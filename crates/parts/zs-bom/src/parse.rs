//! Read a parts list of unknown shape. A table is recognised by its header row (KiCad, Altium and most
//! other exports have one, sometimes below a preamble); anything else is read line by line.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Table { delimiter: char },
    Text,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "warning", rename_all = "snake_case")]
pub enum Warning {
    /// The quantity column and the number of designators differ; the column is used.
    QuantityMismatch { stated: u64, designators: u64 },
    /// No readable quantity; the number of designators, or one, is used.
    QuantityUnreadable { text: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BomLine {
    /// Line of the input, from one.
    pub row: u64,
    pub designators: Vec<String>,
    /// Pieces per board.
    pub quantity: u64,
    pub mpn: Option<String>,
    pub manufacturer: Option<String>,
    pub value: Option<String>,
    pub footprint: Option<String>,
    pub description: Option<String>,
    /// Distributor numbers the list names: connection and SKU.
    pub skus: Vec<(String, String)>,
    /// Marked "do not populate": kept in the list, not bought.
    pub dnp: bool,
    pub warnings: Vec<Warning>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parsed {
    pub source: Source,
    pub lines: Vec<BomLine>,
    /// Rows that name no part, with their text, so nothing disappears silently.
    pub skipped: Vec<(u64, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Column {
    Designator,
    Quantity,
    Mpn,
    Manufacturer,
    Value,
    Footprint,
    Description,
    Dnp,
    Fitted,
    Sku(&'static str),
}

/// Header names after [`plain`]. KiCad's symbol fields export, its older scripts, Altium's report and the
/// fab upload templates; a name that means different things in different tools is left out.
const HEADERS: &[(&str, Column)] = &[
    ("reference", Column::Designator),
    ("references", Column::Designator),
    ("referencedesignator", Column::Designator),
    ("referencedesignators", Column::Designator),
    ("refdes", Column::Designator),
    ("ref", Column::Designator),
    ("refs", Column::Designator),
    ("designator", Column::Designator),
    ("designators", Column::Designator),
    ("quantity", Column::Quantity),
    ("qty", Column::Quantity),
    ("qnty", Column::Quantity),
    ("quantityperpcb", Column::Quantity),
    ("menge", Column::Quantity),
    ("mpn", Column::Mpn),
    ("partnumber", Column::Mpn),
    ("manufacturerpartnumber", Column::Mpn),
    ("manufacturerpartnumber1", Column::Mpn),
    ("manufacturerpart", Column::Mpn),
    ("manufacturerpart1", Column::Mpn),
    ("manufacturerpn", Column::Mpn),
    ("mfrpartnumber", Column::Mpn),
    ("mfrpart", Column::Mpn),
    ("mfgpartnumber", Column::Mpn),
    ("mfgpart", Column::Mpn),
    ("mfrpn", Column::Mpn),
    ("mfgpn", Column::Mpn),
    ("manufacturer", Column::Manufacturer),
    ("manufacturer1", Column::Manufacturer),
    ("manufacturername", Column::Manufacturer),
    ("mfr", Column::Manufacturer),
    ("mfg", Column::Manufacturer),
    ("hersteller", Column::Manufacturer),
    ("value", Column::Value),
    ("comment", Column::Value),
    ("designation", Column::Value),
    ("wert", Column::Value),
    ("footprint", Column::Footprint),
    ("package", Column::Footprint),
    ("pattern", Column::Footprint),
    ("description", Column::Description),
    ("dnp", Column::Dnp),
    ("dnf", Column::Dnp),
    ("donotpopulate", Column::Dnp),
    ("fitted", Column::Fitted),
    ("lcsc", Column::Sku("jlcpcb")),
    ("lcscpart", Column::Sku("jlcpcb")),
    ("lcscpartnumber", Column::Sku("jlcpcb")),
    ("jlcpcbpart", Column::Sku("jlcpcb")),
    ("jlcpart", Column::Sku("jlcpcb")),
    ("digikey", Column::Sku("digikey")),
    ("digikeypn", Column::Sku("digikey")),
    ("digikeypartnumber", Column::Sku("digikey")),
    ("mouser", Column::Sku("mouser")),
    ("mouserpn", Column::Sku("mouser")),
    ("mouserpartnumber", Column::Sku("mouser")),
];

fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn column(name: &str) -> Option<Column> {
    let n = plain(name);
    HEADERS.iter().find(|(h, _)| *h == n).map(|(_, c)| *c)
}

/// Text of an uploaded file. Spreadsheets save UTF-16 or a Windows code page; Latin-1 is close enough to
/// the latter for the characters that matter here (`µ`, `±`, umlauts).
pub fn decode(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| read(*c)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => std::str::from_utf8(bytes)
            .map_or_else(|_| bytes.iter().map(|b| char::from(*b)).collect(), str::to_owned),
    }
}

pub fn parse(text: &str) -> Parsed {
    let text = text.trim_start_matches('\u{feff}');
    table(text).unwrap_or_else(|| free_text(text))
}

type Row = (u64, Vec<String>);

fn rows(text: &str, delimiter: char) -> Vec<Row> {
    let mut out = Vec::new();
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter as u8)
        .from_reader(text.as_bytes());
    // The input is text already, so a record can only fail in ways `flexible` allows.
    for r in reader.records().flatten() {
        let row = r.position().map_or(0, csv::Position::line);
        out.push((row, r.iter().map(|c| c.trim().to_owned()).collect()));
    }
    out
}

/// The delimiter and header row that name the most columns. A header names at least two, one of which
/// says what the part is; a preamble above it is skipped.
fn table(text: &str) -> Option<Parsed> {
    const PREAMBLE: usize = 30;
    let mut best: Option<(usize, char, usize, Vec<Row>)> = None;
    for delimiter in [',', ';', '\t', '|'] {
        let rows = rows(text, delimiter);
        for (i, (_, cells)) in rows.iter().enumerate().take(PREAMBLE) {
            let known: Vec<Column> = cells.iter().filter_map(|c| column(c)).collect();
            let names_part = known
                .iter()
                .any(|c| matches!(c, Column::Mpn | Column::Value | Column::Sku(_)));
            if known.len() < 2 || !names_part {
                continue;
            }
            if best.as_ref().is_none_or(|(n, ..)| known.len() > *n) {
                best = Some((known.len(), delimiter, i, rows.clone()));
            }
        }
    }
    let (_, delimiter, header, rows) = best?;
    let columns: Vec<Option<Column>> = rows[header].1.iter().map(|c| column(c)).collect();
    let mut lines = Vec::new();
    let mut skipped = Vec::new();
    for (row, cells) in &rows[header + 1..] {
        if cells.iter().all(String::is_empty) {
            continue;
        }
        match line(*row, cells, &columns) {
            Some(l) => lines.push(l),
            None => skipped.push((*row, cells.join(&delimiter.to_string()))),
        }
    }
    Some(Parsed {
        source: Source::Table { delimiter },
        lines,
        skipped,
    })
}

fn line(row: u64, cells: &[String], columns: &[Option<Column>]) -> Option<BomLine> {
    let mut l = BomLine {
        row,
        ..Default::default()
    };
    let mut quantity = "";
    for (cell, column) in cells.iter().zip(columns) {
        let Some(column) = column else { continue };
        // KiCad writes `~` for an empty field.
        if cell.is_empty() || cell == "~" {
            continue;
        }
        // The first filled column of a kind wins: `Manufacturer Part 1` before an alternate.
        let set = |slot: &mut Option<String>| {
            slot.get_or_insert_with(|| cell.clone());
        };
        match column {
            Column::Designator => l.designators.extend(designators(cell)),
            Column::Quantity => quantity = cell,
            Column::Mpn => set(&mut l.mpn),
            Column::Manufacturer => set(&mut l.manufacturer),
            Column::Value => set(&mut l.value),
            Column::Footprint => set(&mut l.footprint),
            Column::Description => set(&mut l.description),
            Column::Sku(c) => l.skus.push(((*c).to_owned(), cell.clone())),
            Column::Dnp => {
                l.dnp |= !matches!(plain(cell).as_str(), "" | "0" | "no" | "false" | "n");
            }
            Column::Fitted => {
                l.dnp |= matches!(plain(cell).as_str(), "notfitted" | "no" | "false" | "0");
            }
        }
    }
    if l.mpn.is_none() && l.value.is_none() && l.skus.is_empty() {
        return None;
    }
    let counted = l.designators.len() as u64;
    l.quantity = match number(quantity) {
        Some(stated) => {
            if counted > 0 && counted != stated {
                l.warnings.push(Warning::QuantityMismatch {
                    stated,
                    designators: counted,
                });
            }
            stated
        }
        None => {
            if !quantity.is_empty() {
                l.warnings.push(Warning::QuantityUnreadable {
                    text: quantity.to_owned(),
                });
            }
            counted.max(1)
        }
    };
    Some(l)
}

/// `12`, `1,000`, `4.0`. A point before three digits (`1.000`) could be either; it is refused rather than
/// be wrong by a factor of a thousand.
fn number(text: &str) -> Option<u64> {
    let t = text.trim();
    if let Some((whole, rest)) = t.split_once('.') {
        let zeros = !rest.is_empty() && rest.len() != 3 && rest.bytes().all(|b| b == b'0');
        return zeros.then(|| whole.parse().ok()).flatten();
    }
    let mut groups = t.split(',');
    let first = groups.next()?;
    let mut digits = first.to_owned();
    for g in groups {
        if g.len() != 3 || first.is_empty() || first.len() > 3 {
            return None;
        }
        digits.push_str(g);
    }
    digits.parse().ok()
}

/// `C1`, `R12`, `TP3`: letters, then digits.
fn designator(text: &str) -> Option<(&str, u64)> {
    let split = text.find(|c: char| c.is_ascii_digit())?;
    let (prefix, digits) = text.split_at(split);
    let letters = !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_alphabetic());
    if !letters || digits.starts_with('0') {
        return None;
    }
    Some((prefix, digits.parse().ok()?))
}

fn designators(cell: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let parts = cell.split([',', ';', ' ', '\n', '\t']);
    for part in parts.map(str::trim).filter(|p| !p.is_empty()) {
        // `R1-R4` is a range; `JP1-2` is a name, so both ends need the same prefix.
        let ends = part.split_once("..").or_else(|| part.split_once('-'));
        let range = ends
            .and_then(|(a, b)| Some((designator(a)?, designator(b)?)))
            .filter(|(a, b)| a.0 == b.0 && a.1 < b.1 && b.1 - a.1 < 1000);
        let names: Vec<String> = match range {
            Some(((prefix, from), (_, to))) => (from..=to).map(|n| format!("{prefix}{n}")).collect(),
            None => vec![part.to_owned()],
        };
        out.extend(names.into_iter().filter(|n| seen.insert(n.clone())));
    }
    out
}

/// `10x`, `x10`, `10`; at most six digits, since longer numbers are part numbers.
fn count(token: &str) -> Option<u64> {
    let t = token.to_lowercase();
    let t = t.strip_suffix("pcs").unwrap_or(&t);
    let t = t.strip_prefix('x').unwrap_or(t);
    let t = t.strip_suffix('x').unwrap_or(t);
    let plausible = (1..=6).contains(&t.len()) && !t.starts_with('0');
    plausible.then(|| t.parse().ok()).flatten()
}

/// One part per line, in any order: number, quantity, designators.
fn free_text(text: &str) -> Parsed {
    let mut lines = Vec::new();
    let mut skipped = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let row = i as u64 + 1;
        if raw.trim().is_empty() {
            continue;
        }
        let tokens: Vec<&str> = raw
            .split([' ', '\t', ',', ';', '|'])
            .map(|t| t.trim_matches('"'))
            .filter(|t| !t.is_empty())
            .collect();
        let mut l = BomLine {
            row,
            ..Default::default()
        };
        let mut quantity = None;
        for t in &tokens {
            // Short tokens like `U1` are designators; a part number that short does not occur in practice.
            if let Some(n) = count(t).filter(|_| quantity.is_none()) {
                quantity = Some(n);
            } else if tokens.len() > 1 && designator(t).is_some() && t.len() <= 4 {
                l.designators.push((*t).to_owned());
            } else if l.mpn.is_none() && t.len() >= 3 && t.bytes().any(|b| b.is_ascii_digit()) {
                l.mpn = Some((*t).to_owned());
            }
        }
        if l.mpn.is_none() {
            skipped.push((row, raw.trim().to_owned()));
            continue;
        }
        l.quantity = quantity.unwrap_or((l.designators.len() as u64).max(1));
        lines.push(l);
    }
    Parsed {
        source: Source::Text,
        lines,
        skipped,
    }
}
