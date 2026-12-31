//! What a machine can hold against a label file without knowing the answer. An error is a slip of the
//! labeller; a note is something a person or another labeller should look at.

use super::format::{Basis, Bbox, Dimension, Fact, LabelFile, LandPattern, Limits, Meaning, Span};
use super::targets::{Ask, Asked, COMPLETE_UP_TO, Case};
use super::{norm, vocab};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use zs_extract::{Page, PageText};

/// Labellers read boxes off an image, so a word a little outside still belongs to the box.
const SLACK: f64 = 4.0;

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub errors: Vec<String>,
    pub notes: Vec<String>,
}

/// Every place the file points to, with its path (`pins/5/name`).
pub struct Anchor {
    pub path: String,
    pub page: u32,
    pub bbox: Bbox,
    /// `None` for an ambiguous fact, which quotes nothing.
    pub text: Option<String>,
    pub value: Value,
}

pub fn anchors(path: &str, v: &Value, out: &mut Vec<Anchor>) {
    match v {
        Value::Object(o) => {
            if let (Some(page), Some(Ok(bbox))) = (
                o.get("page").and_then(Value::as_u64),
                o.get("bbox").map(|b| serde_json::from_value::<Bbox>(b.clone())),
            ) {
                out.push(Anchor {
                    path: path.to_owned(),
                    page: page as u32,
                    bbox,
                    text: o.get("text").and_then(Value::as_str).map(str::to_owned),
                    value: o.get("value").cloned().unwrap_or(Value::Null),
                });
                return;
            }
            for (k, v) in o {
                anchors(&join(path, k), v, out);
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                let key = [
                    "number", "quantity", "meaning", "id", "key", "code", "name", "role",
                ]
                .iter()
                .find_map(|k| v.get(k).and_then(Value::as_str))
                .map_or_else(|| i.to_string(), str::to_owned);
                anchors(&join(path, &key), v, out);
            }
        }
        _ => {}
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_owned()
    } else {
        format!("{path}/{key}")
    }
}

/// `doc` is the text layer of the document, `case` the target of the set when the case is in one.
pub fn check(file: &LabelFile, doc: &PageText, case: Option<(&Case, &Asked)>) -> Report {
    check_drawn(file, doc, case, &|_, _| false)
}

/// `drawn` tells whether anything is printed in a box: text of a bitmap is in no text layer.
pub fn check_drawn(
    file: &LabelFile,
    doc: &PageText,
    case: Option<(&Case, &Asked)>,
    drawn: &dyn Fn(u32, Bbox) -> bool,
) -> Report {
    let mut r = Report::default();
    if file.document.pages as usize != doc.pages.len() {
        r.errors.push(format!(
            "document: {} pages stated, the file has {}",
            file.document.pages,
            doc.pages.len()
        ));
    }
    if let Some((c, asked)) = case {
        if c.target != file.target {
            r.errors.push("target: differs from the target of the set".into());
        }
        if c.sha256 != file.document.sha256 {
            r.errors.push("document: not the document of the set".into());
        }
        quantities(file, asked, &mut r);
    }
    page_lists(file, &mut r);
    pins(file, case.map(|c| c.0), &mut r);
    dimensions("package", &file.labels.package.dimensions, &mut r);
    if let LandPattern::Dimensions(d) = &file.labels.land_pattern {
        dimensions("land_pattern", d, &mut r);
    }
    geometry(file, &mut r);
    super::sections::check(file, &mut r);
    for x in &file.labels.ratings {
        for l in x.value.values() {
            let Limits { min, typ, max, unit } = l;
            let path = format!("ratings/{}", x.quantity);
            let kind = vocab::rating(&x.quantity);
            // A ratio is a count: its unit is "".
            let count = kind == Some(vocab::Kind::In(zs_model::Unit::One));
            let shown = if count && unit.is_empty() { "1" } else { unit };
            ordered(&path, [*min, *typ, *max], shown, &mut r);
            // A percentage of another value is allowed anywhere.
            if let (Some(k), Some((_, u))) = (kind, vocab::unit(unit))
                && !k.takes(u)
                && u != zs_model::Unit::Percent
                && !unit.is_empty()
            {
                r.notes
                    .push(format!("{path}: {unit:?} is no unit of this quantity"));
            }
        }
    }
    let labels = serde_json::to_value(&file.labels).unwrap_or_default();
    let mut all = Vec::new();
    anchors("", &labels, &mut all);
    for a in &all {
        place(a, doc, drawn, &mut r);
    }
    ambiguous("", &labels, &mut r);
    r
}

