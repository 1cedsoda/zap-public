//! Pins outside pin tables: pinout drawings (a name beside, above or below each pin number), onsemi's
//! `STYLE 21: PIN 1. GATE 2. SOURCE 3. DRAIN` lists picked by the `STYLE 21` the first page names, and
//! plain `1. GATE` lists. Only a set that numbers exactly the package's pins is taken: drawings and
//! lists carry no header that says what they are.

use crate::layout::{self, Row};
use crate::package::package_keys;
use crate::{Page, PageText, Word};
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use zs_identity::PackageName;

/// Pin number to name, with the page and box of the whole set.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub page: u32,
    pub pins: BTreeMap<u32, String>,
    pub bbox: [f32; 4],
    /// Numbers not read but placed from the package's numbering (`dual_row`).
    pub inferred: Vec<u32>,
}

fn xc(w: &Word) -> f32 {
    (w.bbox[0] + w.bbox[2]) / 2.0
}

fn yc(w: &Word) -> f32 {
    (w.bbox[1] + w.bbox[3]) / 2.0
}

fn number(w: &Word) -> Option<u32> {
    let t = w.text.trim();
    if t.is_empty() || t.len() > 3 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok().filter(|n| (1..=600).contains(n))
}

/// A drawing label that names a pin: letters, not a package name or a drawing caption.
fn name_word(w: &Word) -> Option<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[A-Za-z0-9~/_+#!\-−–.\[\]']{1,20}$").expect("valid regex"));
    let t = crate::pins::clean_name(&w.text);
    let caption = [
        "TOP", "VIEW", "BOTTOM", "SIDE", "PIN", "PINS", "PAD", "PACKAGE", "FIGURE", "FIG", "MARKING", "AND",
        "OR", "OF", "THE", "SEE", "NOTE", "(TOP", "VIEW)",
    ];
    // Pin labels are mostly capitals (`VCC`, `QSPI_CSn`, `nRST`); words of prose (`Features`) are not.
    let upper = t.chars().filter(char::is_ascii_uppercase).count();
    let lower = t.chars().filter(char::is_ascii_lowercase).count();
    (re.is_match(&t)
        && upper > 0
        && upper >= lower
        && !caption.contains(&t.to_uppercase().as_str())
        && package_keys(&t).is_empty())
    .then_some(t)
}

fn grow(b: [f32; 4], w: &[f32; 4]) -> [f32; 4] {
    [b[0].min(w[0]), b[1].min(w[1]), b[2].max(w[2]), b[3].max(w[3])]
}

struct Pair {
    num: u32,
    name: String,
    bbox: [f32; 4],
}

/// Rows with subscripts joined to their base (`V` `CC` to `VCC`, `A` `0` to `A0`): a smaller word
/// right after another. The subscript sits lower and may fall into the next row (NE555 `V` `CC`
/// beside a row of FK pin numbers), so it is looked up in every row.
pub(crate) fn subscripts_joined(rows: &[Row]) -> Vec<Row> {
    let mut out: Vec<Row> = rows.to_vec();
    let mut used = vec![Vec::new(); rows.len()];
    for (ri, r) in rows.iter().enumerate() {
        for (wi, base) in r.words.iter().enumerate() {
            let letters = base.text.trim_start_matches(['+', '-', '−', '–']);
            if used[ri].contains(&wi)
                || !(1..=2).contains(&letters.len())
                || !letters.chars().all(|c| c.is_ascii_alphabetic())
            {
                continue;
            }
            let h = base.bbox[3] - base.bbox[1];
            let sub = rows.iter().enumerate().find_map(|(rj, o)| {
                o.words.iter().enumerate().find_map(|(wj, w)| {
                    let gap = w.bbox[0] - base.bbox[2];
                    let hs = w.bbox[3] - w.bbox[1];
                    let inside = yc(w) > base.bbox[1] && yc(w) < base.bbox[3] + 0.3 * h;
                    ((rj, wj) != (ri, wi)
                        && !used[rj].contains(&wj)
                        && (-0.5..1.5).contains(&gap)
                        && hs < 0.85 * h
                        && inside)
                        .then_some((rj, wj))
                })
            });
            if let Some((rj, wj)) = sub {
                let w = &rows[rj].words[wj];
                let b = &mut out[ri].words[wi];
                b.text.push_str(&w.text);
                b.bbox = grow(b.bbox, &w.bbox);
                used[rj].push(wj);
            }
        }
    }
    for (r, u) in out.iter_mut().zip(&used) {
        let mut i = 0;
        r.words.retain(|_| {
            i += 1;
            !u.contains(&(i - 1))
        });
    }
    out
}

/// A label the PDF broke into two words with no space between (`PC13-TAMPER-RT` `C`) as one.
fn split_words_joined(row: &Row) -> Row {
    let mut out = row.clone();
    let mut words: Vec<Word> = Vec::new();
    for w in &row.words {
        if let Some(last) = words.last_mut() {
            let h = last.bbox[3] - last.bbox[1];
            let gap = w.bbox[0] - last.bbox[2];
            let same = ((w.bbox[3] - w.bbox[1]) - h).abs() <= 0.15 * h;
            // Absolute too: rotated labels of a QFP side are tall boxes a hair apart.
            if (-0.5..(0.2 * h).min(1.2)).contains(&gap)
                && same
                && number(w).is_none()
                && number(last).is_none()
            {
                last.text.push_str(&w.text);
                last.bbox = grow(last.bbox, &w.bbox);
                continue;
            }
        }
        words.push(w.clone());
    }
    out.words = words;
    out
}

