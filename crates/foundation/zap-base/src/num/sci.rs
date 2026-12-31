//! Short decimal forms of floats for display: the decimal with the fewest significant digits near a float, so
//! that `9899.999999999998` reads `9900` and an outward-rounded bound loses its float noise.
//!
//! [`Sci`] is exact decimal arithmetic on `mantissa * 10^exponent` with an `i128` mantissa. It is meant for
//! the few short numbers of one displayed value; operations return `None` instead of rounding when the exact
//! result does not fit.

use core::cmp::Ordering;
use core::fmt;

#[cfg(test)]
mod tests;

/// A finite decimal `mantissa * 10^exponent`, normalized: the mantissa has no trailing zeros and zero is
/// `0 * 10^0`. So structural equality is value equality.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sci {
    mantissa: i128,
    exponent: i32,
}

/// The most significant digits a float needs to round-trip.
const F64_DIGITS: u32 = 17;

fn pow10(k: u32) -> Option<i128> {
    10i128.checked_pow(k)
}

fn digit_count(m: u128) -> u32 {
    if m == 0 { 1 } else { m.ilog10() + 1 }
}

impl Sci {
    pub const ZERO: Sci = Sci {
        mantissa: 0,
        exponent: 0,
    };

    /// `mantissa * 10^exponent`, normalized. An exponent that would leave the `i32` range saturates.
    pub fn new(mantissa: i128, exponent: i32) -> Sci {
        if mantissa == 0 {
            return Sci::ZERO;
        }
        let (mut m, mut e) = (mantissa, exponent);
        while m % 10 == 0 {
            m /= 10;
            e = e.saturating_add(1);
        }
        Sci {
            mantissa: m,
            exponent: e,
        }
    }

    pub fn mantissa(&self) -> i128 {
        self.mantissa
    }
    pub fn exponent(&self) -> i32 {
        self.exponent
    }
    pub fn is_zero(&self) -> bool {
        self.mantissa == 0
    }
    pub fn is_negative(&self) -> bool {
        self.mantissa < 0
    }

    /// The number of significant digits (`1` for zero): `9900` has 2, `0.047` has 2.
    pub fn digits(&self) -> u32 {
        digit_count(self.mantissa.unsigned_abs())
    }

    /// The power of ten of the leading digit, `floor(log10(|x|))`; `0` for zero. `4700` gives 3, `0.047` -2.
    pub fn leading_exponent(&self) -> i32 {
        if self.is_zero() {
            return 0;
        }
        self.exponent.saturating_add(self.digits() as i32 - 1)
    }

    /// The shortest decimal that reads back as `x` (Rust's round-trip formatting); `None` for NaN and
    /// infinities.
    pub fn from_f64(x: f64) -> Option<Sci> {
        if !x.is_finite() {
            return None;
        }
        // `{:e}` is the shortest round-trip form, computed in software and identical on every platform.
        let text = format!("{x:e}");
        let (mantissa, exponent) = text.split_once('e')?;
        let exponent: i32 = exponent.parse().ok()?;
        let fraction = mantissa.split_once('.').map_or(0, |(_, f)| f.len());
        let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
        let m: i128 = digits.parse().ok()?;
        Some(Sci::new(m, exponent - fraction as i32))
    }

    /// The nearest float (correctly rounded); `±inf` beyond the float range.
    pub fn to_f64(&self) -> f64 {
        format!("{}e{}", self.mantissa, self.exponent)
            .parse()
            .unwrap_or(f64::NAN)
    }

    /// Rounded to at most `n` significant digits (at least 1), half away from zero.
    pub fn round_to_digits(self, n: u32) -> Sci {
        let n = n.max(1);
        let d = self.digits();
        if d <= n {
            return self;
        }
        let drop = d - n;
        let rounded = pow10(drop).and_then(|p| crate::num::round::div_round_half_away(self.mantissa, p));
        match rounded {
            Some(m) => Sci::new(m, self.exponent.saturating_add(drop as i32)),
            None => self,
        }
    }

    /// `self * 10^k`, exact.
    pub fn shift(self, k: i32) -> Sci {
        Sci::new(self.mantissa, self.exponent.saturating_add(k))
    }

    pub fn abs(self) -> Sci {
        Sci::new(self.mantissa.abs(), self.exponent)
    }

    /// Exact comparison of the values.
    pub fn cmp_value(&self, other: &Sci) -> Ordering {
        let (sa, sb) = (self.mantissa.signum(), other.mantissa.signum());
        if sa != sb {
            return sa.cmp(&sb);
        }
        if sa == 0 {
            return Ordering::Equal;
        }
        let magnitude = match self.leading_exponent().cmp(&other.leading_exponent()) {
            Ordering::Equal => {
                // Same leading position: scaling the one with fewer digits to the other's digit count fits.
                let (a, b) = (self.mantissa.unsigned_abs(), other.mantissa.unsigned_abs());
                let (da, db) = (self.digits(), other.digits());
                let up = |m: u128, k: u32| 10u128.checked_pow(k).and_then(|p| m.checked_mul(p));
                match da.cmp(&db) {
                    Ordering::Equal => a.cmp(&b),
                    Ordering::Less => up(a, db - da).map_or(Ordering::Greater, |a| a.cmp(&b)),
                    Ordering::Greater => up(b, da - db).map_or(Ordering::Less, |b| a.cmp(&b)),
                }
            }
            unequal => unequal,
        };
        if sa > 0 { magnitude } else { magnitude.reverse() }
    }

