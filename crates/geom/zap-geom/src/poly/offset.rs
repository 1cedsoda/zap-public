//! Growing and shrinking shapes, and stroking paths (track wires), through the integer mesh of
//! `i_overlay` in `MathMode::Integer`: fixed-point directions and integer trigonometry, so the result is
//! bit-identical on every platform for the pinned library version.

use core::f64::consts::PI;

use i_overlay::i_float::int::angle::Angle as TurnAngle;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::IntShapes;
use i_overlay::mesh::int::arc::ArcOptions;
use i_overlay::mesh::int::outline::offset::IntOutlineOffset;
use i_overlay::mesh::int::stroke::offset::IntStrokeOffset;
use i_overlay::mesh::int::style::{IntLineCap, IntLineJoin, IntOutlineStyle, IntStrokeStyle};
use i_overlay::mesh::math::MathMode;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Nm, Point2, Vec2};

use crate::poly::flatten::{ArcFit, circle_points, step_angle};
use crate::poly::shape::{check_length, check_point, to_int_ring};
use crate::poly::{PolyError, Shape, work};

#[cfg(test)]
mod tests;

/// How offset edges meet at a corner that opens up (a convex corner when growing, a concave one when
/// shrinking).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Join {
    /// An arc of the offset radius, flattened within the chord tolerance; the morphological offset.
    Round,
    /// Edges extended to their intersection; corners with an interior angle below `min_angle` are cut off
    /// at the miter length for that angle (`d / sin(min_angle / 2)`). `min_angle` is clamped to 5°..180°
    /// (engine rule for integer math); turns below 5° are always beveled.
    Miter { min_angle: Angle },
    /// The two offset edge ends joined by a straight segment.
    Bevel,
}

/// The end of a stroked open path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cap {
    /// A half disk: the end of a track.
    Round,
    /// Extended by half the width.
    Square,
    /// Flush with the end point.
    Butt,
}

/// How to stroke a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StrokeStyle {
    pub width: Nm,
    pub cap: Cap,
    pub join: Join,
}

impl StrokeStyle {
    /// A copper track: round caps and round joins.
    pub fn track(width: Nm) -> StrokeStyle {
        StrokeStyle {
            width,
            cap: Cap::Round,
            join: Join::Round,
        }
    }
}

/// Engine arc settings whose steps keep chords within `tolerance` of a circle of `radius`.
fn arc_options(radius: Nm, tolerance: Nm) -> Result<ArcOptions, PolyError> {
    let step = step_angle(Nm(radius.0.max(1)), tolerance)?;
    // One turn is 2^32 binary units; rounding down keeps the step at or below the bound.
    let bits = round_f64_to_i64(step / (2.0 * PI) * 4_294_967_296.0 - 0.5).unwrap_or(0);
    let lo = i64::from(ArcOptions::MIN_STEP.bits());
    let hi = i64::from(ArcOptions::MAX_STEP.bits());
    if bits < lo && radius.0 > tolerance.0 {
        // The engine cannot subdivide finer than 1/1024 turn.
        return Err(PolyError::too_many_segments(radius.0, tolerance.0));
    }
    Ok(ArcOptions {
        max_step: TurnAngle::from_bits(bits.clamp(lo, hi) as u32),
        // Full-precision rotation matrices: the angular gaps are guaranteed either way, this only makes
        // the vertices land closer to the true circle.
        rotation_precision: 32,
    })
}

/// An angle in microdegrees as an engine angle (one turn = 2^32), clamped to one half turn.
fn turn_angle(a: Angle) -> TurnAngle {
    let micro = a.0.clamp(0, Angle::FULL_TURN.0 / 2);
    let bits = (i128::from(micro) << 32) / i128::from(Angle::FULL_TURN.0);
    TurnAngle::from_bits(bits.min(i128::from(u32::MAX)) as u32)
}

fn int_join(join: Join, radius: Nm, tolerance: Nm) -> Result<IntLineJoin, PolyError> {
    Ok(match join {
        Join::Round => IntLineJoin::Round(arc_options(radius, tolerance)?),
        Join::Miter { min_angle } => IntLineJoin::Miter(turn_angle(min_angle)),
        Join::Bevel => IntLineJoin::Bevel,
    })
}

fn int_cap(cap: Cap, radius: Nm, tolerance: Nm) -> Result<IntLineCap<i64>, PolyError> {
    Ok(match cap {
        Cap::Round => IntLineCap::Round(arc_options(radius, tolerance)?),
        Cap::Square => IntLineCap::Square,
        Cap::Butt => IntLineCap::Butt,
    })
}

