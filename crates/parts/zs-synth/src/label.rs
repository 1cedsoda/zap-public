//! Labels from the part and from where the typesetter put each fact (`data/truth/FORMAT.md`).

use crate::facts::asks;
use crate::layouts::{Case, Conflict};
use crate::package::{Dim, Package, Shape};
use crate::part::{Signal, asked};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub type Bbox = [f64; 4];

/// A fact's place on the page, by the typesetter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub id: String,
    pub page: u32,
    pub bbox: Bbox,
    pub text: String,
    /// Printed, but the scan has worn characters of it away.
    #[serde(default)]
    pub lost: bool,
}

pub struct Anchors {
    spots: BTreeMap<String, Vec<Spot>>,
    /// Pages by mark: `pin:0`, `dim:0`, `order`.
    marks: BTreeMap<String, Vec<u32>>,
}

pub fn union(a: Bbox, b: Bbox) -> Bbox {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// `PB3`, `RST` for `~{RST}`, `VDD` for `V_{DD}`.
pub fn printed(name: &str) -> String {
    crate::doc::unsub(name).replace("~{", "").replace('}', "")
}

impl Anchors {
    pub fn new(spots: &[Spot], marks: &[(String, u32)]) -> Anchors {
        let mut by: BTreeMap<String, Vec<Spot>> = BTreeMap::new();
        for s in spots {
            for id in s.id.split('|') {
                by.entry(id.to_owned()).or_default().push(s.clone());
            }
        }
        let mut m: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        for (k, p) in marks {
            m.entry(k.clone()).or_default().push(*p);
        }
        Anchors { spots: by, marks: m }
    }

    /// The first legible place that shows the fact, tables before drawings.
    pub fn get(&self, id: &str) -> Option<&Spot> {
        let drawn = format!("d/{id}");
        let all = || {
            [id, &drawn]
                .into_iter()
                .filter_map(|k| self.spots.get(k))
                .flatten()
        };
        all().find(|s| !s.lost).or_else(|| all().next())
    }

    /// The first of several ids, separated by `|`, that is on a page.
    pub fn first(&self, ids: &str) -> Option<&Spot> {
        ids.split('|').find_map(|id| self.get(id))
    }
    /// Several cells of one fact as one box, their text in reading order.
    fn join(&self, base: &str, fields: &[&str]) -> Option<Spot> {
        let mut parts: Vec<&Spot> = fields
            .iter()
            .filter_map(|f| self.get(&format!("{base}:{f}")))
            .collect();
        let first = (*parts.first()?).clone();
        parts.sort_by(|a, b| {
            let row = (a.bbox[1] - b.bbox[1]).abs() < 2.0;
            if row {
                a.bbox[0].total_cmp(&b.bbox[0])
            } else {
                a.bbox[1].total_cmp(&b.bbox[1])
            }
        });
        let text = parts
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let bbox = parts.iter().fold(first.bbox, |b, p| union(b, p.bbox));
        Some(Spot {
            bbox,
            text,
            lost: parts.iter().any(|p| p.lost),
            ..first
        })
    }

    pub fn pages(&self, prefixes: &[String]) -> Vec<u32> {
        let mut v: Vec<u32> = Vec::new();
        for p in prefixes {
            v.extend(self.marks.get(p).into_iter().flatten());
            let of = |k: &String| {
                k.starts_with(p.as_str()) || k.strip_prefix("d/").is_some_and(|k| k.starts_with(p.as_str()))
            };
            v.extend(
                self.spots
                    .iter()
                    .filter(|(k, _)| of(k))
                    .flat_map(|(_, s)| s.iter().map(|s| s.page)),
            );
        }
        v.sort_unstable();
        v.dedup();
        v
    }
}

fn tenth(b: Bbox) -> Value {
    json!(b.map(|x| (x * 10.0).round() / 10.0))
}

/// Labels write full-width characters as their ASCII forms.
pub fn ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c as u32 {
            u @ 0xFF01..=0xFF5E => char::from_u32(u - 0xFEE0).unwrap_or(c),
            _ => c,
        })
        .collect()
}

