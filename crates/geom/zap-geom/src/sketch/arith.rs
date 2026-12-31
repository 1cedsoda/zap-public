//! Sketch-specific arithmetic on top of `zap_base::num`'s geometry API: placing points given in a shape's own frame
//! (with half sizes kept exact), exact rational interpolation, and curve parameters. Generic vector, angle
//! and rounding operations live in `zap_base::num`; everything here rounds through `zap_base::num::round`.

use zap_base::num::round::{div_round_half_away, round_f64_to_i64};
use zap_base::num::{Angle, Decimal, Nm, Point2, Vec2};

pub(crate) const QUARTER: i64 = Angle::RIGHT.0;
pub(crate) const TURN: i64 = Angle::FULL_TURN.0;

pub(crate) fn pt(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

pub(crate) fn vec2(x: i64, y: i64) -> Vec2 {
    Vec2 { x: Nm(x), y: Nm(y) }
}

/// A sum of angles, computed wide, as a direction in `0 <= a < 360°`.
pub(crate) fn norm_angle(a: i128) -> Angle {
    // The remainder is below one turn, so it fits i64; `zap_base::num` normalizes the sign.
    Angle((a % i128::from(TURN)) as i64).normalized()
}

/// `(sin, cos)` through `zap_base::num`'s platform-identical functions.
pub(crate) fn sin_cos(a: Angle) -> (f64, f64) {
    let r = a.normalized().to_radians_f64();
    (zap_base::num::math::sin(r), zap_base::num::math::cos(r))
}

/// The direction angle of the float vector `(x, y)`, rounded to microdegrees and normalized.
pub(crate) fn angle_of(x: f64, y: f64) -> Option<Angle> {
    let micro = zap_base::num::math::atan2(y, x) * (180_000_000.0 / core::f64::consts::PI);
    Some(norm_angle(i128::from(round_f64_to_i64(micro)?)))
}

/// `num / den` rounded half away from zero, as `i64`.
pub(crate) fn div_round(num: i128, den: i128) -> Option<i64> {
    i64::try_from(div_round_half_away(num, den)?).ok()
}

/// `origin + R(rotation) · (lx, ly) / den`. Shapes pass doubled local coordinates with `den = 2` so half
/// sizes stay exact; the result is exact for multiples of 90° and rounded on the absolute coordinate
/// otherwise.
pub(crate) fn place(origin: Point2, rotation: Angle, lx: i128, ly: i128, den: i128) -> Option<Point2> {
    let v = vec2(i64::try_from(lx).ok()?, i64::try_from(ly).ok()?);
    match rotation.quarter_turns() {
        Some(q) => {
            let r = v.rotate_quarter(q);
            let x = div_round(i128::from(origin.x.0) * den + i128::from(r.x.0), den)?;
            let y = div_round(i128::from(origin.y.0) * den + i128::from(r.y.0), den)?;
            Some(pt(x, y))
        }
        None if den == 1 => origin.checked_add(v.rotate(rotation)?),
        None => place_f(origin, rotation, lx as f64 / den as f64, ly as f64 / den as f64),
    }
}

/// `origin + R(rotation) · (fx, fy)` for an offset that is already a float; rounded.
pub(crate) fn place_f(origin: Point2, rotation: Angle, fx: f64, fy: f64) -> Option<Point2> {
    let (rx, ry) = match rotation.quarter_turns() {
        Some(q) => match q % 4 {
            0 => (fx, fy),
            1 => (-fy, fx),
            2 => (-fx, -fy),
            _ => (fy, -fx),
        },
        None => {
            let (s, c) = sin_cos(rotation);
            (fx * c - fy * s, fx * s + fy * c)
        }
    };
    Some(pt(
        round_f64_to_i64(origin.x.0 as f64 + rx)?,
        round_f64_to_i64(origin.y.0 as f64 + ry)?,
    ))
}

/// `base + dir · num / den` for a wide direction vector, rounded on the absolute coordinate.
pub(crate) fn along(base: Point2, dir: (i128, i128), num: i128, den: i128) -> Option<Point2> {
    let x = div_round(
        i128::from(base.x.0)
            .checked_mul(den)?
            .checked_add(dir.0.checked_mul(num)?)?,
        den,
    )?;
    let y = div_round(
        i128::from(base.y.0)
            .checked_mul(den)?
            .checked_add(dir.1.checked_mul(num)?)?,
        den,
    )?;
    Some(pt(x, y))
}

/// `a + (b - a) · num / den`, rounded on the absolute coordinate.
pub(crate) fn lerp(a: Point2, b: Point2, num: i128, den: i128) -> Option<Point2> {
    let d = (
        i128::from(b.x.0) - i128::from(a.x.0),
        i128::from(b.y.0) - i128::from(a.y.0),
    );
    along(a, d, num, den)
}

/// The exact vector `to - from` in `i128`, which cannot overflow.
pub(crate) fn wide_delta(from: Point2, to: Point2) -> (i128, i128) {
    (
        i128::from(to.x.0) - i128::from(from.x.0),
        i128::from(to.y.0) - i128::from(from.y.0),
    )
}

/// A curve parameter `0 <= t <= 1` as the exact fraction `(num, den)`; `None` outside the range or when the
/// decimal has more digits than `i128` can scale.
pub(crate) fn unit_param(t: Decimal) -> Option<(i128, i128)> {
    let den = 10i128.checked_pow(t.scale())?;
    let num = t.mantissa();
    if num < 0 || num > den {
        None
    } else {
        Some((num, den))
    }
}
