//! What a training sheet states beside pins, limits, dimensions and order numbers: value tables, the key to the part
//! number, contacts, mechanical data. Labels are those of guideline 3 (`data/truth/FORMAT.md`).

use crate::label::{Anchors, ascii, fact, none, numbers};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// A value as the label writes it. The unit is the one that is printed, in the cell or in the head of its column.
#[derive(Clone, Debug, PartialEq)]
pub enum Amount {
    Range {
        min: Option<f64>,
        nom: Option<f64>,
        max: Option<f64>,
        unit: String,
    },
    Words(String),
    List(Vec<Amount>),
    /// An empty cell or a dash.
    Missing,
}

impl Amount {
    pub fn nom(v: f64, unit: &str) -> Amount {
        Amount::range(None, Some(v), None, unit)
    }
    pub fn max(v: f64, unit: &str) -> Amount {
        Amount::range(None, None, Some(v), unit)
    }
    pub fn min(v: f64, unit: &str) -> Amount {
        Amount::range(Some(v), None, None, unit)
    }
    pub fn span(a: f64, b: f64, unit: &str) -> Amount {
        Amount::range(Some(a), None, Some(b), unit)
    }
    pub fn both(v: f64, unit: &str) -> Amount {
        Amount::span(-v, v, unit)
    }
    pub fn words(s: impl Into<String>) -> Amount {
        Amount::Words(s.into())
    }
    fn range(min: Option<f64>, nom: Option<f64>, max: Option<f64>, unit: &str) -> Amount {
        Amount::Range {
            min,
            nom,
            max,
            unit: unit.to_owned(),
        }
    }

    fn json(&self) -> Value {
        match self {
            Amount::Range { min, nom, max, unit } => {
                json!({"min": min, "nom": nom, "max": max, "unit": unit})
            }
            Amount::Words(w) => json!({"words": ascii(w)}),
            Amount::List(v) => json!({"list": v.iter().map(Amount::json).collect::<Vec<_>>()}),
            Amount::Missing => none(),
        }
    }

    /// What a printed value says: `±1 %`, `4.7 µH`, `620–630 nm`, `±1 %, ±5 %`, and words for everything else.
    pub fn read(text: &str) -> Amount {
        const UNITS: [&str; 30] = [
            "%", "Ω", "kΩ", "MΩ", "GΩ", "pF", "nF", "µF", "F", "µH", "mH", "kHz", "MHz", "mm", "nm", "K",
            "V", "A", "mA", "W", "°C", "ppm/K", "Hz", "ppm", "N", "N·m", "mN·m", "g", "°", "dB",
        ];
        let one = |s: &str| -> Option<Amount> {
            let (number, unit) = s.trim().rsplit_once(' ')?;
            if !UNITS.contains(&unit) {
                return None;
            }
            let plain = |x: &str| x.replace('−', "-").parse::<f64>().ok();
            if let Some(x) = number.strip_prefix("max. ") {
                return Some(Amount::max(plain(x)?, unit));
            }
            if let Some(x) = number.strip_prefix("min. ") {
                return Some(Amount::min(plain(x)?, unit));
            }
            if let Some(x) = number.strip_prefix('±') {
                return Some(Amount::both(plain(x)?, unit));
            }
            match number.split_once('–') {
                Some((a, b)) => Some(Amount::span(plain(a)?, plain(b)?, unit)),
                None => Some(Amount::nom(plain(number)?, unit)),
            }
        };
        let all: Option<Vec<Amount>> = text.split(", ").map(one).collect();
        match all {
            Some(mut v) if v.len() == 1 => v.remove(0),
            Some(v) => Amount::List(v),
            None => Amount::words(text),
        }
    }
    /// Whether the printed text can be read as this value. Numbers in another unit or without their tolerance are not
    /// compared: the generator sets `scaled` for them.
    fn read_in(&self, text: &str) -> bool {
        match self {
            Amount::Range { min, nom, max, .. } => {
                let seen = numbers(text);
                [min, nom, max]
                    .into_iter()
                    .flatten()
                    .all(|v| seen.iter().any(|s| (s.abs() - v.abs()).abs() < 1e-6))
            }
            Amount::Words(w) => {
                let bare = |s: &str| s.split_whitespace().collect::<String>();
                bare(text) == bare(w)
            }
            Amount::List(v) => v.iter().all(|a| a.read_in(text)),
            Amount::Missing => true,
        }
    }
}

