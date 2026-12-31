//! Two label files against each other, and their merge. Both go through one walk: `diff` lists the cells
//! where the two differ, `merge` puts the decision in the same place, so no difference can be forgotten.

use super::format::{Decided, LabelFile, Labels};
use super::validate::{anchors, millimetres};
use super::{norm, vocab};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// One comparable thing: a page list, a fact, or a whole row that only one file has.
pub struct Cell {
    pub field: String,
    /// The field without the row: what agreement is counted by.
    pub kind: String,
    pub a: Option<Value>,
    pub b: Option<Value>,
    pub same: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    A,
    B,
    /// Both readings are defensible: every one counts as right.
    Ambiguous,
    /// Neither; `value` holds the right cell.
    Other,
    /// The row does not belong in the file.
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    pub label: Value,
    pub page: Option<u32>,
    pub bbox: Option<[f64; 4]>,
    /// The cut-out, next to the decisions file.
    pub crop: Option<String>,
}

/// A difference; the decider fills in `chosen`, `reason` and `by`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub field: String,
    pub kind: String,
    pub a: Option<Side>,
    pub b: Option<Side>,
    pub chosen: Option<Choice>,
    #[serde(default)]
    pub value: Option<Value>,
    pub reason: String,
    pub by: String,
}

/// Equal cells and all cells per kind.
pub type Agreement = BTreeMap<String, (usize, usize)>;

type Decide<'a> = dyn FnMut(Cell) -> Result<Option<Value>, String> + 'a;

struct Rows<'s> {
    section: &'s str,
    /// Of the row and its place.
    key: fn(usize, &Value) -> String,
    cells: &'s [&'s str],
}

const PINS: Rows<'static> = Rows {
    section: "pins",
    key: |_, r| text(&r["number"]),
    cells: &["name", "type", "function", "group", "use", "alternates"],
};
const DIMENSIONS: Rows<'static> = Rows {
    section: "package/dimensions",
    key: |_, r| text(&r["meaning"]),
    cells: &["symbol", "value"],
};
const LAND: Rows<'static> = Rows {
    section: "land_pattern",
    ..DIMENSIONS
};
const RATINGS: Rows<'static> = Rows {
    section: "ratings",
    key: |_, r| format!("{}.{}", text(&r["quantity"]), text(&r["basis"])),
    cells: &["conditions", "value", "on"],
};
const ORDERING: Rows<'static> = Rows {
    section: "ordering",
    key: |_, r| canonical("number", Some(&r["number"])).unwrap_or_default(),
    cells: &["package_as_printed", "terminals", "packing"],
};

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

