//! When a meander monopole resonates.
//!
//! The model of the meander-line literature, by inductance: a quarter-wave monopole and a shorter, folded one of the
//! same resonance have the same total inductance. The folded one has that of a straight strip as long as the spine,
//! and per turn that of a two-wire line of half the depth, shorted by the piece between two runs:
//!
//! `S (ln(8 S / b) - 1) + 2 N / k * ln(2 p / b) * tan(k d / 2) = l/4 (ln(2 l / b) - 1)`
//!
//! with the spine `S`, the wavelength `l` on the board and `k = 2 pi / l`, `N` turns at the pitch `p` of the depth
//! `d`, and the wire diameter `b` that a strip of the width `w` stands for, `w / 2`. (Both sides are those of the
//! dipole with its image, divided by the same factor.) Without turns it says `S = l / 4`.
//!
//! The board counts as a dielectric half space, `(1 + er) / 2`; a thin board slows the wave less, so the real
//! resonance lies above the estimate.
//!
//! Lengths are in nanometres.

use core::f64::consts::{PI, TAU};

use zap_guest::num::math::{ln, sqrt, tan};

/// Metres per second, times nanometres per metre.
const LIGHT: f64 = 299_792_458.0 * 1e9;

/// Halvings of an interval: more than a float has digits, so the result does not depend on where it started.
const STEPS: usize = 100;

/// On a board of the permittivity `er`.
pub fn wavelength(frequency: f64, er: f64) -> f64 {
    LIGHT / frequency / sqrt((1.0 + er) / 2.0)
}

pub fn frequency(wavelength: f64, er: f64) -> f64 {
    LIGHT / wavelength / sqrt((1.0 + er) / 2.0)
}

/// The zero of an increasing function.
fn zero(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    for _ in 0..STEPS {
        let mid = lo + (hi - lo) / 2.0;
        if f(mid) < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo + (hi - lo) / 2.0
}

#[derive(Clone, Copy, Debug)]
pub struct Meander {
    pub spine: f64,
    pub turns: f64,
    pub pitch: f64,
    pub width: f64,
    /// How far the runs reach across the spine, from middle to middle.
    pub depth: f64,
}

impl Meander {
    /// The inductance that is missing to a resonance at `wave`; below zero while the meander is too short.
    fn excess(&self, wave: f64) -> f64 {
        let b = self.width / 2.0;
        let k = TAU / wave;
        let straight = self.spine * (ln(8.0 * self.spine / b) - 1.0);
        let folded = 2.0 * self.turns / k * ln(2.0 * self.pitch / b) * tan(k * self.depth / 2.0);
        straight + folded - wave / 4.0 * (ln(2.0 * wave / b) - 1.0)
    }

    /// The depth that resonates at `wave`, at most `reach`: none if the spine alone is long enough.
    pub fn depth_for(&self, wave: f64, reach: f64) -> f64 {
        let at = |depth| Meander { depth, ..*self }.excess(wave);
        // The stubs become a quarter wave long at half a wave of depth, where the tangent has its pole.
        let most = reach.min(wave / 2.0 * 0.99);
        if at(0.0) >= 0.0 {
            0.0
        } else if at(most) <= 0.0 {
            most
        } else {
            zero(0.0, most, at)
        }
    }

    pub fn wavelength(&self) -> f64 {
        // From the pole of the tangent, or half a wave of spine, to far more than the length of the copper.
        let least = (2.0 * self.spine).max(self.depth * PI / 1.57);
        let most = 100.0 * (self.spine + self.turns * self.depth);
        zero(least, most, |wave| -self.excess(wave))
    }
}