pub fn fact(value: impl Into<Value>, s: &Spot) -> Value {
    if s.lost {
        return json!({"unreadable": true, "page": s.page, "bbox": tenth(s.bbox)});
    }
    let value = match value.into() {
        Value::String(v) => Value::from(ascii(&v)),
        v => v,
    };
    json!({"value": value, "page": s.page, "bbox": tenth(s.bbox), "text": ascii(&s.text)})
}

pub fn none() -> Value {
    json!({"not_stated": true})
}

/// The guideline's reading of a description: its first phrase, at most twelve words.
fn phrase(text: &str) -> String {
    let end = [". ", "; "]
        .iter()
        .filter_map(|e| text.find(e))
        .min()
        .unwrap_or(text.len());
    let words: Vec<&str> = text[..end]
        .trim_end_matches(['.', ';'])
        .split_whitespace()
        .take(12)
        .collect();
    words.join(" ")
}

fn ambiguous(values: Vec<Value>, reason: &str, s: &Spot) -> Value {
    if s.lost {
        return fact(Value::Null, s);
    }
    json!({"ambiguous": values, "reason": reason, "page": s.page, "bbox": tenth(s.bbox)})
}

fn names(signal: &Signal) -> String {
    crate::doc::unsub(&signal.name)
}

/// The numbers printed in a text, whatever its minus sign.
pub fn numbers(text: &str) -> Vec<f64> {
    let t: String = text
        .chars()
        .map(|c| if matches!(c, '−' | '–') { '-' } else { c })
        .collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    // "-55...+125" is a range, its points belong to neither number.
    for ch in t.replace("...", " ").chars().chain([' ']) {
        if ch.is_ascii_digit() || ch == '.' || (ch == '-' && cur.is_empty()) {
            cur.push(ch);
        } else {
            out.extend(cur.parse::<f64>());
            cur.clear();
        }
    }
    out
}

/// The value of a label must be readable in the text beside it.
fn stated(what: &str, text: &str, values: &[Option<f64>]) -> Result<(), String> {
    let mut seen = numbers(text);
    // `1:2.5`: the second winding over the first.
    if let (true, [a, b]) = (text.contains(':'), seen.as_slice()) {
        seen = vec![crate::package::round(b / a, 4)];
    }
    let sums: Vec<f64> = match (text.contains('±'), seen.as_slice()) {
        // The tolerance itself may be the fact.
        (true, [a, b]) => vec![a - b, *a, a + b, -b, *b],
        (true, [a]) => vec![-a, *a],
        _ => seen,
    };
    for v in values.iter().flatten() {
        if !sums.iter().any(|s| (s - v).abs() < 1e-6) {
            return Err(format!("{what}: {v} is not in {text:?}"));
        }
    }
    Ok(())
}

fn dimension(
    a: &Anchors,
    kind: &str,
    v: usize,
    d: &Dim,
    meaning: &str,
    conflict: Option<&Conflict>,
) -> Result<Option<Value>, String> {
    let base = format!("{kind}:{v}:{}", d.key);
    let Some(s) = a.join(&base, &["min", "nom", "max", "val"]) else {
        return Ok(None);
    };
    let shown = |f: &str| a.get(&format!("{base}:{f}")).is_some();
    let whole = shown("val");
    let (min, max) = (
        d.min.filter(|_| whole || shown("min")),
        d.max.filter(|_| whole || shown("max")),
    );
    let nom = d.nom.filter(|_| whole || shown("nom"));
    stated(&base, &s.text, &[min, nom, max])?;
    let value = |nom: Option<f64>| json!({"min": min, "nom": nom, "max": max, "unit": "mm"});
    let anchored = match conflict {
        Some(Conflict::Pitch(x, y)) if d.meaning == "pitch" => ambiguous(
            vec![value(Some(*x)), value(Some(*y))],
            "The drawing and the table of package data state different pitches.",
            &s,
        ),
        _ => fact(value(nom), &s),
    };
    let symbol = a.get(&crate::doc::symbol_id(kind, v, d)).map(|s| &s.text);
    Ok(Some(
        json!({"symbol": symbol, "meaning": meaning, "value": anchored}),
    ))
}