/// What a cell says, in one notation; `None` when nothing is stated.
pub fn canonical(cell: &str, v: Option<&Value>) -> Option<String> {
    let v = v?;
    match v {
        Value::Null => None,
        Value::Object(o) if o.contains_key("not_stated") => None,
        Value::Object(o) if o.contains_key("unreadable") => Some("unreadable".into()),
        Value::Object(o) if o.contains_key("ambiguous") => {
            let all: BTreeSet<String> = o["ambiguous"]
                .as_array()?
                .iter()
                .filter_map(|x| canonical(cell, Some(x)))
                .collect();
            Some(format!("ambiguous {all:?}"))
        }
        Value::Object(o) if o.contains_key("bbox") => canonical(cell, o.get("value")),
        Value::Object(o) if o.contains_key("words") => Some(norm::fold(&text(&o["words"])).to_lowercase()),
        Value::Object(o) if o.contains_key("list") => {
            let all: BTreeSet<String> = o["list"]
                .as_array()?
                .iter()
                .filter_map(|x| canonical(cell, Some(x)))
                .collect();
            Some(format!("list {all:?}"))
        }
        Value::Object(o) if o.contains_key("unit") && o.contains_key("max") => {
            // The ohm sign and the Greek letter are one unit, but `unit_text` knows only the letter.
            let unit = text(&o["unit"]).replace('\u{2126}', "Ω");
            let (k, base) = match (millimetres(&unit), zs_extract::units::unit_text(&unit)) {
                (Some(k), _) => (k, "mm".to_owned()),
                (_, Some((k, u))) => (k, format!("{u:?}")),
                _ if vocab::unit(&unit).is_some() => {
                    let (k, u) = vocab::unit(&unit)?;
                    (k, format!("{u:?}"))
                }
                _ => (1.0, norm::fold(&unit)),
            };
            let n = |key: &str| {
                o.get(key)
                    .and_then(Value::as_f64)
                    .map_or("-".to_owned(), |x| format!("{:.6e}", x * k + 0.0))
            };
            Some(format!(
                "{} {}{} {} {base}",
                n("min"),
                n("nom"),
                n("typ"),
                n("max")
            ))
        }
        Value::Array(a) => {
            let all: BTreeSet<String> = a
                .iter()
                .map(|x| match x {
                    Value::Object(c) if c.contains_key("name") => {
                        let get = |k: &str| c.get(k).map(text).unwrap_or_default();
                        norm::fold(&format!(
                            "{}{}={}{}",
                            get("heading"),
                            get("name"),
                            get("value").trim_end_matches('.'),
                            get("unit")
                        ))
                    }
                    // Terminals that are joined, in any order.
                    Value::Array(_) => canonical(cell, Some(x)).unwrap_or_default(),
                    other => other.to_string(),
                })
                .collect();
            Some(format!("{all:?}"))
        }
        Value::String(s) if cell == "function" => {
            Some(norm::fold(s).to_lowercase().trim_end_matches('.').to_owned())
        }
        Value::String(s) => Some(norm::fold(s)),
        other => Some(other.to_string()),
    }
}

fn same(cell: &str, a: Option<&Value>, b: Option<&Value>) -> bool {
    canonical(cell, a) == canonical(cell, b)
}

fn cell(
    out: &mut Map<String, Value>,
    (a, b): (&Value, &Value),
    (name, field, kind): (&str, String, String),
    f: &mut Decide<'_>,
) -> Result<(), String> {
    let (x, y) = (a.get(name), b.get(name));
    // An optional field that neither file has stays away.
    if x.is_none() && y.is_none() {
        return Ok(());
    }
    let got = f(Cell {
        field,
        kind,
        a: x.cloned(),
        b: y.cloned(),
        same: same(name, x, y),
    })?;
    out.insert(name.to_owned(), got.unwrap_or(Value::Null));
    Ok(())
}

/// Rows of one key belong together by how many of their cells agree: a table lists the same quantity under
/// several conditions, in any order.
fn align<'v>(
    spec: &Rows<'_>,
    a: &'v [Value],
    b: &'v [Value],
) -> Vec<(String, Option<&'v Value>, Option<&'v Value>)> {
    let mut keys: Vec<String> = Vec::new();
    for (i, r) in a.iter().enumerate().chain(b.iter().enumerate()) {
        let k = (spec.key)(i, r);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let mut out = Vec::new();
    for k in keys {
        let of = |rows: &'v [Value]| -> Vec<&'v Value> {
            rows.iter()
                .enumerate()
                .filter(|(i, r)| (spec.key)(*i, r) == k)
                .map(|x| x.1)
                .collect()
        };
        let (mine, theirs) = (of(a), of(b));
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        for (i, x) in mine.iter().enumerate() {
            for (j, y) in theirs.iter().enumerate() {
                let alike = spec
                    .cells
                    .iter()
                    .filter(|c| same(c, x.get(**c), y.get(**c)))
                    .count();
                pairs.push((spec.cells.len() - alike, i, j));
            }
        }
        pairs.sort_unstable();
        let mut partner = vec![None; mine.len()];
        let mut used = vec![false; theirs.len()];
        for (_, i, j) in pairs {
            if partner[i].is_none() && !used[j] {
                partner[i] = Some(j);
                used[j] = true;
            }
        }
        let mut rows: Vec<(Option<&Value>, Option<&Value>)> = mine
            .iter()
            .zip(&partner)
            .map(|(x, j)| (Some(*x), j.map(|j| theirs[j])))
            .collect();
        rows.extend(
            theirs
                .iter()
                .zip(&used)
                .filter(|(_, u)| !**u)
                .map(|(y, _)| (None, Some(*y))),
        );
        let several = rows.len() > 1;
        for (i, (x, y)) in rows.into_iter().enumerate() {
            let name = if several {
                format!("{}/{k}#{}", spec.section, i + 1)
            } else {
                format!("{}/{k}", spec.section)
            };
            out.push((name, x, y));
        }
    }
    out
}

/// Whether the terminals are a grid (`A1` to `C3` or more). One row of letters is a connector.
pub fn ball_grid<'a>(numbers: impl Iterator<Item = &'a str>) -> bool {
    let rows: BTreeSet<&str> = numbers
        .filter_map(|n| {
            let digits = n.trim_start_matches(|c: char| c.is_ascii_uppercase());
            let row = &n[..n.len() - digits.len()];
            let ball = (1..=2).contains(&row.len())
                && !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit());
            ball.then_some(row)
        })
        .collect();
    rows.len() >= 3
}

