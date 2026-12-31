//! Exact rational oracle shared by the property tests, built on the crate's own `Big`.

use core::cmp::Ordering;

use proptest::prelude::*;

use crate::num::big::{Big, float_parts};
use crate::num::{Decimal, Interval};

/// An exact rational `±num / den` with `den > 0`.
#[derive(Clone, Debug)]
pub(crate) struct Exact {
    neg: bool,
    num: Big,
    den: Big,
}

impl Exact {
    pub(crate) fn int(v: i128) -> Exact {
        Exact {
            neg: v < 0,
            num: Big::from_u128(v.unsigned_abs()),
            den: Big::from_u128(1),
        }
    }

    /// `10^k`, also for negative `k`.
    pub(crate) fn pow10(k: i32) -> Exact {
        let (num, den) = if k >= 0 {
            (Big::pow10(k.unsigned_abs()), Big::from_u128(1))
        } else {
            (Big::from_u128(1), Big::pow10(k.unsigned_abs()))
        };
        Exact { neg: false, num, den }
    }

    pub(crate) fn neg(&self) -> Exact {
        Exact {
            neg: !self.neg,
            num: self.num.clone(),
            den: self.den.clone(),
        }
    }

    pub(crate) fn mul(&self, other: &Exact) -> Exact {
        Exact {
            neg: self.neg != other.neg,
            num: self.num.mul(&other.num),
            den: self.den.mul(&other.den),
        }
    }

    pub(crate) fn add(&self, other: &Exact) -> Exact {
        let a = self.num.mul(&other.den);
        let b = other.num.mul(&self.den);
        let den = self.den.mul(&other.den);
        if self.neg == other.neg {
            return Exact {
                neg: self.neg,
                num: a.add(&b),
                den,
            };
        }
        match a.cmp_big(&b) {
            Ordering::Less => Exact {
                neg: other.neg,
                num: b.sub(&a),
                den,
            },
            _ => Exact {
                neg: self.neg,
                num: a.sub(&b),
                den,
            },
        }
    }

    pub(crate) fn sub(&self, other: &Exact) -> Exact {
        self.add(&other.neg())
    }

    /// `self / other` for a non-zero `other`.
    pub(crate) fn div(&self, other: &Exact) -> Exact {
        Exact {
            neg: self.neg != other.neg,
            num: self.num.mul(&other.den),
            den: self.den.mul(&other.num),
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.num.is_zero()
    }

    fn signum(&self) -> i8 {
        if self.num.is_zero() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    pub(crate) fn cmp(&self, other: &Exact) -> Ordering {
        let (sa, sb) = (self.signum(), other.signum());
        if sa != sb || sa == 0 {
            return sa.cmp(&sb);
        }
        let magnitude = self.num.mul(&other.den).cmp_big(&other.num.mul(&self.den));
        if sa > 0 { magnitude } else { magnitude.reverse() }
    }
}

impl PartialEq for Exact {
    fn eq(&self, other: &Exact) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

/// The exact value of a finite float.
pub(crate) fn rational(x: f64) -> Exact {
    let Some((m, e)) = float_parts(x) else {
        panic!("not a finite float: {x}");
    };
    let one = Big::from_u128(1);
    let (num, den) = if e >= 0 {
        (Big::from_u128(u128::from(m)).shl(e.unsigned_abs()), one)
    } else {
        (Big::from_u128(u128::from(m)), one.shl(e.unsigned_abs()))
    };
    Exact {
        neg: x.is_sign_negative(),
        num,
        den,
    }
}

pub(crate) fn decimal_rational(d: Decimal) -> Exact {
    Exact {
        neg: d.mantissa() < 0,
        num: Big::from_u128(d.mantissa().unsigned_abs()),
        den: Big::pow10(d.scale()),
    }
}

/// `lo <= exact`, with an infinite `lo` standing for "unbounded below".
pub(crate) fn below(lo: f64, exact: &Exact) -> bool {
    (lo.is_infinite() && lo < 0.0) || (lo.is_finite() && rational(lo).cmp(exact) != Ordering::Greater)
}

/// `exact <= hi`, with an infinite `hi` standing for "unbounded above".
pub(crate) fn above(hi: f64, exact: &Exact) -> bool {
    (hi.is_infinite() && hi > 0.0) || (hi.is_finite() && exact.cmp(&rational(hi)) != Ordering::Greater)
}

/// Whether the interval contains the exact rational.
pub(crate) fn encloses(iv: &Interval, exact: &Exact) -> bool {
    !iv.is_empty() && below(iv.lo(), exact) && above(iv.hi(), exact)
}

/// Bitwise equality, except that both zeros are equal.
pub(crate) fn same_float(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.abs() <= 0.0 && b.abs() <= 0.0)
}

/// Finite floats over the whole range, including subnormals, zeros and small exact values.
pub(crate) fn finite() -> impl Strategy<Value = f64> {
    use proptest::num::f64 as flags;
    prop_oneof![
        flags::POSITIVE | flags::NEGATIVE | flags::NORMAL | flags::SUBNORMAL | flags::ZERO,
        (-1000i32..1000).prop_map(|i| f64::from(i) / 8.0),
        -1.0e6..1.0e6f64,
    ]
}

pub(crate) fn bound() -> impl Strategy<Value = f64> {
    prop_oneof![8 => finite(), 1 => Just(f64::INFINITY), 1 => Just(f64::NEG_INFINITY)]
}

/// Intervals with finite and infinite bounds; may be empty.
pub(crate) fn interval() -> impl Strategy<Value = Interval> {
    (bound(), bound()).prop_map(|(a, b)| Interval::new(a.min(b), a.max(b)))
}

/// A non-empty interval and a finite point inside it.
pub(crate) fn interval_with_point() -> impl Strategy<Value = (Interval, f64)> {
    (interval(), 0.0..=1.0f64, finite()).prop_filter_map("empty interval", |(iv, t, c)| {
        if iv.is_empty() {
            return None;
        }
        let (lo, hi) = (iv.lo(), iv.hi());
        let mut x = if lo.is_finite() && hi.is_finite() {
            lo + t * (hi - lo)
        } else {
            c
        };
        if !x.is_finite() {
            x = c;
        }
        let x = x.max(lo).min(hi);
        x.is_finite().then_some((iv, x))
    })
}
