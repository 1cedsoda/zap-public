use core::cmp::Ordering;
use core::fmt;

use crate::num::big::{Big, float_parts};
use crate::num::interval::div_enclosure;
use crate::num::round::gcd_u128;
use crate::num::{Decimal, Interval};

#[cfg(test)]
mod tests;

/// An exact rational number with a 128-bit numerator and denominator, in lowest terms with a positive
/// denominator. So equality of the parts is equality of the numbers.
///
/// Arithmetic is exact or `None` (the result, or a step towards it, does not fit 128 bits); nothing rounds.
/// Comparison is always exact.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    /// Never `i128::MIN`, so negation and magnitude always fit.
    num: i128,
    den: i128,
}

/// Below this magnitude the sum of two products of two factors fits `i128`.
const SMALL: u128 = 1 << 62;

/// The greatest common divisor for a positive `b`; 64-bit where both fit, which is nearly always.
fn gcd(a: u128, b: u128) -> u128 {
    match (u64::try_from(a), u64::try_from(b)) {
        (Ok(a), Ok(b)) => u128::from(gcd_u64(a, b)),
        _ => gcd_u128(a, b),
    }
}

fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    if a == 0 {
        return b;
    }
    if b == 0 {
        return a;
    }
    let shift = (a | b).trailing_zeros();
    a >>= a.trailing_zeros();
    loop {
        b >>= b.trailing_zeros();
        if a > b {
            core::mem::swap(&mut a, &mut b);
        }
        b -= a;
        if b == 0 {
            return a << shift;
        }
    }
}

/// `n / g` for a divisor `g` of `n`; in 64 bits where both fit.
fn exact_div(n: i128, g: u128) -> i128 {
    if g == 1 {
        return n;
    }
    match (i64::try_from(n), i64::try_from(g)) {
        (Ok(n), Ok(g)) => i128::from(n / g),
        // `g` divides `n`, so it is at most `|n|` or `n` is zero.
        _ => i128::try_from(g).map_or(0, |g| n / g),
    }
}

/// The 256-bit product as (high, low).
fn wide_mul(a: u128, b: u128) -> (u128, u128) {
    const LOW: u128 = u64::MAX as u128;
    let (a1, a0, b1, b0) = (a >> 64, a & LOW, b >> 64, b & LOW);
    let (low, mid1, mid2, high) = (a0 * b0, a1 * b0, a0 * b1, a1 * b1);
    let carry = (low >> 64) + (mid1 & LOW) + (mid2 & LOW);
    (
        high + (mid1 >> 64) + (mid2 >> 64) + (carry >> 64),
        (carry << 64) | (low & LOW),
    )
}

impl Rational {
    pub const ZERO: Rational = Rational { num: 0, den: 1 };
    pub const ONE: Rational = Rational { num: 1, den: 1 };

    /// `num / den` in lowest terms; `None` for a zero denominator or when it does not fit.
    pub fn new(num: i128, den: i128) -> Option<Rational> {
        if den == 0 || num == i128::MIN || den == i128::MIN {
            return None;
        }
        let (num, den) = if den < 0 { (-num, -den) } else { (num, den) };
        let g = gcd(num.unsigned_abs(), den.unsigned_abs());
        Some(Rational {
            num: exact_div(num, g),
            den: exact_div(den, g),
        })
    }

    pub const fn int(n: i64) -> Rational {
        Rational {
            num: n as i128,
            den: 1,
        }
    }

    /// `10^exp`; `None` beyond 10^38 or below 10^-38.
    pub fn pow10(exp: i32) -> Option<Rational> {
        let power = 10i128.checked_pow(exp.unsigned_abs())?;
        Some(if exp >= 0 {
            Rational { num: power, den: 1 }
        } else {
            Rational { num: 1, den: power }
        })
    }

    /// The exact value of a float; `None` for infinities, NaN and floats beyond 128 bits.
    pub fn from_f64(x: f64) -> Option<Rational> {
        let (mantissa, exponent) = float_parts(x)?;
        if mantissa == 0 {
            return Some(Rational::ZERO);
        }
        let zeros = mantissa.trailing_zeros();
        let odd = i128::from(mantissa >> zeros);
        let exponent = exponent + zeros as i32;
        let magnitude = if exponent >= 0 {
            // The odd part has at most 53 bits, so the bit lengths decide whether the shift fits.
            let bits = 128 - odd.leading_zeros() + exponent.unsigned_abs();
            (bits < 128).then(|| Rational {
                num: odd << exponent,
                den: 1,
            })
        } else {
            (exponent > -127).then(|| Rational {
                num: odd,
                den: 1 << exponent.unsigned_abs(),
            })
        }?;
        Some(if x < 0.0 { -magnitude } else { magnitude })
    }

