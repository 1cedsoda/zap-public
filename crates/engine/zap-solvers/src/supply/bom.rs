//! The BOM's supply columns: manufacturer part, distributor SKU, unit and extended price for a build of
//! N boards, from the lock (which part, which offer) and the snapshot (price breaks, MOQ, stock). The BOM
//! writer groups instances its own way ([`supply_of`] fills in one of its lines); [`priced`] groups the
//! lock by part and offer for a purchase view.

use std::collections::BTreeMap;

use zap_base::num::Decimal;

use crate::supply::layers::{OfferId, Supply};
use crate::supply::lock::Lock;

#[cfg(test)]
mod tests;

/// One part bought from one offer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PricedLine {
    pub manufacturer: String,
    pub mpn: String,
    /// Empty when the part has no offer.
    pub distributor: String,
    pub sku: String,
    pub currency: String,
    /// Instance paths, in path order.
    pub references: Vec<String>,
    /// Pieces for the whole build: references times boards.
    pub needed: u64,
    /// Pieces taken from shelves.
    pub on_hand: u64,
    /// Pieces ordered: at least the offer's minimum order quantity.
    pub ordered: u64,
    pub unit_price: Option<Decimal>,
    /// `unit_price` times `ordered`.
    pub extended_price: Option<Decimal>,
    /// Whether the snapshot had `needed` in stock; `None` without the offer in the snapshot.
    pub in_stock: Option<bool>,
}

/// The pieces every instance has from shelves when `boards` boards are built. What the lock gave it comes first; what is
/// left on its shelves, for more boards than the lock was made for, goes to the instances in path order.
fn shelved<'l>(lock: &'l Lock, supply: &Supply, boards: u64) -> BTreeMap<&'l str, u64> {
    let mut left: BTreeMap<(&str, String, String), u64> = BTreeMap::new();
    let mut out: BTreeMap<&str, u64> = BTreeMap::new();
    for is_locked in [true, false] {
        for (path, part) in &lock.parts {
            let had = out.entry(path).or_default();
            for (layer, &pieces) in &part.shelves {
                let key = (
                    layer.as_str(),
                    part.manufacturer.to_ascii_lowercase(),
                    part.mpn.to_ascii_uppercase(),
                );
                let there = left
                    .entry(key)
                    .or_insert_with(|| supply.on_hand(layer, &part.manufacturer, &part.mpn));
                let open = boards.saturating_sub(*had);
                let take = if is_locked { pieces.min(open) } else { open }.min(*there);
                *there -= take;
                *had += take;
            }
        }
    }
    out
}

fn price_line(
    lock: &Lock,
    supply: &Supply,
    shelved: &BTreeMap<&str, u64>,
    references: Vec<String>,
    boards: u64,
) -> Option<PricedLine> {
    let first = lock.parts.get(references.first()?)?;
    if first.mpn.is_empty() {
        return None;
    }
    let needed = (references.len() as u64).saturating_mul(boards);
    let own = references.iter().filter_map(|r| shelved.get(r.as_str()));
    let on_hand = own.fold(0, |all: u64, n| all.saturating_add(*n));
    let buy = needed - on_hand;
    // Bought together with the parts of other contexts, a line pays for its own pieces at the price of all.
    let pooled = references.iter().filter_map(|r| lock.pooled.get(r)).max();
    let pooled = pooled.map_or(buy, |all| buy.max(*all));
    let mut line = PricedLine {
        manufacturer: first.manufacturer.clone(),
        mpn: first.mpn.clone(),
        distributor: String::new(),
        sku: String::new(),
        currency: String::new(),
        references,
        needed,
        on_hand,
        ordered: buy,
        unit_price: None,
        extended_price: None,
        in_stock: None,
    };
    let Some(locked) = &first.offer else {
        return Some(line);
    };
    line.distributor = locked.distributor.clone();
    line.sku = locked.sku.clone();
    line.currency = locked.currency.clone();
    if buy == 0 {
        return Some(line);
    }
    let times = |unit: Decimal| Decimal::try_new(i128::from(buy), 0).and_then(|n| unit.checked_mul(n));
    match supply.find(&OfferId::from(locked)) {
        Some(offer) => {
            line.unit_price = offer.unit_price(pooled);
            line.in_stock = Some(offer.in_stock(pooled));
            if pooled > buy {
                line.extended_price = line.unit_price.and_then(times);
            } else {
                line.ordered = offer.order_quantity(buy);
                line.extended_price = offer.extended_price(buy);
            }
        }
        None => {
            line.unit_price = Some(locked.unit_price);
            line.extended_price = times(locked.unit_price);
        }
    }
    Some(line)
}

