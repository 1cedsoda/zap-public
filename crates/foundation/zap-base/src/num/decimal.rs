use core::cmp::Ordering;
use core::hash::{Hash, Hasher};

use crate::num::Interval;

#[cfg(test)]
mod tests;

/// An exact decimal `mantissa * 10^-scale`, as written in source. `0.1` is one tenth, not a binary
/// approximation, and `1.50` keeps its scale so it prints back as written. Equality (`Eq`) is structural
/// (`1.5 != 1.50`); compare values with [`Decimal::cmp_value`].
///
/// Range: the mantissa has at most 96 bits (`|mantissa| <= Decimal::MAX_MANTISSA`, about 7.9e28) and the scale
/// is at most [`Decimal::MAX_SCALE`] (28). Every operation is exact or returns `None`; nothing rounds.
#[derive(Clone, Copy, Debug)]
pub struct Decimal(rust_decimal::Decimal);

#[inception::error]
pub enum DecimalError {
    #[code("num.decimal_syntax")]
    #[description("The text is not a decimal number.")]
    Syntax,
    #[code("num.decimal_overflow")]
    #[description("The decimal does not fit the supported range.")]
    Overflow,
    /// More fractional digits than [`Decimal::MAX_SCALE`] after dropping trailing zeros (`1e-30`).
    #[code("num.decimal_precision")]
    #[description("The decimal has more fractional digits than are supported.")]
    TooPrecise { scale: u32 },
}

/// Exponents beyond this cannot produce a value inside the supported range.
const MAX_PARSE_EXPONENT: i64 = 1_000_000;

impl Decimal {
    pub const ZERO: Decimal = Decimal::new(0, 0);
    pub const ONE: Decimal = Decimal::new(1, 0);
    pub const MAX_SCALE: u32 = 28;
    pub const MAX_MANTISSA: i128 = (1 << 96) - 1;