pub fn quantities(file: &LabelFile, asked: &Asked, r: &mut Report) {
    let have: BTreeSet<(&str, Basis)> = file
        .labels
        .ratings
        .iter()
        .map(|x| (x.quantity.as_str(), x.basis))
        .collect();
    for (q, bases) in asked {
        for b in bases {
            if !have.contains(&(q.as_str(), *b)) {
                r.errors.push(format!(
                    "ratings: {q} ({b:?}) is asked and missing; label it not_stated if the sheet has none"
                ));
            }
        }
    }
    for (q, b) in have {
        if !asked.get(q).is_some_and(|bases| bases.contains(&b)) {
            r.errors.push(format!("ratings: {q} ({b:?}) is not asked"));
        }
    }
}

fn page_lists(file: &LabelFile, r: &mut Report) {
    let l = &file.labels;
    let mut check = |name: &str, list: &[u32], used: Vec<(String, u32)>| {
        let set: BTreeSet<u32> = list.iter().copied().collect();
        if set.len() != list.len() || !list.is_sorted() {
            r.errors.push(format!("{name}: not sorted or a page twice"));
        }
        if set.iter().any(|p| *p == 0 || *p > file.document.pages) {
            r.errors.push(format!("{name}: a page outside the document"));
        }
        for (what, page) in used {
            if !set.contains(&page) {
                r.errors.push(format!("{name}: {what} is read from page {page}"));
            }
        }
    };
    let pages = |v: Value| {
        let mut out = Vec::new();
        anchors("", &v, &mut out);
        out.into_iter().map(|a| (a.path, a.page)).collect::<Vec<_>>()
    };
    let json = |v: Result<Value, serde_json::Error>| v.unwrap_or_default();
    let mut pinned = pages(json(serde_json::to_value(&l.pins)));
    pinned.extend(pages(json(serde_json::to_value(&l.contacts))));
    pinned.extend(pages(json(serde_json::to_value(&l.nodes))));
    check("pin_pages", &l.pin_pages, pinned);
    let mut drawn = pages(json(serde_json::to_value(&l.package.dimensions)));
    drawn.extend(pages(json(serde_json::to_value(&l.land_pattern))));
    check("drawing_pages", &l.drawing_pages, drawn);
    check(
        "rating_pages",
        &l.rating_pages,
        pages(json(serde_json::to_value(&l.ratings))),
    );
    let mut tables = pages(json(serde_json::to_value(&l.table)));
    tables.extend(pages(json(serde_json::to_value(&l.codes))));
    check(
        "table_pages",
        l.table_pages.as_deref().unwrap_or_default(),
        tables,
    );
    check(
        "mechanical_pages",
        l.mechanical_pages.as_deref().unwrap_or_default(),
        pages(json(serde_json::to_value(&l.mechanical))),
    );
    check(
        "ordering_pages",
        &l.ordering_pages,
        pages(json(serde_json::to_value(&l.ordering))),
    );
}

/// A pad, or a soldered tab of a shield (`SH1`): in the list of pins, but not in the number of terminals.
fn exposed(number: &str) -> bool {
    ["EP", "SH"].iter().any(|p| {
        number
            .strip_prefix(p)
            .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
    })
}