    pub const fn numerator(&self) -> i128 {
        self.num
    }
    /// Always positive.
    pub const fn denominator(&self) -> i128 {
        self.den
    }
    pub const fn is_zero(&self) -> bool {
        self.num == 0
    }
    pub const fn is_whole(&self) -> bool {
        self.den == 1
    }
    /// `-1`, `0` or `1`.
    pub const fn signum(&self) -> i32 {
        self.num.signum() as i32
    }
    pub fn abs(self) -> Rational {
        Rational {
            num: self.num.abs(),
            den: self.den,
        }
    }

    fn is_small(&self) -> bool {
        self.num.unsigned_abs() < SMALL && self.den.unsigned_abs() < SMALL
    }

    pub fn checked_add(self, other: Rational) -> Option<Rational> {
        if self.den == other.den {
            let sum = self.num.checked_add(other.num)?;
            return if self.den == 1 {
                (sum != i128::MIN).then_some(Rational { num: sum, den: 1 })
            } else {
                Rational::new(sum, self.den)
            };
        }
        if self.is_small() && other.is_small() {
            return Rational::new(self.num * other.den + other.num * self.den, self.den * other.den);
        }
        // Knuth: with the common divisor of the denominators taken out first, intermediate values stay as
        // small as they can.
        let g = gcd(self.den.unsigned_abs(), other.den.unsigned_abs());
        let (left, right) = (exact_div(other.den, g), exact_div(self.den, g));
        let sum = self
            .num
            .checked_mul(left)?
            .checked_add(other.num.checked_mul(right)?)?;
        Rational::new(sum, self.den.checked_mul(left)?)
    }

    pub fn checked_sub(self, other: Rational) -> Option<Rational> {
        self.checked_add(-other)
    }

    pub fn checked_mul(self, other: Rational) -> Option<Rational> {
        // Both factors are in lowest terms, so after the cross divisors are gone the product is too.
        let g1 = gcd(self.num.unsigned_abs(), other.den.unsigned_abs());
        let g2 = gcd(other.num.unsigned_abs(), self.den.unsigned_abs());
        let num = exact_div(self.num, g1).checked_mul(exact_div(other.num, g2))?;
        let den = exact_div(self.den, g2).checked_mul(exact_div(other.den, g1))?;
        (num != i128::MIN).then_some(Rational { num, den })
    }

    /// `1 / self`; `None` for zero.
    pub fn checked_recip(self) -> Option<Rational> {
        match self.num.signum() {
            0 => None,
            1 => Some(Rational {
                num: self.den,
                den: self.num,
            }),
            _ => Some(Rational {
                num: -self.den,
                den: -self.num,
            }),
        }
    }

    pub fn checked_div(self, other: Rational) -> Option<Rational> {
        self.checked_mul(other.checked_recip()?)
    }

    /// `self^n`; `x^0` is 1. `None` for a negative power of zero.
    pub fn checked_powi(self, n: i32) -> Option<Rational> {
        let base = if n < 0 { self.checked_recip()? } else { self };
        let k = n.unsigned_abs();
        // Powers of numbers in lowest terms are in lowest terms.
        let num = base.num.checked_pow(k)?;
        let den = base.den.checked_pow(k)?;
        (num != i128::MIN).then_some(Rational { num, den })
    }

    /// Exact comparison with a float; infinities compare as such, NaN as greater than everything.
    pub fn cmp_f64(&self, x: f64) -> Ordering {
        if !x.is_finite() {
            return if x < 0.0 {
                Ordering::Greater
            } else {
                Ordering::Less
            };
        }
        if let Some(exact) = Rational::from_f64(x) {
            return self.cmp(&exact);
        }
        // `x` is not zero here: zero converts.
        let sign = if x < 0.0 { -1 } else { 1 };
        if self.signum() != sign {
            return self.signum().cmp(&sign);
        }
        let Some((mantissa, exponent)) = float_parts(x) else {
            return Ordering::Less;
        };
        let left = Big::from_u128(self.num.unsigned_abs()).shl(exponent.min(0).unsigned_abs());
        let right = Big::from_u128(u128::from(mantissa))
            .mul(&Big::from_u128(self.den.unsigned_abs()))
            .shl(exponent.max(0).unsigned_abs());
        let magnitude = left.cmp_big(&right);
        if sign > 0 { magnitude } else { magnitude.reverse() }
    }

