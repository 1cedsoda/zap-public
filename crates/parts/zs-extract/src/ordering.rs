//! Ordering tables (`Ordering Information`, `Ordering Code`): orderable numbers with their package text.

use crate::layout::{self, Table, union};
use crate::package::package_keys;
use crate::{Extraction, Extractor, Hint, PageText};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub struct OrderingTable;

impl Extractor for OrderingTable {
    fn name(&self) -> &str {
        "ordering"
    }
    fn version(&self) -> u32 {
        7
    }
    fn extract(&self, doc: &PageText, _: &Hint) -> Result<Extraction, String> {
        // The package text becomes the orderable's `package_text`: only a name the package grammar reads
        // (`SO16`, `SOIC-8`), never a temperature or packing cell.
        let ordering = rows(doc)
            .into_iter()
            .map(|r| OrderRow {
                package: crate::package::package_name(doc, &r.package).unwrap_or_default(),
                ..r
            })
            .collect();
        Ok(Extraction {
            ordering,
            ..Extraction::default()
        })
    }
}

/// A row of an ordering table: a number the document names, and where.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderRow {
    pub mpn: String,
    pub package: String,
    /// 0 when the extractor does not say.
    pub page: u32,
    pub bbox: Option<[f32; 4]>,
    pub text: String,
}