/// Number–name pairs of a page: a name right before or after a number in a row (the sides of a SOIC or
/// QFP drawing), or for a row of bare numbers the name straight above or below each (SOT-23 drawings,
/// the rotated names along the top and bottom of a QFP).
fn pairs(page: &Page, rows: &[Row], lenient: bool) -> Vec<Pair> {
    let mut out = Vec::new();
    let rows: Vec<Row> = subscripts_joined(rows).iter().map(split_words_joined).collect();
    let rows = &rows[..];
    let words: Vec<&Word> = rows.iter().flat_map(|r| r.words.iter()).collect();
    for r in rows {
        let ws = &r.words;
        // `7 6 5 4 3 2 1 0`: the bits of a register.
        if ws
            .windows(3)
            .any(|w| ["2", "1", "0"] == [&*w[0].text, &*w[1].text, &*w[2].text])
        {
            continue;
        }
        let all_numbers = ws.len() >= 2 && ws.iter().all(|w| number(w).is_some());
        for (i, w) in ws.iter().enumerate() {
            let Some(n) = number(w) else { continue };
            if all_numbers {
                let width = (w.bbox[2] - w.bbox[0]).max(4.0);
                let best = words
                    .iter()
                    .filter(|o| number(o).is_none() && (xc(o) - xc(w)).abs() <= width.max(6.0))
                    .filter(|o| {
                        let d = (yc(o) - yc(w)).abs();
                        d > 2.0 && d < 90.0
                    })
                    .filter_map(|o| name_word(o).map(|t| (t, *o)))
                    // Rotated labels of a QFP side stand at one height, a pitch apart: the column
                    // decides before the distance.
                    .min_by(|a, b| {
                        let d = |o: &Word| 4.0 * (xc(o) - xc(w)).abs() + (yc(o) - yc(w)).abs();
                        d(a.1).total_cmp(&d(b.1))
                    });
                if let Some((name, o)) = best {
                    out.push(Pair {
                        num: n,
                        name,
                        bbox: grow(w.bbox, &o.bbox),
                    });
                }
                continue;
            }
            let h = (w.bbox[3] - w.bbox[1]).max(4.0);
            let near = |o: &Word| {
                let gap = if o.bbox[0] >= w.bbox[2] {
                    o.bbox[0] - w.bbox[2]
                } else {
                    w.bbox[0] - o.bbox[2]
                };
                (gap <= 6.0 * h).then_some(gap)
            };
            let left = i
                .checked_sub(1)
                .map(|j| &ws[j])
                .and_then(|o| near(o).map(|g| (o, g)));
            let right = ws.get(i + 1).and_then(|o| near(o).map(|g| (o, g)));
            // Lenient: any word with letters; the whole label is checked once it is complete.
            let word_ok = |o: &Word| {
                if lenient {
                    (number(o).is_none() && o.text.chars().any(char::is_alphabetic)).then(|| o.text.clone())
                } else {
                    name_word(o)
                }
            };
            let named_left = left.and_then(|(o, g)| word_ok(o).map(|t| (t, o, g)));
            let named_right = right.and_then(|(o, g)| word_ok(o).map(|t| (t, o, g)));
            let num_left = left.is_none_or(|(o, _)| number(o).is_some());
            let num_right = right.is_none_or(|(o, _)| number(o).is_some());
            let pick = match (named_left, named_right) {
                (Some(l), None) if num_right => Some(l),
                (None, Some(rt)) if num_left => Some(rt),
                (Some(l), Some(rt)) => Some(if l.2 <= rt.2 { l } else { rt }),
                _ => None,
            };
            // A number alone in its row with its label just above or below (`C` over `1` beside a
            // SOT-23 outline).
            let pick = pick.or_else(|| {
                if lenient || left.is_some() || right.is_some() {
                    return None;
                }
                words
                    .iter()
                    .filter(|o| number(o).is_none())
                    .filter(|o| {
                        let half = (o.bbox[2] - o.bbox[0]).max(w.bbox[2] - w.bbox[0]) * 0.8;
                        let dy = (yc(o) - yc(w)).abs();
                        (xc(o) - xc(w)).abs() <= half && dy > 2.0 && dy < 2.5 * h
                    })
                    .filter_map(|o| name_word(o).map(|t| (t, *o)))
                    .min_by(|a, b| (yc(a.1) - yc(w)).abs().total_cmp(&(yc(b.1) - yc(w)).abs()))
                    .map(|(t, o)| (t, o, 0.0))
            });
            if let Some((name, o, _)) = pick {
                let mut name = name;
                let mut bbox = grow(w.bbox, &o.bbox);
                if lenient {
                    // `Non-inverting input 1`: the words of the label run up to the number.
                    let left_side = o.bbox[2] <= w.bbox[0];
                    let at = ws.iter().position(|x| std::ptr::eq(x, o)).unwrap_or(i);
                    let mut parts = vec![o.text.clone()];
                    let mut k = at;
                    loop {
                        let next = if left_side { k.checked_sub(1) } else { Some(k + 1) };
                        let Some(j) = next.filter(|&j| j < ws.len()) else {
                            break;
                        };
                        let (a, b) = if left_side {
                            (&ws[j], &ws[k])
                        } else {
                            (&ws[k], &ws[j])
                        };
                        if b.bbox[0] - a.bbox[2] > 0.5 * h || number(&ws[j]).is_some() {
                            break;
                        }
                        if left_side {
                            parts.insert(0, ws[j].text.clone());
                        } else {
                            parts.push(ws[j].text.clone());
                        }
                        bbox = grow(bbox, &ws[j].bbox);
                        k = j;
                    }
                    name = crate::pins::clean_name(&parts.join(" "));
                    let label = name.starts_with(|c: char| c.is_ascii_uppercase() || "+-".contains(c));
                    if !label || name.len() > 32 || !package_keys(&name).is_empty() {
                        continue;
                    }
                }
                out.push(Pair { num: n, name, bbox });
            }
        }
    }
    let _ = page;
    out
}

