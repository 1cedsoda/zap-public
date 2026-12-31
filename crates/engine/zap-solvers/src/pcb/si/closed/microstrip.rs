use std::f64::consts::{E, PI};

use zap_base::num::math::{atan, cos, exp, ln, pow, sin, sqrt};

use crate::pcb::si::VACUUM_IMPEDANCE;
use crate::pcb::si::math::{cosh, tanh};

/// Impedance of a strip of zero thickness in air, `u = w / h` (Hammerstad and Jensen, eq. 1 and 2).
fn air_impedance(u: f64) -> f64 {
    let f = 6.0 + (2.0 * PI - 6.0) * exp(-pow(30.666 / u, 0.7528));
    VACUUM_IMPEDANCE / (2.0 * PI) * ln(f / u + sqrt(1.0 + (2.0 / u) * (2.0 / u)))
}

/// Effective permittivity of a strip of zero thickness (Hammerstad and Jensen, eq. 3 to 5).
fn effective(u: f64, er: f64) -> f64 {
    let u4 = pow(u, 4.0);
    let a = 1.0 + ln((u4 + pow(u / 52.0, 2.0)) / (u4 + 0.432)) / 49.0 + ln(1.0 + pow(u / 18.1, 3.0)) / 18.7;
    let b = 0.564 * pow((er - 0.9) / (er + 3.0), 0.053);
    0.5 * (er + 1.0) + 0.5 * (er - 1.0) * pow(1.0 + 10.0 / u, -a * b)
}

/// What a thickness adds to the width, both over `h`: in air and on the substrate (eq. 6 and 7).
fn widening(u: f64, t: f64, er: f64) -> (f64, f64) {
    if t <= 0.0 {
        return (0.0, 0.0);
    }
    let coth = 1.0 / tanh(sqrt(6.517 * u));
    let air = t / PI * ln(1.0 + 4.0 * E / (t * coth * coth));
    (air, 0.5 * (1.0 + 1.0 / cosh(sqrt(er - 1.0))) * air)
}

/// A single microstrip; `u = w / h`, `t` is the thickness over `h`.
pub(crate) fn single(u: f64, t: f64, er: f64) -> (f64, f64) {
    let (air, mixed) = widening(u, t, er);
    let z = air_impedance(u + mixed);
    let e = effective(u + mixed, er);
    let ratio = air_impedance(u + air) / z;
    (z / sqrt(e), e * ratio * ratio)
}

/// The effective permittivity under a cover. `u` is the width and `c` the height of the cover's top over the
/// substrate, both over `h`.
///
/// Without a cover it is [`effective`]; with one that fills the space it is `cover · effective(er / cover)`,
/// because scaling every permittivity scales the capacitance. How far a real cover has come from the one to the
/// other follows from Svacina's conformal map: one minus his filling factor of the air above, relative to that
/// without a cover.
pub(crate) fn covered(u: f64, c: f64, e: f64, er: f64, cover: f64) -> f64 {
    let wide = u + 2.0 / PI * ln(17.08 * (0.5 * u + 0.92));
    let above = |c: f64| {
        let v = 2.0 / PI * atan(PI * c / (0.5 * PI * wide - 2.0));
        let angle = 0.5 * PI * v;
        (1.0 - v) * ln(PI * wide * cos(angle) / (PI * (0.5 + c) + angle) + sin(angle))
    };
    let filled = 1.0 - above(c) / above(0.0);
    let full = cover * effective(u, er / cover);
    e + (full - effective(u, er)) * filled
}

/// An edge-coupled pair of zero thickness, even and odd mode; `u = w / h`, `g = gap / h` (Kirschning and Jansen,
/// static part).
fn pair_thin(u: f64, g: f64, er: f64) -> [(f64, f64); 2] {
    let e = effective(u, er);
    let z = air_impedance(u) / sqrt(e);

    let v = u * (20.0 + g * g) / (10.0 + g * g) + g * exp(-g);
    let even = effective(v, er);
    let a = 0.7287 * (e - 0.5 * (er + 1.0)) * (1.0 - exp(-0.179 * u));
    let b = 0.747 * er / (0.15 + er);
    let c = b - (b - 0.207) * exp(-0.414 * u);
    let d = 0.593 + 0.694 * exp(-0.562 * u);
    let odd = (0.5 * (er + 1.0) + a - e) * exp(-c * pow(g, d)) + e;

    // ln(g^10 / (1 + (g / m)^10)), kept finite for any g.
    let tenth = |m: f64| -ln(pow(g, -10.0) + pow(m, -10.0));
    let q1 = 0.8695 * pow(u, 0.194);
    let q2 = 1.0 + 0.7519 * g + 0.189 * pow(g, 2.31);
    let q3 = 0.1975 + pow(16.6 + pow(8.4 / g, 6.0), -0.387) + tenth(3.4) / 241.0;
    let q4 = 2.0 * q1 / q2 / (exp(-g) * pow(u, q3) + (2.0 - exp(-g)) * pow(u, -q3));
    let q5 = 1.794 + 1.14 * ln(1.0 + 0.638 / (g + 0.517 * pow(g, 2.43)));
    let q6 = 0.2305 + tenth(5.8) / 281.3 + ln(1.0 + 0.598 * pow(g, 1.154)) / 5.1;
    let q7 = (10.0 + 190.0 * g * g) / (1.0 + 82.3 * g * g * g);
    let q8 = exp(-6.5 - 0.95 * ln(g) - pow(g / 0.15, 5.0));
    let q9 = ln(q7) * (q8 + 1.0 / 16.5);
    let q10 = q4 - q5 / q2 * exp(ln(u) * q6 * pow(u, -q9));

    // The published constant is 377 Ω, and the fit was made with it.
    let of = |mode: f64, q: f64| (z * sqrt(e / mode) / (1.0 - z / 377.0 * sqrt(e) * q), mode);
    [of(even, q4), of(odd, q10)]
}

/// An edge-coupled pair, even and odd mode. The thickness widens the strips as for a single one, less on the
/// inner edge in the even mode (Jansen 1978), and adds the field between the inner flanks to the odd mode.
pub(crate) fn pair(u: f64, g: f64, t: f64, er: f64) -> [(f64, f64); 2] {
    if t <= 0.0 {
        return pair_thin(u, g, er);
    }
    let widened = |er: f64, widen: f64| {
        let flank = 2.0 * t / (g * er);
        pair_thin(u + widen * (1.0 - 0.5 * exp(-0.69 * widen / flank)), g, er)
    };
    let (air, mixed) = widening(u, t, er);
    let (thin, in_air) = (widened(er, mixed), widened(1.0, air));
    // As for a single strip, the permittivity follows from the ratio of the impedances in air.
    let thick = |i: usize| {
        let z = thin[i].0;
        (z, in_air[i].0 * in_air[i].0 / (z * z))
    };
    // The flanks face each other through air. Capacitances over the vacuum permittivity.
    let (z, e) = thick(1);
    let wall = 2.0 * t / g;
    let c = VACUUM_IMPEDANCE / z;
    let (with, air) = (c * sqrt(e) + wall, c / sqrt(e) + wall);
    [thick(0), (VACUUM_IMPEDANCE / sqrt(with * air), with / air)]
}
