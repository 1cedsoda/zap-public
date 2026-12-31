use core::cmp::Ordering;

use crate::num::{Decimal, Interval, Rational};

#[cfg(test)]
mod tests;

/// One real number as far as it is known: exactly, or as an interval of floats that contains it.
///
/// Literals and `+ - * /` and whole powers of exact numbers are exact. Roots, logarithms, exponentials and an
/// exact operation whose result does not fit 128 bits give an outward-rounded enclosure. An enclosure of
/// width zero is the number itself, so the operations return it as `Exact`; build an approximate bound with
/// [`Bound::approx`] to keep that form.
///
/// Equality is identity of the representation. Two equal enclosures count as the same number: a value is
/// computed one way, and its enclosure stands for it.
#[derive(Clone, Copy, Debug)]
pub enum Bound {
    Exact(Rational),
    Approx(Interval),
}

impl PartialEq for Bound {
    fn eq(&self, other: &Bound) -> bool {
        match (self, other) {
            (Bound::Exact(a), Bound::Exact(b)) => a == b,
            (Bound::Approx(a), Bound::Approx(b)) => a.same(b),
            _ => false,
        }
    }
}
impl Eq for Bound {}

impl core::hash::Hash for Bound {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::mem::discriminant(self).hash(state);
        match self {
            Bound::Exact(r) => r.hash(state),
            Bound::Approx(iv) => iv.hash(state),
        }
    }
}

impl From<Rational> for Bound {
    fn from(r: Rational) -> Bound {
        Bound::Exact(r)
    }
}
impl From<Decimal> for Bound {
    fn from(d: Decimal) -> Bound {
        Bound::Exact(d.into())
    }
}
impl From<i64> for Bound {
    fn from(n: i64) -> Bound {
        Bound::Exact(n.into())
    }
}
/// The number the float is, not a neighbourhood of it. Infinities and NaN are no numbers: nothing is known.
impl From<f64> for Bound {
    fn from(x: f64) -> Bound {
        if x.is_finite() {
            Bound::approx(Interval::point(x))
        } else {
            Bound::UNKNOWN
        }
    }
}

impl Bound {
    pub const ZERO: Bound = Bound::Exact(Rational::ZERO);
    pub const ONE: Bound = Bound::Exact(Rational::ONE);
    /// A number nothing is known about.
    pub const UNKNOWN: Bound = Bound::Approx(Interval::ENTIRE);

    /// The number inside `enclosure`: exact when the enclosure is a single float.
    pub fn approx(enclosure: Interval) -> Bound {
        match enclosure.single_point().and_then(Rational::from_f64) {
            Some(exact) => Bound::Exact(exact),
            None => Bound::Approx(enclosure),
        }
    }

    pub fn is_exact(&self) -> bool {
        matches!(self, Bound::Exact(_))
    }
    pub fn exact(&self) -> Option<Rational> {
        match self {
            Bound::Exact(r) => Some(*r),
            Bound::Approx(_) => None,
        }
    }
    /// The tightest interval of floats around the number.
    pub fn enclosure(&self) -> Interval {
        match self {
            Bound::Exact(r) => r.enclosure(),
            Bound::Approx(iv) => *iv,
        }
    }
    /// The nearest float of an exact number, the middle of an enclosure: for solvers, scores and display.
    pub fn to_f64(&self) -> f64 {
        match self {
            Bound::Exact(r) => r.to_f64(),
            Bound::Approx(iv) => iv.mid().unwrap_or(0.0),
        }
    }
    /// Whether the number is certainly zero.
    pub fn is_zero(&self) -> bool {
        matches!(self, Bound::Exact(r) if r.is_zero())
    }

    /// `exact` where both numbers are exact and the result fits, else `enclosed` on the enclosures.
    fn binary(
        &self,
        other: &Bound,
        exact: impl Fn(Rational, Rational) -> Option<Rational>,
        enclosed: impl Fn(&Interval, &Interval) -> Interval,
    ) -> Bound {
        if let (Bound::Exact(a), Bound::Exact(b)) = (self, other)
            && let Some(r) = exact(*a, *b)
        {
            return Bound::Exact(r);
        }
        Bound::approx(enclosed(&self.enclosure(), &other.enclosure()))
    }