fn close(a: &[f32; 4], b: &[f32; 4], d: f32) -> bool {
    a[0] - d <= b[2] && b[0] - d <= a[2] && a[1] - d <= b[3] && b[1] - d <= a[3]
}

/// Pairs of one drawing: the two sides of a SOIC sit a package body apart, rows of pins closer.
fn near_pair(a: &[f32; 4], b: &[f32; 4]) -> bool {
    let (dx, dy) = (80.0, 40.0);
    a[0] - dx <= b[2] && b[0] - dx <= a[2] && a[1] - dy <= b[3] && b[1] - dy <= a[3]
}

/// Whether the numbers are exactly 1..=n, or 1..=n-1 for a package whose last terminal is the pad.
fn complete(pins: &BTreeMap<u32, String>, n: u32) -> bool {
    let k = pins.len() as u32;
    if n <= 3 {
        // A discrete's drawing may leave its unused middle pin unnamed.
        return k + 1 >= n && k >= 2 && pins.keys().all(|p| (1..=n).contains(p));
    }
    (k == n || k + 1 == n && n > 4) && pins.keys().copied().eq(1..=k)
}

/// A cluster of pairs as one drawing when it numbers the pins without a clash; drawings side by side
/// or stacked (PDIP, SOIC, TSSOP of one part) are cut apart at the widest gap and judged again.
fn judge(members: &[&Pair], n: u32, page: u32, depth: u32, out: &mut Vec<Found>) {
    if members.is_empty() {
        return;
    }
    let mut pins: BTreeMap<u32, String> = BTreeMap::new();
    let mut clash = false;
    let mut bbox = members[0].bbox;
    for p in members {
        bbox = grow(bbox, &p.bbox);
        match pins.get(&p.num) {
            Some(name) if *name != p.name => clash = true,
            Some(_) => {}
            None => {
                pins.insert(p.num, p.name.clone());
            }
        }
    }
    let mut names: Vec<&String> = pins.values().collect();
    names.sort();
    names.dedup();
    // One name on most pins is a caption read many times, but for a power transistor's leads.
    let power = pins.len() == 8 && names.iter().all(|n| ["G", "D", "S"].contains(&n.as_str()));
    let varied = 2 * names.len() >= pins.len() || power && names.len() == 3;
    if !clash && varied && complete(&pins, n) {
        out.push(Found {
            page,
            pins,
            bbox,
            inferred: Vec::new(),
        });
        return;
    }
    if !clash || depth >= 3 || members.len() < 4 {
        return;
    }
    let cut = |axis: usize| {
        let mut c: Vec<f32> = members
            .iter()
            .map(|p| (p.bbox[axis] + p.bbox[axis + 2]) / 2.0)
            .collect();
        c.sort_by(f32::total_cmp);
        c.windows(2)
            .map(|w| (w[1] - w[0], (w[0] + w[1]) / 2.0))
            .max_by(|a, b| a.0.total_cmp(&b.0))
    };
    let (Some(x), Some(y)) = (cut(0), cut(1)) else {
        return;
    };
    let (axis, at) = if x.0 >= y.0 { (0, x.1) } else { (1, y.1) };
    let (a, b): (Vec<&Pair>, Vec<&Pair>) = members
        .iter()
        .partition(|p| (p.bbox[axis] + p.bbox[axis + 2]) / 2.0 < at);
    judge(&a, n, page, depth + 1, out);
    judge(&b, n, page, depth + 1, out);
}

/// The number–name pairs of one page, for the accuracy harness's dumps.
pub(crate) fn debug(doc: &PageText, page: u32) -> String {
    let mut s = String::new();
    for p in doc.pages.iter().filter(|p| p.number == page) {
        let rows = layout::rows(p);
        for x in pairs(p, &rows, false) {
            s.push_str(&format!("{} {} {:?}\n", x.num, x.name, x.bbox));
        }
    }
    s
}

