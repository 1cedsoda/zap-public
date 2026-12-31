//! A supply snapshot: for each manufacturer part number, the offers distributors made on one date. It is
//! a project file (`supply/<date>.json`), written only by `zap supply fetch` and read by `zap lock`, so a
//! resolution is reproducible even though the market is not. The JSON is canonical: parts by number,
//! offers by distributor and SKU, price breaks by quantity, prices as decimal strings.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use zap_base::num::Decimal;

use crate::supply::error::SupplyError;

#[cfg(test)]
pub(crate) mod tests;

/// The snapshot format version this build writes and reads.
pub const SNAPSHOT_VERSION: u32 = 1;

/// Where a part is in its life at the manufacturer, as the distributor reports it, from good to bad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lifecycle {
    Active,
    /// Not recommended for new designs.
    Nrnd,
    LastTimeBuy,
    Obsolete,
    #[default]
    Unknown,
}

/// From this quantity on, each piece costs `unit_price`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceBreak {
    pub quantity: u64,
    #[serde(with = "decimal_text")]
    pub unit_price: Decimal,
}

/// One distributor's offer of one manufacturer part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// The distributor (`JLCPCB`).
    pub distributor: String,
    /// The supply layer it is from (`jlcpcb_private/main`), set when the layers of a build are put together; empty
    /// without layers and in a snapshot, whose place says it.
    #[serde(skip)]
    pub layer: String,
    /// The distributor's stock keeping unit (`C60490`).
    pub sku: String,
    /// The manufacturer and part number as the distributor writes them; the manufacturer's spelling
    /// differs between distributors (`YAGEO`, `Yageo`), see [`same_manufacturer`].
    pub manufacturer: String,
    pub mpn: String,
    /// Pieces in stock on the snapshot's date.
    pub stock: u64,
    /// The minimum order quantity.
    pub moq: u64,
    /// ISO 4217 currency of every price of the offer.
    pub currency: String,
    /// By ascending quantity.
    pub price_breaks: Vec<PriceBreak>,
    #[serde(default)]
    pub lifecycle: Lifecycle,
    /// The distributor's package text (`0402`), for people; not checked.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub package: String,
    /// Distributor-specific facts by name (`jlcpcb.library`: `basic`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attributes: BTreeMap<String, String>,
}

impl Offer {
    /// What is ordered when `needed` pieces are wanted: at least the minimum order quantity.
    pub fn order_quantity(&self, needed: u64) -> u64 {
        needed.max(self.moq).max(1)
    }

    /// The unit price at the order quantity for `needed` pieces: the price of the largest break not
    /// above it. `None` without a break that low.
    pub fn unit_price(&self, needed: u64) -> Option<Decimal> {
        let ordered = self.order_quantity(needed);
        self.price_breaks
            .iter()
            .filter(|b| b.quantity <= ordered)
            .max_by_key(|b| b.quantity)
            .map(|b| b.unit_price)
    }

    /// The price of the order for `needed` pieces: unit price times order quantity.
    pub fn extended_price(&self, needed: u64) -> Option<Decimal> {
        let unit = self.unit_price(needed)?;
        unit.checked_mul(Decimal::try_new(i128::from(self.order_quantity(needed)), 0)?)
    }

    /// Whether the distributor had `needed` pieces in stock.
    pub fn in_stock(&self, needed: u64) -> bool {
        self.stock >= needed
    }

    fn canonicalize(&mut self) {
        self.price_breaks.sort_by_key(|b| b.quantity);
        self.price_breaks.dedup_by_key(|b| b.quantity);
    }
}

/// The offers for a set of parts on one date.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u32,
    /// `YYYY-MM-DD`, the day the offers were fetched.
    pub date: String,
    /// The adapters the offers came from, sorted.
    pub sources: Vec<String>,
    /// Offers by the manufacturer part number they were asked for (the part's `mpn`; a family number
    /// with `?` or `*` collects the orderable numbers it stands for).
    pub parts: BTreeMap<String, Vec<Offer>>,
}

impl Snapshot {
    pub fn new(date: &str) -> Snapshot {
        Snapshot {
            version: SNAPSHOT_VERSION,
            date: date.to_owned(),
            sources: Vec::new(),
            parts: BTreeMap::new(),
        }
    }

    /// The project-relative file this snapshot is stored in.
    pub fn file_name(&self) -> String {
        format!("supply/{}.json", self.date)
    }

    /// Adds `offers` for `mpn`, replacing earlier offers of the same distributor and SKU.
    pub fn insert(&mut self, mpn: &str, offers: Vec<Offer>) {
        let entry = self.parts.entry(mpn.to_owned()).or_default();
        for mut offer in offers {
            offer.canonicalize();
            entry.retain(|o| (&o.distributor, &o.sku) != (&offer.distributor, &offer.sku));
            entry.push(offer);
        }
        entry.sort_by(|a, b| (&a.distributor, &a.sku).cmp(&(&b.distributor, &b.sku)));
    }

    /// Records that offers came from `source`.
    pub fn add_source(&mut self, source: &str) {
        if !self.sources.iter().any(|s| s == source) {
            self.sources.push(source.to_owned());
            self.sources.sort();
        }
    }