/// The rows of body length and width when nothing printed tells which is which: no letters, and a square
/// body or a ball grid.
fn body_pair(dimensions: &Value, grid: bool) -> Option<(usize, usize)> {
    let rows = dimensions.as_array()?;
    let one = |meaning: &str| {
        let mut hits = (0..rows.len()).filter(|i| rows[*i]["meaning"] == meaning);
        let i = hits.next()?;
        (hits.next().is_none() && rows[i]["symbol"].is_null()).then_some(i)
    };
    let (l, w) = (one("body_length")?, one("body_width")?);
    let nominal = |i: usize| &rows[i]["value"]["value"]["nom"];
    let square = same("value", rows[l].get("value"), rows[w].get("value"))
        || nominal(l).is_number() && nominal(l) == nominal(w);
    (grid || square).then_some((l, w))
}

/// `b` with its body length and width exchanged where that is no difference and brings it closer to `a`.
fn turned(a: &Value, b: &Value, grid: bool) -> Value {
    let mut out = b.clone();
    if let (Some((l, w)), Some((m, x))) = (body_pair(a, grid), body_pair(b, grid)) {
        let alike = |i: usize, j: usize| usize::from(same("value", a[i].get("value"), b[j].get("value")));
        if alike(l, x) + alike(w, m) > alike(l, m) + alike(w, x) {
            out[m]["meaning"] = json!("body_width");
            out[x]["meaning"] = json!("body_length");
        }
    }
    out
}

fn rows(spec: &Rows<'_>, a: &Value, b: &Value, f: &mut Decide<'_>) -> Result<Value, String> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let (a, b) = (list(a), list(b));
    let kind = spec.section.replace('/', ".");
    let mut out = Vec::new();
    for (field, x, y) in align(spec, &a, &b) {
        let row = f(Cell {
            field: field.clone(),
            kind: format!("{kind}.row"),
            a: x.cloned(),
            b: y.cloned(),
            same: x.is_some() && y.is_some(),
        })?;
        let (Some(x), Some(y)) = (x, y) else {
            out.extend(row);
            continue;
        };
        // A decision about the whole row stands for all of its cells.
        if row.as_ref() != Some(x) {
            out.extend(row);
            continue;
        }
        let mut row = x.as_object().cloned().unwrap_or_default();
        for c in spec.cells {
            cell(
                &mut row,
                (x, y),
                (c, format!("{field}/{c}"), format!("{kind}.{c}")),
                f,
            )?;
        }
        out.push(Value::Object(row));
    }
    Ok(Value::Array(out))
}

