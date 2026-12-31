//! One currency for a comparison. The rate's date travels with every converted amount.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
pub use zs_connect::providers::ecb::{Ecb, RateSource, RateTable};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Converted {
    pub amount: f64,
    pub currency: String,
    pub rate: f64,
    /// `None` when nothing was converted.
    pub rate_date: Option<NaiveDate>,
}

/// `None` when the table does not know one of the currencies: an unconverted amount must not be compared.
pub fn convert(amount: f64, from: &str, to: &str, rates: Option<&RateTable>) -> Option<Converted> {
    if from == to && !from.is_empty() {
        return Some(Converted {
            amount,
            currency: to.to_owned(),
            rate: 1.0,
            rate_date: None,
        });
    }
    let table = rates?;
    let rate = table.rate(from, to)?;
    Some(Converted {
        amount: amount * rate,
        currency: to.to_owned(),
        rate,
        rate_date: Some(table.date),
    })
}