    pub fn add(&self, other: &Bound) -> Bound {
        self.binary(other, Rational::checked_add, Interval::add)
    }
    pub fn sub(&self, other: &Bound) -> Bound {
        self.binary(other, Rational::checked_sub, Interval::sub)
    }
    pub fn mul(&self, other: &Bound) -> Bound {
        self.binary(other, Rational::checked_mul, Interval::mul)
    }
    /// The quotient; [`Bound::UNKNOWN`] when the divisor may be zero.
    pub fn div(&self, other: &Bound) -> Bound {
        self.binary(other, Rational::checked_div, Interval::div)
    }
    pub fn neg(&self) -> Bound {
        match self {
            Bound::Exact(r) => Bound::Exact(-*r),
            Bound::Approx(iv) => Bound::Approx(iv.neg()),
        }
    }
    /// `self^n` with `x^0 = 1`; [`Bound::UNKNOWN`] for a negative power of a number that may be zero.
    pub fn powi(&self, n: i32) -> Bound {
        if let Bound::Exact(r) = self
            && let Some(power) = r.checked_powi(n)
        {
            return Bound::Exact(power);
        }
        Bound::approx(self.enclosure().powi(n))
    }

    /// `self * scale` rounded to the nearest whole number, ties to even ([`Rational::round_scaled`]), and
    /// whether that was exact. An enclosure rounds when both its ends round alike; `None` when they do not
    /// or the result does not fit.
    pub fn round_scaled(&self, scale: u64) -> Option<(i64, bool)> {
        match self {
            Bound::Exact(r) => r.round_scaled(scale),
            Bound::Approx(iv) => {
                let end = |x: f64| Rational::from_f64(x)?.round_scaled(scale).map(|(n, _)| n);
                let (lo, hi) = (end(iv.lo())?, end(iv.hi())?);
                // An enclosure a few floats wide may straddle a tie; its middle decides.
                if lo == hi {
                    Some((lo, false))
                } else if hi - lo == 1 {
                    end(iv.mid()?).map(|n| (n, false))
                } else {
                    None
                }
            }
        }
    }
}

/// The outer edge of a bound: where a set it limits ends for comparisons.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Edge {
    Exact(Rational),
    Float(f64),
}

impl Edge {
    pub(crate) fn below(bound: &Bound) -> Edge {
        match bound {
            Bound::Exact(r) => Edge::Exact(*r),
            Bound::Approx(iv) => Edge::Float(iv.lo()),
        }
    }
    pub(crate) fn above(bound: &Bound) -> Edge {
        match bound {
            Bound::Exact(r) => Edge::Exact(*r),
            Bound::Approx(iv) => Edge::Float(iv.hi()),
        }
    }
    pub(crate) fn cmp(&self, other: &Edge) -> Ordering {
        match (self, other) {
            (Edge::Exact(a), Edge::Exact(b)) => a.cmp(b),
            (Edge::Exact(a), Edge::Float(b)) => a.cmp_f64(*b),
            (Edge::Float(a), Edge::Exact(b)) => b.cmp_f64(*a).reverse(),
            // Bounds are never NaN and zero is stored as +0.0.
            (Edge::Float(a), Edge::Float(b)) => a.total_cmp(b),
        }
    }
    pub(crate) fn signum(&self) -> i32 {
        match self {
            Edge::Exact(r) => r.signum(),
            Edge::Float(x) if *x > 0.0 => 1,
            Edge::Float(x) if *x < 0.0 => -1,
            Edge::Float(_) => 0,
        }
    }
    pub(crate) fn is_finite(&self) -> bool {
        match self {
            Edge::Exact(_) => true,
            Edge::Float(x) => x.is_finite(),
        }
    }
}
