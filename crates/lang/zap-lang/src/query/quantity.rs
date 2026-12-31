//! Quantities as values (spec sections 5.3 to 5.5): a set of numbers in coherent units with an optional nominal. The
//! dimension is the type's; the checker has compared it.

use std::sync::Arc;

use zap_base::num::{Bound, Limits};

/// The set of a quantity: disjoint intervals in ascending order, nearly always one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Parts {
    One(Limits),
    /// Two or more.
    Many(Arc<[Limits]>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Quantity {
    parts: Parts,
    pub nominal: Option<Bound>,
}

/// Why a range is none (spec 5.3).
pub type Invalid = &'static str;

impl From<Limits> for Quantity {
    fn from(limits: Limits) -> Quantity {
        Quantity {
            parts: Parts::One(limits),
            nominal: None,
        }
    }
}

impl Quantity {
    pub const ENTIRE: Quantity = Quantity {
        parts: Parts::One(Limits::ENTIRE),
        nominal: None,
    };

    /// One number, which is its own nominal.
    pub fn point(value: impl Into<Bound>) -> Quantity {
        let value = value.into();
        Quantity {
            parts: Parts::One(Limits::point(value)),
            nominal: Some(value),
        }
    }

    /// A length of whole nanometres.
    pub fn nanometres(length: zap_base::num::Nm) -> Quantity {
        let metre = Bound::Exact(
            zap_base::num::Rational::new(1, 1_000_000_000).unwrap_or(zap_base::num::Rational::ZERO),
        );
        Quantity::point(Bound::from(length.0).mul(&metre))
    }
    pub fn of(parts: impl IntoIterator<Item = Limits>) -> Quantity {
        let parts = Limits::disjoint(parts);
        let parts = match parts.as_slice() {
            [] => Parts::One(Limits::EMPTY),
            [one] => Parts::One(*one),
            _ => Parts::Many(parts.into()),
        };
        Quantity { parts, nominal: None }
    }

    pub fn with_nominal(mut self, nominal: Option<Bound>) -> Quantity {
        self.nominal = nominal;
        self
    }

    pub fn parts(&self) -> &[Limits] {
        match &self.parts {
            Parts::One(one) => std::slice::from_ref(one),
            Parts::Many(parts) => parts,
        }
    }

    pub fn hull(&self) -> Limits {
        match &self.parts {
            Parts::One(one) => *one,
            Parts::Many(parts) => parts.iter().fold(Limits::EMPTY, |a, b| a.hull(b)),
        }
    }

    pub fn is_empty(&self) -> bool {
        matches!(&self.parts, Parts::One(one) if one.is_empty())
    }

    pub fn is_entire(&self) -> bool {
        matches!(&self.parts, Parts::One(one) if one.is_entire())
    }

    /// Neither a bound nor a nominal. A nominal alone is a value that is only typical (spec 5.3).
    pub fn is_unstated(&self) -> bool {
        self.is_entire() && self.nominal.is_none()
    }

    /// The only value of the set.
    pub fn single(&self) -> Option<Bound> {
        match &self.parts {
            Parts::One(one) => one.point_value(),
            Parts::Many(_) => None,
        }
    }

    pub fn same_set(&self, other: &Quantity) -> bool {
        self.parts == other.parts
    }

    /// The common values, with this quantity's nominal where it is still one of them, else the other's.
    pub fn intersect(&self, other: &Quantity) -> Quantity {
        let set = match (&self.parts, &other.parts) {
            (Parts::One(a), Parts::One(b)) => Quantity::from(a.intersect(b)),
            _ => Quantity::of(
                self.parts()
                    .iter()
                    .flat_map(|a| other.parts().iter().map(|b| a.intersect(b))),
            ),
        };
        let nominal = [self.nominal, other.nominal]
            .into_iter()
            .flatten()
            .find(|n| set.has(n));
        set.with_nominal(nominal)
    }

    pub fn has(&self, value: &Bound) -> bool {
        self.parts().iter().any(|p| p.contains(*value))
    }

    /// Every value of `other` is one of this.
    pub fn contains(&self, other: &Quantity) -> bool {
        other
            .parts()
            .iter()
            .all(|b| b.is_empty() || self.parts().iter().any(|a| a.contains_limits(b)))
    }

    pub fn union(&self, other: &Quantity) -> Quantity {
        Quantity::of(self.parts().iter().chain(other.parts()).copied())
    }

    // ---- sugar ---------------------------------------------------------------------------------------------------

    /// `a .. b`.
    pub fn range(a: &Quantity, b: &Quantity) -> Result<Quantity, Invalid> {
        let (Some(lo), Some(hi)) = (a.single(), b.single()) else {
            return Err("the end of a range is one value: write `.min`, `.max` or `.nominal`");
        };
        let set = Limits::new(lo, hi);
        if set.is_empty() {
            return Err("the range ends before it starts");
        }
        Ok(set.into())
    }

    /// `>= x`: at least every value of `x`.
    pub fn at_least(&self) -> Quantity {
        match self.hull().upper() {
            Some(max) => Limits::at_least(max).into(),
            None => Quantity::ENTIRE,
        }
    }

    /// `<= x`.
    pub fn at_most(&self) -> Quantity {
        match self.hull().lower() {
            Some(min) => Limits::at_most(min).into(),
            None => Quantity::ENTIRE,
        }
    }

    /// `n +plus -minus`; a side is relative to the nominal or in its dimension.
    pub fn tolerance(
        &self,
        (plus, plus_relative): (&Quantity, bool),
        (minus, minus_relative): (&Quantity, bool),
    ) -> Result<Quantity, Invalid> {
        let Some(nominal) = self.single() else {
            return Err("a tolerance stands around one value");
        };
        let magnitude = Limits::point(nominal).abs();
        let side = |side: &Quantity, relative: bool| -> Result<Limits, Invalid> {
            let Some(width) = side.single() else {
                return Err("a tolerance is one value");
            };
            let width = Limits::point(width);
            if width.all_lt(&Limits::point(Bound::ZERO)) {
                return Err("a tolerance is not negative");
            }
            Ok(if relative { magnitude.mul(&width) } else { width })
        };
        if minus_relative && Limits::point(Bound::ONE).all_le(&minus.hull()) {
            return Err("a relative tolerance down to zero leaves no value");
        }
        let at = Limits::point(nominal);
        let set = at
            .sub(&side(minus, minus_relative)?)
            .hull(&at.add(&side(plus, plus_relative)?));
        Ok(Quantity::from(set).with_nominal(Some(nominal)))
    }

    // ---- arithmetic on the hull --------------------------------------------------------------------------------------

    fn map2(&self, other: &Quantity, f: impl Fn(&Limits, &Limits) -> Limits) -> Quantity {
        let nominal = match (self.nominal, other.nominal) {
            (Some(a), Some(b)) => f(&Limits::point(a), &Limits::point(b)).point_value(),
            _ => None,
        };
        let set = Quantity::from(f(&self.hull(), &other.hull()));
        let nominal = nominal.filter(|n| set.has(n));
        set.with_nominal(nominal)
    }

    pub fn map(&self, f: impl Fn(&Limits) -> Limits) -> Quantity {
        let nominal = self.nominal.and_then(|n| f(&Limits::point(n)).point_value());
        let set = Quantity::from(f(&self.hull()));
        let nominal = nominal.filter(|n| set.has(n));
        set.with_nominal(nominal)
    }

    pub fn add(&self, other: &Quantity) -> Quantity {
        self.map2(other, Limits::add)
    }

    pub fn sub(&self, other: &Quantity) -> Quantity {
        self.map2(other, Limits::sub)
    }

    pub fn mul(&self, other: &Quantity) -> Quantity {
        self.map2(other, Limits::mul)
    }

    pub fn div(&self, other: &Quantity) -> Quantity {
        self.map2(other, Limits::div)
    }

    pub fn min(&self, other: &Quantity) -> Quantity {
        self.map2(other, Limits::min)
    }

    pub fn max(&self, other: &Quantity) -> Quantity {
        self.map2(other, Limits::max)
    }

    pub fn neg(&self) -> Quantity {
        self.map(Limits::neg)
    }

    pub fn powi(&self, n: i32) -> Quantity {
        self.map(|l| l.powi(n))
    }

    /// The deviation relative to the nominal.
    pub fn tol(&self) -> Option<Quantity> {
        let nominal = Limits::point(self.nominal?);
        let set = self.hull().sub(&nominal).div(&nominal.abs());
        Some(Quantity::from(set))
    }

    // ---- tests (spec 5.5) ------------------------------------------------------------------------------------------------

    pub fn le(&self, other: &Quantity) -> Option<bool> {
        let (a, b) = (self.hull(), other.hull());
        if a.all_le(&b) {
            Some(true)
        } else if b.all_lt(&a) {
            Some(false)
        } else {
            None
        }
    }

    pub fn lt(&self, other: &Quantity) -> Option<bool> {
        other.le(self).map(|b| !b)
    }

    pub fn equal(&self, other: &Quantity) -> Option<bool> {
        if self.intersect(other).is_empty() {
            return Some(false);
        }
        match (self.single(), other.single()) {
            (Some(a), Some(b)) if a == b => Some(true),
            _ => None,
        }
    }

    pub fn within(&self, other: &Quantity) -> Option<bool> {
        if other.contains(self) {
            Some(true)
        } else if self.intersect(other).is_empty() {
            Some(false)
        } else {
            None
        }
    }
}

/// In coherent units: `4.7 .. 5.3`, `>= 2`, `5`.
impl std::fmt::Display for Quantity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, part) in self.parts().iter().enumerate() {
            if i > 0 {
                f.write_str(" | ")?;
            }
            match (part.lower(), part.upper()) {
                _ if part.is_empty() => f.write_str("no value")?,
                (Some(a), Some(b)) if a == b => write!(f, "{}", a.to_f64())?,
                (Some(a), Some(b)) => write!(f, "{} .. {}", a.to_f64(), b.to_f64())?,
                (Some(a), None) => write!(f, ">= {}", a.to_f64())?,
                (None, Some(b)) => write!(f, "<= {}", b.to_f64())?,
                (None, None) => f.write_str("every value")?,
            }
        }
        Ok(())
    }
}