/// Which side of the body is its length, where the letters or the lack of them decide.
fn meaning(a: &Anchors, v: usize, p: &Package, d: &Dim) -> &'static str {
    if !matches!(d.key, "D" | "D1" | "E" | "E1" | "D2" | "E2")
        || d.meaning == "lead_span"
        || p.body.0 != p.body.1
    {
        return d.meaning;
    }
    let sides: Vec<&Dim> = p
        .dims
        .iter()
        .filter(|x| matches!(x.meaning, "body_length" | "body_width"))
        .collect();
    let lettered = |x: &&Dim| a.get(&crate::doc::symbol_id("dim", v, x)).is_some();
    if matches!(p.shape, Shape::Diode | Shape::Free) || !sides.iter().all(lettered) {
        return d.meaning;
    }
    // The pad's length runs with the body's.
    let (d, of_pad) = match d.key {
        "D2" | "E2" => {
            let along = sides
                .iter()
                .find(|x| (x.meaning == "body_length") == (d.key == "D2"));
            (*along.expect("a body has two sides"), true)
        }
        _ => (d, false),
    };
    // Of a square body the first letter is the length.
    match (sides.iter().all(|x| d.symbol <= x.symbol), of_pad) {
        (true, false) => "body_length",
        (false, false) => "body_width",
        (true, true) => "pad_length",
        (false, true) => "pad_width",
    }
}

fn conditions_of(r: &crate::part::Rating) -> Vec<Value> {
    r.conditions
        .iter()
        .map(|x| json!({"name": crate::doc::unsub(x.symbol), "value": crate::doc::number(x.value), "unit": x.unit}))
        .collect()
}
pub struct Meta<'a> {
    pub case: &'a str,
    pub sha256: String,
    pub pages: usize,
    pub seed: u64,
}

