//! Integer geometry: lengths in nanometers, angles in microdegrees. Arithmetic is exact and checked; floats
//! appear only in the explicitly named `*_f64` conversions and in rotations by angles that are not quarter
//! turns.

use crate::num::math;
use crate::num::round::{div_round_half_away, midpoint_i64, round_f64_to_i64};
use crate::num::{Bound, Decimal};

#[cfg(test)]
mod tests;

/// A length or coordinate in integer nanometers. 64 bits cover a building at nanometer resolution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Nm(pub i64);

impl Nm {
    pub const ZERO: Nm = Nm(0);

    /// An exact length from a decimal in millimeters; `None` if it is not a whole number of nanometers or
    /// does not fit.
    pub fn from_mm(mm: Decimal) -> Option<Nm> {
        mm.to_scaled_i128(6).and_then(|nm| i64::try_from(nm).ok()).map(Nm)
    }

    /// The coordinate of a length in metres, to nearest with ties to even, and whether that was exact.
    /// `None` if it does not fit or is known too vaguely to name one nanometer.
    ///
    /// With [`Angle::round_degrees`] the only place where a quantity is rounded to a grid.
    pub fn round_metres(metres: &Bound) -> Option<(Nm, bool)> {
        metres
            .round_scaled(1_000_000_000)
            .map(|(nm, exact)| (Nm(nm), exact))
    }
    /// For solvers and rendering only; never stored.
    pub fn to_mm_f64(self) -> f64 {
        self.0 as f64 / 1e6
    }

    pub fn checked_add(self, other: Nm) -> Option<Nm> {
        self.0.checked_add(other.0).map(Nm)
    }

    pub fn checked_sub(self, other: Nm) -> Option<Nm> {
        self.0.checked_sub(other.0).map(Nm)
    }

    pub fn checked_neg(self) -> Option<Nm> {
        self.0.checked_neg().map(Nm)
    }

    pub fn checked_mul_i64(self, factor: i64) -> Option<Nm> {
        self.0.checked_mul(factor).map(Nm)
    }

    pub const fn from_nm(nm: i64) -> Nm {
        Nm(nm)
    }

    /// The value in nanometers.
    pub const fn get(self) -> i64 {
        self.0
    }

    /// The midpoint, rounded half away from zero like [`Point2::midpoint`].
    pub fn midpoint(self, other: Nm) -> Nm {
        Nm(midpoint_i64(self.0, other.0))
    }
}

/// An angle in integer microdegrees, so 90°, 45°, 30° and 120° are exact and rotations compose without drift.
/// Values are not normalized by arithmetic; [`Angle::normalized`] maps them into one turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Angle(pub i64);

impl Angle {
    pub const ZERO: Angle = Angle(0);
    pub const FULL_TURN: Angle = Angle(360_000_000);
    pub const RIGHT: Angle = Angle(90_000_000);

    /// An exact angle from a decimal in degrees; `None` if it is not a whole number of microdegrees or does
    /// not fit.
    pub fn from_degrees_decimal(degrees: Decimal) -> Option<Angle> {
        degrees
            .to_scaled_i128(6)
            .and_then(|ud| i64::try_from(ud).ok())
            .map(Angle)
    }

    /// The angle of a quantity in degrees, the coherent unit of angles; rounded as [`Nm::round_metres`].
    pub fn round_degrees(degrees: &Bound) -> Option<(Angle, bool)> {
        degrees
            .round_scaled(1_000_000)
            .map(|(micro, exact)| (Angle(micro), exact))
    }
    /// The same direction in `0 <= a < 360°`.
    pub fn normalized(self) -> Angle {
        Angle(self.0.rem_euclid(Angle::FULL_TURN.0))
    }

    pub fn checked_add(self, other: Angle) -> Option<Angle> {
        self.0.checked_add(other.0).map(Angle)
    }

    pub fn checked_sub(self, other: Angle) -> Option<Angle> {
        self.0.checked_sub(other.0).map(Angle)
    }

    /// The number of counter-clockwise quarter turns (`0..4`) if the angle is a multiple of 90°.
    pub fn quarter_turns(self) -> Option<u8> {
        let n = self.normalized().0;
        (n % Angle::RIGHT.0 == 0).then_some((n / Angle::RIGHT.0) as u8)
    }

    /// For solvers and rendering only. Normalized first, so large multiples of a turn lose no precision.
    pub fn to_radians_f64(self) -> f64 {
        self.normalized().0 as f64 * (core::f64::consts::PI / 180_000_000.0)
    }

