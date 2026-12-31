use core::cmp::Ordering;

use crate::num::bound::Edge;
use crate::num::{Bound, Interval, Rational};

#[cfg(test)]
mod tests;

/// A closed set of real numbers between two [`Bound`]s, either of which may be missing (the set is unbounded
/// on that side). The empty set is a value.
///
/// With exact bounds every operation of interval arithmetic is exact: `5V ± 5%` ends at 5.25 V and nowhere
/// else. An approximate bound stands for the outer end of its enclosure, so the set always contains every
/// value it could contain.
///
/// Every operation contains all true results, but it is not monotone in the computed sets: where the exact
/// result for a larger operand fits 128 bits and that for a smaller one does not, the smaller one's is
/// rounded outward and may end past the larger one's. Whoever narrows step by step intersects with what
/// is known already.
///
/// A set whose two bounds are the same number is a *point* ([`Limits::point_value`]), also when the number
/// is only known approximately; arithmetic on points gives points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Limits {
    /// Canonical: a missing bound is [`Bound::UNKNOWN`] and the empty set has two empty enclosures, so equal
    /// sets with equally known bounds are equal.
    lo: Bound,
    hi: Bound,
}

/// The ends of an interval keep their exact float values.
impl From<Interval> for Limits {
    fn from(iv: Interval) -> Limits {
        if iv.is_empty() {
            return Limits::EMPTY;
        }
        let end = |x: f64| x.is_finite().then(|| Bound::from(x));
        Limits::between(end(iv.lo()), end(iv.hi()))
    }
}
impl From<Bound> for Limits {
    fn from(bound: Bound) -> Limits {
        Limits::point(bound)
    }
}

/// An end of a set in a product or quotient.
#[derive(Clone, Copy)]
enum End {
    Below,
    At(Bound),
    Above,
}

fn sign_of(bound: &Bound) -> (i32, i32) {
    (Edge::below(bound).signum(), Edge::above(bound).signum())
}

/// Which of two bounds with the same edge represents it: an exact one, else the one whose enclosure comes
/// first in a fixed order.
fn preferred(a: &Bound, b: &Bound) -> Ordering {
    match (a, b) {
        (Bound::Exact(_), Bound::Exact(_)) => Ordering::Equal,
        (Bound::Exact(_), Bound::Approx(_)) => Ordering::Less,
        (Bound::Approx(_), Bound::Exact(_)) => Ordering::Greater,
        (Bound::Approx(a), Bound::Approx(b)) => a.lo().total_cmp(&b.lo()).then(a.hi().total_cmp(&b.hi())),
    }
}

fn cmp_lower(a: &Bound, b: &Bound) -> Ordering {
    Edge::below(a).cmp(&Edge::below(b))
}
fn cmp_upper(a: &Bound, b: &Bound) -> Ordering {
    Edge::above(a).cmp(&Edge::above(b))
}

/// `a` if its edge compares to that of `b` as `wanted`, `b` if the other way round, else the preferred one.
fn pick(a: Bound, b: Bound, order: Ordering, wanted: Ordering) -> Bound {
    if order == wanted || (order == Ordering::Equal && preferred(&a, &b).is_le()) {
        a
    } else {
        b
    }
}
fn least_lower(a: Bound, b: Bound) -> Bound {
    pick(a, b, cmp_lower(&a, &b), Ordering::Less)
}
fn greatest_lower(a: Bound, b: Bound) -> Bound {
    pick(a, b, cmp_lower(&a, &b), Ordering::Greater)
}
fn least_upper(a: Bound, b: Bound) -> Bound {
    pick(a, b, cmp_upper(&a, &b), Ordering::Less)
}
fn greatest_upper(a: Bound, b: Bound) -> Bound {
    pick(a, b, cmp_upper(&a, &b), Ordering::Greater)
}

/// The smallest set around the products or quotients of the ends.
#[derive(Default)]
struct Corners {
    below: bool,
    above: bool,
    ends: Option<(Bound, Bound)>,
}

impl Corners {
    fn add(&mut self, end: End) {
        match end {
            End::Below => self.below = true,
            End::Above => self.above = true,
            End::At(b) => {
                self.ends = Some(match self.ends {
                    None => (b, b),
                    Some((lo, hi)) => (least_lower(lo, b), greatest_upper(hi, b)),
                });
            }
        }
    }
    fn set(self) -> Limits {
        let (lo, hi) = match self.ends {
            Some((lo, hi)) => (Some(lo), Some(hi)),
            None => (None, None),
        };
        Limits::between(lo.filter(|_| !self.below), hi.filter(|_| !self.above))
    }