/// Bank, use and alternate functions of a pin, each only where the sheet has a column for it.
fn further(a: &Anchors, base: &str, columns: usize, pin: &mut Value) {
    pin["group"] = a
        .get(&format!("{base}:group"))
        .map_or_else(none, |s| fact(s.text.clone(), s));
    pin["use"] = ["user", "dedicated", "both"]
        .iter()
        .find_map(|u| Some(fact(*u, a.get(&format!("{base}:use_{u}"))?)))
        .unwrap_or_else(none);
    let fields: Vec<String> = (0..columns).map(|i| format!("alt{i}")).collect();
    let list: Vec<Value> = fields
        .iter()
        .filter_map(|k| {
            let name = &a.get(&format!("{base}:{k}"))?.text;
            let heading = a.get(&format!("head:{k}")).map_or("", |s| s.text.as_str());
            Some(json!({"heading": ascii(heading), "name": ascii(name)}))
        })
        .collect();
    let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
    pin["alternates"] = a
        .join(base, &fields)
        .map_or_else(none, |s| fact(Value::from(list), &s));
}
pub fn label(case: &Case, a: &Anchors, m: &Meta) -> Result<Value, String> {
    let t = case.target;
    let var = &case.part.variants[t];
    let pk = &var.package;
    let conflict = case.conflict.as_ref();
    let must = |id: String| a.get(&id).ok_or_else(|| format!("{id} is not on any page"));

    let functions = case.more.as_ref().is_some_and(|m| asks(m.category, "functions"));
    let mut pins = Vec::new();
    for x in &var.pins {
        let base = format!("pin:{t}:{}", x.number);
        // A terminal whose number is all the sheet prints.
        if x.signal.name.is_empty() {
            pins.push(json!({"number": x.number, "name": none(), "type": none(), "function": none()}));
            continue;
        }
        let s = must(format!("{base}:name"))?;
        if s.text != printed(&x.signal.name) {
            return Err(format!(
                "{base}: the page shows {:?}, the part has {:?}",
                s.text, x.signal.name
            ));
        }
        let mut name = fact(names(&x.signal), s);
        let mut other = None;
        if let Some(Conflict::Pins(list)) = conflict
            && let Some((_, in_table, drawn)) = list.iter().find(|(n, _, _)| *n == x.number)
        {
            // The row that describes the name the drawing gives this pin.
            other = var.pins.iter().find(|y| y.signal.name == *drawn);
            let v = [in_table, drawn]
                .map(|n| Value::from(crate::doc::unsub(n)))
                .to_vec();
            name = ambiguous(
                v,
                "The pin table and the pin drawing name this pin differently.",
                s,
            );
        }
        // The functions of a multiplexing table stand in columns of their own and are left out by the guideline.
        let column = |field: &str, value: fn(&str) -> String| {
            let Some(s) = a.get(&format!("{base}:{field}")) else {
                return none();
            };
            let own = value(&s.text);
            let theirs = other
                .and_then(|y| a.get(&format!("pin:{t}:{}:{field}", y.number)))
                .map(|s| value(&s.text));
            match theirs {
                Some(v) if v != own => ambiguous(
                    vec![own.into(), v.into()],
                    "The pin table and the pin drawing name this pin differently.",
                    s,
                ),
                _ => fact(own, s),
            }
        };
        let kind = column("type", |s| if s == "—" { String::new() } else { s.to_owned() });
        let kind = if kind["value"] == "" { none() } else { kind };
        let function = column("function", phrase);
        // A pad has the number the document prints for it anywhere, and else none.
        let bare = pk.ep.is_some()
            && x.number == (pk.terminals + 1).to_string()
            && a.get(&format!("num:{t}:{}", x.number)).is_none();
        let number = if bare { "EP" } else { &x.number };
        let mut pin = json!({"number": number, "name": name, "type": kind, "function": function});
        if functions {
            further(a, &base, x.signal.alts.len(), &mut pin);
        }
        pins.push(pin);
    }

    let mut dims = Vec::new();
    for d in &pk.dims {
        dims.extend(dimension(a, "dim", t, d, meaning(a, t, pk, d), conflict)?);
    }
    if dims.is_empty() && case.more.is_none() {
        return Err("no dimension of the package is on any page".into());
    }
    let mut lands = Vec::new();
    for d in &pk.lands {
        lands.extend(dimension(a, "land", t, d, d.meaning, None)?);
    }

    let mut ratings = Vec::new();
    for (i, r) in case.part.ratings.iter().enumerate() {
        let Some(q) = r.quantity else { continue };
        if case.more.is_some() && !asked(case.part.class).contains(&(q, r.basis)) {
            continue;
        }
        let base = format!("rate:{i}");
        // A guaranteed value is a limit; the typical column beside it is another basis.
        let typ = r.typ.filter(|_| r.basis != "guaranteed");
        if case.more.is_some()
            && r.basis == "guaranteed"
            && asked(case.part.class).contains(&(q, "typical"))
            && let Some(v) = r.typ
            && let Some(s) = a.join(&base, &["typ"])
        {
            stated(&base, &s.text, &[Some(v)])?;
            ratings.push(
                json!({"quantity": q, "basis": "typical", "conditions": conditions_of(r),
                        "value": fact(json!({"min": null, "typ": v, "max": null, "unit": r.unit}), &s)}),
            );
        }
        let fields: &[&str] = if typ.is_some() {
            &["min", "typ", "max", "val"]
        } else {
            &["min", "max", "val"]
        };
        let s = a
            .join(&base, fields)
            .ok_or_else(|| format!("{base} is not on any page"))?;
        let min = if r.both { r.max.map(|x| -x) } else { r.min };
        stated(&base, &s.text, &[min, typ, r.max])?;
        let conditions = conditions_of(r);
        ratings.push(json!({"quantity": q, "basis": r.basis, "conditions": conditions,
            "value": fact(json!({"min": min, "typ": typ, "max": r.max, "unit": r.unit}), &s)}));
    }

    for (q, basis) in asked(case.part.class) {
        if !ratings
            .iter()
            .any(|r| r["quantity"] == *q && r["basis"] == *basis)
        {
            ratings.push(json!({"quantity": q, "basis": basis, "conditions": [], "value": none()}));
        }
    }
    let mut ordering = Vec::new();
    for (i, _) in case.part.orders.iter().enumerate().filter(|(_, o)| !o.foreign) {
        let id = |f: &str| format!("order:{i}:{f}");
        let of = |f: &str| -> Result<Value, String> {
            match a.get(&id(f)) {
                None if case.loose && f != "number" => Ok(none()),
                s => {
                    let s = s.ok_or_else(|| format!("{} is not on any page", id(f)))?;
                    Ok(match f {
                        "terminals" => fact(s.text.parse::<u32>().map_err(|e| e.to_string())?, s),
                        _ => fact(s.text.clone(), s),
                    })
                }
            }
        };
        ordering.push(json!({"number": of("number")?, "package_as_printed": of("package")?, "terminals": of("terminals")?, "packing": of("packing")?}));
    }

    let family = match a
        .get(&format!("pkg:{t}:title"))
        .or_else(|| a.get(&format!("pkg:{t}:name")))
    {
        Some(s) => fact(s.text.clone(), s),
        None => none(),
    };
    let mut in_pin_table = vec![format!("pin:{t}:"), format!("num:{t}:"), format!("pin:{t}")];
    if let Some(more) = &case.more {
        // Contacts are read from the same drawings as pins; without either question there are no such pages.
        in_pin_table.push(crate::typeset::REGION.into());
        if !asks(more.category, "pins") {
            pins.clear();
            in_pin_table.clear();
        }
    }
    let mut out = json!({
    "version": 1,
    "case": m.case,
    "document": {"sha256": m.sha256, "url": null, "pages": m.pages, "language": case.doc.lang, "revision": case.revision},
    "manufacturer": case.maker,
    "target": {"part": case.number, "package_as_printed": pk.printed, "terminals": pk.terminals, "package_code": (!pk.code.is_empty()).then_some(&pk.code)},
    "labels": {
        "pin_pages": a.pages(&in_pin_table),
        "drawing_pages": a.pages(&[format!("dim:{t}:"), format!("dim:{t}"), format!("land:{t}:"), format!("land:{t}")]),
        "rating_pages": a.pages(&["rate:".into(), "limit:".into()]),
        "ordering_pages": a.pages(&["order:".into()]),
        "pins": pins,
        "pins_complete": true,
        "package": {"family_as_printed": family, "standard": a.get(&format!("std:{t}")).map_or_else(none, |s| fact(s.text.clone(), s)), "dimensions": dims},
        "land_pattern": if lands.is_empty() { none() } else { Value::from(lands) },
        "ratings": ratings,
        "ordering": ordering,
    },
    "provenance": provenance(m.seed),
        });
    if let Some(more) = &case.more {
        out["category"] = more.category.into();
        if !case.part.class.is_empty() {
            out["class"] = case.part.class.into();
        }
        out["provenance"]["guideline"] = "3".into();
        out["provenance"]["labellers"][0]["version"] = format!("{}, seed {}", more.generator, m.seed).into();
        let labels = out["labels"].as_object_mut().expect("an object just made");
        more.label(a, m.case, &case.number, labels)?;
    }
    Ok(out)
}