impl Shape {
    /// The shape grown by `delta` (shrunk if negative): outer contours move out, holes shrink. Round
    /// joins are flattened within `tolerance` with vertices on the true arc, so a round offset is at most
    /// `tolerance` (+1 nm rounding) smaller than the exact one. `tolerance` is ignored by other joins but
    /// must still be valid. Offsetting by zero returns the shape unchanged.
    pub fn offset(&self, delta: Nm, join: Join, tolerance: Nm) -> Result<Shape, PolyError> {
        check_length(delta)?;
        if tolerance.0 < 1 {
            return Err(PolyError::invalid_tolerance(tolerance.0));
        }
        if delta.0 == 0 || self.is_empty() {
            return Ok(self.clone());
        }
        let radius = Nm(delta.0.abs());
        let style = IntOutlineStyle::<i64>::new(delta.0)
            .line_join(int_join(join, radius, tolerance)?)
            .math(MathMode::Integer);
        let input: IntShapes<i64> = self.to_int();
        if input.validate_outline(&style).is_err() {
            return Err(PolyError::mesh_out_of_range());
        }
        work::did(input.iter().flatten().map(Vec::len).sum());
        let result = match input.outline(&style) {
            Ok(result) => result,
            // The engine's error type stays inside this crate (it is not part of the API).
            Err(_) => return Err(PolyError::mesh_out_of_range()),
        };
        Shape::from_int_checked(result)
    }

    /// Grown by `delta` with round joins.
    pub fn grow(&self, delta: Nm, tolerance: Nm) -> Result<Shape, PolyError> {
        self.offset(delta, Join::Round, tolerance)
    }

    /// Shrunk by `delta` with round joins.
    pub fn shrink(&self, delta: Nm, tolerance: Nm) -> Result<Shape, PolyError> {
        self.offset(
            delta
                .checked_neg()
                .ok_or_else(|| PolyError::offset_out_of_range(delta.0))?,
            Join::Round,
            tolerance,
        )
    }
}

/// The copper of a wire: the open polyline `path` stroked with `style`. Consecutive duplicate points are
/// dropped; a path that is a single point gives a disk of the stroke width (round caps) or a square
/// (square caps), nothing for butt caps. The engine strokes with radius `ceil(width / 2)`, so an odd
/// width grows by 1 nm.
pub fn stroke(path: &[Point2], style: StrokeStyle, tolerance: Nm) -> Result<Shape, PolyError> {
    stroke_impl(path, style, tolerance, false)
}

/// A closed ring stroked with `style` (an outline of the ring, e.g. a silk or keep-out border); caps do not
/// apply.
pub fn stroke_closed(ring: &[Point2], style: StrokeStyle, tolerance: Nm) -> Result<Shape, PolyError> {
    stroke_impl(ring, style, tolerance, true)
}

/// A track: `path` with `width`, round caps and round joins.
pub fn stroke_track(path: &[Point2], width: Nm, tolerance: Nm) -> Result<Shape, PolyError> {
    stroke(path, StrokeStyle::track(width), tolerance)
}

fn stroke_impl(path: &[Point2], style: StrokeStyle, tolerance: Nm, closed: bool) -> Result<Shape, PolyError> {
    check_length(style.width)?;
    if style.width.0 < 1 {
        return Err(PolyError::invalid_width(style.width.0));
    }
    if tolerance.0 < 1 {
        return Err(PolyError::invalid_tolerance(tolerance.0));
    }
    let mut points: Vec<Point2> = Vec::with_capacity(path.len());
    for &p in path {
        if points.last() != Some(&p) {
            points.push(p);
        }
    }
    if closed && points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let radius = Nm((style.width.0 + 1) / 2);
    let Some(&first) = points.first() else {
        return Err(PolyError::empty_path());
    };
    if points.len() == 1 {
        return match style.cap {
            Cap::Round => Shape::polygon(&circle_points(first, radius, tolerance, ArcFit::Inscribed)?),
            Cap::Square => {
                check_point(first)?;
                let corner = |sign: i64| {
                    first
                        .checked_add(Vec2::new(Nm(sign * radius.0), Nm(sign * radius.0)))
                        .ok_or_else(|| PolyError::coordinate_out_of_range(first.x.0, first.y.0))
                };
                Shape::rect(corner(-1)?, corner(1)?)
            }
            Cap::Butt => {
                to_int_ring(&points)?;
                Ok(Shape::empty())
            }
        };
    }
    let ring = to_int_ring(&points)?;
    let cap = int_cap(style.cap, radius, tolerance)?;
    let int_style = IntStrokeStyle::<i64>::new(style.width.0)
        .start_cap(cap.clone())
        .end_cap(cap)
        .line_join(int_join(style.join, radius, tolerance)?)
        .math(MathMode::Integer);
    let input: &[IntPoint<i64>] = &ring;
    if input.validate_stroke(&int_style).is_err() {
        return Err(PolyError::mesh_out_of_range());
    }
    work::did(input.len());
    let result = match input.stroke(&int_style, closed) {
        Ok(result) => result,
        Err(_) => return Err(PolyError::mesh_out_of_range()),
    };
    Shape::from_int_checked(result)
}