fn pins(file: &LabelFile, case: Option<&Case>, r: &mut Report) {
    let l = &file.labels;
    let asked = file
        .category
        .as_deref()
        .and_then(vocab::category)
        .is_none_or(|c| c.asks.contains(&Ask::Pins));
    let elsewhere = l.pins_not_stated == Some(true);
    if !asked || elsewhere {
        if !l.pins.is_empty() {
            r.errors.push(if elsewhere {
                "pins: labelled, and pins_not_stated says there are none".into()
            } else {
                "pins: the category does not ask for them".into()
            });
        }
        return;
    }
    let mut seen = BTreeSet::new();
    for p in &l.pins {
        if p.number.trim().is_empty() || p.number.trim() != p.number {
            r.errors.push(format!("pins: {:?} is no pin number", p.number));
        }
        if !seen.insert(p.number.as_str()) {
            r.errors.push(format!("pins: number {} twice", p.number));
        }
    }
    let leads: Vec<&str> = seen.iter().copied().filter(|n| !exposed(n)).collect();
    let want = file.target.terminals as usize;
    if file.partial().is_some() {
        return;
    }
    if !l.pins_complete {
        let sampled: BTreeSet<&str> = l.pins_sampled.iter().flatten().map(String::as_str).collect();
        if want <= COMPLETE_UP_TO {
            r.errors.push(format!(
                "pins: a part with {want} terminals is labelled completely"
            ));
        }
        if sampled != leads.iter().copied().collect() {
            r.errors.push("pins: not the numbers of pins_sampled".into());
        }
        match case.map(Case::sample) {
            Some(Ok(Some(drawn))) if drawn.iter().map(String::as_str).collect::<BTreeSet<_>>() != sampled => {
                r.errors
                    .push("pins_sampled: not the numbers drawn for this case".into());
            }
            Some(Err(e)) => r.errors.push(e),
            _ => {}
        }
        return;
    }
    if l.pins_sampled.is_some() {
        r.errors
            .push("pins_sampled: only when pins_complete is false".into());
    }
    let numeric: Option<BTreeSet<u32>> = leads.iter().map(|n| n.parse().ok()).collect();
    // The document may number the pad under the body as one more lead.
    let pad = numeric
        .as_ref()
        .is_some_and(|n| n.len() == want + 1 && n.contains(&(want as u32 + 1)));
    if leads.len() != want && !pad {
        r.errors.push(format!(
            "pins: {} labelled, the package has {want} terminals",
            leads.len()
        ));
    }
    if let Some(n) = numeric
        && let Some(last) = n.last()
    {
        let gaps: Vec<String> = (1..*last)
            .filter(|i| !n.contains(i))
            .map(|i| i.to_string())
            .collect();
        if !gaps.is_empty() {
            let text = format!("pins: no number {}", gaps.join(", "));
            // An outline with a lead left out keeps the numbers of the full one.
            if leads.len() == want {
                r.notes.push(text);
            } else {
                r.errors.push(text);
            }
        }
    }
}

fn ordered(path: &str, v: [Option<f64>; 3], unit: &str, r: &mut Report) {
    let given: Vec<f64> = v.into_iter().flatten().collect();
    if given.is_empty() {
        r.errors
            .push(format!("{path}: neither minimum, middle nor maximum"));
    }
    if given.iter().any(|x| !x.is_finite()) || !given.is_sorted() {
        r.errors
            .push(format!("{path}: {given:?} is not in ascending order"));
    }
    if unit.trim().is_empty() {
        r.errors.push(format!("{path}: no unit"));
    }
}

pub fn millimetres(unit: &str) -> Option<f64> {
    match unit.trim().to_lowercase().as_str() {
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => Some(1.0),
        "in" | "inch" | "inches" | "\"" => Some(25.4),
        "mil" | "mils" => Some(0.0254),
        "um" | "µm" | "μm" => Some(0.001),
        "cm" => Some(10.0),
        _ => None,
    }
}

fn dimensions(section: &str, list: &[Dimension], r: &mut Report) {
    for d in list {
        let path = format!(
            "{section}/{:?}{}",
            d.meaning,
            d.symbol.as_ref().map(|s| format!(" ({s})")).unwrap_or_default()
        );
        for v in d.value.values() {
            ordered(&path, [v.min, v.nom, v.max], &v.unit, r);
            if [v.min, v.nom, v.max].into_iter().flatten().any(|x| x < 0.0) {
                r.errors.push(format!("{path}: negative"));
            }
            let angle = d.meaning == Meaning::Other && norm::fold(&v.unit).starts_with('°');
            if millimetres(&v.unit).is_none() && !angle {
                r.errors
                    .push(format!("{path}: {:?} is no unit of length", v.unit));
            }
        }
    }
}

/// The smallest and largest value of a dimension that is stated once and without doubt, in millimetres.
fn range(list: &[Dimension], m: Meaning) -> Option<(f64, f64)> {
    let mut hits = list.iter().filter(|d| d.meaning == m);
    let (d, None) = (hits.next()?, hits.next()) else {
        return None;
    };
    let Fact::Read { value, .. } = &d.value else {
        return None;
    };
    let Span { min, nom, max, unit } = value;
    let k = millimetres(unit)?;
    let v: Vec<f64> = [*min, *nom, *max].into_iter().flatten().map(|x| x * k).collect();
    Some((*v.first()?, *v.last()?))
}