    /// The inverse of [`Angle::to_radians_f64`] for solvers (from `atan2`): rounded half away from zero to
    /// whole microdegrees and normalized; `None` for NaN and infinities.
    pub fn from_radians_f64(radians: f64) -> Option<Angle> {
        if !radians.is_finite() {
            return None;
        }
        let turns = radians / core::f64::consts::TAU;
        // Reduce to less than one turn first so the scaled value stays well inside i64.
        let fraction = turns - libm::trunc(turns);
        let micro = round_f64_to_i64(fraction * Angle::FULL_TURN.0 as f64)?;
        Some(Angle(micro).normalized())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Point2 {
    pub x: Nm,
    pub y: Nm,
}

impl Point2 {
    pub const ORIGIN: Point2 = Point2 {
        x: Nm::ZERO,
        y: Nm::ZERO,
    };

    pub const fn new(x: Nm, y: Nm) -> Point2 {
        Point2 { x, y }
    }

    pub fn checked_add(self, v: Vec2) -> Option<Point2> {
        Some(Point2 {
            x: self.x.checked_add(v.x)?,
            y: self.y.checked_add(v.y)?,
        })
    }

    /// The vector from `other` to `self`.
    pub fn checked_sub(self, other: Point2) -> Option<Vec2> {
        Some(Vec2 {
            x: self.x.checked_sub(other.x)?,
            y: self.y.checked_sub(other.y)?,
        })
    }

    /// The midpoint, each coordinate rounded half away from zero when it falls on half a nanometer.
    pub fn midpoint(self, other: Point2) -> Point2 {
        Point2 {
            x: Nm(mid_i64(self.x.0, other.x.0)),
            y: Nm(mid_i64(self.y.0, other.y.0)),
        }
    }

    /// The point at `num / den` of the way from `self` to `to`, rounded half away from zero per coordinate;
    /// `None` for `den == 0` or if a result does not fit.
    pub fn lerp(self, to: Point2, num: i128, den: i128) -> Option<Point2> {
        let along = |a: Nm, b: Nm| -> Option<Nm> {
            let delta = i128::from(b.0) - i128::from(a.0);
            let step = div_round_half_away(delta.checked_mul(num)?, den)?;
            i64::try_from(i128::from(a.0).checked_add(step)?).ok().map(Nm)
        };
        Some(Point2 {
            x: along(self.x, to.x)?,
            y: along(self.y, to.y)?,
        })
    }

    /// `cross(b - a, c - a)`: positive if `a, b, c` turn counter-clockwise, negative if clockwise, zero if
    /// collinear. `None` only if the exact value leaves `i128` (coordinates near the `i64` range); use
    /// [`Point2::orientation`] for the sign, which is always exact.
    pub fn orient(a: Point2, b: Point2, c: Point2) -> Option<i128> {
        let (ux, uy) = (
            i128::from(b.x.0) - i128::from(a.x.0),
            i128::from(b.y.0) - i128::from(a.y.0),
        );
        let (vx, vy) = (
            i128::from(c.x.0) - i128::from(a.x.0),
            i128::from(c.y.0) - i128::from(a.y.0),
        );
        ux.checked_mul(vy)?.checked_sub(uy.checked_mul(vx)?)
    }

    /// The sign of [`Point2::orient`], exact for all inputs: `Greater` counter-clockwise, `Less` clockwise.
    pub fn orientation(a: Point2, b: Point2, c: Point2) -> core::cmp::Ordering {
        let (ux, uy) = (
            i128::from(b.x.0) - i128::from(a.x.0),
            i128::from(b.y.0) - i128::from(a.y.0),
        );
        let (vx, vy) = (
            i128::from(c.x.0) - i128::from(a.x.0),
            i128::from(c.y.0) - i128::from(a.y.0),
        );
        // Differences are below 2^64 in magnitude, so each product fits u128 with its sign kept apart.
        cmp_signed_products((ux, vy), (uy, vx))
    }

    /// Twice the signed area of a closed ring (shoelace; the last point connects to the first): positive
    /// counter-clockwise. `None` if the sum leaves `i128`.
    pub fn ring_area2(ring: &[Point2]) -> Option<i128> {
        let mut sum: i128 = 0;
        for (i, p) in ring.iter().enumerate() {
            let q = ring[(i + 1) % ring.len()];
            let term = Vec2::new(p.x, p.y).cross(Vec2::new(q.x, q.y));
            sum = sum.checked_add(term)?;
        }
        Some(sum)
    }
}

fn mid_i64(a: i64, b: i64) -> i64 {
    midpoint_i64(a, b)
}

/// Compares `a.0 * a.1` with `b.0 * b.1` exactly for factors below 2^64 in magnitude.
fn cmp_signed_products(a: (i128, i128), b: (i128, i128)) -> core::cmp::Ordering {
    use core::cmp::Ordering;
    let sign = |p: (i128, i128)| p.0.signum() * p.1.signum();
    let magnitude = |p: (i128, i128)| p.0.unsigned_abs() * p.1.unsigned_abs();
    let (sa, sb) = (sign(a), sign(b));
    if sa != sb {
        return sa.cmp(&sb);
    }
    match sa {
        0 => Ordering::Equal,
        1 => magnitude(a).cmp(&magnitude(b)),
        _ => magnitude(b).cmp(&magnitude(a)),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Vec2 {
    pub x: Nm,
    pub y: Nm,
}

impl Vec2 {
    pub const ZERO: Vec2 = Vec2 {
        x: Nm::ZERO,
        y: Nm::ZERO,
    };

    pub const fn new(x: Nm, y: Nm) -> Vec2 {
        Vec2 { x, y }
    }

    pub fn checked_add(self, other: Vec2) -> Option<Vec2> {
        Some(Vec2 {
            x: self.x.checked_add(other.x)?,
            y: self.y.checked_add(other.y)?,
        })
    }

    pub fn checked_sub(self, other: Vec2) -> Option<Vec2> {
        Some(Vec2 {
            x: self.x.checked_sub(other.x)?,
            y: self.y.checked_sub(other.y)?,
        })
    }

    pub fn checked_neg(self) -> Option<Vec2> {
        Some(Vec2 {
            x: self.x.checked_neg()?,
            y: self.y.checked_neg()?,
        })
    }

    /// Exact, except that it saturates at `i128::MAX` in the single case `x = y = i64::MIN` on both sides.
    pub fn dot(self, other: Vec2) -> i128 {
        let xx = i128::from(self.x.0) * i128::from(other.x.0);
        let yy = i128::from(self.y.0) * i128::from(other.y.0);
        xx.saturating_add(yy)
    }

    /// The z component of the 3D cross product; exact for all inputs.
    pub fn cross(self, other: Vec2) -> i128 {
        // Each product lies in [-(2^126 - 2^63), 2^126], so the difference stays inside i128.
        i128::from(self.x.0) * i128::from(other.y.0) - i128::from(self.y.0) * i128::from(other.x.0)
    }

    pub fn length_sq(self) -> i128 {
        self.dot(self)
    }

    /// Rotated counter-clockwise by `n` quarter turns, exactly. A coordinate of `i64::MIN` that must be
    /// negated saturates to `i64::MAX`; use [`Vec2::rotate`] to detect that.
    pub fn rotate_quarter(self, n: u8) -> Vec2 {
        let (x, y) = (self.x.0, self.y.0);
        let (x, y) = match n % 4 {
            0 => (x, y),
            1 => (y.saturating_neg(), x),
            2 => (x.saturating_neg(), y.saturating_neg()),
            _ => (y, x.saturating_neg()),
        };
        Vec2 { x: Nm(x), y: Nm(y) }
    }

    /// Rotated counter-clockwise by `a`: exact for multiples of 90° (`None` only if a coordinate of
    /// `i64::MIN` would have to be negated), otherwise computed in f64 and rounded half away from zero to whole
    /// nanometers (`None` if a result does not fit).
    pub fn rotate(self, a: Angle) -> Option<Vec2> {
        let (x, y) = (self.x.0, self.y.0);
        if let Some(n) = a.quarter_turns() {
            let (x, y) = match n {
                0 => (x, y),
                1 => (y.checked_neg()?, x),
                2 => (x.checked_neg()?, y.checked_neg()?),
                _ => (y, x.checked_neg()?),
            };
            return Some(Vec2 { x: Nm(x), y: Nm(y) });
        }
        let radians = a.to_radians_f64();
        let (sin, cos) = (math::sin(radians), math::cos(radians));
        let (fx, fy) = (x as f64, y as f64);
        let rx = round_f64_to_i64(fx * cos - fy * sin)?;
        let ry = round_f64_to_i64(fx * sin + fy * cos)?;
        Some(Vec2 { x: Nm(rx), y: Nm(ry) })
    }

    /// `self * num / den`, each coordinate rounded half away from zero; `None` for `den == 0` or overflow.
    pub fn checked_scale(self, num: i64, den: i64) -> Option<Vec2> {
        let scale = |c: Nm| -> Option<Nm> {
            let q = div_round_half_away(i128::from(c.0) * i128::from(num), i128::from(den))?;
            i64::try_from(q).ok().map(Nm)
        };
        Some(Vec2 {
            x: scale(self.x)?,
            y: scale(self.y)?,
        })
    }

    /// For solvers and rendering only.
    pub fn length_f64(self) -> f64 {
        math::hypot(self.x.0 as f64, self.y.0 as f64)
    }
}
