use std::f64::consts::PI;

use zap_base::num::math::{pow, sqrt};

use super::microstrip;
use crate::pcb::si::VACUUM_IMPEDANCE;
use crate::pcb::si::math::{elliptic_ratio, ratio_tanh_coth};

/// Exponent of the transition to the microstrip, fitted to the field solver.
const BLEND: f64 = 20.0;
/// A coplanar waveguide over a ground plane (Ghione and Naldi 1987), with the field between the flanks of the
/// strip and of the ground added for the thickness.
pub(crate) fn single(w: f64, s: f64, t: f64, h: f64, er: f64) -> (f64, f64) {
    let upper = 2.0 * elliptic_ratio(w / (w + 2.0 * s));
    let lower = 2.0 * ratio_tanh_coth(PI * w / (4.0 * h), PI * (w + 2.0 * s) / (4.0 * h));
    let flanks = 2.0 * t / s;
    // Far ground copper leaves a microstrip, which the map above does not become: it lets no field pass from
    // the top of the strip through the gap to the plane. Copper only ever adds capacitance, so both are lower
    // bounds; the larger one governs, with a smooth transition.
    let (z, e) = microstrip::single(w / h, t / h, er);
    let both = |a: f64, b: f64| pow(pow(a, BLEND) + pow(b, BLEND), 1.0 / BLEND);
    let c = VACUUM_IMPEDANCE / z;
    let air = both(upper + lower + flanks, c / sqrt(e));
    let with = both(upper + er * lower + flanks, c * sqrt(e));
    (VACUUM_IMPEDANCE / sqrt(with * air), with / air)
}
