use core::cmp::Ordering;
use core::num::FpCategory;

#[cfg(test)]
mod tests;

/// A closed interval of f64 with outward rounding: every operation returns an interval that contains the
/// exact result for all inputs in the operands. The empty interval is a value; bounds may be infinite; NaN
/// never appears. There is no `PartialEq`: use [`Interval::same`] (bitwise, for determinism tests) or the
/// set relations.
///
/// Bounds stand for real numbers: infinite bounds mean "unbounded", `[+inf, +inf]` is empty, and a zero bound
/// is always stored as `+0.0` so that [`Interval::same`] does not depend on the sign of zero.
#[derive(Clone, Copy, Debug)]
pub struct Interval {
    lo: f64,
    hi: f64,
}

/// By the bits of the bounds, which is what [`Interval::same`] compares (a zero bound is always `+0.0`).
impl core::hash::Hash for Interval {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.lo.to_bits().hash(state);
        self.hi.to_bits().hash(state);
    }
}
impl Interval {
    pub const EMPTY: Interval = Interval {
        lo: f64::INFINITY,
        hi: f64::NEG_INFINITY,
    };
    pub const ENTIRE: Interval = Interval {
        lo: f64::NEG_INFINITY,
        hi: f64::INFINITY,
    };

    /// `[lo, hi]`, or empty if `lo > hi` or either is NaN.
    pub fn new(lo: f64, hi: f64) -> Interval {
        if lo.is_nan()
            || hi.is_nan()
            || lo > hi
            || (lo.is_infinite() && lo > 0.0)
            || (hi.is_infinite() && hi < 0.0)
        {
            return Interval::EMPTY;
        }
        Interval {
            lo: positive_zero(lo),
            hi: positive_zero(hi),
        }
    }
    pub fn point(x: f64) -> Interval {
        Interval::new(x, x)
    }
    pub fn at_least(lo: f64) -> Interval {
        Interval::new(lo, f64::INFINITY)
    }
    pub fn at_most(hi: f64) -> Interval {
        Interval::new(f64::NEG_INFINITY, hi)
    }

    pub fn lo(&self) -> f64 {
        self.lo
    }
    pub fn hi(&self) -> f64 {
        self.hi
    }
    pub fn is_empty(&self) -> bool {
        self.lo > self.hi
    }
    pub fn is_entire(&self) -> bool {
        self.lo.is_infinite() && self.lo < 0.0 && self.hi.is_infinite() && self.hi > 0.0
    }
    pub fn contains(&self, x: f64) -> bool {
        !self.is_empty() && self.lo <= x && x <= self.hi
    }
    /// `other ⊆ self`.
    pub fn contains_interval(&self, other: &Interval) -> bool {
        if other.is_empty() {
            return true;
        }
        !self.is_empty() && self.lo <= other.lo && other.hi <= self.hi
    }
    pub fn intersect(&self, other: &Interval) -> Interval {
        if self.is_empty() || other.is_empty() {
            return Interval::EMPTY;
        }
        Interval::new(self.lo.max(other.lo), self.hi.min(other.hi))
    }
    pub fn hull(&self, other: &Interval) -> Interval {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Interval::new(self.lo.min(other.lo), self.hi.max(other.hi))
    }
    /// Bitwise identity of the bounds.
    pub fn same(&self, other: &Interval) -> bool {
        self.lo.to_bits() == other.lo.to_bits() && self.hi.to_bits() == other.hi.to_bits()
    }