    /// `±inf * b`: every sign `b` may have; `0 * inf` is `0`, since bounds stand for real numbers.
    fn add_unbounded(&mut self, positive: bool, b: &Bound) {
        let (low, high) = sign_of(b);
        if low <= 0 && high >= 0 {
            self.add(End::At(Bound::ZERO));
        }
        if high > 0 {
            self.add(if positive { End::Above } else { End::Below });
        }
        if low < 0 {
            self.add(if positive { End::Below } else { End::Above });
        }
    }

    fn product(&mut self, a: End, b: End) {
        match (a, b) {
            (End::At(a), End::At(b)) => self.add(End::At(a.mul(&b))),
            (End::At(b), unbounded) | (unbounded, End::At(b)) => {
                self.add_unbounded(matches!(unbounded, End::Above), &b);
            }
            (End::Above, End::Above) | (End::Below, End::Below) => self.add(End::Above),
            (End::Above, End::Below) | (End::Below, End::Above) => self.add(End::Below),
        }
    }

    /// For a divisor set without zero.
    fn quotient(&mut self, a: End, b: End) {
        match (a, b) {
            (End::At(a), End::At(b)) => self.add(End::At(a.div(&b))),
            (End::At(_), _) => self.add(End::At(Bound::ZERO)),
            (_, End::At(b)) => self.add_unbounded(matches!(a, End::Above), &b),
            // An unbounded quotient of unbounded ends: anything from zero on.
            _ => {
                self.add(End::At(Bound::ZERO));
                self.product(a, b);
            }
        }
    }
}

impl Limits {
    pub const EMPTY: Limits = Limits {
        lo: Bound::Approx(Interval::EMPTY),
        hi: Bound::Approx(Interval::EMPTY),
    };
    /// Every real number.
    pub const ENTIRE: Limits = Limits {
        lo: Bound::UNKNOWN,
        hi: Bound::UNKNOWN,
    };

    /// From `lo` to `hi`, a missing bound leaving that side open; empty if `lo` lies above `hi`.
    pub fn between(lo: Option<Bound>, hi: Option<Bound>) -> Limits {
        let lo = lo.unwrap_or(Bound::UNKNOWN);
        let hi = hi.unwrap_or(Bound::UNKNOWN);
        let (below, above) = (Edge::below(&lo), Edge::above(&hi));
        if below.cmp(&above) == Ordering::Greater {
            return Limits::EMPTY;
        }
        Limits {
            lo: if below.is_finite() { lo } else { Bound::UNKNOWN },
            hi: if above.is_finite() { hi } else { Bound::UNKNOWN },
        }
    }
    pub fn new(lo: impl Into<Bound>, hi: impl Into<Bound>) -> Limits {
        Limits::between(Some(lo.into()), Some(hi.into()))
    }
    pub fn point(value: impl Into<Bound>) -> Limits {
        let value = value.into();
        Limits::between(Some(value), Some(value))
    }
    pub fn at_least(lo: impl Into<Bound>) -> Limits {
        Limits::between(Some(lo.into()), None)
    }
    pub fn at_most(hi: impl Into<Bound>) -> Limits {
        Limits::between(None, Some(hi.into()))
    }

    /// The lower bound; `None` when the set is empty or unbounded below.
    pub fn lower(&self) -> Option<Bound> {
        Edge::below(&self.lo).is_finite().then_some(self.lo)
    }
    /// The upper bound; `None` when the set is empty or unbounded above.
    pub fn upper(&self) -> Option<Bound> {
        Edge::above(&self.hi).is_finite().then_some(self.hi)
    }
    pub fn is_empty(&self) -> bool {
        matches!(self.lo, Bound::Approx(iv) if iv.is_empty())
    }
    pub fn is_entire(&self) -> bool {
        !self.is_empty() && self.lower().is_none() && self.upper().is_none()
    }
    /// Bounded on both sides and not empty.
    pub fn is_bounded(&self) -> bool {
        self.lower().is_some() && self.upper().is_some()
    }
    /// Whether every bound there is is exact.
    pub fn is_exact(&self) -> bool {
        self.lower().is_none_or(|b| b.is_exact()) && self.upper().is_none_or(|b| b.is_exact())
    }
    /// The number, if the set is one number.
    pub fn point_value(&self) -> Option<Bound> {
        self.lower().filter(|lo| *lo == self.hi)
    }

    /// The tightest interval of floats around the set: for solvers, scores and display.
    pub fn enclosure(&self) -> Interval {
        if self.is_empty() {
            return Interval::EMPTY;
        }
        Interval::new(self.lo.enclosure().lo(), self.hi.enclosure().hi())
    }
    /// The lower end of [`Limits::enclosure`].
    pub fn lo_f64(&self) -> f64 {
        self.lo.enclosure().lo()
    }
    /// The upper end of [`Limits::enclosure`].
    pub fn hi_f64(&self) -> f64 {
        self.hi.enclosure().hi()
    }