/// Pin sets drawn on the pages: clusters of nearby pairs that number 1..=n without a clash.
fn drawings(doc: &PageText, n: u32, lenient: bool) -> Vec<Found> {
    let mut out = Vec::new();
    for page in &doc.pages {
        let rows = layout::rows(page);
        let ps = pairs(page, &rows, lenient);
        let mut cluster: Vec<usize> = (0..ps.len()).collect();
        fn root(c: &mut [usize], i: usize) -> usize {
            let mut i = i;
            while c[i] != i {
                c[i] = c[c[i]];
                i = c[i];
            }
            i
        }
        for i in 0..ps.len() {
            for j in i + 1..ps.len() {
                if near_pair(&ps[i].bbox, &ps[j].bbox) {
                    let (a, b) = (root(&mut cluster, i), root(&mut cluster, j));
                    cluster[a] = b;
                }
            }
        }
        let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for i in 0..ps.len() {
            let r = root(&mut cluster, i);
            groups.entry(r).or_default().push(i);
        }
        for g in groups.values() {
            let members: Vec<&Pair> = g.iter().map(|&i| &ps[i]).filter(|p| p.num <= n + 1).collect();
            judge(&members, n, page.number, 0, &mut out);
        }
    }
    out
}

fn list_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:PIN\s+)?(\d{1,2})\s*[.:\-–]\s*([A-Za-z][A-Za-z0-9/_+#.()\-−–' ]{0,24})$")
            .expect("valid regex")
    })
}

fn named_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([A-Z][A-Za-z0-9_/#+\-]{0,15})\s*\(\s*[Pp]in\s*(\d{1,3})\s*\)").expect("valid regex")
    })
}

/// `STYLE 21:` lists of the outline page, the one the document names elsewhere as `STYLE 21`.
fn style_list(doc: &PageText, n: u32) -> Option<Found> {
    static NAMED: OnceLock<Regex> = OnceLock::new();
    static HEAD: OnceLock<Regex> = OnceLock::new();
    let named = NAMED.get_or_init(|| Regex::new(r"^STYLE\s+(\d{1,2})$").expect("valid regex"));
    let head = HEAD.get_or_init(|| Regex::new(r"^STYLE\s+(\d{1,2}):$").expect("valid regex"));
    let mut style = None;
    for page in &doc.pages {
        for r in layout::rows(page) {
            for c in layout::cells(&r.words) {
                if let Some(m) = named.captures(c.text().trim()) {
                    style = style.or(Some(m[1].to_owned()));
                }
            }
        }
    }
    let style = style?;
    for page in &doc.pages {
        let rows = layout::rows(page);
        for (i, r) in rows.iter().enumerate() {
            // Words of a row as `STYLE` + `21:` pairs.
            for (k, w) in r.words.iter().enumerate() {
                let Some(next) = r.words.get(k + 1) else {
                    continue;
                };
                let text = format!("{} {}", w.text, next.text);
                let Some(m) = head.captures(&text) else {
                    continue;
                };
                if m[1] != style {
                    continue;
                }
                let (x0, y0) = (w.bbox[0], w.bbox[3]);
                // The column of this style: up to the next `STYLE` heading of the row.
                let heads: Vec<f32> = r
                    .words
                    .iter()
                    .filter(|o| o.text == "STYLE")
                    .map(|o| o.bbox[0])
                    .collect();
                let left = heads
                    .iter()
                    .copied()
                    .filter(|&x| x < x0)
                    .fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.max(x))))
                    .map_or(x0 - 15.0, |p| x0 - 0.25 * (x0 - p));
                let right = heads
                    .iter()
                    .copied()
                    .filter(|&x| x > x0)
                    .fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.min(x))))
                    .map_or(x0 + 150.0, |nx| nx - 2.0);
                let mut pins = BTreeMap::new();
                let mut bbox = grow(w.bbox, &next.bbox);
                for below in rows[i + 1..].iter().take(6) {
                    if below.center() - y0 > 60.0 {
                        break;
                    }
                    let ws: Vec<Word> = below
                        .words
                        .iter()
                        .filter(|o| o.bbox[0] >= left && o.bbox[0] < right)
                        .cloned()
                        .collect();
                    if ws.iter().any(|o| o.text == "STYLE") {
                        break;
                    }
                    let text = layout::join(&ws);
                    if let Some(c) = list_re().captures(text.trim()) {
                        if let Ok(num) = c[1].parse::<u32>() {
                            pins.insert(num, c[2].trim().to_owned());
                        }
                        for o in &ws {
                            bbox = grow(bbox, &o.bbox);
                        }
                    }
                }
                if complete(&pins, n) {
                    return Some(Found {
                        inferred: Vec::new(),
                        page: page.number,
                        pins,
                        bbox,
                    });
                }
            }
        }
    }
    None
}

/// `1. GATE`, `2. SOURCE`, `3. DRAIN` as cells of one page.
fn plain_list(doc: &PageText, n: u32) -> Option<Found> {
    for page in &doc.pages {
        let mut pins = BTreeMap::new();
        let mut bbox: Option<[f32; 4]> = None;
        for r in layout::rows(page) {
            for c in layout::cells(&r.words) {
                let text = c.text();
                if text.trim_start().starts_with("STYLE") {
                    continue;
                }
                // `1. GATE` or `TEMP (Pin 1): Temperature Sense Input.`
                let (num, name) = if let Some(m) = list_re().captures(text.trim()) {
                    (m[1].parse::<u32>().ok(), m[2].trim().to_owned())
                } else if let Some(m) = named_re().captures(text.trim()) {
                    (m[2].parse::<u32>().ok(), m[1].to_owned())
                } else {
                    continue;
                };
                let Some(num) = num else { continue };
                if pins.contains_key(&num) {
                    continue;
                }
                pins.insert(num, name);
                let b = layout::union(&c.words).unwrap_or([0.0; 4]);
                bbox = Some(bbox.map_or(b, |x| grow(x, &b)));
            }
        }
        // A tab or pad counted as the last terminal (SOT-223-4) is not listed.
        if complete(&pins, n) || n == 4 && pins.keys().copied().eq(1..n) {
            return Some(Found {
                inferred: Vec::new(),
                page: page.number,
                pins,
                bbox: bbox.unwrap_or([0.0; 4]),
            });
        }
    }
    None
}

