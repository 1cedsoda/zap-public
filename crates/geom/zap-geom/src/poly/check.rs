//! Geometric checks on finished copper: minimum width (necks) and clearance between two shapes. The
//! helpers return data; the `check_*` wrappers turn it into findings (`zap_base::diag::Diagnostic`).

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::{Nm, Point2};

use crate::board::near::{Rings, area_of_shape, grown};
use crate::poly::offset::Join;
use crate::poly::shape::Rect;
use crate::poly::{PolyError, Polygon, Shape};

#[cfg(test)]
mod tests;

/// A piece of copper narrower than the required width somewhere.
pub const MIN_WIDTH: Code = Code("poly.min_width");
/// Two shapes closer than the required clearance.
pub const CLEARANCE: Code = Code("poly.clearance");

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WidthIssueKind {
    /// Shrinking by half the width removes the piece entirely: it is narrower everywhere.
    TooThin,
    /// Shrinking by half the width splits the piece into `parts`: it has a neck.
    Neck { parts: usize },
}

/// One connected piece of a shape that fails the width test.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WidthIssue {
    /// Index into [`Shape::polygons`].
    pub piece: usize,
    pub bbox: Rect,
    pub kind: WidthIssueKind,
}

/// The pieces of `shape` that are narrower than `min_width`, by the shrink-by-half test: each piece is
/// shrunk by just under `min_width / 2` (round joins within `tolerance`); a piece that vanishes is too thin,
/// one that falls apart has a neck.
///
/// Approximate in two ways: a thin spur that ends freely (a dead-end finger) just disappears in the shrink
/// without changing the piece count and is not reported; and a strip up to 10 nm narrower than `min_width` still passes,
/// through the shrink by just under half and vertex rounding. `min_width` must be at least 4 nm.
pub fn width_issues(shape: &Shape, min_width: Nm, tolerance: Nm) -> Result<Vec<WidthIssue>, PolyError> {
    // Below 4 nm the shrink by just under half would be zero and nothing would ever be reported.
    if min_width.0 < 4 {
        return Err(PolyError::invalid_width(min_width.0));
    }
    let half = half_of(min_width);
    let mut issues = Vec::new();
    for (piece, polygon) in shape.polygons().iter().enumerate() {
        let single = Shape::from_polygon(polygon.clone());
        let Some(bbox) = single.bbox() else {
            continue;
        };
        let parts = core_of(&single, half, tolerance)?.polygons().len();
        let kind = match parts {
            0 => WidthIssueKind::TooThin,
            1 => continue,
            parts => WidthIssueKind::Neck { parts },
        };
        issues.push(WidthIssue { piece, bbox, kind });
    }
    Ok(issues)
}

/// What [`width_issues`] shrinks by: just under half, so a strip of exactly `min_width` keeps a core and passes. The core is
/// several nanometers thick, since one of 2 nm falls apart when its corners are rounded to whole ones.
pub fn half_of(min_width: Nm) -> Nm {
    Nm((min_width.0 / 2 - 4).max(1))
}

/// How far rounding to whole nanometers may bring a corner of a core nearer to the edge than it was shrunk by.
const ROUNDED: i64 = 2;

/// `shape` shrunk by `half`, without what is left over although it is not that deep in the shape.
///
/// There are two such leftovers, both far smaller than `tolerance` times `half`. The shrink goes around a corner in chords
/// up to `tolerance` inside the arc, and where the chords of two corners meet, a triangle can stay between them. And at an
/// edge of some nanometers the engine may leave a triangle on the edge itself. Taken for a part of the core, either is a
/// neck where the copper is wide, or grows back into a disc.
pub fn core_of(shape: &Shape, half: Nm, tolerance: Nm) -> Result<Shape, PolyError> {
    let core = shape.shrink(half, tolerance)?;
    let large = 2 * i128::from(tolerance.0) * i128::from(half.0);
    let is_deep = |part: &Polygon| {
        // A corner of a triangle between chords can lie on the arc, and the engine makes its own with finer arcs too.
        part.double_area() > large
            || reaches(shape, part, half.0 - ROUNDED) && is_left(shape, part, half, tolerance)
    };
    let deep: Vec<bool> = core.polygons().iter().map(is_deep).collect();
    if !deep.contains(&false) {
        return Ok(core);
    }
    Ok(core.retained(|i| deep.get(i).copied().unwrap_or(true)))
}

/// How much finer arcs are where a part may be there only because of their chords.
const FINER: i64 = 25;