    pub fn add(&self, other: &Interval) -> Interval {
        if self.is_empty() || other.is_empty() {
            return Interval::EMPTY;
        }
        Interval::new(
            add_enclosure(self.lo, other.lo).0,
            add_enclosure(self.hi, other.hi).1,
        )
    }
    pub fn sub(&self, other: &Interval) -> Interval {
        self.add(&other.neg())
    }
    pub fn mul(&self, other: &Interval) -> Interval {
        if self.is_empty() || other.is_empty() {
            return Interval::EMPTY;
        }
        let corners = [
            mul_enclosure(self.lo, other.lo),
            mul_enclosure(self.lo, other.hi),
            mul_enclosure(self.hi, other.lo),
            mul_enclosure(self.hi, other.hi),
        ];
        hull_of(&corners)
    }
    /// Division by an interval that contains zero yields [`Interval::ENTIRE`] (or empty for an empty operand).
    pub fn div(&self, other: &Interval) -> Interval {
        if self.is_empty() || other.is_empty() {
            return Interval::EMPTY;
        }
        if other.contains(0.0) {
            return Interval::ENTIRE;
        }
        let corners = [
            div_enclosure(self.lo, other.lo),
            div_enclosure(self.lo, other.hi),
            div_enclosure(self.hi, other.lo),
            div_enclosure(self.hi, other.hi),
        ];
        hull_of(&corners)
    }
    pub fn neg(&self) -> Interval {
        if self.is_empty() {
            return Interval::EMPTY;
        }
        Interval::new(-self.hi, -self.lo)
    }
    /// The square roots of the non-negative part; empty if there is none.
    pub fn sqrt(&self) -> Interval {
        if self.is_empty() || self.hi < 0.0 {
            return Interval::EMPTY;
        }
        let lo = if self.lo <= 0.0 {
            0.0
        } else {
            sqrt_enclosure(self.lo).0
        };
        Interval::new(lo, sqrt_enclosure(self.hi).1)
    }
    /// `self^n`; `x^0 = 1` for every `x`, and negative powers divide `1` by the positive power (so they are
    /// [`Interval::ENTIRE`] when the operand contains zero).
    pub fn powi(&self, n: i32) -> Interval {
        if self.is_empty() {
            return Interval::EMPTY;
        }
        if n == 0 {
            return Interval::point(1.0);
        }
        let power = self.powu(n.unsigned_abs());
        if n > 0 {
            power
        } else {
            Interval::point(1.0).div(&power)
        }
    }
    /// `hi - lo` rounded up; `0` for an empty interval.
    pub fn width(&self) -> f64 {
        if self.is_empty() {
            return 0.0;
        }
        add_enclosure(self.hi, -self.lo).1
    }
    /// A point inside the interval, for solvers' starting values: the midpoint for finite bounds, `0` for the
    /// entire line, and `±f64::MAX` for half-unbounded intervals. `None` if empty.
    pub fn mid(&self) -> Option<f64> {
        if self.is_empty() {
            return None;
        }
        let mid = match (self.lo.is_infinite(), self.hi.is_infinite()) {
            (true, true) => 0.0,
            (true, false) => -f64::MAX,
            (false, true) => f64::MAX,
            // Halving first cannot overflow; the clamp catches halved subnormals rounding outside.
            (false, false) => (self.lo / 2.0 + self.hi / 2.0).max(self.lo).min(self.hi),
        };
        Some(positive_zero(mid))
    }

    /// The same as [`Interval::mid`], named for what it is: a starting value for a solver, not the value of
    /// the quantity. Use [`Interval::single_point`] where the value must be known.
    pub fn start_point(&self) -> Option<f64> {
        self.mid()
    }

    /// The value if the interval is a single finite point (`lo` and `hi` bitwise equal), else `None`.
    pub fn single_point(&self) -> Option<f64> {
        let point = !self.is_empty() && self.lo.is_finite() && self.lo.to_bits() == self.hi.to_bits();
        point.then_some(self.lo)
    }

    /// `{|x| : x in self}`, exact.
    pub fn abs(&self) -> Interval {
        if self.is_empty() || self.lo >= 0.0 {
            return *self;
        }
        if self.hi <= 0.0 {
            return self.neg();
        }
        Interval::new(0.0, (-self.lo).max(self.hi))
    }

    /// `{min(x, y) : x in self, y in other}`, exact.
    pub fn min(&self, other: &Interval) -> Interval {
        if self.is_empty() || other.is_empty() {
            return Interval::EMPTY;
        }
        Interval::new(self.lo.min(other.lo), self.hi.min(other.hi))
    }