    /// Every offer recorded for `mpn` (the number as asked for).
    pub fn offers(&self, mpn: &str) -> &[Offer] {
        self.parts.get(mpn).map_or(&[], Vec::as_slice)
    }

    /// The offers of the manufacturer part `manufacturer` `mpn`: listed under `mpn`, with a number the
    /// pattern admits and the same manufacturer. Clones with the same number from another maker are left
    /// out.
    pub fn offers_for(&self, manufacturer: &str, mpn: &str) -> impl Iterator<Item = &Offer> + use<'_> {
        let (manufacturer, wanted) = (manufacturer.to_owned(), mpn.to_owned());
        self.offers(mpn).iter().filter(move |o| {
            mpn_matches(&wanted, &o.mpn) && same_manufacturer(&manufacturer, &o.manufacturer)
        })
    }

    /// The canonical JSON text, ending in a newline.
    pub fn to_json(&self) -> String {
        let mut canonical = self.clone();
        for offers in canonical.parts.values_mut() {
            for offer in offers.iter_mut() {
                offer.canonicalize();
            }
            offers.sort_by(|a, b| (&a.distributor, &a.sku).cmp(&(&b.distributor, &b.sku)));
        }
        canonical.sources.sort();
        canonical.sources.dedup();
        // Plain data of strings, integers and maps with string keys: serialization cannot fail.
        let mut text = serde_json::to_string_pretty(&canonical).unwrap_or_default();
        text.push('\n');
        text
    }

    pub fn from_json(text: &str) -> Result<Snapshot, SupplyError> {
        let snapshot: Snapshot = serde_json::from_str(text).map_err(|e| SupplyError::snapshot_syntax(e))?;
        if snapshot.version != SNAPSHOT_VERSION {
            return Err(SupplyError::snapshot_version(snapshot.version));
        }
        Ok(snapshot)
    }

    /// `fnv1a64:<hex>` of the canonical text: what a lock records to notice a changed snapshot.
    pub fn checksum(&self) -> String {
        format!(
            "fnv1a64:{:016x}",
            zap_base::num::hash::fnv1a64(self.to_json().as_bytes())
        )
    }
}

/// Whether the distributor's number `offered` is the part number `wanted`: equal ignoring ASCII case, or,
/// for a family number, admitted by its pattern (`?` one character, `*` any tail).
pub fn mpn_matches(wanted: &str, offered: &str) -> bool {
    let mut wanted = wanted.chars();
    let mut offered = offered.trim().chars();
    while let Some(w) = wanted.next() {
        let is_met = match w {
            '*' => return wanted.all(|c| c == '*'),
            '?' => offered.next().is_some(),
            c => offered.next().is_some_and(|o| o.eq_ignore_ascii_case(&c)),
        };
        if !is_met {
            return false;
        }
    }
    offered.next().is_none()
}

/// Whether two spellings name the same manufacturer: the first word (up to a space or `(`), letters and
/// digits only, equal ignoring case (`Yageo` and `YAGEO`, `Murata` and `Murata Electronics`, `Uniroyal`
/// and `UNI-ROYAL(Uniroyal Elec)`), or one is the initials of the other (`GCT` and `Global Connector
/// Technology`), or one is what the other has in brackets (`Hirose` and `HRS(Hirose)`).
pub fn same_manufacturer(a: &str, b: &str) -> bool {
    let word = |w: &str| -> String {
        w.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let first = |s: &str| {
        word(
            s.split(|c: char| c.is_whitespace() || c == '(')
                .find(|t| !t.is_empty())
                .unwrap_or(""),
        )
    };
    let initials = |s: &str| -> String {
        s.split_whitespace()
            .filter_map(|w| word(w).chars().next())
            .collect()
    };
    let (fa, fb) = (first(a), first(b));
    if fa.is_empty() || fb.is_empty() {
        return false;
    }
    let single = |s: &str| s.split_whitespace().count() == 1;
    // Of several words in brackets the first may be a place, so they count only as a whole.
    let bracketed = |s: &str, other: &str, first: &str| {
        let inner = s.split_once('(').and_then(|(_, rest)| rest.split_once(')'));
        inner.is_some_and(|(name, _)| {
            let name_word = word(name);
            !name_word.is_empty() && (name_word == word(other) || single(name) && name_word == first)
        })
    };
    fa == fb
        || (single(a) && fa.len() > 1 && fa == initials(b))
        || (single(b) && fb.len() > 1 && fb == initials(a))
        || bracketed(a, b, &fb)
        || bracketed(b, a, &fa)
}

/// Decimals as JSON and TOML strings, so a price prints back exactly as written.
pub(crate) mod decimal_text {
    use serde::{Deserialize, Deserializer, Serializer};
    use zap_base::num::Decimal;

    pub fn serialize<S: Serializer>(value: &Decimal, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Decimal, D::Error> {
        let text = String::deserialize(d)?;
        Decimal::parse(&text).map_err(|_| serde::de::Error::custom(format!("`{text}` is not a decimal")))
    }
}
