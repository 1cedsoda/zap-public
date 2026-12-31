//! Lists of parts that a person exports or keeps, as the snapshot of a supply layer.

use zap_base::num::Decimal;

use super::error::SupplyError;
use super::select::profile::Inventory;
use super::snapshot::{Offer, PriceBreak, Snapshot};

#[cfg(test)]
mod tests;

/// A snapshot and what of the file is not in it or was assumed, one line each.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    pub snapshot: Snapshot,
    pub notes: Vec<String>,
}

/// A shelf from `mpn,quantity[,manufacturer]`.
pub fn shelf(text: &str, date: &str) -> Result<Imported, SupplyError> {
    let mut snapshot = Snapshot::new(date);
    snapshot.add_source("csv");
    for item in Inventory::from_csv(text)?.items {
        let offer = Offer {
            // Two makers of one number are two entries.
            sku: item.manufacturer.clone(),
            manufacturer: item.manufacturer,
            mpn: item.mpn.clone(),
            stock: item.quantity,
            ..bare("shelf")
        };
        add(&mut snapshot, offer);
    }
    Ok(Imported {
        snapshot,
        notes: Vec::new(),
    })
}

/// The parts of a JLCPCB account (Parts Manager, "Parts Inventory on JLCPCB"), from the CSV of its website.
///
/// JLCPCB does not document the file. The columns are those that the open-source program jBOM 7.3.2 reads
/// (`services/promote/source_adapters.py`); nobody has compared them with an export of an account yet
///. Columns are found by name, so more of them or another order do no harm.
pub fn jlcpcb_private(text: &str, date: &str) -> Result<Imported, SupplyError> {
    let rows = csv(text);
    let is_header = |row: &Vec<String>| PART.iter().any(|name| row.iter().any(|c| same(c, name)));
    let Some(at) = rows.iter().position(|(_, row)| is_header(row)) else {
        return Err(SupplyError::account_syntax(
            1,
            "no column `JLCPCB Part #`: this is no parts list of a JLCPCB account".to_owned(),
        ));
    };
    let (line, header) = &rows[at];
    let column = |names: &[&str]| header.iter().position(|h| names.iter().any(|n| same(h, n)));
    let (Some(part), Some(mpn)) = (column(PART), column(MPN)) else {
        return Err(SupplyError::account_syntax(
            *line,
            "no column `MFR Part #`".to_owned(),
        ));
    };
    let quantities: Vec<usize> = QUANTITY.iter().filter_map(|n| column(&[n])).collect();
    if quantities.is_empty() {
        let detail = format!("no column with a quantity ({})", QUANTITY.join(", "));
        return Err(SupplyError::account_syntax(*line, detail));
    }
    let (price, maker) = (column(PRICE), column(&["Manufacturer", "Brand"]));
    let (footprint, library) = (column(&["Footprint", "Package"]), column(&["Library Type"]));
    let mut snapshot = Snapshot::new(date);
    snapshot.add_source("jlcpcb-account-csv");
    let mut notes = Vec::new();
    for (line, row) in &rows[at + 1..] {
        let cell = |i: Option<usize>| i.and_then(|i| row.get(i)).map_or("", |c| c.trim());
        let (sku, number) = (cell(Some(part)), cell(Some(mpn)));
        if sku.is_empty() && number.is_empty() {
            continue;
        }
        if sku.is_empty() || number.is_empty() {
            notes.push(format!("line {line} left out: it has no part number"));
            continue;
        }
        let mut stock = 0_u64;
        for i in &quantities {
            let text = cell(Some(*i)).replace(',', "");
            if text.is_empty() {
                continue;
            }
            let count = text
                .parse::<u64>()
                .map_err(|_| SupplyError::account_syntax(*line, format!("`{text}` is not a quantity")))?;
            stock = stock.saturating_add(count);
        }
        let stated = cell(price).trim_start_matches('$');
        let unit_price = if stated.is_empty() {
            notes.push(format!("{number} ({sku}) has no price in the file, taken as 0"));
            Decimal::ZERO
        } else {
            Decimal::parse(stated)
                .map_err(|_| SupplyError::account_syntax(*line, format!("`{stated}` is not a price")))?
        };
        let kind = match cell(library).to_ascii_lowercase() {
            kind if kind.is_empty() => "private".to_owned(),
            kind => kind,
        };
        let offer = Offer {
            sku: sku.to_owned(),
            manufacturer: cell(maker).to_owned(),
            mpn: number.to_owned(),
            stock,
            price_breaks: vec![PriceBreak {
                quantity: 1,
                unit_price,
            }],
            package: cell(footprint).to_owned(),
            attributes: [("jlcpcb.library".to_owned(), kind)].into(),
            ..bare("JLCPCB")
        };
        add(&mut snapshot, offer);
    }
    Ok(Imported { snapshot, notes })
}

const PART: &[&str] = &["JLCPCB Part #", "JLC Part #"];
const MPN: &[&str] = &["MFR Part #", "MFR.Part #"];
const PRICE: &[&str] = &["Unit Price($)"];
const QUANTITY: &[&str] = &[
    "JLCPCB Parts Qty",
    "Global Sourcing Parts Qty",
    "Consigned Parts Qty",
];

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b)
}

fn bare(distributor: &str) -> Offer {
    Offer {
        layer: String::new(),
        distributor: distributor.to_owned(),
        sku: String::new(),
        manufacturer: String::new(),
        mpn: String::new(),
        stock: 0,
        moq: 1,
        currency: "USD".to_owned(),
        price_breaks: Vec::new(),
        lifecycle: Default::default(),
        package: String::new(),
        attributes: Default::default(),
    }
}

/// A part that stands in two rows has the pieces of both.
fn add(snapshot: &mut Snapshot, mut offer: Offer) {
    let mpn = offer.mpn.clone();
    let there = snapshot.offers(&mpn).iter().find(|o| o.sku == offer.sku);
    if let Some(there) = there {
        offer.stock = offer.stock.saturating_add(there.stock);
    }
    snapshot.insert(&mpn, vec![offer]);
}

/// The rows of a CSV file (RFC 4180) with the line each begins in; empty ones are left out.
fn csv(text: &str) -> Vec<(usize, Vec<String>)> {
    let mut rows = Vec::new();
    let (mut row, mut cell) = (Vec::new(), String::new());
    let (mut line, mut begun, mut quoted) = (1, 1, false);
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut finish = |row: &mut Vec<String>, cell: &mut String, begun: usize| {
        row.push(std::mem::take(cell));
        let row = std::mem::take(row);
        if row.iter().any(|c| !c.trim().is_empty()) {
            rows.push((begun, row));
        }
    };
    while let Some(c) = chars.next() {
        if c == '\n' {
            line += 1;
        }
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            ',' if !quoted => row.push(std::mem::take(&mut cell)),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                finish(&mut row, &mut cell, begun);
                begun = line;
            }
            c => cell.push(c),
        }
    }
    finish(&mut row, &mut cell, begun);
    rows
}