/// The drawn or listed pins of the package: a named style first, then a drawing that sits next to the
/// package's name, any complete drawing, a plain list.
pub(crate) fn pins(doc: &PageText, n: u32, want: Option<&PackageName>) -> Option<Found> {
    if n < 2 {
        return None;
    }
    if let Some(f) = style_list(doc, n) {
        return Some(f);
    }
    // A package name next to the drawing: the wanted one, or (no want) one with n terminals.
    #[derive(Clone, Copy, PartialEq)]
    enum Label {
        Same,
        Agrees,
        Count,
    }
    let labelled = |f: &Found, need: Label| {
        doc.pages
            .iter()
            .filter(|p| p.number == f.page)
            .flat_map(|p| p.lines.iter())
            .filter(|l| close(&l.bbox, &f.bbox, 60.0))
            .any(|l| {
                package_keys(&l.text).iter().any(|(_, _, k)| match want {
                    Some(w) => match need {
                        Label::Same => k.name() == w.name(),
                        Label::Agrees => k.agrees(w),
                        Label::Count => k.agrees(w) || k.leads() == n,
                    },
                    None => k.leads() == n,
                })
            })
    };
    let found = drawings(doc, n, false);
    if want.is_some()
        && let Some(f) = [Label::Same, Label::Agrees]
            .into_iter()
            .find_map(|need| found.iter().find(|f| labelled(f, need)))
    {
        return Some(f.clone());
    }
    // A numbered list (`1- Ground/Adjust`) says what it is; an unlabelled drawing may be another
    // package's (the TO-252 beside the SOT-223).
    if let Some(f) = plain_list(doc, n) {
        return Some(f);
    }
    if let Some(f) = found.first() {
        return Some(f.clone());
    }
    // Mixed-case labels (`Non-inverting input`, `Output`) only beside a package name that fits.
    drawings(doc, n, true)
        .into_iter()
        .find(|f| labelled(f, Label::Count))
}