fn geometry(file: &LabelFile, r: &mut Report) {
    let d = &file.labels.package.dimensions;
    let get = |m| range(d, m);
    let n = file.target.terminals;
    let sides: Vec<(f64, f64)> = [Meaning::BodyLength, Meaning::BodyWidth]
        .into_iter()
        .filter_map(get)
        .collect();
    let longest = sides.iter().map(|s| s.1).fold(0.0, f64::max);
    // The longer side may be the one a scan hides.
    let hidden = d.iter().any(|d| {
        matches!(d.meaning, Meaning::BodyLength | Meaning::BodyWidth)
            && matches!(d.value, Fact::Unreadable { .. })
    });
    if let Some((pitch, _)) = get(Meaning::Pitch)
        && longest > 0.0
        && !hidden
        && n >= 4
    {
        // The arrangement with the fewest gaps in a row that the count allows: a grid, four rows, two.
        let family = file
            .labels
            .package
            .family_as_printed
            .values()
            .first()
            .cloned()
            .unwrap_or_default()
            .to_uppercase();
        let grid = ["BGA", "CSP", "LGA"].iter().any(|f| family.contains(f));
        let quad = family.contains("QF") || family.contains("LCC");
        let row = if grid {
            f64::from(n).sqrt().ceil()
        } else if family.contains("SIP") || family.contains("TO-") {
            f64::from(n)
        } else if quad {
            (f64::from(n) / 4.0).ceil()
        } else if family.contains("SO") || family.contains("DIP") || family.contains("DFN") {
            (f64::from(n) / 2.0).ceil()
        } else {
            (f64::from(n) / 4.0).ceil()
        };
        let span = pitch * (row - 1.0);
        if span > longest * 1.02 {
            r.errors.push(format!(
                "package: {} gaps of {pitch:.3} mm are {span:.2} mm, the body is {longest:.2} mm",
                row - 1.0
            ));
        } else if row > 1.0 && span < longest * 0.2 {
            r.notes.push(format!(
                "package: {} gaps of {pitch:.3} mm fill only {span:.2} mm of the body's {longest:.2} mm",
                row - 1.0
            ));
        }
    }
    let shortest = sides.iter().map(|s| s.0).fold(f64::MAX, f64::min);
    let mut within = |small: Meaning, large: Option<(f64, f64)>, name: &str| {
        if let (Some(s), Some(l)) = (get(small), large)
            && s.0 > l.1
        {
            r.errors.push(format!(
                "package: {small:?} of {:.3} mm is larger than {name} of {:.3} mm",
                s.0, l.1
            ));
        }
    };
    within(Meaning::Standoff, get(Meaning::Height), "the height");
    within(Meaning::LeadWidth, get(Meaning::Pitch), "the pitch");
    within(Meaning::LeadLength, get(Meaning::LeadSpan), "the lead span");
    if let Some((_, span)) = get(Meaning::LeadSpan)
        && shortest < f64::MAX
        && span < shortest * 0.98
    {
        r.errors.push(format!(
            "package: the leads span {span:.2} mm, less than the body's {shortest:.2} mm"
        ));
    }
}

fn ambiguous(path: &str, v: &Value, r: &mut Report) {
    match v {
        Value::Object(o) => {
            if let Some(Value::Array(a)) = o.get("ambiguous") {
                if a.len() < 2 {
                    r.errors
                        .push(format!("{path}: ambiguous with fewer than two readings"));
                }
                if o.get("reason")
                    .and_then(Value::as_str)
                    .is_none_or(|s| s.trim().is_empty())
                {
                    r.errors.push(format!("{path}: ambiguous without a reason"));
                }
                return;
            }
            for (k, v) in o {
                ambiguous(&join(path, k), v, r);
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                ambiguous(&join(path, &i.to_string()), v, r);
            }
        }
        _ => {}
    }
}

fn place(a: &Anchor, doc: &PageText, drawn: &dyn Fn(u32, Bbox) -> bool, r: &mut Report) {
    let path = &a.path;
    let Some(page) = a.page.checked_sub(1).and_then(|i| doc.pages.get(i as usize)) else {
        r.errors
            .push(format!("{path}: page {} of {}", a.page, doc.pages.len()));
        return;
    };
    let [x0, y0, x1, y1] = a.bbox;
    let (w, h) = (f64::from(page.width), f64::from(page.height));
    // A turned page is sized one way by some tools and the other way by others.
    let inside = |w: f64, h: f64| x0 >= -1.0 && y0 >= -1.0 && x1 <= w + 1.0 && y1 <= h + 1.0;
    if !(x0 < x1 && y0 < y1 && (inside(w, h) || inside(h, w))) {
        r.errors.push(format!(
            "{path}: box {:?} is not on page {} of {w} x {h} points",
            a.bbox, a.page
        ));
        return;
    }
    let Some(text) = &a.text else { return };
    let wanted = norm::quoted(text);
    if wanted.is_empty() {
        r.errors.push(format!("{path}: no text quoted"));
        return;
    }
    let near = in_box(page, a.bbox);
    let have: String = near.concat();
    let missing: Vec<&String> = wanted.iter().filter(|q| !stands(q, &near, &have)).collect();
    if !missing.is_empty() {
        let quote: usize = wanted.iter().map(|q| q.chars().count()).sum();
        let little = have.chars().count() * 2 < quote;
        match find(page, &wanted) {
            // The same word elsewhere on the page is no proof against a box in which a picture is.
            Some(_) if little && drawn(a.page, a.bbox) => r.notes.push(format!(
                "{path}: {text:?} cannot be checked, page {} has a picture there",
                a.page
            )),
            Some(b) => r.errors.push(format!(
                "{path}: {text:?} is not in the box {:?} but stands at {b:.0?} on page {}",
                a.bbox, a.page
            )),
            None if little => r.notes.push(format!(
                "{path}: {text:?} cannot be checked, page {} has no text there",
                a.page
            )),
            None => r.errors.push(format!(
                "{path}: {text:?} is not in the box {:?} of page {}, which reads {:?}",
                a.bbox,
                a.page,
                have.chars().take(60).collect::<String>()
            )),
        }
        return;
    }
    let quoted: String = wanted.concat();
    let lost = unread(&a.value, &quoted);
    if !lost.is_empty() && !quoted.contains("+/-") {
        r.notes.push(format!(
            "{path}: {} does not stand in the quoted {text:?}",
            lost.join(", ")
        ));
    }
}