    pub fn contains(&self, x: impl Into<Bound>) -> bool {
        self.contains_limits(&Limits::point(x))
    }
    /// `other ⊆ self`.
    pub fn contains_limits(&self, other: &Limits) -> bool {
        if other.is_empty() {
            return true;
        }
        !self.is_empty()
            && (self.lower().is_none() || cmp_lower(&self.lo, &other.lo).is_le())
            && (self.upper().is_none() || cmp_upper(&other.hi, &self.hi).is_le())
    }
    /// Every number of the set is less than or equal to every number of `other`; `false` when either is empty.
    pub fn all_le(&self, other: &Limits) -> bool {
        self.gap_to(other).is_some_and(Ordering::is_le)
    }
    /// Every number of the set is less than every number of `other`; `false` when either is empty.
    pub fn all_lt(&self, other: &Limits) -> bool {
        self.gap_to(other).is_some_and(Ordering::is_lt)
    }
    /// The upper bound compared with the lower bound of `other`.
    fn gap_to(&self, other: &Limits) -> Option<Ordering> {
        Some(Edge::above(&self.upper()?).cmp(&Edge::below(&other.lower()?)))
    }
    /// The union of `parts` as disjoint sets in ascending order: empty parts dropped, touching and
    /// overlapping ones merged. So each set of reals has one representation.
    pub fn disjoint(parts: impl IntoIterator<Item = Limits>) -> Vec<Limits> {
        let mut parts: Vec<Limits> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.sort_by(Limits::canonical_cmp);
        parts.dedup_by(|part, last| {
            let overlaps = !last.all_lt(part);
            if overlaps {
                *last = last.hull(part);
            }
            overlaps
        });
        parts
    }
    /// The ends in ascending order of the lower, then the upper bound; `Equal` exactly for equal sets. A
    /// fixed total order for sorting.
    pub fn canonical_cmp(&self, other: &Limits) -> Ordering {
        cmp_lower(&self.lo, &other.lo)
            .then_with(|| cmp_upper(&self.hi, &other.hi))
            .then_with(|| preferred(&self.lo, &other.lo))
            .then_with(|| preferred(&self.hi, &other.hi))
    }

    /// Every number that is at least some number of the set: the set without its upper bound.
    pub fn upward(&self) -> Limits {
        if self.is_empty() {
            return Limits::EMPTY;
        }
        Limits::between(self.lower(), None)
    }
    /// Every number that is at most some number of the set: the set without its lower bound.
    pub fn downward(&self) -> Limits {
        if self.is_empty() {
            return Limits::EMPTY;
        }
        Limits::between(None, self.upper())
    }
    pub fn intersect(&self, other: &Limits) -> Limits {
        if self.is_empty() || other.is_empty() {
            return Limits::EMPTY;
        }
        Limits::between(
            Some(greatest_lower(self.lo, other.lo)),
            Some(least_upper(self.hi, other.hi)),
        )
    }
    /// The smallest set of this form that contains both.
    pub fn hull(&self, other: &Limits) -> Limits {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Limits::between(
            Some(least_lower(self.lo, other.lo)),
            Some(greatest_upper(self.hi, other.hi)),
        )
    }

    fn ends(&self) -> (End, End) {
        (
            self.lower().map_or(End::Below, End::At),
            self.upper().map_or(End::Above, End::At),
        )
    }

