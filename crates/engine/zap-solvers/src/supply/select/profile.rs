//! What a unit of each criterion of a selection is worth, and lists of parts on hand.

use std::collections::BTreeMap;

use crate::supply::error::SupplyError;
use crate::supply::snapshot::same_manufacturer;

#[cfg(test)]
mod tests;

/// The name of the profile of a design without a context.
pub const DEFAULT_PROFILE: &str = "default";

/// The weights of the objective. Every term is in currency units for the whole build, so the weights say
/// what a unit of each criterion is worth in money.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub name: String,
    /// Weight of the purchase price.
    pub price: f64,
    /// The cost of a part whose stock just covers the build; it falls linearly to zero at `stock_target`
    /// times the need.
    pub stock: f64,
    pub stock_target: f64,
    /// What one full point of preference score is worth, per instance and board.
    pub prefer: f64,
    /// The cost of each distinct part on the build (a reel, a feeder, a line of the BOM).
    pub distinct_part: f64,
    /// The cost of a part that cannot be bought for the build (not in stock, or no offer at all).
    pub unavailable: f64,
    /// Preferred manufacturers and distributors; empty: no preference.
    pub manufacturers: Vec<String>,
    pub distributors: Vec<String>,
    /// The cost of a distinct part not from a preferred manufacturer, and of one bought from another
    /// distributor.
    pub non_preferred: f64,
    /// Fees per distinct part whose offer has the attribute `key=value` (JLCPCB's loading fee for
    /// extended parts in economic assembly: `"jlcpcb.library=extended" = 3.07`; `basic` and `preferred`
    /// load free).
    pub fees: BTreeMap<String, f64>,
    /// How many verified drop-in alternates to keep per instance.
    pub alternates: usize,
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            name: DEFAULT_PROFILE.to_owned(),
            price: 1.0,
            stock: 0.05,
            stock_target: 5.0,
            prefer: 0.01,
            distinct_part: 0.25,
            unavailable: 1000.0,
            manufacturers: Vec::new(),
            distributors: Vec::new(),
            non_preferred: 0.2,
            fees: BTreeMap::new(),
            alternates: 3,
        }
    }
}

impl Profile {
    /// Whether `manufacturer` is preferred (always, without a list).
    pub fn preferred_manufacturer(&self, manufacturer: &str) -> bool {
        self.manufacturers.is_empty()
            || self
                .manufacturers
                .iter()
                .any(|m| same_manufacturer(m, manufacturer))
    }

    /// Whether `distributor` is preferred (always, without a list).
    pub fn preferred_distributor(&self, distributor: &str) -> bool {
        self.distributors.is_empty()
            || self
                .distributors
                .iter()
                .any(|d| d.eq_ignore_ascii_case(distributor))
    }
}

/// Parts on hand: pieces by manufacturer part number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    pub items: Vec<InventoryItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InventoryItem {
    pub mpn: String,
    /// Empty: any manufacturer of that number.
    pub manufacturer: String,
    pub quantity: u64,
}

impl Inventory {
    /// Reads `mpn,quantity[,manufacturer]` lines after a header line; blank lines and lines starting with
    /// `#` are skipped. Fields are not quoted.
    pub fn from_csv(text: &str) -> Result<Inventory, SupplyError> {
        let mut items = Vec::new();
        let mut lines = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty() && !l.trim_start().starts_with('#'));
        let Some((_, header)) = lines.next() else {
            return Ok(Inventory::default());
        };
        let header: Vec<String> = header.split(',').map(|h| h.trim().to_ascii_lowercase()).collect();
        let column = |name: &str| header.iter().position(|h| h == name);
        let (Some(mpn_at), Some(qty_at)) = (column("mpn"), column("quantity")) else {
            return Err(SupplyError::inventory_syntax(
                1,
                "the header needs `mpn` and `quantity`".to_owned(),
            ));
        };
        let maker_at = column("manufacturer");
        for (n, line) in lines {
            let cells: Vec<&str> = line.split(',').map(str::trim).collect();
            let cell = |i: usize| cells.get(i).copied().unwrap_or("");
            let mpn = cell(mpn_at);
            if mpn.is_empty() {
                return Err(SupplyError::inventory_syntax(n + 1, "no part number".to_owned()));
            }
            let quantity = cell(qty_at).parse::<u64>().map_err(|_| {
                SupplyError::inventory_syntax(n + 1, format!("`{}` is not a quantity", cell(qty_at)))
            })?;
            items.push(InventoryItem {
                mpn: mpn.to_owned(),
                manufacturer: maker_at.map(|i| cell(i).to_owned()).unwrap_or_default(),
                quantity,
            });
        }
        Ok(Inventory { items })
    }
}