    /// `{max(x, y) : x in self, y in other}`, exact.
    pub fn max(&self, other: &Interval) -> Interval {
        if self.is_empty() || other.is_empty() {
            return Interval::EMPTY;
        }
        Interval::new(self.lo.max(other.lo), self.hi.max(other.hi))
    }

    /// `e^x`, enclosed: libm is not correctly rounded, so each bound is widened by one ulp outward.
    pub fn exp(&self) -> Interval {
        if self.is_empty() {
            return Interval::EMPTY;
        }
        let lo = if self.lo.is_infinite() {
            0.0
        } else {
            crate::num::math::exp(self.lo).next_down().max(0.0)
        };
        let hi = if self.hi.is_infinite() {
            f64::INFINITY
        } else {
            crate::num::math::exp(self.hi).next_up()
        };
        Interval::new(lo, hi)
    }

    /// The natural logarithm of the positive part, enclosed (one ulp outward); empty if there is none.
    pub fn ln(&self) -> Interval {
        self.monotone_log(crate::num::math::ln)
    }

    /// The decimal logarithm of the positive part, enclosed (one ulp outward); empty if there is none.
    pub fn log10(&self) -> Interval {
        self.monotone_log(crate::num::math::log10)
    }

    fn monotone_log(&self, f: fn(f64) -> f64) -> Interval {
        if self.is_empty() || self.hi <= 0.0 {
            return Interval::EMPTY;
        }
        let lo = if self.lo <= 0.0 {
            f64::NEG_INFINITY
        } else {
            f(self.lo).next_down()
        };
        let hi = if self.hi.is_infinite() {
            f64::INFINITY
        } else {
            f(self.hi).next_up()
        };
        Interval::new(lo, hi)
    }

    fn powu(&self, k: u32) -> Interval {
        let (lo, hi) = (self.lo, self.hi);
        if k.is_multiple_of(2) {
            if lo >= 0.0 {
                Interval::new(pow_enclosure(lo, k).0, pow_enclosure(hi, k).1)
            } else if hi <= 0.0 {
                Interval::new(pow_enclosure(-hi, k).0, pow_enclosure(-lo, k).1)
            } else {
                Interval::new(0.0, pow_enclosure(-lo, k).1.max(pow_enclosure(hi, k).1))
            }
        } else {
            let l = if lo >= 0.0 {
                pow_enclosure(lo, k).0
            } else {
                -pow_enclosure(-lo, k).1
            };
            let h = if hi >= 0.0 {
                pow_enclosure(hi, k).1
            } else {
                -pow_enclosure(-hi, k).0
            };
            Interval::new(l, h)
        }
    }
}

/// Below this magnitude the error terms of `*`, `/` and `sqrt` may underflow, so exactness is not decided and
/// results are widened on both sides.
const TINY: f64 = 1e-280;

fn is_zero(x: f64) -> bool {
    x.classify() == FpCategory::Zero
}

fn positive_zero(x: f64) -> f64 {
    if is_zero(x) { 0.0 } else { x }
}

fn sign_of(x: f64) -> Option<Ordering> {
    if x > 0.0 {
        Some(Ordering::Greater)
    } else if x < 0.0 {
        Some(Ordering::Less)
    } else if is_zero(x) {
        Some(Ordering::Equal)
    } else {
        None
    }
}

/// Encloses the exact value whose round-to-nearest result is `r`, given the sign of `exact - r` if known.
fn enclose(r: f64, exact_minus_r: Option<Ordering>) -> (f64, f64) {
    match exact_minus_r {
        Some(Ordering::Equal) => (r, r),
        Some(Ordering::Greater) => (r, r.next_up()),
        Some(Ordering::Less) => (r.next_down(), r),
        None => (r.next_down(), r.next_up()),
    }
}

/// A finite exact result whose rounded value overflowed to `r = ±inf`.
fn overflowed(r: f64) -> (f64, f64) {
    if r > 0.0 {
        (f64::MAX, f64::INFINITY)
    } else {
        (f64::NEG_INFINITY, -f64::MAX)
    }
}

