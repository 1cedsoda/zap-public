//! Arcs and circles as polylines with a chord tolerance in nanometers.
//!
//! The number of segments comes from the tolerance: an arc of radius `r` split into steps of angle `θ`
//! deviates from its chords by the sagitta `r (1 − cos(θ/2))`, so `θ = 2 acos(1 − t/r)` keeps it at most
//! `t`. Points are computed with `zap_base::num::math` (libm) and rounded half away from zero, so the result is
//! identical on every platform; rounding adds at most 0.71 nm to the tolerance. Steps never exceed 45°,
//! so a circle has at least 8 sides.

use core::f64::consts::PI;

use zap_base::num::math;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2, Vec2};

use crate::poly::shape::{check_length, check_point};
use crate::poly::{PolyError, Shape};

#[cfg(test)]
mod tests;

/// The finest subdivision the kernel produces: more segments per full turn are refused with
/// `poly.too_many_segments` instead of silently using a coarser tolerance.
pub const MAX_SEGMENTS_PER_TURN: i64 = 1 << 16;

/// How a flattened circle relates to the true one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArcFit {
    /// Vertices on a circle one nanometer smaller, so that even after rounding they lie inside the true
    /// circle: the polygon lies inside it (copper never grows). Chords stay within `tolerance + 2 nm`.
    Inscribed,
    /// Edges outside the circle: the polygon covers it (obstacles and keep-outs never shrink).
    Circumscribed,
}

/// The largest step angle in radians whose chords stay within `tolerance` of a circle of `radius`.
pub(crate) fn step_angle(radius: Nm, tolerance: Nm) -> Result<f64, PolyError> {
    if tolerance.0 < 1 {
        return Err(PolyError::invalid_tolerance(tolerance.0));
    }
    if radius.0 < 1 {
        return Err(PolyError::invalid_radius(radius.0));
    }
    let max_step = PI / 4.0;
    if tolerance.0 >= radius.0 {
        return Ok(max_step);
    }
    let x = 1.0 - tolerance.0 as f64 / radius.0 as f64;
    let step = 2.0 * math::atan2(math::sqrt(1.0 - x * x), x);
    Ok(step.min(max_step))
}

/// Segments needed for `sweep` radians (positive), refusing a subdivision finer than
/// [`MAX_SEGMENTS_PER_TURN`].
fn segment_count(sweep: f64, radius: Nm, tolerance: Nm) -> Result<i64, PolyError> {
    let step = step_angle(radius, tolerance)?;
    // `round(q + 0.5)` is `ceil(q)` except at exact integers, where it adds one harmless segment.
    let per_turn = round_f64_to_i64(2.0 * PI / step + 0.5).unwrap_or(i64::MAX);
    if per_turn > MAX_SEGMENTS_PER_TURN {
        return Err(PolyError::too_many_segments(radius.0, tolerance.0));
    }
    Ok(round_f64_to_i64(sweep / step + 0.5).unwrap_or(1).max(1))
}

fn point_at(center: Point2, radius: f64, theta: f64) -> Result<Point2, PolyError> {
    let x = round_f64_to_i64(radius * math::cos(theta)).unwrap_or(i64::MAX);
    let y = round_f64_to_i64(radius * math::sin(theta)).unwrap_or(i64::MAX);
    let p = Point2::new(Nm(center.x.0.saturating_add(x)), Nm(center.y.0.saturating_add(y)));
    check_point(p)?;
    Ok(p)
}

/// An exact point for an angle that is a multiple of 90°, otherwise rounded like the others.
fn endpoint(center: Point2, radius: Nm, angle: Angle) -> Result<Point2, PolyError> {
    let v = Vec2::new(radius, Nm::ZERO)
        .rotate(angle)
        .ok_or_else(|| PolyError::offset_out_of_range(radius.0))?;
    let p = Point2::new(
        Nm(center.x.0.saturating_add(v.x.0)),
        Nm(center.y.0.saturating_add(v.y.0)),
    );
    check_point(p)?;
    Ok(p)
}

/// The arc around `center` from angle `start` over `sweep` (counter-clockwise if positive) as a
/// polyline with both endpoints, vertices on the circle, chords within `tolerance`.
pub fn arc_points(
    center: Point2,
    radius: Nm,
    start: Angle,
    sweep: Angle,
    tolerance: Nm,
) -> Result<Vec<Point2>, PolyError> {
    check_point(center)?;
    check_length(radius)?;
    if sweep.0 == 0 || sweep.0.unsigned_abs() > Angle::FULL_TURN.0 as u64 {
        return Err(PolyError::invalid_sweep(sweep.0));
    }
    // Not `Angle::to_radians_f64`: that normalizes and would lose the direction of a negative sweep.
    let sweep_rad = sweep.0 as f64 * (PI / 180_000_000.0);
    let n = segment_count(sweep_rad.abs(), radius, tolerance)?;
    let start_rad = start.to_radians_f64();
    let end = start
        .checked_add(sweep)
        .ok_or_else(|| PolyError::invalid_sweep(sweep.0))?;
    let r = radius.0 as f64;
    let mut points = Vec::with_capacity(n as usize + 1);
    points.push(endpoint(center, radius, start)?);
    for k in 1..n {
        points.push(point_at(center, r, start_rad + sweep_rad * k as f64 / n as f64)?);
    }
    points.push(endpoint(center, radius, end)?);
    Ok(points)
}

/// A full circle as a closed ring (counter-clockwise, starting at angle 0), chords within `tolerance`.
pub fn circle_points(
    center: Point2,
    radius: Nm,
    tolerance: Nm,
    fit: ArcFit,
) -> Result<Vec<Point2>, PolyError> {
    check_point(center)?;
    check_length(radius)?;
    let n = segment_count(2.0 * PI, radius, tolerance)?;
    let r = match fit {
        // One nanometer less than the radius covers the rounding of the vertices (at most 0.71 nm).
        ArcFit::Inscribed => radius.0 as f64 - 1.0,
        // Edge midpoints of a regular n-gon lie at `R cos(π/n)`; one more nanometer covers rounding.
        ArcFit::Circumscribed => radius.0 as f64 / math::cos(PI / n as f64) + 1.0,
    };
    (0..n)
        .map(|k| point_at(center, r, 2.0 * PI * k as f64 / n as f64))
        .collect()
}

impl Shape {
    /// A disk whose boundary lies inside the true circle, within `tolerance`.
    pub fn circle(center: Point2, radius: Nm, tolerance: Nm) -> Result<Shape, PolyError> {
        Shape::polygon(&circle_points(center, radius, tolerance, ArcFit::Inscribed)?)
    }

    /// A disk that covers the true circle, at most `tolerance` (plus 1 nm) larger.
    pub fn circle_covering(center: Point2, radius: Nm, tolerance: Nm) -> Result<Shape, PolyError> {
        Shape::polygon(&circle_points(center, radius, tolerance, ArcFit::Circumscribed)?)
    }
}