/// How the rows of a list in the newer sections find each other; `None` for a list that is one cell.
fn row_key(list: &str) -> Option<fn(usize, &Value) -> String> {
    Some(match list {
        "table" | "nodes" => |_, r| text(&r["id"]),
        "rows" => |_, r| norm::fold(&text(&r["key"])),
        // Their order carries meaning: cells follow the columns, the number is made of the positions.
        "columns" => |i, _| (i + 1).to_string(),
        "positions" => |i, r| {
            r.get("name")
                .map_or_else(|| (i + 1).to_string(), |n| norm::fold(&text(n)))
        },
        "options" => |_, r| text(&r["code"]),
        "roles" => |_, r| text(&r["role"]),
        "mechanical" => |_, r| text(&r["quantity"]),
        _ => return None,
    })
}

/// The newer sections, by their shape: objects field by field, lists row by row, facts and everything else as cells.
fn tree(
    name: &str,
    field: &str,
    kind: &str,
    (a, b): (Option<&Value>, Option<&Value>),
    f: &mut Decide<'_>,
) -> Result<Option<Value>, String> {
    let fact = |o: &Map<String, Value>| {
        ["bbox", "not_stated", "unreadable"]
            .iter()
            .any(|k| o.contains_key(*k))
    };
    match (a, b) {
        (None, None) => return Ok(None),
        (Some(Value::Object(x)), Some(Value::Object(y))) if !fact(x) && !fact(y) => {
            let mut out = Map::new();
            for k in x.keys().chain(y.keys().filter(|k| !x.contains_key(*k))) {
                let at = (format!("{field}/{k}"), format!("{kind}.{k}"));
                if let Some(v) = tree(k, &at.0, &at.1, (x.get(k), y.get(k)), f)? {
                    out.insert(k.clone(), v);
                } else {
                    out.insert(k.clone(), Value::Null);
                }
            }
            return Ok(Some(Value::Object(out)));
        }
        (Some(Value::Array(x)), Some(Value::Array(y))) => {
            if let Some(key) = row_key(name) {
                return tree_rows((field, kind), key, (x, y), f).map(Some);
            }
            if name == "cells" && x.len() == y.len() {
                let mut out = Vec::new();
                for (i, (p, q)) in x.iter().zip(y).enumerate() {
                    let v = tree("cell", &format!("{field}/{}", i + 1), kind, (Some(p), Some(q)), f)?;
                    out.push(v.unwrap_or(Value::Null));
                }
                return Ok(Some(Value::Array(out)));
            }
        }
        _ => {}
    }
    f(Cell {
        field: field.to_owned(),
        kind: kind.to_owned(),
        a: a.cloned(),
        b: b.cloned(),
        same: same(name, a, b),
    })
}

fn tree_rows(
    (field, kind): (&str, &str),
    key: fn(usize, &Value) -> String,
    (a, b): (&[Value], &[Value]),
    f: &mut Decide<'_>,
) -> Result<Value, String> {
    let spec = Rows {
        section: field,
        key,
        cells: &["value", "conditions", "on", "basis"],
    };
    let mut out = Vec::new();
    for (field, x, y) in align(&spec, a, b) {
        let row = f(Cell {
            field: field.clone(),
            kind: format!("{kind}.row"),
            a: x.cloned(),
            b: y.cloned(),
            same: x.is_some() && y.is_some(),
        })?;
        match (x, y) {
            (Some(p), Some(_)) if row.as_ref() == Some(p) => {
                out.extend(tree("", &field, kind, (x, y), f)?);
            }
            _ => out.extend(row),
        }
    }
    Ok(Value::Array(out))
}

