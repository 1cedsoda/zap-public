//! The published prices of a provider as data: `data/quotes/<provider>-<date>.json`, fitted to what the
//! provider quoted for a few boards on that date. Amounts are USD.

use std::sync::OnceLock;

use serde::Deserialize;
use zap_base::num::Decimal;
use zap_base::num::math::{exp, ln};
use zap_base::world::Date;

use super::money::Range;

/// The lists that come with this build.
pub(super) const PUBLISHED: [&str; 2] = [
    include_str!("../../data/quotes/jlcpcb-2026-12-25.json"),
    include_str!("../../data/quotes/pcbway-2026-12-25.json"),
];

/// Why a price list cannot be read.
#[inception::error]
pub enum QuoteError {
    #[code("quote.list")]
    #[description("The price list is not valid JSON of this format.")]
    List {
        #[caused_by]
        source: serde_json::Error,
    },
}

/// What a price may differ from the rule: the cheapest and the dearest quote against it.
pub type Spread = [f64; 2];
/// From, to; without the latter there is no end.
type Quantities = (u64, Option<u64>);
/// Up to so many (without end for the last), for so much.
pub type Tier = (Option<u64>, f64);

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PriceList {
    /// As `std::production::Provider` names it.
    pub provider: String,
    /// The day the prices were read.
    pub read: String,
    pub valid_days: u32,
    pub sources: Sources,
    /// The numbers of boards that can be ordered, ascending.
    pub quantities: Vec<u64>,
    pub fab: Vec<FabRule>,
    /// A panel that the customer draws costs what a board with a long side does, whatever its size.
    #[serde(default)]
    pub panel_as_large: bool,
    pub assembly: Assembly,
    pub shipping: Freight,
}

/// The pages the prices are from.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    pub fab: String,
    pub assembly: String,
    pub shipping: String,
}

fn yes() -> bool {
    true
}

/// One item of the price of bare boards, for the orders it is about.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FabRule {
    pub item: String,
    /// Copper layers; any without it.
    #[serde(default)]
    pub layers: Option<u32>,
    pub quantity: Quantities,
    /// Neither side is longer.
    #[serde(default)]
    pub side_up_to_mm: Option<f64>,
    /// One side is longer.
    #[serde(default)]
    pub side_over_mm: Option<f64>,
    /// Only for this finish: what it costs beside the board.
    #[serde(default)]
    pub finish: Option<String>,
    #[serde(default)]
    pub fixed_usd: f64,
    /// By the area of all boards.
    #[serde(default)]
    pub usd_per_m2: f64,
    /// By the area of one board.
    #[serde(default)]
    pub usd_per_design_cm2: f64,
    #[serde(default)]
    pub minimum_usd: f64,
    #[serde(default)]
    pub grid: Option<Grid>,
    pub spread: Spread,
    /// Compared with quotes that were not used to make it.
    #[serde(default = "yes")]
    pub checked: bool,
}

