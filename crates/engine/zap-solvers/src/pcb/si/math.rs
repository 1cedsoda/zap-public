//! Hyperbolic functions and complete elliptic integrals, in the forms the conformal maps need.

use std::f64::consts::{LN_2, PI};

use zap_base::num::math::{exp, ln, sqrt};

pub(super) fn cosh(x: f64) -> f64 {
    0.5 * (exp(x) + exp(-x))
}

pub(super) fn tanh(x: f64) -> f64 {
    let e = exp(-2.0 * x.abs());
    (1.0 - e) / (1.0 + e) * x.signum()
}

/// `ln cosh x`, without overflow.
fn ln_cosh(x: f64) -> f64 {
    let x = x.abs();
    x + ln(1.0 + exp(-2.0 * x)) - LN_2
}

/// `ln sinh x` for `x > 0`, without overflow.
fn ln_sinh(x: f64) -> f64 {
    x + ln(1.0 - exp(-2.0 * x)) - LN_2
}

/// The arithmetic-geometric mean; it converges quadratically, twelve steps reach the last bit from any start
/// used here.
fn agm(mut a: f64, mut b: f64) -> f64 {
    for _ in 0..12 {
        (a, b) = (0.5 * (a + b), sqrt(a * b));
    }
    a
}

/// `K(k) / K(k')` from the logarithms of the modulus and of the complementary modulus. Both are given because
/// one cannot be recovered from the other once it is within rounding of 1. `K(k) = π / (2 agm(1, k'))`.
fn ratio(ln_k: f64, ln_kc: f64) -> f64 {
    // K(k) -> ln(4 / k') and K(k') -> π/2 as k' -> 0; the next term is of order k'^2.
    if ln_kc < -18.0 {
        return 2.0 / PI * (2.0 * LN_2 - ln_kc);
    }
    if ln_k < -18.0 {
        return PI / 2.0 / (2.0 * LN_2 - ln_k);
    }
    agm(1.0, exp(ln_k)) / agm(1.0, exp(ln_kc))
}

/// `K(k) / K(k')` for a plain modulus in `(0, 1)`.
pub(super) fn elliptic_ratio(k: f64) -> f64 {
    ratio(ln(k), 0.5 * ln((1.0 - k) * (1.0 + k)))
}

/// `K(k) / K(k')` for `k = tanh a`.
pub(super) fn ratio_tanh(a: f64) -> f64 {
    ratio(ln_sinh(a) - ln_cosh(a), -ln_cosh(a))
}

/// `K(k) / K(k')` for `k = tanh a · tanh c`.
pub(super) fn ratio_tanh_tanh(a: f64, c: f64) -> f64 {
    let denominator = ln_cosh(a) + ln_cosh(c);
    ratio(
        ln_sinh(a) + ln_sinh(c) - denominator,
        0.5 * (ln_cosh(c - a) + ln_cosh(c + a)) - denominator,
    )
}

/// `K(k) / K(k')` for `k = tanh a / tanh c`, `a < c`.
pub(super) fn ratio_tanh_coth(a: f64, c: f64) -> f64 {
    let denominator = ln_cosh(a) + ln_sinh(c);
    ratio(
        ln_sinh(a) + ln_cosh(c) - denominator,
        0.5 * (ln_sinh(c - a) + ln_sinh(c + a)) - denominator,
    )
}
