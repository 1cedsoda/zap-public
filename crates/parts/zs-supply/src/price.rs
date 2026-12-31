//! What an order really costs: minimum, multiple, and a higher break that is cheaper in total.

use serde::{Deserialize, Serialize};
use zs_connect::Offer;

/// Why the order quantity differs from the wanted one. Several can apply; the last one decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Raised {
    No,
    ToMinimum,
    ToMultiple,
    /// Buying up to this break costs less in total than the smaller quantity.
    ToCheaperBreak,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    pub wanted: u64,
    /// What has to be ordered, at least `wanted`.
    pub quantity: u64,
    pub unit_price: f64,
    pub total: f64,
    pub currency: String,
    pub raised: Raised,
    pub in_stock: bool,
}

/// The cheapest valid order of at least `wanted` pieces. `None` when the offer has no price or cannot
/// sell that many. A larger quantity is not chosen when only the smaller one is in stock.
pub fn quote(offer: &Offer, wanted: u64) -> Option<Quote> {
    if wanted == 0 {
        return None;
    }
    let multiple = offer.order_multiple.unwrap_or(1).max(1);
    let up = |q: u64| q.div_ceil(multiple).checked_mul(multiple);
    let breaks: Vec<(u64, f64)> = offer
        .price_breaks
        .iter()
        // A price of zero is how some sources write "ask us".
        .filter(|b| b.unit_price.is_finite() && b.unit_price > 0.0)
        .map(|b| (b.quantity, b.unit_price))
        .collect();
    let lowest = breaks.iter().map(|b| b.0).min()?;
    let minimum = wanted.max(offer.moq).max(lowest);
    let base = up(minimum)?;
    let sellable = |q: &u64| offer.max_quantity.is_none_or(|m| *q <= m);
    let at = |quantity: u64, raised: Raised| -> Option<Quote> {
        let unit_price = breaks.iter().filter(|b| b.0 <= quantity).max_by_key(|b| b.0)?.1;
        Some(Quote {
            wanted,
            quantity,
            unit_price,
            total: unit_price * quantity as f64,
            currency: offer.currency.clone(),
            raised,
            in_stock: offer.stock >= quantity,
        })
    };
    let reason = if base > minimum {
        Raised::ToMultiple
    } else if base > wanted {
        Raised::ToMinimum
    } else {
        Raised::No
    };
    let mut best = Some(base).filter(sellable).and_then(|q| at(q, reason))?;
    let mut higher: Vec<u64> = breaks
        .iter()
        .filter_map(|b| up(b.0))
        .filter(|q| *q > base)
        .filter(sellable)
        .collect();
    higher.sort_unstable();
    for q in higher {
        let Some(c) = at(q, Raised::ToCheaperBreak) else {
            continue;
        };
        if c.total < best.total && (c.in_stock || !best.in_stock) {
            best = c;
        }
    }
    Some(best)
}

/// The most of `wanted` that can ship from stock now: rounded down to the multiple, zero below the
/// minimum. For filling one demand from several sellers.
pub fn available(offer: &Offer, wanted: u64) -> u64 {
    let multiple = offer.order_multiple.unwrap_or(1).max(1);
    let have = offer
        .stock
        .min(offer.max_quantity.unwrap_or(u64::MAX))
        .min(wanted);
    let q = have / multiple * multiple;
    if q >= offer.moq { q } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zs_connect::PriceBreak;

    fn offer(moq: u64, multiple: Option<u64>, stock: u64, breaks: &[(u64, f64)]) -> Offer {
        let mut o = Offer::new("d", "s", "acme", "X1");
        o.moq = moq;
        o.order_multiple = multiple;
        o.stock = stock;
        o.currency = "USD".into();
        o.price_breaks = breaks
            .iter()
            .map(|(quantity, unit_price)| PriceBreak {
                quantity: *quantity,
                unit_price: *unit_price,
            })
            .collect();
        o
    }

    #[test]
    fn minimum_and_multiple_raise_the_order() {
        let o = offer(10, Some(4), 1000, &[(1, 1.0)]);
        let q = quote(&o, 3).unwrap();
        assert_eq!((q.quantity, q.raised), (12, Raised::ToMultiple));
        let q = quote(&offer(10, None, 1000, &[(1, 1.0)]), 3).unwrap();
        assert_eq!((q.quantity, q.raised), (10, Raised::ToMinimum));
        assert_eq!(q.total, 10.0);
        // The first break is a minimum of its own when the source states a lower one.
        assert_eq!(quote(&offer(1, None, 1000, &[(5, 1.0)]), 2).unwrap().quantity, 5);
    }

    #[test]
    fn a_cheaper_higher_break_wins_only_if_it_is_in_stock() {
        let breaks = [(1, 1.0), (100, 0.5)];
        let q = quote(&offer(1, None, 1000, &breaks), 60).unwrap();
        assert_eq!((q.quantity, q.raised), (100, Raised::ToCheaperBreak));
        assert_eq!(q.total, 50.0);
        // 50 pieces cost the same as 100: the smaller order wins.
        assert_eq!(quote(&offer(1, None, 1000, &breaks), 50).unwrap().quantity, 50);
        let q = quote(&offer(1, None, 70, &breaks), 60).unwrap();
        assert_eq!((q.quantity, q.in_stock), (60, true));
    }

    #[test]
    fn no_price_or_too_many_is_no_quote() {
        assert_eq!(quote(&offer(1, None, 5, &[]), 1), None);
        assert_eq!(quote(&offer(1, None, 5, &[(1, 0.0)]), 1), None);
        assert_eq!(quote(&offer(1, None, 5, &[(1, 1.0)]), 0), None);
        let mut o = offer(1, None, 500, &[(1, 1.0), (100, 0.1)]);
        o.max_quantity = Some(50);
        assert_eq!(quote(&o, 40).unwrap().quantity, 40);
        assert_eq!(quote(&o, 60), None);
        // Quantities near the limit do not wrap around.
        assert_eq!(quote(&offer(1, Some(1000), 5, &[(1, 1.0)]), u64::MAX), None);
    }

    #[test]
    fn available_respects_minimum_and_multiple() {
        assert_eq!(available(&offer(1, Some(10), 57, &[]), 100), 50);
        assert_eq!(available(&offer(100, None, 57, &[]), 100), 0);
        assert_eq!(available(&offer(1, None, 57, &[]), 20), 20);
    }
}