    /// The tightest interval of floats that contains the number: a point if it is a float, otherwise the two
    /// neighbouring floats.
    pub fn enclosure(&self) -> Interval {
        const EXACT: u128 = 1 << 53;
        if self.num.unsigned_abs() <= EXACT && self.den.unsigned_abs() <= EXACT {
            let (lo, hi) = div_enclosure(self.num as f64, self.den as f64);
            return Interval::new(lo, hi);
        }
        // Three roundings leave the quotient within a few floats of the number; exact comparisons walk the
        // rest of the way. The range of the parts keeps every candidate finite and normal.
        let mut lo = self.num as f64 / self.den as f64;
        while self.cmp_f64(lo) == Ordering::Less {
            lo = lo.next_down();
        }
        while self.cmp_f64(lo.next_up()) != Ordering::Less {
            lo = lo.next_up();
        }
        match self.cmp_f64(lo) {
            Ordering::Equal => Interval::point(lo),
            _ => Interval::new(lo, lo.next_up()),
        }
    }

    /// The nearest float, ties to even: for solvers, scores and display.
    pub fn to_f64(&self) -> f64 {
        const EXACT: u128 = 1 << 53;
        if self.num.unsigned_abs() <= EXACT && self.den.unsigned_abs() <= EXACT {
            return self.num as f64 / self.den as f64;
        }
        let iv = self.enclosure();
        let (lo, hi) = (iv.lo(), iv.hi());
        // The midpoint of two neighbouring floats of this range is a 54-bit number and fits a rational.
        let middle = Rational::from_f64(lo)
            .zip(Rational::from_f64(hi))
            .and_then(|(a, b)| a.checked_add(b)?.checked_mul(Rational { num: 1, den: 2 }));
        match middle.map(|m| self.cmp(&m)) {
            Some(Ordering::Greater) => hi,
            Some(Ordering::Equal) if lo.to_bits() & 1 == 1 => hi,
            _ => lo,
        }
    }

    /// `self * scale` rounded to a whole number, to nearest with ties to even, and whether that was exact.
    /// `None` if the result does not fit `i64`. This is the one rounding rule by which a value becomes a
    /// coordinate or an angle of the geometry.
    pub fn round_scaled(&self, scale: u64) -> Option<(i64, bool)> {
        let den = self.den.unsigned_abs();
        let magnitude = self.num.unsigned_abs();
        let whole = (magnitude / den).checked_mul(u128::from(scale))?;
        let rest = magnitude % den;
        // `rest * scale / den` by binary long division: `rest * scale` itself may leave 128 bits, while a
        // remainder below `den < 2^127` can always be doubled.
        let (mut quotient, mut remainder) = (0u128, 0u128);
        for bit in (0..u64::BITS - scale.leading_zeros()).rev() {
            (quotient, remainder) = (2 * quotient, 2 * remainder);
            if remainder >= den {
                (quotient, remainder) = (quotient + 1, remainder - den);
            }
            if scale >> bit & 1 == 1 {
                remainder += rest;
                if remainder >= den {
                    (quotient, remainder) = (quotient + 1, remainder - den);
                }
            }
        }
        let floor = whole.checked_add(quotient)?;
        let up = match (2 * remainder).cmp(&den) {
            Ordering::Less => false,
            Ordering::Greater => true,
            Ordering::Equal => floor % 2 == 1,
        };
        let rounded = i128::try_from(floor.checked_add(u128::from(up))?).ok()?;
        let signed = if self.num < 0 { -rounded } else { rounded };
        Some((i64::try_from(signed).ok()?, remainder == 0))
    }
}

impl core::ops::Neg for Rational {
    type Output = Rational;
    fn neg(self) -> Rational {
        Rational {
            num: -self.num,
            den: self.den,
        }
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Rational) -> Ordering {
        if self.den == other.den {
            return self.num.cmp(&other.num);
        }
        let (sa, sb) = (self.num.signum(), other.num.signum());
        if sa != sb {
            return sa.cmp(&sb);
        }
        if self.is_small() && other.is_small() {
            return (self.num * other.den).cmp(&(other.num * self.den));
        }
        let left = wide_mul(self.num.unsigned_abs(), other.den.unsigned_abs());
        let right = wide_mul(other.num.unsigned_abs(), self.den.unsigned_abs());
        if sa < 0 {
            right.cmp(&left)
        } else {
            left.cmp(&right)
        }
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Rational) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl From<i64> for Rational {
    fn from(n: i64) -> Rational {
        Rational::int(n)
    }
}

/// Every decimal is a rational: its mantissa has 96 bits and its scale is at most 28.
impl From<Decimal> for Rational {
    fn from(d: Decimal) -> Rational {
        let den = 10i128.pow(d.scale());
        let g = gcd(d.mantissa().unsigned_abs(), den.unsigned_abs());
        Rational {
            num: exact_div(d.mantissa(), g),
            den: exact_div(den, g),
        }
    }
}

/// `3`, `-1/3`: for debugging and tests; values are shown with [`crate::units::format_quantity`].
impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 {
            write!(f, "{}", self.num)
        } else {
            write!(f, "{}/{}", self.num, self.den)
        }
    }
}

impl fmt::Debug for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