/// When the generator last changed; a clock would make every build another file.
const DATE: &str = "2026-12-28";

pub fn provenance(seed: u64) -> Value {
    json!({"guideline": "2.1",
        "labellers": [{"name": "zs-synth", "model": null, "version": format!("{}, seed {seed}", crate::VERSION), "date": DATE}]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_with_any_minus() {
        assert_eq!(numbers("−0.3 to 6.5"), [-0.3, 6.5]);
        assert_eq!(numbers("4.90 (0.193)"), [4.9, 0.193]);
        assert!(stated("x", "4.90 ±0.10", &[Some(4.8), Some(4.9), Some(5.0)]).is_ok());
        assert!(stated("x", "±20", &[Some(-20.0), Some(20.0)]).is_ok());
        assert!(stated("x", "1.27 BSC", &[Some(1.2)]).is_err());
    }

    #[test]
    fn cells_of_one_fact_join_in_reading_order() {
        let spot = |id: &str, x: f64, y: f64, t: &str| Spot {
            id: id.into(),
            page: 1,
            bbox: [x, y, x + 9.0, y + 8.0],
            text: t.into(),
            lost: false,
        };
        let a = Anchors::new(
            &[
                spot("dim:0:A:max", 60.0, 10.0, "1.2"),
                spot("dim:0:A:min", 30.0, 10.5, "0.8"),
            ],
            &[],
        );
        let s = a.join("dim:0:A", &["min", "nom", "max"]).unwrap();
        assert_eq!((s.text.as_str(), s.bbox), ("0.8 1.2", [30.0, 10.0, 69.0, 18.5]));
    }
}