    /// `mantissa * 10^-scale` for in-range constants.
    ///
    /// # Panics
    /// If `|mantissa| > MAX_MANTISSA` or `scale > MAX_SCALE`; in a `const` this is a compile error. Values
    /// computed at run time go through [`Decimal::try_new`].
    #[allow(
        clippy::panic,
        reason = "contract of a const constructor; run-time values use try_new"
    )]
    pub const fn new(mantissa: i128, scale: u32) -> Self {
        match Decimal::try_new(mantissa, scale) {
            Some(d) => d,
            None => panic!("Decimal::new: mantissa beyond 96 bits or scale beyond 28"),
        }
    }

    /// `mantissa * 10^-scale`, or `None` outside the supported range.
    pub const fn try_new(mantissa: i128, scale: u32) -> Option<Self> {
        let magnitude = mantissa.unsigned_abs();
        if magnitude > Decimal::MAX_MANTISSA as u128 || scale > Decimal::MAX_SCALE {
            return None;
        }
        Some(Decimal(rust_decimal::Decimal::from_parts(
            magnitude as u32,
            (magnitude >> 32) as u32,
            (magnitude >> 64) as u32,
            mantissa < 0,
            scale,
        )))
    }

    pub const fn mantissa(&self) -> i128 {
        self.0.mantissa()
    }

    pub const fn scale(&self) -> u32 {
        self.0.scale()
    }

    pub const fn is_zero(&self) -> bool {
        self.mantissa() == 0
    }

    /// Parses `[-]digits[.digits][e[+-]digits]`, keeping the written scale.
    ///
    /// Without an exponent the result prints back exactly as written (except leading zeros of the integer
    /// part and the sign of zero). An exponent is folded into the scale: `1.5e3` is stored and printed as
    /// `1500`, `2e-3` as `0.002`. Values outside the range of [`Decimal`] are an `Overflow`.
    pub fn parse(text: &str) -> Result<Self, DecimalError> {
        let bytes = text.as_bytes();
        let len = bytes.len();
        let mut i = 0;
        let negative = bytes.first() == Some(&b'-');
        if negative {
            i = 1;
        }

        let mut magnitude: u128 = 0;
        let int_start = i;
        while i < len && bytes[i].is_ascii_digit() {
            magnitude = push_digit(magnitude, bytes[i])?;
            i += 1;
        }
        if i == int_start {
            return Err(DecimalError::syntax());
        }

        let mut frac_digits: i64 = 0;
        if i < len && bytes[i] == b'.' {
            i += 1;
            let frac_start = i;
            while i < len && bytes[i].is_ascii_digit() {
                magnitude = push_digit(magnitude, bytes[i])?;
                frac_digits += 1;
                i += 1;
            }
            if i == frac_start {
                return Err(DecimalError::syntax());
            }
        }

        let mut exponent: i64 = 0;
        if i < len && (bytes[i] == b'e' || bytes[i] == b'E') {
            i += 1;
            let mut exponent_negative = false;
            if i < len && (bytes[i] == b'+' || bytes[i] == b'-') {
                exponent_negative = bytes[i] == b'-';
                i += 1;
            }
            let exp_start = i;
            while i < len && bytes[i].is_ascii_digit() {
                exponent = exponent * 10 + i64::from(bytes[i] - b'0');
                if exponent > MAX_PARSE_EXPONENT {
                    return Err(DecimalError::overflow());
                }
                i += 1;
            }
            if i == exp_start {
                return Err(DecimalError::syntax());
            }
            if exponent_negative {
                exponent = -exponent;
            }
        }
        if i != len {
            return Err(DecimalError::syntax());
        }

        let mut scale = frac_digits - exponent;
        // A zero has no digits to lose, so an extreme exponent only clamps its scale.
        if magnitude == 0 {
            scale = scale.clamp(0, i64::from(Decimal::MAX_SCALE));
        }
        if scale < 0 {
            if magnitude != 0 {
                let shifted = u32::try_from(-scale)
                    .ok()
                    .and_then(|shift| 10u128.checked_pow(shift))
                    .and_then(|p| magnitude.checked_mul(p));
                let Some(shifted) = shifted else {
                    return Err(DecimalError::overflow());
                };
                magnitude = shifted;
            }
            scale = 0;
        }
        // Trailing fraction zeros carry no value: `1.00000000000000000000000000000` is one.
        while scale > i64::from(Decimal::MAX_SCALE) && magnitude != 0 && magnitude.is_multiple_of(10) {
            magnitude /= 10;
            scale -= 1;
        }
        if scale > i64::from(Decimal::MAX_SCALE) {
            return Err(DecimalError::too_precise(
                u32::try_from(scale).unwrap_or(u32::MAX),
            ));
        }
        let value = u32::try_from(scale)
            .ok()
            .zip(i128::try_from(magnitude).ok())
            .and_then(|(scale, m)| Decimal::try_new(if negative { -m } else { m }, scale));
        match value {
            Some(value) => Ok(value),
            None => Err(DecimalError::overflow()),
        }
    }

    /// Exact comparison of the values, independent of the scale (`1.5` equals `1.50`).
    pub fn cmp_value(&self, other: &Decimal) -> Ordering {
        // Unlike rust_decimal's own `Ord`, this is exact for every pair: it never rescales by rounding.
        let (a, b) = (self.mantissa(), other.mantissa());
        let (sa, sb) = (a.signum(), b.signum());
        if sa != sb {
            return sa.cmp(&sb);
        }
        if sa == 0 {
            return Ordering::Equal;
        }
        let magnitude = cmp_magnitude(a.unsigned_abs(), self.scale(), b.unsigned_abs(), other.scale());
        if sa > 0 { magnitude } else { magnitude.reverse() }
    }

    /// The sum with the larger of both scales (`1.5 + 0.25 = 1.75`, `1.50 + 1 = 2.50`).
    pub fn checked_add(self, other: Decimal) -> Option<Decimal> {
        let (a, b, scale) = self.align(other)?;
        Decimal::try_new(a.checked_add(b)?, scale)
    }

    /// The difference with the larger of both scales; `None` if it does not fit.
    pub fn checked_sub(self, other: Decimal) -> Option<Decimal> {
        let (a, b, scale) = self.align(other)?;
        Decimal::try_new(a.checked_sub(b)?, scale)
    }

    /// The negation, same scale.
    pub fn checked_neg(self) -> Option<Decimal> {
        Decimal::try_new(-self.mantissa(), self.scale())
    }

    /// The product; scales add (`1.5 * 0.2 = 0.30`).
    pub fn checked_mul(self, other: Decimal) -> Option<Decimal> {
        Decimal::try_new(
            self.mantissa().checked_mul(other.mantissa())?,
            self.scale().checked_add(other.scale())?,
        )
    }

    /// Multiplies by `10^exp` exactly (prefixes such as `k`, `m`, `n`). A positive shift first consumes
    /// fractional digits (`4.7` shifted by 3 is `4700`), a negative one adds them (`4.7` by -6 is `0.0000047`).
    pub fn checked_shift(self, exp: i32) -> Option<Decimal> {
        let (m, scale) = (self.mantissa(), self.scale());
        let e = exp.unsigned_abs();
        if exp >= 0 {
            if scale >= e {
                Decimal::try_new(m, scale - e)
            } else {
                Decimal::try_new(mul_pow10(m, e - scale)?, 0)
            }
        } else {
            Decimal::try_new(m, scale.checked_add(e)?)
        }
    }

    /// The exact integer `self * 10^target_scale`, or `None` if it is not whole or does not fit; with a
    /// target scale of 6, `1.5` gives `1_500_000` and `1.0000005` gives `None`.
    pub fn to_scaled_i128(&self, target_scale: u32) -> Option<i128> {
        let (m, scale) = (self.mantissa(), self.scale());
        if scale <= target_scale {
            return mul_pow10(m, target_scale - scale);
        }
        let divisor = 10i128.pow(scale - target_scale);
        if m % divisor == 0 { Some(m / divisor) } else { None }
    }

    /// The tightest interval of f64 that contains the exact value: a point if the value is a float,
    /// otherwise the two neighbouring floats.
    pub fn to_interval(&self) -> Interval {
        let m = self.mantissa();
        if m == 0 {
            return Interval::point(0.0);
        }
        // Rust's float parsing is correctly rounded and pure software, so the candidate is deterministic; the
        // exact comparison below decides on which side of it the value lies. The range of Decimal keeps the
        // candidate finite and normal.
        let Ok(nearest) = self.to_string().parse::<f64>() else {
            return Interval::ENTIRE;
        };
        let positive = m > 0;
        let (lo, hi) = match (
            positive,
            crate::num::big::cmp_decimal_with_f64(m.unsigned_abs(), self.scale(), nearest.abs()),
        ) {
            (_, Ordering::Equal) => (nearest, nearest),
            (true, Ordering::Greater) | (false, Ordering::Less) => (nearest, nearest.next_up()),
            (true, Ordering::Less) | (false, Ordering::Greater) => (nearest.next_down(), nearest),
        };
        Interval::new(lo, hi)
    }

    fn align(self, other: Decimal) -> Option<(i128, i128, u32)> {
        let scale = self.scale().max(other.scale());
        let a = mul_pow10(self.mantissa(), scale - self.scale())?;
        let b = mul_pow10(other.mantissa(), scale - other.scale())?;
        Some((a, b, scale))
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Decimal) -> bool {
        self.mantissa() == other.mantissa() && self.scale() == other.scale()
    }
}