fn hull_of(enclosures: &[(f64, f64)]) -> Interval {
    let lo = enclosures.iter().map(|e| e.0).fold(f64::INFINITY, f64::min);
    let hi = enclosures.iter().map(|e| e.1).fold(f64::NEG_INFINITY, f64::max);
    Interval::new(lo, hi)
}

/// Lower and upper bound of the exact `a + b`. Callers never pass `-inf + +inf`.
fn add_enclosure(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    if s.is_nan() {
        return (f64::NEG_INFINITY, f64::INFINITY);
    }
    if s.is_infinite() {
        return if a.is_infinite() || b.is_infinite() {
            (s, s)
        } else {
            overflowed(s)
        };
    }
    // TwoSum (Knuth): `err` is exactly `(a + b) - s` when nothing overflows.
    let bb = s - a;
    let err = (a - (s - bb)) + (b - bb);
    enclose(s, if err.is_finite() { sign_of(err) } else { None })
}

/// Lower and upper bound of the exact `a * b`; `0 * inf` is `0`, since bounds stand for real numbers.
fn mul_enclosure(a: f64, b: f64) -> (f64, f64) {
    if is_zero(a) || is_zero(b) {
        return (0.0, 0.0);
    }
    let p = a * b;
    if a.is_infinite() || b.is_infinite() {
        return (p, p);
    }
    if p.is_infinite() {
        return overflowed(p);
    }
    if p.abs() < TINY {
        return enclose(p, None);
    }
    // The rounding error of a product is representable, and fma computes it exactly.
    enclose(p, sign_of(libm::fma(a, b, -p)))
}

/// Lower and upper bound of the exact `a / b` for `b != 0`. `inf / inf` stands for any non-negative (or
/// non-positive) quotient, so it is enclosed by the whole half-line.
pub(crate) fn div_enclosure(a: f64, b: f64) -> (f64, f64) {
    if is_zero(a) {
        return (0.0, 0.0);
    }
    if a.is_infinite() && b.is_infinite() {
        return if (a > 0.0) == (b > 0.0) {
            (0.0, f64::INFINITY)
        } else {
            (f64::NEG_INFINITY, 0.0)
        };
    }
    let q = a / b;
    if a.is_infinite() || b.is_infinite() {
        return (q, q);
    }
    if q.is_infinite() {
        return overflowed(q);
    }
    if q.abs() < TINY || a.abs() < TINY {
        return enclose(q, None);
    }
    // The remainder `a - q * b` is representable and equals `b * (a / b - q)`.
    let remainder = libm::fma(-q, b, a);
    let direction = sign_of(remainder).map(|o| if b > 0.0 { o } else { o.reverse() });
    enclose(q, direction)
}

/// Lower and upper bound of the exact square root of `x >= 0`.
fn sqrt_enclosure(x: f64) -> (f64, f64) {
    if is_zero(x) || x.is_infinite() {
        return (x, x);
    }
    let r = crate::num::math::sqrt(x);
    if x < TINY {
        let (lo, hi) = enclose(r, None);
        return (lo.max(0.0), hi);
    }
    // `r * r - x` is representable; its sign is the opposite of `sqrt(x) - r`.
    let residual = libm::fma(r, r, -x);
    enclose(r, sign_of(residual).map(Ordering::reverse))
}

/// Lower and upper bound of `x^k` for `x >= 0` by binary exponentiation. All factors are non-negative, so
/// products of lower (upper) bounds are lower (upper) bounds.
fn pow_enclosure(x: f64, k: u32) -> (f64, f64) {
    let mut base = (x, x);
    let mut acc = (1.0, 1.0);
    let mut e = k;
    while e > 0 {
        if e & 1 == 1 {
            acc = (
                mul_enclosure(acc.0, base.0).0.max(0.0),
                mul_enclosure(acc.1, base.1).1,
            );
        }
        e >>= 1;
        if e > 0 {
            base = (
                mul_enclosure(base.0, base.0).0.max(0.0),
                mul_enclosure(base.1, base.1).1,
            );
        }
    }
    acc
}