fn walk(a: &Labels, b: &Labels, f: &mut Decide<'_>) -> Result<Labels, String> {
    let json = |l: &Labels| serde_json::to_value(l).map_err(|e| e.to_string());
    let (a, b) = (json(a)?, json(b)?);
    let mut out = Map::new();
    for name in [
        "pin_pages",
        "drawing_pages",
        "rating_pages",
        "ordering_pages",
        "pins_complete",
        "pins_sampled",
        "pins_not_stated",
        "table_pages",
        "mechanical_pages",
    ] {
        cell(&mut out, (&a, &b), (name, name.into(), name.into()), f)?;
    }
    out.insert("pins".into(), rows(&PINS, &a["pins"], &b["pins"], f)?);
    let (p, q) = (&a["package"], &b["package"]);
    let mut package = Map::new();
    for name in ["family_as_printed", "standard"] {
        let at = (name, format!("package/{name}"), format!("package.{name}"));
        cell(&mut package, (p, q), at, f)?;
    }
    let grid = ball_grid(
        a["pins"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p["number"].as_str()),
    );
    let theirs = turned(&p["dimensions"], &q["dimensions"], grid);
    package.insert(
        "dimensions".into(),
        rows(&DIMENSIONS, &p["dimensions"], &theirs, f)?,
    );
    out.insert("package".into(), Value::Object(package));
    let (p, q) = (&a["land_pattern"], &b["land_pattern"]);
    if p.is_array() && q.is_array() {
        out.insert("land_pattern".into(), rows(&LAND, p, q, f)?);
    } else {
        let name = "land_pattern";
        cell(&mut out, (&a, &b), (name, name.into(), name.into()), f)?;
    }
    out.insert("ratings".into(), rows(&RATINGS, &a["ratings"], &b["ratings"], f)?);
    out.insert(
        "ordering".into(),
        rows(&ORDERING, &a["ordering"], &b["ordering"], f)?,
    );
    for name in ["table", "codes", "contacts", "nodes", "mechanical"] {
        if let Some(v) = tree(name, name, name, (a.get(name), b.get(name)), f)? {
            out.insert(name.into(), v);
        }
    }
    serde_json::from_value(Value::Object(out)).map_err(|e| format!("the merged labels: {e}"))
}

fn comparable(a: &LabelFile, b: &LabelFile) -> Result<(), String> {
    for (what, same) in [
        ("case", a.case == b.case),
        ("document", a.document.sha256 == b.document.sha256),
        ("target", a.target == b.target),
        ("category", a.category == b.category),
        ("class", a.class == b.class),
        (
            "guideline version",
            a.provenance.guideline == b.provenance.guideline,
        ),
    ] {
        if !same {
            return Err(format!("the two files differ in their {what}"));
        }
    }
    Ok(())
}

fn side(v: Value) -> Side {
    let mut at = Vec::new();
    anchors("", &v, &mut at);
    let first = at.first();
    Side {
        page: first.map(|a| a.page),
        bbox: first.map(|a| a.bbox),
        crop: None,
        label: v,
    }
}

pub fn diff(a: &LabelFile, b: &LabelFile) -> Result<(Vec<Decision>, Agreement), String> {
    comparable(a, b)?;
    let (mut out, mut agreement) = (Vec::new(), Agreement::new());
    walk(&a.labels, &b.labels, &mut |c| {
        let n = agreement.entry(c.kind.clone()).or_default();
        n.0 += usize::from(c.same);
        n.1 += 1;
        let keep = c.a.clone().or_else(|| c.b.clone());
        if !c.same {
            out.push(Decision {
                field: c.field,
                kind: c.kind,
                a: c.a.map(side),
                b: c.b.map(side),
                chosen: None,
                value: None,
                reason: String::new(),
                by: String::new(),
            });
        }
        Ok(keep)
    })?;
    Ok((out, agreement))
}

