//! Amounts of a quote: US dollars to the millionth, always from the least to the most.

use std::fmt;
use std::iter::Sum;
use std::ops::Add;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zap_base::num::round::round_f64_to_i64;

/// Millionths of a dollar.
const UNIT: i64 = 1_000_000;

/// An amount in USD, exact to the millionth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Money(pub i64);

impl Money {
    pub const ZERO: Money = Money(0);

    /// `usd` to the nearest millionth; what no amount can hold becomes the largest one.
    pub fn usd(usd: f64) -> Money {
        Money(round_f64_to_i64(usd * UNIT as f64).unwrap_or(i64::MAX))
    }

    pub fn to_f64(self) -> f64 {
        self.0 as f64 / UNIT as f64
    }

    /// With two decimals, as a price is written.
    pub fn cents(self) -> String {
        let cents = (i128::from(self.0) + i128::from(UNIT) / 200).div_euclid(i128::from(UNIT) / 100);
        format!("{}.{:02}", cents / 100, cents % 100)
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let all = self.0.unsigned_abs();
        let unit = UNIT.unsigned_abs();
        let digits = format!("{:06}", all % unit);
        let kept = digits.trim_end_matches('0').len().max(2);
        write!(f, "{sign}{}.{}", all / unit, &digits[..kept])
    }
}

/// Between two amounts, both included. `min` is never above `max`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Range {
    min: Money,
    max: Money,
}

impl Range {
    pub const ZERO: Range = Range {
        min: Money::ZERO,
        max: Money::ZERO,
    };

    pub fn new(a: Money, b: Money) -> Range {
        Range {
            min: a.min(b),
            max: a.max(b),
        }
    }

    pub fn usd(a: f64, b: f64) -> Range {
        Range::new(Money::usd(a), Money::usd(b))
    }

    pub fn point(usd: f64) -> Range {
        Range::usd(usd, usd)
    }

    pub fn min(self) -> Money {
        self.min
    }

    pub fn max(self) -> Money {
        self.max
    }

    pub fn contains(self, usd: f64) -> bool {
        (self.min..=self.max).contains(&Money::usd(usd))
    }

    pub fn is_zero(self) -> bool {
        self == Range::ZERO
    }

    /// The smallest range with both in it.
    pub fn hull(self, other: Range) -> Range {
        Range::new(self.min.min(other.min), self.max.max(other.max))
    }

    /// The larger of the two at either end: `max(a, b)` over the ranges.
    pub fn at_least(self, other: Range) -> Range {
        Range::new(self.min.max(other.min), self.max.max(other.max))
    }

    pub fn times(self, by: f64) -> Range {
        Range::usd(self.min.to_f64() * by, self.max.to_f64() * by)
    }

    /// For one of `pieces`.
    pub fn each(self, pieces: u64) -> Range {
        self.times(1.0 / pieces.max(1) as f64)
    }
}

impl Add for Range {
    type Output = Range;

    fn add(self, other: Range) -> Range {
        Range::new(
            Money(self.min.0.saturating_add(other.min.0)),
            Money(self.max.0.saturating_add(other.max.0)),
        )
    }
}

impl Sum for Range {
    fn sum<I: Iterator<Item = Range>>(all: I) -> Range {
        all.fold(Range::ZERO, Add::add)
    }
}

/// `3.04 .. 3.46`, or one amount where both are equal.
impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.min == self.max {
            return self.min.fmt(f);
        }
        write!(f, "{} .. {}", self.min, self.max)
    }
}

/// The text is no amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoAmount;

impl fmt::Display for NoAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected an amount in USD, as in `3.04 .. 3.46`")
    }
}

impl FromStr for Range {
    type Err = NoAmount;

    fn from_str(text: &str) -> Result<Range, NoAmount> {
        let one = |t: &str| {
            t.trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or(NoAmount)
        };
        match text.split_once("..") {
            Some((min, max)) => Ok(Range::usd(one(min)?, one(max)?)),
            None => Ok(Range::point(one(text)?)),
        }
    }
}

impl Serialize for Range {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Range {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Range, D::Error> {
        String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
    }
}
