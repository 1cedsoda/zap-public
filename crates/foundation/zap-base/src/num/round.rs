//! Integer rounding used by geometry and unit conversion. Every function rounds half away from zero, the
//! rule people expect from a written value (`0.5 nm` is `1 nm`, `-0.5 nm` is `-1 nm`).

#[cfg(test)]
mod tests;

/// `n / d` rounded half away from zero; `None` for `d == 0` or if the result does not fit.
pub fn div_round_half_away(n: i128, d: i128) -> Option<i128> {
    let q = n.checked_div(d)?;
    let r = n.checked_rem(d)?;
    // |r| < |d| <= 2^127, so the doubled remainder fits u128.
    if 2 * r.unsigned_abs() >= d.unsigned_abs() {
        let away = if (n < 0) == (d < 0) { 1 } else { -1 };
        q.checked_add(away)
    } else {
        Some(q)
    }
}

/// `x` rounded half away from zero; `None` for NaN, infinities and values outside `i64`.
pub fn round_f64_to_i64(x: f64) -> Option<i64> {
    // 2^63, exactly representable; every float in [-2^63, 2^63) converts exactly after rounding.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if !x.is_finite() {
        return None;
    }
    let r = libm::round(x);
    if (-LIMIT..LIMIT).contains(&r) {
        Some(r as i64)
    } else {
        None
    }
}

/// `n / d` rounded half away from zero as an `i64`; `None` for `d == 0` or if the result does not fit.
pub fn div_round_half_away_i64(n: i128, d: i128) -> Option<i64> {
    div_round_half_away(n, d).and_then(|q| i64::try_from(q).ok())
}

/// The midpoint of `a` and `b` rounded half away from zero; never overflows (the result lies between them).
pub fn midpoint_i64(a: i64, b: i64) -> i64 {
    let sum = i128::from(a) + i128::from(b);
    // Truncating division plus the remainder (-1, 0 or 1) rounds half away from zero.
    (sum / 2 + sum % 2) as i64
}

/// `floor(sqrt(n))`, exact (integer Newton iteration of the standard library, no floats).
pub fn isqrt_u128(n: u128) -> u128 {
    n.isqrt()
}

/// The exact square root of `n` if `n` is a perfect square (`None` for negative `n` and non-squares).
pub fn isqrt_exact(n: i128) -> Option<i128> {
    if n < 0 {
        return None;
    }
    let s = n.isqrt();
    (s.checked_mul(s) == Some(n)).then_some(s)
}

/// The greatest common divisor; `gcd(0, 0) = 0`.
pub fn gcd_u128(a: u128, b: u128) -> u128 {
    let (mut a, mut b) = (a, b);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
