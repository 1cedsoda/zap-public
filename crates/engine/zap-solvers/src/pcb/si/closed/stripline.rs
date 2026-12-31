use std::f64::consts::{LN_2, PI};

use zap_base::num::math::{cos, exp, ln, pow, sin, sqrt};

use crate::pcb::si::VACUUM_IMPEDANCE;
use crate::pcb::si::math::{ratio_tanh, ratio_tanh_coth, ratio_tanh_tanh};

/// Capacitance over the vacuum permittivity of a strip centred in air between planes `b` apart (Wheeler 1978;
/// Cohn's exact form for zero thickness).
fn centred(w: f64, t: f64, b: f64) -> f64 {
    let x = t / b;
    if x <= 0.0 {
        return 4.0 * ratio_tanh(PI * w / (2.0 * b));
    }
    let m = 2.0 / (1.0 + 2.0 / 3.0 * x / (1.0 - x));
    let widen = x / (PI * (1.0 - x))
        * (1.0 - 0.5 * ln(pow(x / (2.0 - x), 2.0) + pow(0.0796 * x / (w / b + 1.1 * x), m)));
    let r = 1.0 / (w / (b - t) + widen);
    let y = 8.0 / PI * r;
    VACUUM_IMPEDANCE / (30.0 * ln(1.0 + 4.0 / PI * r * (y + sqrt(y * y + 6.27))))
}

/// Fringing capacitance of one edge to one plane (Cohn 1954, eq. 2).
fn fringe(x: f64) -> f64 {
    if x <= 0.0 {
        return 2.0 * LN_2 / PI;
    }
    let r = 1.0 / (1.0 - x);
    (2.0 * r * ln(r + 1.0) - (r - 1.0) * ln(r * r - 1.0)) / PI
}

/// What the second strip of a thin pair centred in air adds to the capacitance of one, in the even (negative)
/// and the odd mode (Cohn 1955, eq. 2 to 7, exact).
fn coupling(w: f64, s: f64, b: f64) -> [f64; 2] {
    let (a, c) = (PI * w / (2.0 * b), PI * (w + s) / (2.0 * b));
    let alone = centred(w, 0.0, b);
    [ratio_tanh_tanh(a, c), ratio_tanh_coth(a, c)].map(|k| 4.0 * k - alone)
}

/// Heights and permittivities below and above the strip.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sides {
    pub(crate) below: (f64, f64),
    pub(crate) above: (f64, f64),
}

/// What an off-centre strip holds beyond [`halves`], from the two limits that are known exactly: the fringing
/// field of a half-infinite strip between planes at the distances `d` and `b - d` (for a wide strip, both
/// edges), and that of a thin wire in the same place (for a narrow one).
fn off_centre(w: f64, sides: Sides, t: f64) -> f64 {
    let b = sides.below.0 + sides.above.0 + t;
    let d = (sides.below.0 + 0.5 * t) / b;
    let edge = (ln(1.0 / (1.0 - d)) / d + ln(1.0 / d) / (1.0 - d)) / PI;
    let wide = 2.0 * (edge - 4.0 * LN_2 / PI);
    let halves = 0.5 * (centred(w, 0.0, 2.0 * d * b) + centred(w, 0.0, 2.0 * (1.0 - d) * b));
    let narrow = centred(w, 0.0, b * sin(PI * d)) - halves;
    if wide <= 0.0 || narrow <= 0.0 {
        return 0.0;
    }
    // The smaller one governs, with a smooth transition.
    pow(pow(wide, -4.0) + pow(narrow, -4.0), -0.25)
}

/// An off-centre strip holds, towards each plane, half the capacitance of a strip centred at that distance
/// (Wadell), and `extra` through both.
fn halves(sides: Sides, below: f64, above: f64, extra: f64) -> (f64, f64) {
    let air = 0.5 * (below + above) + extra;
    let with =
        0.5 * (below * sides.below.1 + above * sides.above.1 + extra * (sides.below.1 + sides.above.1));
    (VACUUM_IMPEDANCE / sqrt(with * air), with / air)
}

pub(crate) fn single(w: f64, t: f64, sides: Sides) -> (f64, f64) {
    let of = |h: f64| centred(w, t, 2.0 * h + t);
    halves(
        sides,
        of(sides.below.0),
        of(sides.above.0),
        off_centre(w, sides, t),
    )
}

/// Even and odd mode.
pub(crate) fn pair(w: f64, s: f64, t: f64, sides: Sides) -> [(f64, f64); 2] {
    let of = |h: f64| centred(w, t, 2.0 * h + t);
    let (below, above) = (of(sides.below.0), of(sides.above.0));
    let extra = off_centre(w, sides, t);
    // The second strip counts as for a pair centred between planes so close that a thin wire has the
    // capacitance it has here, corrected by the ratio of the mutual potentials of two thin wires. Beyond a gap
    // of 1.5 of that distance the coupling has its asymptotic shape, and the wires alone describe its decay.
    let b = sides.below.0 + sides.above.0 + t;
    let turn = 2.0 * PI * (sides.below.0 + 0.5 * t) / b;
    let near = b * sin(0.5 * turn);
    let mutual = |s: f64, b: f64, turn: f64| {
        // ln((cosh x - cos φ) / (cosh x - 1)), without cancellation or overflow.
        let e = exp(-PI * s / b);
        ln(1.0 + 2.0 * e * (1.0 - cos(turn)) / ((1.0 - e) * (1.0 - e)))
    };
    let shape = s.min(1.5 * near);
    let ratio = mutual(s, b, turn) / mutual(shape, near, PI);
    let [even, odd] = coupling(w, shape, near).map(|c| ratio * c);

    // The influence of the thickness (Cohn 1955, eq. 18, 20 and 22).
    let (f0, f) = (fringe(0.0), fringe(t / near));
    let even = f / f0 * even;
    let odd = {
        // Cohn gives the first for wide gaps, the second for narrow ones, and changes over at s = 5 t. Each
        // falls short on the other's side, so the larger one governs at every gap, with a smooth transition
        // (fitted to the field solver) in place of his step.
        let alone = 0.5 * (below + above) + extra;
        let far = alone + f / f0 * odd;
        let close = alone + odd - 2.0 * (f - f0) + 2.0 * t / s;
        let width = 1.2 * (f - f0);
        let step = if width > 0.0 {
            width * exp(-(far - close).abs() / width)
        } else {
            0.0
        };
        far.max(close) + step - alone
    };
    [even, odd].map(|c| halves(sides, below, above, extra + c))
}