/// The words whose middle is in the box, line by line.
pub fn in_box(page: &Page, b: Bbox) -> Vec<String> {
    let inside = |w: &[f32; 4]| {
        let x = f64::from(w[0] + w[2]) / 2.0;
        let y = f64::from(w[1] + w[3]) / 2.0;
        // A word may be longer than the box around its first half.
        let covers = f64::from(w[0]) < b[2] && f64::from(w[2]) > b[0];
        (x > b[0] - SLACK && x < b[2] + SLACK || covers) && y > b[1] - SLACK && y < b[3] + SLACK
    };
    let mut words: Vec<_> = page
        .lines
        .iter()
        .flat_map(|l| &l.words)
        .filter(|w| inside(&w.bbox))
        .collect();
    // The cells of a row are lines of their own in the text layer: read by height, then from the left.
    words.sort_by(|a, b| {
        let y = |w: &zs_extract::Word| (w.bbox[1] + w.bbox[3]) / 2.0;
        ((y(a) / 3.0).round(), a.bbox[0])
            .partial_cmp(&((y(b) / 3.0).round(), b.bbox[0]))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    words.iter().map(|w| norm::plain(&w.text)).collect()
}

/// In one piece, or made of the words in the box in another order (a cell of two lines, small capitals set
/// apart), each used once.
pub fn stands(quote: &str, words: &[String], joined: &str) -> bool {
    if joined.contains(quote) {
        return true;
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for w in words.iter().filter(|w| !w.is_empty()) {
        *counts.entry(w).or_default() += 1;
    }
    let mut rest = quote;
    while !rest.is_empty() {
        let Some(w) = counts
            .iter()
            .filter(|(w, n)| **n > 0 && rest.starts_with(**w))
            .map(|(w, _)| *w)
            .max_by_key(|w| w.len())
        else {
            return false;
        };
        *counts.get_mut(w).expect("a counted word") -= 1;
        rest = &rest[w.len()..];
    }
    true
}

/// Where the whole quotation stands in one line of the page.
fn find(page: &Page, wanted: &[String]) -> Option<[f32; 4]> {
    // A bare number stands on every page somewhere: that says nothing about this one.
    if wanted.iter().map(|q| q.chars().count()).sum::<usize>() < 3 {
        return None;
    }
    page.lines
        .iter()
        .find(|l| {
            let t = norm::plain(&l.text);
            wanted.iter().all(|q| t.contains(q.as_str()))
        })
        .map(|l| l.bbox)
}

/// The parts of a value that the quotation does not hold.
fn unread(value: &Value, quoted: &str) -> Vec<String> {
    match value {
        Value::String(s) => {
            let s = norm::plain(s);
            if quoted.contains(&s) { Vec::new() } else { vec![s] }
        }
        Value::Object(o) => o
            .iter()
            .filter(|(k, _)| *k != "unit")
            .filter_map(|(_, v)| v.as_f64())
            // `10 Ω to 1 MΩ` is one amount in MΩ: one of the prefixes has to give the printed digits.
            .filter(|x| {
                !(-4..=4).any(|k| {
                    let y = (x.abs() * 1000f64.powi(k) * 1e6).round() / 1e6;
                    y > 0.0 && quoted.contains(y.to_string().trim_start_matches('0'))
                })
            })
            .map(|x| x.abs().to_string())
            .filter(|s| !quoted.contains(s.trim_start_matches('0')))
            .collect(),
        _ => Vec::new(),
    }
}