/// A dual-row drawing (SOIC, SOP, DIP, TSSOP, MSOP) read in part: the pin numbers that were read lie
/// in two columns and fit the counter-clockwise numbering at one pitch (pin `k` of the left column at
/// `y1 + (k - 1) * pitch`, pin `m` of the right one at `y1 + (n - m) * pitch`), so the unread ones
/// are placed from their slot and marked as inferred. Each slot takes the label beside it; a label
/// between two slots with none of their own (`Inputs A` with a brace) goes to both, with the sign
/// (`−`, `+`) that sits on one slot's row and no other (`Inputs A +`).
pub(crate) fn dual_row(doc: &PageText, n: u32, want: Option<&PackageName>) -> Option<Found> {
    let dual = [
        "SOIC", "SOP", "DIP", "PDIP", "TSSOP", "MSOP", "SSOP", "VSSOP", "ESOP",
    ];
    if n < 6 || !n.is_multiple_of(2) || want.is_some_and(|k| !dual.contains(&k.family.as_str())) {
        return None;
    }
    let half = n / 2;
    let sign_of = |t: &str| match t {
        "+" => Some('+'),
        "-" | "−" | "—" | "–" => Some('-'),
        _ => None,
    };
    for page in &doc.pages {
        let words: Vec<&Word> = page.lines.iter().flat_map(|l| l.words.iter()).collect();
        // Numbers, also with a sign glued on (`3+`, `-6`).
        let mut nums: Vec<(u32, &Word, Option<char>)> = Vec::new();
        for w in &words {
            let t = w.text.trim();
            let (body, sign) = match (t.strip_suffix(['+', '-', '−']), t.strip_prefix(['+', '-', '−'])) {
                (Some(b), _) => (b, sign_of(&t[b.len()..])),
                (None, Some(b)) => (b, sign_of(&t[..t.len() - b.len()])),
                _ => (t, None),
            };
            if let Ok(k) = body.parse::<u32>()
                && (1..=n).contains(&k)
                && body.len() <= 2
            {
                nums.push((k, w, sign));
            }
        }
        // Two columns: pins 1..=half on the left, the rest on the right, one x each.
        let col = |left: bool| -> Vec<(u32, f32, f32, Option<char>)> {
            nums.iter()
                .filter(|(k, _, _)| (*k <= half) == left)
                .map(|(k, w, s)| (*k, xc(w), yc(w), *s))
                .collect()
        };
        let (l, r) = (col(true), col(false));
        if l.len() < 2 || r.len() < 2 || ((l.len() + r.len()) as u32) * 4 < n * 3 {
            continue;
        }
        let spread = |c: &[(u32, f32, f32, Option<char>)]| {
            let xs: Vec<f32> = c.iter().map(|e| e.1).collect();
            xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min)
        };
        let lx = l.iter().map(|e| e.1).sum::<f32>() / l.len() as f32;
        let rx = r.iter().map(|e| e.1).sum::<f32>() / r.len() as f32;
        if spread(&l) > 8.0 || spread(&r) > 8.0 || rx - lx < 20.0 {
            continue;
        }
        // Slot index of each read number, then a least-squares line y = y1 + slot * pitch.
        let slot = |k: u32| if k <= half { k - 1 } else { n - k };
        let pts: Vec<(f32, f32)> = l.iter().chain(&r).map(|e| (slot(e.0) as f32, e.2)).collect();
        let m = pts.len() as f32;
        let (sx, sy) = pts.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        let sxx: f32 = pts.iter().map(|p| p.0 * p.0).sum();
        let sxy: f32 = pts.iter().map(|p| p.0 * p.1).sum();
        let den = m * sxx - sx * sx;
        if den.abs() < 1e-3 {
            continue;
        }
        let pitch = (m * sxy - sx * sy) / den;
        let y1 = (sy - pitch * sx) / m;
        if !(4.0..60.0).contains(&pitch) || pts.iter().any(|p| (y1 + p.0 * pitch - p.1).abs() > 0.25 * pitch)
        {
            continue;
        }
        let slot_y = |k: u32| y1 + slot(k) as f32 * pitch;
        // Labels: words with letters outside the columns, joined along their row.
        let mut labels: Vec<(String, [f32; 4], bool)> = Vec::new();
        let mut used = vec![false; words.len()];
        let mut order: Vec<usize> = (0..words.len()).collect();
        order.sort_by(|&a, &b| words[a].bbox[0].total_cmp(&words[b].bbox[0]));
        for &i in &order {
            let w = words[i];
            let left = xc(w) < lx - 4.0;
            let right = xc(w) > rx + 4.0;
            if used[i] || !(left || right) || !w.text.chars().any(char::is_alphabetic) {
                continue;
            }
            if (left && lx - w.bbox[2] > 120.0) || (right && w.bbox[0] - rx > 120.0) {
                continue;
            }
            used[i] = true;
            let mut text = w.text.clone();
            let mut b = w.bbox;
            let mut last = w;
            for &j in &order {
                let o = words[j];
                let hgt = (last.bbox[3] - last.bbox[1]).max(4.0);
                let ho = o.bbox[3] - o.bbox[1];
                if !used[j]
                    // Tops align; a descender (`Output`) makes boxes of one line differ in height.
                    && (o.bbox[1] - last.bbox[1]).abs() <= 0.3 * hgt
                    && ho <= 2.0 * hgt
                    && o.bbox[0] >= b[2] - 1.0
                    && o.bbox[0] - b[2] <= 1.2 * hgt
                    && (xc(o) < lx - 4.0) == left
                    && (xc(o) > rx + 4.0) == right
                {
                    used[j] = true;
                    text.push(' ');
                    text.push_str(&o.text);
                    // Along the line only: a tall misread (`B` fused with a brace) keeps the height.
                    b[2] = b[2].max(o.bbox[2]);
                    last = o;
                }
            }
            labels.push((text, b, left));
        }
        let mut pins: BTreeMap<u32, String> = BTreeMap::new();
        let near = |k: u32, b: &[f32; 4]| ((b[1] + b[3]) / 2.0 - slot_y(k)).abs();
        for k in 1..=n {
            let left = k <= half;
            if let Some((t, _, _)) = labels
                .iter()
                .filter(|(_, b, side)| *side == left && near(k, b) <= 0.15 * pitch)
                .min_by(|a, b| near(k, &a.1).total_cmp(&near(k, &b.1)))
            {
                pins.insert(k, t.clone());
            }
        }
        // Group labels between two neighbouring slots of one side that have no label.
        for (t, b, left) in &labels {
            let mid = (b[1] + b[3]) / 2.0;
            let ks: Vec<u32> = (1..=n)
                .filter(|&k| (k <= half) == *left && (slot_y(k) - mid).abs() < pitch)
                .collect();
            if let [a, c] = ks[..]
                && !pins.contains_key(&a)
                && !pins.contains_key(&c)
                && (slot_y(a) + slot_y(c) - 2.0 * mid).abs() <= 0.8 * pitch
            {
                for k in [a, c] {
                    // The sign on this pin's row: glued to its number, or a lone sign between the
                    // columns nearer this row than any other.
                    let glued = nums.iter().find(|e| e.0 == k).and_then(|e| e.2);
                    let lone = words
                        .iter()
                        .filter_map(|w| sign_of(w.text.trim()).map(|s| (s, *w)))
                        .find(|(_, w)| {
                            let d = (yc(w) - slot_y(k)).abs();
                            xc(w) > lx
                                && xc(w) < rx
                                && d <= 0.35 * pitch
                                && (1..=n)
                                    .filter(|&o| o != k)
                                    .all(|o| (yc(w) - slot_y(o)).abs() > 0.6 * pitch)
                                && ((xc(w) - lx) < (rx - xc(w))) == (k <= half)
                        });
                    let name = match glued.or(lone.map(|(s, _)| s)) {
                        Some(s) => format!("{t} {s}"),
                        None => t.clone(),
                    };
                    pins.insert(k, name);
                }
            }
        }
        if pins.len() as u32 + 1 < n {
            continue;
        }
        let read: Vec<u32> = nums.iter().map(|e| e.0).collect();
        let inferred: Vec<u32> = (1..=n)
            .filter(|k| !read.contains(k) && pins.contains_key(k))
            .collect();
        let mut bbox = [lx, slot_y(1), rx, slot_y(half)];
        for (_, b, _) in &labels {
            bbox = grow(bbox, b);
        }
        return Some(Found {
            page: page.number,
            pins,
            bbox,
            inferred,
        });
    }
    None
}

