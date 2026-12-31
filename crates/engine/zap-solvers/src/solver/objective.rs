//! What makes one acceptable result better than another (docs 20, "One objective type"): money, and wishes that are
//! met to some degree.

use std::collections::BTreeMap;

use zap_base::num::Decimal;

/// A wish that is met in full.
pub const FULL: u32 = 1000;

/// What a solver aims for besides the hard facts. Least change is no term of it: a solver keeps what still fits
/// ([`super::Solver::solve`]), and the [`Gap`] tells what that costs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Objective {
    /// The soft facts in scope by name, with their weights.
    pub wishes: BTreeMap<String, u32>,
    /// What one full point of a wish of weight 1 is worth in money, where a solver weighs both.
    pub rate: Option<Decimal>,
}

/// How a result does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measure {
    /// Prices, fees and setup together, in the currency of the context.
    pub cost: Option<Decimal>,
    /// How far each wish is met, from 0 to [`FULL`]. One that is missing is not met at all.
    pub scores: BTreeMap<String, u32>,
}

/// What a result comes to: less is better.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub cost: Option<Decimal>,
    /// The sum of weight times what is missing of each wish, in thousandths of a point.
    pub missed: u64,
    /// Both as money, where the objective has a rate.
    pub total: Option<Decimal>,
}

/// A pinned result against one solved from nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub pinned: Value,
    pub fresh: Value,
}

impl Objective {
    pub fn value(&self, measure: &Measure) -> Value {
        let missed = self.wishes.iter().fold(0u64, |sum, (name, weight)| {
            let score = measure.scores.get(name).copied().unwrap_or(0).min(FULL);
            sum.saturating_add(u64::from(*weight).saturating_mul(u64::from(FULL - score)))
        });
        let points = Decimal::parse(&missed.to_string())
            .ok()
            .and_then(|d| d.checked_shift(-3));
        let total = self.rate.zip(points).and_then(|(rate, points)| {
            let wishes = rate.checked_mul(points)?;
            match measure.cost {
                Some(cost) => cost.checked_add(wishes),
                None => Some(wishes),
            }
        });
        Value {
            cost: measure.cost,
            missed,
            total,
        }
    }
}
