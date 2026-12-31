//! What the boards of a context cost, as [`crate::Query::Quote`] answers it.

use serde::{Deserialize, Serialize};

/// Between two amounts in millionths of a US dollar, both included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PriceRange {
    pub min_micro_usd: i64,
    pub max_micro_usd: i64,
}

/// Whether the quote is one for the design as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum QuoteState {
    /// Pinned for this design.
    Current,
    /// Pinned for another board, other parts or prices.
    Stale,
    /// Nobody has asked yet: what a quote would say.
    #[default]
    Provisional,
}

/// The quotes of the context in force.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QuoteReport {
    pub context: String,
    /// The module that is quoted.
    pub subject: String,
    pub state: QuoteState,
    /// Some price is older than its list or offer is good for.
    pub expired: bool,
    /// One for each number of boards, ascending; none for a context without stages.
    pub quotes: Vec<QuoteInfo>,
    /// What is pinned for the other contexts, to compare with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<ContextQuote>,
}

/// The quote for one number of boards.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QuoteInfo {
    pub boards: u64,
    /// Of the lines that have a price.
    pub total: PriceRange,
    pub per_board: PriceRange,
    /// On a panel, how many boards it has: `boards` and `per_board` count panels then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_panel: Option<u64>,
    /// How many lines have none.
    pub unpriced: u32,
    pub stages: Vec<StagePrice>,
    pub lines: Vec<QuoteLineInfo>,
    pub assumptions: Vec<String>,
    /// `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until: Option<String>,
}

/// The part of a stage in the total.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct StagePrice {
    /// `smt`, `smt-2`.
    pub stage: String,
    pub by: String,
    pub price: PriceRange,
}

/// One thing that is paid for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct QuoteLineInfo {
    pub stage: String,
    pub by: String,
    pub item: String,
    pub used: u64,
    /// With minimum quantities and multiples: what is more than `used` is left over.
    pub ordered: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<PriceRange>,
    /// Why there is no price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
    pub source: String,
    pub rule: String,
    /// Why the rule is not verified.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unverified: Option<String>,
    /// What about the design makes it expensive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advice: Option<String>,
}

/// The totals of another context.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ContextQuote {
    pub context: String,
    pub totals: Vec<BoardsTotal>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BoardsTotal {
    pub boards: u64,
    pub total: PriceRange,
    pub unpriced: u32,
}