/// Prices by area of the board (rows) and quantity (columns).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grid {
    pub quantities: Vec<u64>,
    pub areas_cm2: Vec<f64>,
    pub usd: Vec<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Assembly {
    /// A fee for each thing that is done.
    Fees(Box<Fees>),
    /// A price by the numbers of parts.
    Counts(Box<Counts>),
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fees {
    pub spread: Spread,
    pub economic: Economic,
    pub standard: Standard,
    pub smt_joint: Vec<Tier>,
    pub smt_joint_economic: Vec<Tier>,
    pub tht_joint: Vec<Tier>,
    pub tht_labour: f64,
    pub xray: Vec<Tier>,
    pub large_over_cm2: f64,
    pub large: f64,
    pub confirm_placement: f64,
}

/// Small numbers of boards with parts on one side.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Economic {
    pub up_to: u64,
    pub setup: f64,
    pub stencil: f64,
    pub feeder: f64,
    /// For each design on a panel besides the first.
    pub further_design: f64,
    /// The classes of the provider's library that load free.
    pub feeder_free: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Standard {
    /// Per side, like the stencil.
    pub setup: f64,
    pub stencil: f64,
    pub feeder: f64,
    /// For each design on a panel besides the first, per side.
    pub further_design: f64,
    pub minimum_per_board: f64,
    pub packing: f64,
    pub packing_per_cm2: f64,
    pub smallest_mm: f64,
    /// What this kind costs more than the economic one at least, where both can be had.
    pub over_economic: f64,
    pub fixtures: Vec<Tier>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub spread: Spread,
    pub few: Few,
    pub columns: [String; 6],
    /// The quantity, and what the order, a unique part, a part, a fine-pitch part and a through-hole part cost then.
    pub steps: Vec<[f64; 6]>,
}

/// One price for the whole order, up to so many boards.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Few {
    pub up_to: u64,
    pub plain: f64,
    pub fine: f64,
    pub simple_up_to_parts: u64,
    /// What a board with more parts may cost.
    pub larger_up_to: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Freight {
    /// Up to so many kilograms, for so much.
    pub kg_usd: Vec<(f64, f64)>,
    pub spread: Spread,
    pub checked: bool,
}

impl PriceList {
    pub fn from_json(text: &str) -> Result<PriceList, QuoteError> {
        serde_json::from_str(text).map_err(QuoteError::list)
    }

    /// The last day the prices are taken for good.
    pub fn valid_until(&self) -> Option<Date> {
        Date::parse(&self.read).ok()?.after_days(self.valid_days)
    }

    /// The smallest number of boards that can be ordered to have `boards`.
    pub fn orderable(&self, boards: u64) -> Option<u64> {
        self.quantities.iter().copied().find(|q| *q >= boards)
    }

    /// Where a price of `page` is from.
    pub fn read_from(&self, page: &str) -> String {
        format!("{page}, read {}", self.read)
    }
}

/// The lists of this build, by provider.
pub fn published() -> &'static [PriceList] {
    static LISTS: OnceLock<Vec<PriceList>> = OnceLock::new();
    // A test reads each of them: none is left out here.
    LISTS.get_or_init(|| {
        let lists = PUBLISHED.iter().map(|text| PriceList::from_json(text));
        lists.filter_map(Result::ok).collect()
    })
}

/// The board an order is about.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    pub quantity: u64,
    pub layers: u32,
    pub finish: &'a str,
    pub width_mm: f64,
    pub height_mm: f64,
    /// It is priced as a board with a long side.
    pub as_large: bool,
}

impl Order<'_> {
    pub fn board_cm2(&self) -> f64 {
        self.width_mm * self.height_mm / 100.0
    }

    pub fn m2(&self) -> f64 {
        self.width_mm * self.height_mm * self.quantity as f64 / 1e6
    }
}

impl FabRule {
    /// Whether it is about `order`, whatever the finish.
    pub fn covers(&self, order: &Order<'_>) -> bool {
        let (from, to) = self.quantity;
        let long = order.width_mm.max(order.height_mm);
        self.layers.is_none_or(|l| l == order.layers)
            && order.quantity >= from
            && to.is_none_or(|to| order.quantity <= to)
            && self.side_up_to_mm.is_none_or(|mm| long <= mm && !order.as_large)
            && self.side_over_mm.is_none_or(|mm| long > mm || order.as_large)
    }

    /// The price without the spread; `None` where the table does not reach.
    pub fn price(&self, order: &Order<'_>) -> Option<f64> {
        if let Some(grid) = &self.grid {
            return grid.at(order.board_cm2(), order.quantity);
        }
        let usd = self.fixed_usd + self.usd_per_m2 * order.m2() + self.usd_per_design_cm2 * order.board_cm2();
        Some(usd.max(self.minimum_usd))
    }

    /// Whether every board of an order costs it, not the order.
    pub fn is_per_board(&self) -> bool {
        self.item.starts_with("boards") || self.usd_per_m2 > 0.0 || self.grid.is_some()
    }

    pub fn ranged(&self, order: &Order<'_>) -> Option<Range> {
        self.price(order).map(|usd| spread(usd, self.spread))
    }