/// Terminal letters with their pin numbers in parentheses beside a transistor or diode symbol
/// (`C (3)`, `(2) B`, `E (1)`): each `(n)` takes the nearest letter of one terminal set (B C E,
/// G D S, A K). OCR reads the `C` before its terminal circle as `Co`, which counts as `C` here only.
pub(crate) fn schematic(doc: &PageText, n: u32) -> Option<Found> {
    const SETS: &[&[&str]] = &[&["B", "C", "E"], &["G", "D", "S"], &["A", "K"]];
    if !(2..=3).contains(&n) {
        return None;
    }
    let letter = |t: &str| -> Option<&'static str> {
        let t = match t {
            "Co" | "CO" | "Ce" | "C°" => "C",
            t => t,
        };
        SETS.iter().flat_map(|s| s.iter()).find(|&&l| l == t).copied()
    };
    for page in &doc.pages {
        let words: Vec<&Word> = page.lines.iter().flat_map(|l| l.words.iter()).collect();
        let mut pins: BTreeMap<u32, String> = BTreeMap::new();
        let mut bbox: Option<[f32; 4]> = None;
        for w in &words {
            let Some(num) = w
                .text
                .strip_prefix('(')
                .and_then(|t| t.strip_suffix(')'))
                .and_then(|t| t.parse::<u32>().ok())
            else {
                continue;
            };
            let best = words
                .iter()
                .filter_map(|o| letter(o.text.trim()).map(|l| (l, *o)))
                .map(|(l, o)| {
                    let d = (xc(o) - xc(w)).hypot(yc(o) - yc(w));
                    (l, o, d)
                })
                .filter(|(_, _, d)| *d <= 25.0)
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((l, o, _)) = best {
                pins.insert(num, l.to_owned());
                let b = grow(w.bbox, &o.bbox);
                bbox = Some(bbox.map_or(b, |x| grow(x, &b)));
            }
        }
        let names: Vec<&str> = pins.values().map(String::as_str).collect();
        let one_set = SETS
            .iter()
            .any(|s| names.iter().all(|n| s.contains(n)) && names.len() == s.len().min(n as usize));
        let mut distinct = names.clone();
        distinct.sort_unstable();
        distinct.dedup();
        let small = bbox.is_some_and(|b| b[2] - b[0] <= 150.0 && b[3] - b[1] <= 150.0);
        if one_set && small && distinct.len() == names.len() && pins.keys().all(|k| (1..=n).contains(k)) {
            return Some(Found {
                inferred: Vec::new(),
                page: page.number,
                pins,
                bbox: bbox.unwrap_or([0.0; 4]),
            });
        }
    }
    None
}

/// A drawing without pin numbers (`VOUT NC` above, `VIN GND CE` below a SOT-23-5; `TEMP PROG GND VCC`
/// left and `CE CHRG STDBY BAT` right of an SOP-8), numbered by the top-view convention: counter-
/// clockwise from pin 1 at the lower left of a two-row drawing or the upper left of a two-column one.
/// Only taken beside a `top view` caption or a package name of `n` terminals, as nothing else says it
/// is a pinout.
pub(crate) fn unnumbered(doc: &PageText, n: u32, want: Option<&PackageName>) -> Option<Found> {
    if !(3..=64).contains(&n) {
        return None;
    }
    let mut found = Vec::new();
    for page in &doc.pages {
        let words: Vec<Word> = page
            .lines
            .iter()
            .flat_map(|l| l.words.iter())
            .filter(|w| number(w).is_none())
            .filter_map(|w| {
                // Labels of small drawings are short (`STDBY`, `VOUT`), not part numbers or prose.
                let t = name_word(w)?;
                let digits = t.chars().filter(char::is_ascii_digit).count();
                (t.chars().count() <= 6 && digits <= 2 && !t.contains('.')).then_some(Word {
                    text: t,
                    bbox: w.bbox,
                })
            })
            .collect();
        let mut sets = two_columns(&words, n);
        sets.extend(two_rows(&words, n));
        for pins in sets {
            // Each label stands alone: no word of its line is left out (prose, table cells).
            let alone = pins.iter().all(|w| {
                page.lines
                    .iter()
                    .find(|l| l.words.iter().any(|x| x.bbox == w.bbox))
                    .is_none_or(|l| l.words.iter().all(|x| pins.iter().any(|p| p.bbox == x.bbox)))
            });
            if !alone {
                continue;
            }
            let mut bbox = pins[0].bbox;
            for w in &pins {
                bbox = grow(bbox, &w.bbox);
            }
            let label = page
                .lines
                .iter()
                .filter(|l| close(&l.bbox, &bbox, 40.0))
                .map(|l| {
                    let t = l.text.to_lowercase();
                    let keys = package_keys(&l.text);
                    if keys.iter().any(|(_, _, k)| want.is_some_and(|w| k.agrees(w))) {
                        3
                    } else if keys.iter().any(|(_, _, k)| k.leads() == n) {
                        2
                    } else if t.contains("top view") || t.contains("(top") {
                        1
                    } else {
                        0
                    }
                })
                .max()
                .unwrap_or(0);
            if label == 0 {
                continue;
            }
            let map: BTreeMap<u32, String> = pins
                .iter()
                .enumerate()
                .map(|(i, w)| (i as u32 + 1, w.text.clone()))
                .collect();
            found.push((
                label,
                Found {
                    inferred: Vec::new(),
                    page: page.number,
                    pins: map,
                    bbox,
                },
            ));
        }
    }
    found.sort_by_key(|(label, f)| (std::cmp::Reverse(*label), f.page));
    found.into_iter().next().map(|(_, f)| f)
}