/// The supply columns for a BOM line of the instances `references` (paths as in the lock), built `boards`
/// times. `None` if they are not all locked to the same part and offer, or to no part.
pub fn supply_of(lock: &Lock, supply: &Supply, references: &[String], boards: u64) -> Option<PricedLine> {
    let key = |r: &String| {
        lock.parts.get(r).map(|p| {
            (
                p.manufacturer.clone(),
                p.mpn.clone(),
                p.offer.as_ref().map(|o| (o.layer.clone(), o.sku.clone())),
            )
        })
    };
    let first = key(references.first()?)?;
    if references.iter().any(|r| key(r).as_ref() != Some(&first)) {
        return None;
    }
    price_line(
        lock,
        supply,
        &shelved(lock, supply, boards),
        references.to_vec(),
        boards,
    )
}

/// The locked parts grouped by part and offer, for `boards` boards; parts without a number are left out.
pub fn priced(lock: &Lock, supply: &Supply, boards: u64) -> Vec<PricedLine> {
    let lines = priced_apart(lock, supply, boards, &|_| None);
    lines.into_iter().map(|(_, line)| line).collect()
}

/// [`priced`], where the instances of different groups are bought apart: `group` says which one an instance belongs to.
/// They share the shelves.
pub fn priced_apart(
    lock: &Lock,
    supply: &Supply,
    boards: u64,
    group: &dyn Fn(&str) -> Option<usize>,
) -> Vec<(Option<usize>, PricedLine)> {
    let mut groups: BTreeMap<_, Vec<String>> = BTreeMap::new();
    for (path, part) in &lock.parts {
        if part.mpn.is_empty() {
            continue;
        }
        let offer = part.offer.as_ref().map(|o| (&o.distributor, &o.sku, &o.layer));
        groups
            .entry((group(path), &part.manufacturer, &part.mpn, offer))
            .or_default()
            .push(path.clone());
    }
    let shelved = shelved(lock, supply, boards);
    groups
        .into_iter()
        .filter_map(|((group, ..), references)| {
            Some((group, price_line(lock, supply, &shelved, references, boards)?))
        })
        .collect()
}
/// The sum of the extended prices per currency.
pub fn totals(lines: &[PricedLine]) -> BTreeMap<String, Decimal> {
    let mut out: BTreeMap<String, Decimal> = BTreeMap::new();
    for line in lines {
        if let Some(price) = line.extended_price {
            let total = out.entry(line.currency.clone()).or_insert(Decimal::ZERO);
            if let Some(sum) = total.checked_add(price) {
                *total = sum;
            }
        }
    }
    out
}

pub const PRICED_CSV_HEADER: &str =
    "Manufacturer,MPN,Distributor,SKU,References,Needed,Ordered,Currency,Unit price,Extended price,In stock";

/// The priced lines as CSV; references separated by spaces.
pub fn priced_csv(lines: &[PricedLine]) -> String {
    let mut out = String::from(PRICED_CSV_HEADER);
    out.push('\n');
    for line in lines {
        let cells = [
            line.manufacturer.clone(),
            line.mpn.clone(),
            line.distributor.clone(),
            line.sku.clone(),
            line.references.join(" "),
            line.needed.to_string(),
            line.ordered.to_string(),
            line.currency.clone(),
            line.unit_price.map(|p| p.to_string()).unwrap_or_default(),
            line.extended_price.map(|p| p.to_string()).unwrap_or_default(),
            match line.in_stock {
                Some(true) => "yes".to_owned(),
                Some(false) => "no".to_owned(),
                None => String::new(),
            },
        ];
        let cells: Vec<String> = cells.iter().map(|c| csv_cell(c)).collect();
        out.push_str(&cells.join(","));
        out.push('\n');
    }
    out
}

fn csv_cell(text: &str) -> String {
    if text.contains([',', '"', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}