    /// The rule in words.
    pub fn text(&self, order: &Order<'_>) -> String {
        let mut terms = Vec::new();
        if self.fixed_usd > 0.0 {
            terms.push(format!("{}", self.fixed_usd));
        }
        if self.usd_per_m2 > 0.0 {
            terms.push(format!("{} per m² × {} m²", self.usd_per_m2, short(order.m2())));
        }
        if self.usd_per_design_cm2 > 0.0 {
            terms.push(format!(
                "{} per cm² × {} cm² of one board",
                self.usd_per_design_cm2,
                short(order.board_cm2())
            ));
        }
        if self.grid.is_some() {
            terms.push(format!(
                "from a table by size and quantity, {} cm²",
                short(order.board_cm2())
            ));
        }
        let least = match self.minimum_usd > 0.0 {
            true => format!(", at least {}", self.minimum_usd),
            false => String::new(),
        };
        format!("{}{least}", terms.join(" + "))
    }
}

/// Three decimals at most.
pub fn short(value: f64) -> String {
    let milli = zap_base::num::round::round_f64_to_i64(value * 1000.0).unwrap_or(i64::MAX);
    let exact = Decimal::try_new(i128::from(milli), 0).and_then(|n| n.checked_shift(-3));
    exact.map_or_else(|| value.to_string(), |n| n.to_string())
}

pub fn spread(usd: f64, [low, high]: Spread) -> Range {
    Range::usd(usd * low, usd * high)
}

/// Between two points that are both on a power law.
fn between(x: f64, (x0, y0): (f64, f64), (x1, y1): (f64, f64)) -> f64 {
    if x1 <= x0 || y0 <= 0.0 || y1 <= 0.0 {
        return y0;
    }
    let t = ln(x / x0) / ln(x1 / x0);
    exp((1.0 - t) * ln(y0) + t * ln(y1))
}

impl Grid {
    /// Between the sizes and quantities of the table; a smaller board costs what the smallest one does, a larger one
    /// than the table has no price.
    fn at(&self, cm2: f64, quantity: u64) -> Option<f64> {
        let quantity = quantity.max(*self.quantities.first()?);
        let of_row = |row: usize| -> Option<f64> {
            let prices = self.usd.get(row)?;
            let right = self.quantities.iter().position(|q| *q >= quantity)?;
            let left = if self.quantities[right] == quantity {
                right
            } else {
                right - 1
            };
            let point = |i: usize| Some((*self.quantities.get(i)? as f64, *prices.get(i)?));
            Some(between(quantity as f64, point(left)?, point(right)?))
        };
        let below = self.areas_cm2.iter().rposition(|a| *a <= cm2);
        let above = self.areas_cm2.iter().position(|a| *a >= cm2)?;
        let Some(below) = below else { return of_row(above) };
        let corner = |row: usize| Some((*self.areas_cm2.get(row)?, of_row(row)?));
        Some(between(cm2, corner(below)?, corner(above)?))
    }
}

/// What `pieces` cost at tiers. Whether all pieces have the price of the tier they reach, or each those of its own, the
/// page does not say: the range has both.
pub fn tiered(tiers: &[Tier], pieces: u64) -> Range {
    let mut steps = 0.0;
    let mut from = 0;
    for (up_to, usd) in tiers {
        let end = up_to.unwrap_or(u64::MAX).min(pieces);
        steps += end.saturating_sub(from) as f64 * usd;
        if end == pieces {
            return Range::usd(steps, pieces as f64 * usd);
        }
        from = end;
    }
    Range::point(steps)
}

/// What one order of `pieces` costs.
pub fn step(tiers: &[Tier], pieces: u64) -> f64 {
    let reached = tiers.iter().find(|(up_to, _)| up_to.is_none_or(|n| pieces <= n));
    reached.or(tiers.last()).map_or(0.0, |(_, usd)| *usd)
}

impl Freight {
    pub fn price(&self, kg: f64) -> Option<Range> {
        let (_, usd) = self.kg_usd.iter().find(|(up_to, _)| *up_to >= kg)?;
        Some(spread(*usd, self.spread))
    }
}