/// Runs of words stacked at an even spacing, maximal: (words top to bottom).
fn runs(mut col: Vec<Word>) -> Vec<Vec<Word>> {
    col.sort_by(|a, b| yc(a).total_cmp(&yc(b)));
    let mut out: Vec<Vec<Word>> = Vec::new();
    let mut cur: Vec<Word> = Vec::new();
    for w in col {
        let ok = match cur.as_slice() {
            [] => true,
            [only] => (8.0..60.0).contains(&(yc(&w) - yc(only))),
            [.., a, b] => {
                let (d0, d) = (yc(b) - yc(a), yc(&w) - yc(b));
                (d - d0).abs() <= 0.25 * d0
            }
        };
        if !ok {
            out.push(std::mem::take(&mut cur));
            // A new run starts with the last word when the step only was off.
            if let Some(last) = out.last().and_then(|r| r.last()).cloned()
                && (8.0..60.0).contains(&(yc(&w) - yc(&last)))
            {
                cur.push(last);
            }
        }
        cur.push(w);
    }
    out.push(cur);
    out
}

/// SOIC-like: `n/2` labels right-aligned on the left, `n/2` left-aligned on the right, row by row.
fn two_columns(words: &[Word], n: u32) -> Vec<Vec<Word>> {
    if !n.is_multiple_of(2) || n < 4 {
        return Vec::new();
    }
    let k = (n / 2) as usize;
    let column = |edge: usize| -> Vec<Vec<Word>> {
        let mut seen: Vec<f32> = Vec::new();
        let mut out = Vec::new();
        for w in words {
            let x = w.bbox[edge];
            if seen.iter().any(|s| (s - x).abs() <= 6.0) {
                continue;
            }
            seen.push(x);
            let col: Vec<Word> = words
                .iter()
                .filter(|o| (o.bbox[edge] - x).abs() <= 6.0)
                .cloned()
                .collect();
            out.extend(runs(col).into_iter().filter(|r| r.len() == k));
        }
        out
    };
    let mut out = Vec::new();
    for left in column(2) {
        for right in column(0) {
            let gap = right[0].bbox[0] - left[0].bbox[2];
            let step = yc(&left[1]) - yc(&left[0]);
            let rows_match = left
                .iter()
                .zip(&right)
                .all(|(a, b)| (yc(a) - yc(b)).abs() <= 0.4 * step);
            if (40.0..400.0).contains(&gap) && rows_match {
                let mut pins = left.clone();
                pins.extend(right.iter().rev().cloned());
                out.push(pins);
            }
        }
    }
    out
}

/// SOT-23-like: `n - n/2` labels in a row below, `n/2` in a row above, columns overlapping.
fn two_rows(words: &[Word], n: u32) -> Vec<Vec<Word>> {
    if n > 8 {
        return Vec::new();
    }
    let (below, above) = ((n - n / 2) as usize, (n / 2) as usize);
    // Rows of labels: same height, split where the gap is wider than a drawing's pin pitch.
    let mut rows: Vec<Vec<Word>> = Vec::new();
    let mut seen: Vec<f32> = Vec::new();
    for w in words {
        let y = yc(w);
        if seen.iter().any(|s| (s - y).abs() <= 3.0) {
            continue;
        }
        seen.push(y);
        let mut row: Vec<Word> = words
            .iter()
            .filter(|o| (yc(o) - y).abs() <= 3.0)
            .cloned()
            .collect();
        row.sort_by(|a, b| a.bbox[0].total_cmp(&b.bbox[0]));
        let mut cur: Vec<Word> = Vec::new();
        for o in row {
            if cur.last().is_some_and(|l: &Word| o.bbox[0] - l.bbox[2] > 45.0) {
                rows.push(std::mem::take(&mut cur));
            }
            cur.push(o);
        }
        rows.push(cur);
    }
    let span = |r: &[Word]| (r[0].bbox[0], r[r.len() - 1].bbox[2]);
    let mut out = Vec::new();
    for low in rows.iter().filter(|r| r.len() == below) {
        for high in rows.iter().filter(|r| r.len() == above) {
            let dy = yc(&low[0]) - yc(&high[0]);
            let ((l0, l1), (h0, h1)) = (span(low), span(high));
            if (25.0..130.0).contains(&dy) && h0 >= l0 - 25.0 && h1 <= l1 + 25.0 {
                let mut pins = low.clone();
                pins.extend(high.iter().rev().cloned());
                out.push(pins);
            }
        }
    }
    out
}
