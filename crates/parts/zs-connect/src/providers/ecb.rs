//! Euro reference rates of the European Central Bank. Published on working days around 16:00 CET and for
//! information only, so a converted price is an estimate and is shown with the date of its rate.

use super::distributor::failure;
use crate::Result;
use crate::http::{Https, Request, Transport};
use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ID: &str = "ecb";
pub const URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";

/// Units of each currency for one euro, on one day.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RateTable {
    pub source: String,
    pub date: NaiveDate,
    pub per_euro: BTreeMap<String, f64>,
}

impl RateTable {
    /// How many units of `to` one unit of `from` buys.
    pub fn rate(&self, from: &str, to: &str) -> Option<f64> {
        if from == to && !from.is_empty() {
            return Some(1.0);
        }
        let of = |c: &str| match c {
            "EUR" => Some(1.0),
            _ => self.per_euro.get(c).copied(),
        };
        Some(of(to)? / of(from)?)
    }
}

/// Where rates come from; another bank or a contract rate is another implementation.
pub trait RateSource {
    fn rates(&mut self) -> Result<RateTable>;
}

pub struct Ecb<T: Transport = Https> {
    pub transport: T,
}

pub fn parse(xml: &str) -> Result<RateTable> {
    let day = Regex::new(r#"time=['"](\d{4}-\d{2}-\d{2})['"]"#).expect("regex");
    let rate = Regex::new(r#"currency=['"]([A-Z]{3})['"]\s+rate=['"]([0-9.]+)['"]"#).expect("regex");
    let date = day
        .captures(xml)
        .and_then(|c| c[1].parse().ok())
        .ok_or_else(|| failure(ID, "the rate file has no date"))?;
    let per_euro: BTreeMap<String, f64> = rate
        .captures_iter(xml)
        .filter_map(|c| Some((c[1].to_owned(), c[2].parse::<f64>().ok().filter(|r| *r > 0.0)?)))
        .collect();
    if per_euro.is_empty() {
        return Err(failure(ID, "the rate file has no rates"));
    }
    Ok(RateTable {
        source: "European Central Bank".into(),
        date,
        per_euro,
    })
}

impl<T: Transport> RateSource for Ecb<T> {
    fn rates(&mut self) -> Result<RateTable> {
        let answer = self
            .transport
            .send(&Request::get(URL))
            .map_err(|e| failure(ID, e))?;
        if answer.status != 200 {
            return Err(failure(ID, format!("status {}", answer.status)));
        }
        parse(&answer.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::Recorded;

    const XML: &str = "<Cube><Cube time='2026-01-02'><Cube currency='USD' rate='1.25'/>\
                       <Cube currency='GBP' rate='0.5'/></Cube></Cube>";

    #[test]
    fn rates_carry_their_date_and_cross_through_the_euro() {
        let mut t = Recorded::default();
        t.answers.insert(URL.into(), XML.into());
        let r = Ecb { transport: t }.rates().unwrap();
        assert_eq!(r.date.to_string(), "2026-01-02");
        assert_eq!(r.rate("GBP", "USD"), Some(2.5));
        assert_eq!(r.rate("USD", "EUR"), Some(0.8));
        assert_eq!(r.rate("USD", "XXX"), None);
        assert_eq!(r.rate("", ""), None);
        assert!(parse("<html/>").is_err());
    }
}