/// Whether some of `part` is left if `shape` is shrunk by `half` with finer arcs.
fn is_left(shape: &Shape, part: &Polygon, half: Nm, tolerance: Nm) -> bool {
    let part = Shape::from_polygon(part.clone());
    // Beyond that the shape does not matter to the part.
    let (x0, y0, x1, y1) = grown(area_of_shape(&part), 2 * (half.0 + tolerance.0));
    let around = Shape::rect(Point2::new(Nm(x0), Nm(y0)), Point2::new(Nm(x1), Nm(y1)));
    let finer = Nm((tolerance.0 / FINER).max(1));
    let there = around.and_then(|around| Rings::of(shape).intersection(&around).shrink(half, finer));
    // Where arcs cannot be finer the first answer holds.
    there.map_or(true, |there| there.overlaps(&part))
}

/// Whether a corner of `part` is at least `depth` away from every edge of `shape`.
fn reaches(shape: &Shape, part: &Polygon, depth: i64) -> bool {
    let is_clear = |p: &Point2| {
        shape.rings().all(|ring| {
            let points = ring.points();
            let next = points.iter().cycle().skip(1);
            points
                .iter()
                .zip(next)
                .all(|(a, b)| !is_nearer(*p, *a, *b, depth))
        })
    };
    part.outer().points().iter().any(is_clear)
}

/// Whether `p` is nearer than `than` to the segment from `a` to `b`.
fn is_nearer(p: Point2, a: Point2, b: Point2, than: i64) -> bool {
    let beside =
        |p: i64, a: i64, b: i64| p < a.min(b).saturating_sub(than) || p > a.max(b).saturating_add(than);
    if beside(p.x.0, a.x.0, b.x.0) || beside(p.y.0, a.y.0, b.y.0) {
        return false;
    }
    let from = |a: Point2, b: Point2| {
        let of = |a: Nm, b: Nm| i128::from(b.0) - i128::from(a.0);
        (of(a.x, b.x), of(a.y, b.y))
    };
    let square = |(x, y): (i128, i128)| x.saturating_mul(x).saturating_add(y.saturating_mul(y));
    let limit = i128::from(than) * i128::from(than);
    let (along, to) = (from(a, b), from(a, p));
    let (length, at) = (square(along), along.0 * to.0 + along.1 * to.1);
    if at <= 0 {
        return square(to) < limit;
    }
    if at >= length {
        return square(from(b, p)) < limit;
    }
    let across = along.0 * to.1 - along.1 * to.0;
    across.saturating_mul(across) < limit.saturating_mul(length)
}

/// [`width_issues`] as error findings at `span`.
pub fn check_min_width(
    shape: &Shape,
    min_width: Nm,
    tolerance: Nm,
    span: Span,
) -> Result<Vec<Diagnostic>, PolyError> {
    Ok(width_issues(shape, min_width, tolerance)?
        .into_iter()
        .map(|issue| {
            let what = match issue.kind {
                WidthIssueKind::TooThin => "is narrower than".to_owned(),
                WidthIssueKind::Neck { parts } => {
                    format!("has a neck (it falls into {parts} parts) narrower than")
                }
            };
            Diagnostic::error(
                MIN_WIDTH,
                span,
                format!(
                    "copper piece {} {what} the minimum width of {} nm, within {}",
                    issue.piece,
                    min_width.0,
                    describe_rect(&issue.bbox)
                ),
            )
        })
        .collect())
}

/// Where `b` comes closer to `a` than `required`: `b` intersected with `a` grown by `required` (round
/// joins). Empty if the clearance holds; shapes that overlap violate any clearance. Touching the grown
/// boundary exactly is no violation. The grown arcs lie inside the true ones by up to `tolerance`, so a
/// violation shallower than that can be missed; [`crate::poly::fill_zone`] grows obstacles by the extra
/// tolerance so its own results always pass.
pub fn clearance_violation(a: &Shape, b: &Shape, required: Nm, tolerance: Nm) -> Result<Shape, PolyError> {
    if required.0 <= 0 {
        return Ok(a.intersection(b));
    }
    Ok(a.offset(required, Join::Round, tolerance)?.intersection(b))
}

/// [`clearance_violation`] as one error finding per violating region, at `span`.
pub fn check_clearance(
    a: &Shape,
    b: &Shape,
    required: Nm,
    tolerance: Nm,
    span: Span,
) -> Result<Vec<Diagnostic>, PolyError> {
    let violation = clearance_violation(a, b, required, tolerance)?;
    Ok(violation
        .polygons()
        .iter()
        .filter_map(|p| Shape::from_polygon(p.clone()).bbox())
        .map(|bbox| {
            Diagnostic::error(
                CLEARANCE,
                span,
                format!(
                    "copper is closer than the clearance of {} nm, within {}",
                    required.0,
                    describe_rect(&bbox)
                ),
            )
        })
        .collect())
}

pub(crate) fn describe_rect(r: &Rect) -> String {
    format!(
        "({}, {})..({}, {}) nm",
        r.min.x.0, r.min.y.0, r.max.x.0, r.max.y.0
    )
}