impl Eq for Decimal {}

impl Hash for Decimal {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.mantissa().hash(state);
        self.scale().hash(state);
    }
}

fn push_digit(magnitude: u128, digit: u8) -> Result<u128, DecimalError> {
    match magnitude
        .checked_mul(10)
        .and_then(|m| m.checked_add(u128::from(digit - b'0')))
    {
        Some(next) => Ok(next),
        None => Err(DecimalError::overflow()),
    }
}

fn mul_pow10(mantissa: i128, k: u32) -> Option<i128> {
    if mantissa == 0 {
        return Some(0);
    }
    mantissa.checked_mul(10i128.checked_pow(k)?)
}

/// Compares `a * 10^-sa` with `b * 10^-sb` for non-zero magnitudes.
fn cmp_magnitude(a: u128, sa: u32, b: u128, sb: u32) -> Ordering {
    // Only the side with the smaller scale is multiplied; if that overflows u128 it exceeds the other side.
    let scale_up = |m: u128, k: u32| 10u128.checked_pow(k).and_then(|p| m.checked_mul(p));
    match sa.cmp(&sb) {
        Ordering::Equal => a.cmp(&b),
        Ordering::Less => scale_up(a, sb - sa).map_or(Ordering::Greater, |a| a.cmp(&b)),
        Ordering::Greater => scale_up(b, sa - sb).map_or(Ordering::Less, |b| a.cmp(&b)),
    }
}

impl core::fmt::Display for Decimal {
    /// Plain notation with exactly `scale` fractional digits, as written.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let magnitude = self.mantissa().unsigned_abs();
        let scale = self.scale() as usize;
        if self.mantissa() < 0 {
            f.write_str("-")?;
        }
        if scale == 0 {
            return write!(f, "{magnitude}");
        }
        let digits = format!("{magnitude:0>width$}", width = scale + 1);
        let (int_part, frac_part) = digits.split_at(digits.len() - scale);
        write!(f, "{int_part}.{frac_part}")
    }
}

impl core::str::FromStr for Decimal {
    type Err = DecimalError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Decimal::parse(text)
    }
}