/// The final file: what both say, and the decision wherever they differ. Where they agree the place comes
/// from `a`.
pub fn merge(a: &LabelFile, b: &LabelFile, decisions: &[Decision]) -> Result<LabelFile, String> {
    comparable(a, b)?;
    let mut open: BTreeMap<&str, &Decision> = BTreeMap::new();
    for d in decisions {
        if open.insert(&d.field, d).is_some() {
            return Err(format!("{}: decided twice", d.field));
        }
    }
    let mut wrong = Vec::new();
    let mut decided = Vec::new();
    let labels = walk(&a.labels, &b.labels, &mut |c| {
        // The decider may add an entry for a row that both files have: `none` drops it, `other` replaces it.
        let whole = c.kind.ends_with(".row") && open.contains_key(c.field.as_str());
        if c.same && !whole {
            return Ok(c.a);
        }
        if whole && c.same {
            let cells = format!("{}/", c.field);
            open.retain(|f, _| !f.starts_with(&cells));
        }
        let Some(d) = open.remove(c.field.as_str()) else {
            wrong.push(format!("{}: no decision", c.field));
            return Ok(c.a.or(c.b));
        };
        match apply(d, &c) {
            Ok(v) => {
                decided.push(Decided {
                    field: c.field,
                    chosen: d
                        .chosen
                        .and_then(|x| serde_json::to_value(x).ok())
                        .map(|x| text(&x))
                        .unwrap_or_default(),
                    by: d.by.clone(),
                    reason: d.reason.clone(),
                    a: c.a.unwrap_or(Value::Null),
                    b: c.b.unwrap_or(Value::Null),
                });
                Ok(v)
            }
            Err(e) => {
                wrong.push(format!("{}: {e}", c.field));
                Ok(c.a.or(c.b))
            }
        }
    });
    wrong.extend(open.keys().map(|f| format!("{f}: is no difference")));
    if !wrong.is_empty() {
        return Err(wrong.join("\n"));
    }
    let mut out = a.clone();
    out.labels = labels?;
    out.provenance.labellers.extend(b.provenance.labellers.clone());
    for r in &b.provenance.remarks {
        if !out.provenance.remarks.contains(r) {
            out.provenance.remarks.push(r.clone());
        }
    }
    out.provenance.decisions = decided;
    Ok(out)
}

fn apply(d: &Decision, c: &Cell) -> Result<Option<Value>, String> {
    let label = |s: &Option<Side>| s.as_ref().map(|s| s.label.clone());
    // An entry added by hand for a whole row need not repeat it.
    let by_hand = c.same && d.a.is_none() && d.b.is_none();
    if !by_hand && (label(&d.a) != c.a || label(&d.b) != c.b) {
        return Err("the decision was made on other labels".into());
    }
    let choice = d.chosen.ok_or("not decided")?;
    if c.same && !matches!(choice, Choice::None | Choice::Other) {
        return Err("a row that both files have is dropped (`none`) or replaced (`other`)".into());
    }
    if d.by.trim().is_empty() || d.reason.trim().is_empty() {
        return Err("a decision needs `by` and `reason`".into());
    }
    match choice {
        Choice::A => Ok(c.a.clone()),
        Choice::B => Ok(c.b.clone()),
        Choice::None => Ok(None),
        Choice::Other => d.value.clone().map(Some).ok_or("`other` needs a `value`".into()),
        Choice::Ambiguous => both(c, &d.reason).map(Some),
    }
}

fn both(c: &Cell, reason: &str) -> Result<Value, String> {
    let mut readings: Vec<Value> = Vec::new();
    let mut at = None;
    for v in [&c.a, &c.b].into_iter().flatten() {
        let mine = match (v.get("value"), v.get("ambiguous")) {
            (_, Some(Value::Array(a))) => a.clone(),
            (Some(x), _) if v.get("bbox").is_some() => vec![x.clone()],
            _ => Vec::new(),
        };
        for m in mine {
            if !readings
                .iter()
                .any(|r| canonical("", Some(r)) == canonical("", Some(&m)))
            {
                readings.push(m);
            }
        }
        at = at.or_else(|| Some((v.get("page")?.clone(), v.get("bbox")?.clone())));
    }
    match at {
        Some((page, bbox)) if readings.len() > 1 => {
            Ok(json!({"ambiguous": readings, "reason": reason, "page": page, "bbox": bbox}))
        }
        _ => Err("`ambiguous` needs two facts with a value".into()),
    }
}