fn tokens(label: &str) -> Vec<String> {
    label
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn is_part_label(label: &str) -> bool {
    let l = label.to_lowercase();
    let t = tokens(label);
    [
        "part number",
        "part no",
        "part #",
        "orderable",
        "order code",
        "ordering code",
        "order number",
        "ordering number",
        "order no",
        "ordering part",
        "order part",
        "product number",
        "product code",
        "type number",
        "mpn",
    ]
    .iter()
    .any(|k| l.contains(k))
        || (t.len() <= 2
            && t.iter()
                .any(|w| matches!(w.as_str(), "part" | "device" | "model")))
}

const SECONDARY: &[&str] = &[
    "package",
    "packages",
    "pkg",
    "case",
    "marking",
    "mark",
    "top",
    "id",
    "packing",
    "packaging",
    "temperature",
    "temp",
    "range",
    "condition",
    "conditions",
    "voltage",
    "output",
    "vout",
    "qty",
    "quantity",
    "status",
    "pins",
    "pin",
    "option",
    "options",
    "mpq",
    "moq",
    "reel",
    "tape",
    "carrier",
    "media",
    "eco",
    "plan",
    "lead",
    "finish",
    "msl",
    "rohs",
    "green",
    "description",
    "remarks",
    "notes",
    "form",
    "size",
    "code",
];

fn kw(label: &str) -> bool {
    is_part_label(label) || tokens(label).iter().any(|w| SECONDARY.contains(&w.as_str()))
}

fn header(cells: &[String]) -> bool {
    let part = cells.iter().position(|c| is_part_label(c));
    part.is_some_and(|p| cells.iter().enumerate().any(|(i, c)| i != p && kw(c)))
}

/// The leading word of a cell when it is a bare package family (`SOIC`, `TSSOP`), without a count.
fn family_word(text: &str) -> Option<&str> {
    let w = text.split_whitespace().next()?;
    (w.len() >= 2
        && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && !w.chars().last().is_some_and(|c| c.is_ascii_digit())
        && crate::package::key_of(&format!("{w}-8")).is_some())
    .then_some(w)
}

fn names_package(text: &str) -> bool {
    !package_keys(text).is_empty() || family_word(text).is_some()
}

fn mpn_like(token: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^[A-Z0-9][A-Z0-9.\-/#+]{3,}$").expect("valid regex"));
    let up = token.to_uppercase();
    re.is_match(&up) && up.chars().any(|c| c.is_ascii_digit()) && up.chars().any(|c| c.is_ascii_alphabetic())
}

fn read(t: &Table) -> Vec<OrderRow> {
    let labels = t.labels();
    let Some(part) = labels.iter().position(|l| is_part_label(l)) else {
        return Vec::new();
    };
    let named = |l: &str| {
        tokens(l)
            .iter()
            .any(|w| matches!(w.as_str(), "package" | "packages" | "pkg" | "case"))
    };
    // The column whose cells name packages (Nexperia's `Name` under a `Package` span that starts with
    // `Temperature range`), else the one labelled as the package.
    let pkg = (0..labels.len())
        .filter(|&c| c != part)
        .map(|c| {
            let hits = t.body.iter().filter(|r| names_package(&t.text(r, c))).count();
            (c, hits)
        })
        .filter(|&(_, hits)| hits > 0)
        .max_by_key(|&(c, hits)| (hits, named(&labels[c]), usize::MAX - c))
        .map(|(c, _)| c)
        .or_else(|| labels.iter().position(|l| named(l)));
    // TI's `Package Type | Package Drawing | Pins`: `SOIC` and `8` in their own cells.
    let pins = labels
        .iter()
        .enumerate()
        .find(|(i, l)| Some(*i) != pkg && tokens(l).iter().any(|w| w == "pins"))
        .map(|(i, _)| i);
    let pkg_text = |i: usize| {
        let text = pkg.map(|c| t.text(&t.body[i], c)).unwrap_or_default();
        let count = pins
            .map(|c| t.text(&t.body[i], c))
            .and_then(|s| s.trim().parse::<u32>().ok());
        match (family_word(&text), count) {
            (Some(fam), Some(n)) if package_keys(&text).is_empty() => format!("{fam}-{n}"),
            // `SOT-23-THIN` with `6` pins: a family name without its own count takes the column's.
            (_, Some(n)) => match package_keys(&text).first() {
                Some((_, _, k))
                    if k.terminals != n
                        && !text.contains(&k.name())
                        && crate::package::key_of(&format!("{}-{n}", k.family)).is_some() =>
                {
                    format!("{}-{n}", k.family)
                }
                _ => text,
            },
            _ => text,
        }
    };
    let with_mpn: Vec<(usize, String)> = (0..t.body.len())
        .filter_map(|i| {
            let words = t.cell(&t.body[i], part);
            let tok = words
                .iter()
                .map(|w| w.text.trim_end_matches([',', ';', '*']).to_owned())
                .find(|s| mpn_like(s))?;
            Some((i, tok))
        })
        .collect();
    // Merged package cells are either written on the first row of their group (filled down) or centred
    // on it (nearest row).
    let top_aligned = with_mpn
        .first()
        .is_some_and(|(i, _)| !pkg_text(*i).trim().is_empty());
    let labelled: Vec<usize> = (0..t.body.len())
        .filter(|&i| !pkg_text(i).trim().is_empty())
        .collect();
    let mut out = Vec::new();
    for (i, mpn) in with_mpn {
        let package = if top_aligned {
            labelled
                .iter()
                .rev()
                .find(|&&j| j <= i)
                .map(|&j| pkg_text(j))
                .unwrap_or_default()
        } else {
            let y = t.body[i].center();
            let mut best: Option<usize> = None;
            for &j in &labelled {
                let d = (t.body[j].center() - y).abs();
                if best.is_none_or(|b| d < (t.body[b].center() - y).abs()) {
                    best = Some(j);
                }
            }
            best.map(pkg_text).unwrap_or_default()
        };
        let row = &t.body[i];
        out.push(OrderRow {
            mpn,
            package,
            page: row.page,
            bbox: union(&row.words),
            text: row.text(),
        });
    }
    out
}

/// All rows of the ordering tables; tables under an ordering section title when there are any.
pub(crate) fn rows(doc: &PageText) -> Vec<OrderRow> {
    let all = layout::tables(doc, &kw, &header);
    let titled: Vec<&Table> = all
        .iter()
        .filter(|t| t.section.to_lowercase().contains("order"))
        .collect();
    let use_: Vec<&Table> = if titled.is_empty() {
        all.iter().collect()
    } else {
        titled
    };
    let mut out: Vec<OrderRow> = Vec::new();
    for t in use_ {
        for r in read(t) {
            if !out.iter().any(|o| o.mpn == r.mpn) {
                out.push(r);
            }
        }
    }
    out
}