    pub fn checked_add(self, other: Sci) -> Option<Sci> {
        if self.is_zero() {
            return Some(other);
        }
        if other.is_zero() {
            return Some(self);
        }
        let e = self.exponent.min(other.exponent);
        let a = self
            .mantissa
            .checked_mul(pow10((self.exponent - e).unsigned_abs())?)?;
        let b = other
            .mantissa
            .checked_mul(pow10((other.exponent - e).unsigned_abs())?)?;
        Some(Sci::new(a.checked_add(b)?, e))
    }

    pub fn checked_sub(self, other: Sci) -> Option<Sci> {
        self.checked_add(-other)
    }

    pub fn checked_mul(self, other: Sci) -> Option<Sci> {
        Some(Sci::new(
            self.mantissa.checked_mul(other.mantissa)?,
            self.exponent.checked_add(other.exponent)?,
        ))
    }

    /// The exact quotient if it is a decimal with at most `max_digits` significant digits; `None` otherwise
    /// (also for a zero divisor). `1 / 4` is `0.25`, `1 / 3` is `None`.
    pub fn checked_div_within(self, divisor: Sci, max_digits: u32) -> Option<Sci> {
        if divisor.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some(Sci::ZERO);
        }
        for k in 0..=38u32 {
            let n = pow10(k).and_then(|p| self.mantissa.checked_mul(p))?;
            if n % divisor.mantissa == 0 {
                let e = self
                    .exponent
                    .checked_sub(divisor.exponent)?
                    .checked_sub(k as i32)?;
                let q = Sci::new(n / divisor.mantissa, e);
                return (q.digits() <= max_digits).then_some(q);
            }
        }
        None
    }

    /// The decimal with the fewest significant digits in `[lo, hi]`, the one nearest the midpoint among
    /// those; `None` unless both bounds are finite and `lo <= hi`. Zero wins whenever it is inside.
    pub fn shortest_in(lo: f64, hi: f64) -> Option<Sci> {
        if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
            return None;
        }
        if lo <= 0.0 && 0.0 <= hi {
            return Some(Sci::ZERO);
        }
        // Halving first cannot overflow. The nearest n-digit decimal to the midpoint is inside the interval
        // whenever any n-digit decimal is.
        let mid = Sci::from_f64((lo / 2.0 + hi / 2.0).max(lo).min(hi))?;
        for n in 1..=F64_DIGITS {
            let candidate = mid.round_to_digits(n);
            let v = candidate.to_f64();
            if lo <= v && v <= hi {
                return Some(candidate);
            }
        }
        Some(mid)
    }

    /// The shortest decimal within `ulps` floats of `x` on either side ([`Sci::shortest_in`]); removes the
    /// noise of float arithmetic and outward rounding. `None` for NaN and infinities.
    pub fn snap(x: f64, ulps: u32) -> Option<Sci> {
        if !x.is_finite() {
            return None;
        }
        let (mut lo, mut hi) = (x, x);
        for _ in 0..ulps {
            if lo.next_down().is_finite() {
                lo = lo.next_down();
            }
            if hi.next_up().is_finite() {
                hi = hi.next_up();
            }
        }
        Sci::shortest_in(lo, hi)
    }
}

impl core::ops::Neg for Sci {
    type Output = Sci;
    fn neg(self) -> Sci {
        Sci::new(-self.mantissa, self.exponent)
    }
}

impl fmt::Display for Sci {
    /// Plain notation (`4700`, `0.047`) for leading exponents from -5 to 6, otherwise scientific in the
    /// literal syntax of Zap (`4.7e-9`, `1e12`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_zero() {
            return f.write_str("0");
        }
        if self.is_negative() {
            f.write_str("-")?;
        }
        let digits = self.mantissa.unsigned_abs().to_string();
        let lead = self.leading_exponent();
        if !(-5..=6).contains(&lead) {
            let (first, rest) = digits.split_at(1);
            f.write_str(first)?;
            if !rest.is_empty() {
                write!(f, ".{rest}")?;
            }
            return write!(f, "e{lead}");
        }
        if self.exponent >= 0 {
            let zeros = "0".repeat(self.exponent.unsigned_abs() as usize);
            return write!(f, "{digits}{zeros}");
        }
        let fraction = self.exponent.unsigned_abs() as usize;
        if digits.len() > fraction {
            let (int_part, frac_part) = digits.split_at(digits.len() - fraction);
            write!(f, "{int_part}.{frac_part}")
        } else {
            let zeros = "0".repeat(fraction - digits.len());
            write!(f, "0.{zeros}{digits}")
        }
    }
}