/// An amount with the id of the place that prints it.
#[derive(Clone, Debug)]
pub struct Stated {
    pub id: String,
    pub value: Amount,
    /// The text shows it in another unit (`10 MΩ` for 10 000 000 Ω), so its digits cannot be compared.
    pub scaled: bool,
}

#[derive(Clone, Debug)]
pub struct Column {
    /// Plain, as printed.
    pub heading: String,
    pub quantity: Option<&'static str>,
    pub basis: Option<&'static str>,
    pub unit: Option<&'static str>,
    pub conditions: Vec<(String, String, Option<&'static str>)>,
}

#[derive(Clone, Debug)]
pub struct Table {
    /// order_code, size, value, variant, positions or coil.
    pub key: &'static str,
    pub columns: Vec<Column>,
    pub rows: Vec<(String, Vec<Stated>)>,
}

#[derive(Clone, Debug)]
pub struct Position {
    pub code: String,
    pub before: String,
    pub meaning: &'static str,
    /// The target's option first.
    pub options: Vec<(String, Stated)>,
    pub complete: bool,
}

/// As many cells of all value tables of a sheet are labelled (`zs-eval/src/truth/targets.rs`).
const SAMPLE: usize = 40;
type Sets = Vec<Vec<String>>;

#[derive(Clone, Debug)]
pub struct Contacts {
    pub always: Option<Sets>,
    /// Name, whether it springs back, which terminals are joined; `None` where the drawing does not show it.
    pub positions: Vec<(String, Option<bool>, Option<Sets>)>,
    /// The drawing that shows them.
    pub id: String,
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub id: &'static str,
    /// Of `data/truth/nodes.toml`.
    pub of: &'static str,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct Mechanical {
    /// The piece the fact is about, where it is not the whole part.
    pub on: Option<Piece>,
    pub quantity: &'static str,
    pub basis: Option<&'static str>,
    pub conditions: Vec<(String, String, Option<&'static str>)>,
    pub stated: Stated,
}

/// The sections only the training sheets have.
#[derive(Clone, Debug, Default)]
pub struct More {
    pub category: &'static str,
    /// Part of what the label's `provenance` says about its origin.
    pub generator: &'static str,
    pub tables: Vec<Table>,
    pub codes: Vec<Position>,
    pub contacts: Option<Contacts>,
    pub mechanical: Vec<Mechanical>,
}

/// Whether `data/truth/taxonomy.toml` asks a section of a category.
pub fn asks(category: &str, section: &str) -> bool {
    static ALL: LazyLock<BTreeMap<String, Vec<String>>> = LazyLock::new(|| {
        #[derive(serde::Deserialize)]
        struct Category {
            asks: Vec<String>,
        }
        let groups: BTreeMap<String, BTreeMap<String, Category>> =
            toml::from_str(include_str!("../../../../parts/data/truth/taxonomy.toml"))
                .expect("the taxonomy of the repository");
        groups
            .into_values()
            .flatten()
            .map(|(name, c)| (name, c.asks))
            .collect()
    });
    ALL.get(category)
        .unwrap_or_else(|| panic!("no category {category}"))
        .iter()
        .any(|a| a == section)
}
fn conditions(v: &[(String, String, Option<&'static str>)]) -> Value {
    v.iter()
        .map(|(n, x, u)| json!({"name": n, "value": x, "unit": u}))
        .collect()
}

fn stated(a: &Anchors, s: &Stated) -> Result<Value, String> {
    if s.value == Amount::Missing {
        return Ok(none());
    }
    let spot = a
        .first(&s.id)
        .ok_or_else(|| format!("{} is not on any page", s.id))?;
    if !s.scaled && !s.value.read_in(&spot.text) {
        return Err(format!("{}: {:?} is not in {:?}", s.id, s.value, spot.text));
    }
    Ok(fact(s.value.json(), spot))
}

/// Tables are named by the page they begin on and their place on it, counted from the top left.
/// Tables are named by the page they begin on and their place on it, counted from the top left. Of more than [`SAMPLE`] cells only those are
/// labelled that `zs-eval truth cells` draws.
fn tables(a: &Anchors, case: &str, of: &[Table]) -> Result<Value, String> {
    let mut placed = Vec::new();
    for t in of {
        let first = t
            .rows
            .first()
            .and_then(|r| r.1.first())
            .ok_or("a table without cells")?;
        let s = a
            .get(&first.id)
            .ok_or_else(|| format!("{} is not on any page", first.id))?;
        // Page of every row and its number on that page.
        let mut at: Vec<(u32, u32)> = Vec::new();
        for (key, cells) in &t.rows {
            if cells.len() != t.columns.len() {
                return Err(format!("row {key} has {} cells", cells.len()));
            }
            let page = cells
                .iter()
                .find_map(|c| a.first(&c.id))
                .ok_or_else(|| format!("row {key} is not on any page"))?
                .page;
            let n = at.last().filter(|l| l.0 == page).map_or(1, |l| l.1 + 1);
            at.push((page, n));
        }
        placed.push((s.page, s.bbox, t, at));
    }
    placed.sort_by(|x, y| {
        (x.0.cmp(&y.0))
            .then(x.1[1].total_cmp(&y.1[1]))
            .then(x.1[0].total_cmp(&y.1[0]))
    });
    let mut names = Vec::new();
    let (mut page, mut n) = (0, 0);
    for (p, _, t, at) in &placed {
        n = if *p == page { n + 1 } else { 1 };
        page = *p;
        let id = format!("p{p}-{n}");
        for (page, row) in at {
            for k in 1..=t.columns.len() {
                let cell = format!("{id}|{page}|{row}|{k}");
                names.push((crate::split::stable(&format!("{case}|{cell}")), cell));
            }
        }
    }
    let complete = names.len() <= SAMPLE;
    names.sort_unstable();
    let drawn: Vec<&str> = names.iter().take(SAMPLE).map(|x| x.1.as_str()).collect();

    let mut out = Vec::new();
    let (mut page, mut n) = (0, 0);
    for (p, _, t, at) in &placed {
        n = if *p == page { n + 1 } else { 1 };
        page = *p;
        let id = format!("p{p}-{n}");
        let columns: Vec<Value> = t
            .columns
            .iter()
            .map(|c| json!({"heading": c.heading, "quantity": c.quantity, "basis": c.basis, "unit": c.unit, "conditions": conditions(&c.conditions)}))
            .collect();
        let mut rows = Vec::new();
        for ((key, cells), (page, row)) in t.rows.iter().zip(at) {
            let mut any = false;
            let cells: Vec<Value> = cells
                .iter()
                .enumerate()
                .map(|(k, c)| {
                    if complete || drawn.contains(&format!("{id}|{page}|{row}|{}", k + 1).as_str()) {
                        any = true;
                        stated(a, c)
                    } else {
                        Ok(Value::Null)
                    }
                })
                .collect::<Result<_, _>>()?;
            if complete {
                rows.push(json!({"key": key, "cells": cells}));
            } else if any {
                rows.push(json!({"key": key, "at": [page, row], "cells": cells}));
            }
        }
        let mut v = json!({"id": id, "key": t.key, "columns": columns, "rows": rows, "complete": complete});
        if !complete {
            let mut extent: Vec<(u32, u32)> = Vec::new();
            for (page, row) in at {
                match extent.last_mut() {
                    Some(l) if l.0 == *page => l.1 = *row,
                    _ => extent.push((*page, *row)),
                }
            }
            v["extent"] = extent
                .iter()
                .map(|(page, rows)| json!({"page": page, "rows": rows}))
                .collect();
        }
        out.push(v);
    }
    Ok(if out.is_empty() { none() } else { out.into() })
}

fn codes(a: &Anchors, number: &str, of: &[Position]) -> Result<Value, String> {
    if of.is_empty() {
        return Ok(none());
    }
    let whole: String = of.iter().map(|p| format!("{}{}", p.before, p.code)).collect();
    if whole != number {
        return Err(format!("the code spells {whole}, the number is {number}"));
    }
    let mut positions = Vec::new();
    for p in of {
        if p.options.first().is_none_or(|o| o.0 != p.code) {
            return Err(format!("{}: the target's option is not the first", p.code));
        }
        let options: Vec<Value> = p
            .options
            .iter()
            .map(|(c, s)| Ok(json!({"code": c, "means": stated(a, s)?})))
            .collect::<Result<_, String>>()?;
        positions.push(json!({"code": p.code, "before": p.before, "meaning": p.meaning, "options": options, "complete": p.complete}));
    }
    Ok(json!({"number": number, "positions": positions}))
}

fn contacts(a: &Anchors, c: &Contacts) -> Result<Value, String> {
    let s = a
        .get(&c.id)
        .ok_or_else(|| format!("{} is not on any page", c.id))?;
    // A drawing is quoted by the first and the last of its terminals.
    let mut named: Vec<&String> = c
        .always
        .iter()
        .chain(c.positions.iter().filter_map(|p| p.2.as_ref()))
        .flatten()
        .flatten()
        .collect();
    named.sort_by_key(|n| (n.len(), n.as_str()));
    let text = match (named.first(), named.last()) {
        (Some(a), Some(b)) => format!("{a} … {b}"),
        _ => return Err("contacts without terminals".into()),
    };
    let shown = crate::label::Spot { text, ..s.clone() };
    let joined = |v: &Sets| fact(json!(v), &shown);
    let positions: Vec<Value> = c
        .positions
        .iter()
        .map(|(name, returns, sets)| json!({"name": name, "returns": returns, "joined": sets.as_ref().map_or_else(none, joined)}))
        .collect();
    Ok(json!({"always": c.always.as_ref().map(joined), "positions": positions}))
}

impl More {
    /// Adds the sections the category asks for. What the sheet does not state is said to be missing, not left out.
    pub fn label(
        &self,
        a: &Anchors,
        case: &str,
        number: &str,
        labels: &mut Map<String, Value>,
    ) -> Result<(), String> {
        let asks = |s: &str| asks(self.category, s);
        if asks("table") {
            labels.insert("table".into(), tables(a, case, &self.tables)?);
            labels.insert("codes".into(), codes(a, number, &self.codes)?);
            labels.insert(
                "table_pages".into(),
                a.pages(&["tab:".into(), "code:".into()]).into(),
            );
        }
        if asks("contacts") {
            let c = self.contacts.as_ref().map(|c| contacts(a, c)).transpose()?;
            labels.insert("contacts".into(), c.unwrap_or_else(none));
        }
        if asks("mechanical") {
            let mut v = Vec::new();
            let mut nodes: Vec<Value> = Vec::new();
            for m in &self.mechanical {
                if let Some(p) = &m.on
                    && nodes.iter().all(|n| n["id"] != p.id)
                {
                    nodes.push(
                        json!({"id": p.id, "level": "feature", "trait": p.of, "count": p.count, "roles": []}),
                    );
                }
                let on = m.on.as_ref().map(|p| p.id);
                v.push(json!({"on": on, "quantity": m.quantity, "basis": m.basis.unwrap_or("nominal"), "conditions": conditions(&m.conditions), "from": null, "value": stated(a, &m.stated)?}));
            }
            labels.insert("mechanical".into(), if v.is_empty() { none() } else { v.into() });
            if !nodes.is_empty() {
                labels.insert("nodes".into(), nodes.into());
            }
            // A force or a number of cycles may stand among the limits.
            let mut pages: Vec<u32> = self
                .mechanical
                .iter()
                .filter_map(|m| a.first(&m.stated.id))
                .map(|s| s.page)
                .collect();
            pages.sort_unstable();
            pages.dedup();
            labels.insert("mechanical_pages".into(), pages.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::label::Spot;

    fn spot(id: &str, page: u32, y: f64, text: &str) -> Spot {
        Spot {
            id: id.into(),
            page,
            bbox: [40.0, y, 90.0, y + 9.0],
            text: text.into(),
            lost: false,
        }
    }

    fn said(id: &str, value: Amount) -> Stated {
        Stated {
            id: id.into(),
            value,
            scaled: false,
        }
    }

    #[test]
    fn printed_values_are_read_as_what_they_say() {
        assert_eq!(Amount::read("±1 %"), Amount::both(1.0, "%"));
        assert_eq!(Amount::read("4.7 µH"), Amount::nom(4.7, "µH"));
        assert_eq!(Amount::read("620–630 nm"), Amount::span(620.0, 630.0, "nm"));
        assert!(matches!(Amount::read("±1 %, ±5 %"), Amount::List(v) if v.len() == 2));
        for words in ["Tape and reel, 3000", "0805", "X7R", "Tray, 160"] {
            assert_eq!(Amount::read(words), Amount::words(words));
        }
    }

    #[test]
    fn a_cell_must_show_its_value() {
        let a = Anchors::new(&[spot("tab:0:0:0", 1, 10.0, "±0.5 %, ±1 %")], &[]);
        let list = |v: &[f64]| Amount::List(v.iter().map(|x| Amount::both(*x, "%")).collect());
        assert!(stated(&a, &said("tab:0:0:0", list(&[0.5, 1.0]))).is_ok());
        assert!(stated(&a, &said("tab:0:0:0", list(&[0.5, 2.0]))).is_err());
    }

    #[test]
    fn the_positions_spell_the_number() {
        let a = Anchors::new(
            &[
                spot("code:0:0", 1, 10.0, "0805"),
                spot("code:1:0", 1, 20.0, "Tray"),
            ],
            &[],
        );
        let p = |code: &str, before: &str, id: &str, w: &str| Position {
            code: code.into(),
            before: before.into(),
            meaning: "other",
            options: vec![(code.into(), said(id, Amount::words(w)))],
            complete: true,
        };
        let of = [p("08", "", "code:0:0", "0805"), p("T", "-", "code:1:0", "Tray")];
        assert!(codes(&a, "08-T", &of).is_ok());
        assert!(codes(&a, "08T", &of).is_err());
    }

    #[test]
    fn tables_are_counted_from_the_top_of_their_page() {
        let t = |id: &str| Table {
            key: "size",
            columns: vec![Column {
                heading: "W".into(),
                quantity: None,
                basis: None,
                unit: Some("W"),
                conditions: vec![],
            }],
            rows: vec![("0805".into(), vec![said(id, Amount::max(0.1, "W"))])],
        };
        let a = Anchors::new(
            &[
                spot("tab:0:0:0", 2, 300.0, "0.1"),
                spot("tab:1:0:0", 2, 90.0, "0.1"),
                spot("tab:2:0:0", 3, 50.0, "0.1"),
            ],
            &[],
        );
        let v = tables(&a, "x", &[t("tab:0:0:0"), t("tab:1:0:0"), t("tab:2:0:0")]).unwrap();
        let ids: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["p2-1", "p2-2", "p3-1"]);
        assert_eq!(v[0]["rows"][0]["cells"][0]["bbox"][1], 90.0);
    }

    #[test]
    fn of_a_long_table_only_drawn_cells_are_labelled() {
        let column = Column {
            heading: "W".into(),
            quantity: None,
            basis: None,
            unit: Some("W"),
            conditions: vec![],
        };
        let id = |r: usize, k: usize| format!("tab:0:{r}:{k}");
        let row = |r| {
            let cells = (0..2).map(|k| said(&id(r, k), Amount::nom(1.0, "W")));
            (format!("R{r}"), cells.collect())
        };
        let t = Table {
            key: "order_code",
            columns: vec![column.clone(), column],
            rows: (0..30).map(row).collect(),
        };
        let mut spots = Vec::new();
        for r in 0..30 {
            for k in 0..2 {
                spots.push(spot(&id(r, k), 1 + r as u32 / 20, 10.0 * r as f64, "1"));
            }
        }
        let v = tables(&Anchors::new(&spots, &[]), "x", &[t]).unwrap();
        assert_eq!(
            v[0]["extent"],
            json!([{"page": 1, "rows": 20}, {"page": 2, "rows": 10}])
        );
        assert_eq!(v[0]["complete"], false);
        let rows = v[0]["rows"].as_array().unwrap();
        let cells = rows.iter().flat_map(|r| r["cells"].as_array().unwrap());
        assert_eq!(cells.filter(|c| !c.is_null()).count(), SAMPLE);
    }
}
