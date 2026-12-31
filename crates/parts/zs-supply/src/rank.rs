//! Offers of one part, best first for a quantity.

use crate::freshness::{Freshness, freshness};
use crate::fx::{Converted, RateTable, convert};
use crate::price::{Quote, quote};
use chrono::Duration;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use zs_connect::Offer;
use zs_model::Time;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ranked {
    pub offer: Offer,
    /// `None` when the offer has no price for this quantity.
    pub quote: Option<Quote>,
    /// The quote's total in the asked currency; `None` when it has no rate.
    pub total: Option<Converted>,
    pub freshness: Freshness,
}

pub struct Ask<'a> {
    pub quantity: u64,
    pub currency: &'a str,
    pub rates: Option<&'a RateTable>,
    pub lifetime: Duration,
    pub now: Time,
}

/// From stock before not, then the lower total. Offers that cannot be compared (no price, no rate) are
/// kept at the end, not dropped: the reader sees that this distributor has the part.
pub fn rank(offers: &[Offer], ask: &Ask) -> Vec<Ranked> {
    let mut out: Vec<Ranked> = offers
        .iter()
        .map(|o| {
            let q = quote(o, ask.quantity);
            Ranked {
                total: q
                    .as_ref()
                    .and_then(|q| convert(q.total, &q.currency, ask.currency, ask.rates)),
                quote: q,
                freshness: freshness(o.fetched_at, ask.lifetime, ask.now),
                offer: o.clone(),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        let group = |r: &Ranked| match (&r.quote, &r.total) {
            (Some(q), Some(_)) if q.in_stock => 0,
            (Some(_), Some(_)) => 1,
            (Some(_), None) => 2,
            (None, _) => 3,
        };
        let total = |r: &Ranked| r.total.as_ref().map_or(f64::INFINITY, |t| t.amount);
        group(a)
            .cmp(&group(b))
            .then(total(a).partial_cmp(&total(b)).unwrap_or(Ordering::Equal))
            .then_with(|| a.offer.connection.cmp(&b.offer.connection))
            .then_with(|| a.offer.sku.cmp(&b.offer.sku))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_connect::PriceBreak;

    fn offer(connection: &str, stock: u64, currency: &str, price: Option<f64>) -> Offer {
        let mut o = Offer::new(connection, "s", "acme", "X1");
        o.stock = stock;
        o.currency = currency.into();
        o.price_breaks = price
            .map(|unit_price| PriceBreak {
                quantity: 1,
                unit_price,
            })
            .into_iter()
            .collect();
        o
    }

    #[test]
    fn stock_first_then_total_in_one_currency() {
        let table = RateTable {
            source: "test".into(),
            date: "2026-01-02".parse().unwrap(),
            per_euro: [("USD".to_owned(), 2.0)].into(),
        };
        let offers = [
            offer("no-price", 100, "EUR", None),
            offer("no-rate", 100, "XXX", Some(0.01)),
            offer("empty", 0, "EUR", Some(0.1)),
            offer("euro", 100, "EUR", Some(1.0)),
            // 1.50 USD is 0.75 EUR.
            offer("dollar", 100, "USD", Some(1.5)),
        ];
        let ask = Ask {
            quantity: 10,
            currency: "EUR",
            rates: Some(&table),
            lifetime: Duration::hours(1),
            now: zs_model::now(),
        };
        let r = rank(&offers, &ask);
        let order: Vec<&str> = r.iter().map(|r| r.offer.connection.as_str()).collect();
        assert_eq!(order, ["dollar", "euro", "empty", "no-rate", "no-price"]);
        let t = r[0].total.as_ref().unwrap();
        assert_eq!((t.amount, t.rate_date), (7.5, Some(table.date)));
        assert_eq!(r[1].total.as_ref().unwrap().rate_date, None);
        // Without a table only the same currency compares.
        let r = rank(&offers, &Ask { rates: None, ..ask });
        assert_eq!(r[0].offer.connection, "euro");
    }
}