    pub fn add(&self, other: &Limits) -> Limits {
        if self.is_empty() || other.is_empty() {
            return Limits::EMPTY;
        }
        let sum = |a: Option<Bound>, b: Option<Bound>| Some(a?.add(&b?));
        Limits::between(sum(self.lower(), other.lower()), sum(self.upper(), other.upper()))
    }
    pub fn neg(&self) -> Limits {
        if self.is_empty() {
            return Limits::EMPTY;
        }
        Limits::between(self.upper().map(|b| b.neg()), self.lower().map(|b| b.neg()))
    }
    pub fn sub(&self, other: &Limits) -> Limits {
        self.add(&other.neg())
    }
    pub fn mul(&self, other: &Limits) -> Limits {
        if self.is_empty() || other.is_empty() {
            return Limits::EMPTY;
        }
        let ((a, b), (c, d)) = (self.ends(), other.ends());
        if let (End::At(a), End::At(b), End::At(c), End::At(d)) = (a, b, c, d)
            && Edge::below(&a).signum() >= 0
            && Edge::below(&c).signum() >= 0
        {
            return Limits::between(Some(a.mul(&c)), Some(b.mul(&d)));
        }
        let mut corners = Corners::default();
        for x in [a, b] {
            for y in [c, d] {
                corners.product(x, y);
            }
        }
        corners.set()
    }
    /// Division by a set that contains zero yields [`Limits::ENTIRE`] (or empty for an empty operand).
    pub fn div(&self, other: &Limits) -> Limits {
        if self.is_empty() || other.is_empty() {
            return Limits::EMPTY;
        }
        if other.contains(Bound::ZERO) {
            return Limits::ENTIRE;
        }
        let ((a, b), (c, d)) = (self.ends(), other.ends());
        let mut corners = Corners::default();
        for x in [a, b] {
            for y in [c, d] {
                corners.quotient(x, y);
            }
        }
        corners.set()
    }
    /// `self^n`; `x^0 = 1` for every `x`, and negative powers divide 1 by the positive power (so they are
    /// [`Limits::ENTIRE`] when the set contains zero).
    pub fn powi(&self, n: i32) -> Limits {
        if self.is_empty() {
            return Limits::EMPTY;
        }
        if n == 0 {
            return Limits::point(Bound::ONE);
        }
        if n < 0 {
            // The magnitude of `i32::MIN` does not fit; its power is out of reach of both forms anyway.
            return Limits::point(Bound::ONE).div(&self.powi(n.checked_neg().unwrap_or(i32::MAX - 1)));
        }
        // An even power is monotone on the magnitudes, an odd one everywhere.
        let base = if n % 2 == 0 { self.abs() } else { *self };
        Limits::between(base.lower().map(|b| b.powi(n)), base.upper().map(|b| b.powi(n)))
    }
    /// `{|x| : x in self}`.
    pub fn abs(&self) -> Limits {
        if self.is_empty() || Edge::below(&self.lo).signum() >= 0 {
            return *self;
        }
        if Edge::above(&self.hi).signum() <= 0 {
            return self.neg();
        }
        let far = self
            .lower()
            .zip(self.upper())
            .map(|(lo, hi)| greatest_upper(lo.neg(), hi));
        Limits::between(Some(Bound::ZERO), far)
    }
    /// `{min(x, y) : x in self, y in other}`.
    pub fn min(&self, other: &Limits) -> Limits {
        if self.is_empty() || other.is_empty() {
            return Limits::EMPTY;
        }
        Limits::between(
            Some(least_lower(self.lo, other.lo)),
            Some(least_upper(self.hi, other.hi)),
        )
    }
    /// `{max(x, y) : x in self, y in other}`.
    pub fn max(&self, other: &Limits) -> Limits {
        if self.is_empty() || other.is_empty() {
            return Limits::EMPTY;
        }
        Limits::between(
            Some(greatest_lower(self.lo, other.lo)),
            Some(greatest_upper(self.hi, other.hi)),
        )
    }

    /// An increasing function of real arithmetic on the part of the set where it is defined, given as its
    /// enclosure on floats. A point stays a point.
    fn increasing(&self, f: fn(&Interval) -> Interval) -> Limits {
        if self.is_empty() {
            return Limits::EMPTY;
        }
        let whole = f(&self.enclosure());
        if whole.is_empty() {
            return Limits::EMPTY;
        }
        let end = |b: Option<Bound>, reached: f64| {
            let image = b.map(|b| f(&b.enclosure())).filter(|iv| !iv.is_empty());
            image
                .map(Bound::approx)
                .or_else(|| reached.is_finite().then(|| Bound::from(reached)))
        };
        Limits::between(end(self.lower(), whole.lo()), end(self.upper(), whole.hi()))
    }
    /// The square roots of the non-negative part; empty if there is none.
    pub fn sqrt(&self) -> Limits {
        self.increasing(Interval::sqrt)
    }
    pub fn exp(&self) -> Limits {
        self.increasing(Interval::exp)
    }
    /// The natural logarithm of the positive part; empty if there is none.
    pub fn ln(&self) -> Limits {
        self.increasing(Interval::ln)
    }
    /// The decimal logarithm of the positive part; empty if there is none.
    pub fn log10(&self) -> Limits {
        self.increasing(Interval::log10)
    }

    /// `hi - lo`; `None` when the set is empty or unbounded.
    pub fn width(&self) -> Option<Bound> {
        Some(self.upper()?.sub(&self.lower()?))
    }
    /// The middle of a bounded set.
    pub fn middle(&self) -> Option<Bound> {
        let (lo, hi) = (self.lower()?, self.upper()?);
        let half = Bound::Exact(Rational::new(1, 2)?);
        Some(lo.add(&hi).mul(&half))
    }
}
