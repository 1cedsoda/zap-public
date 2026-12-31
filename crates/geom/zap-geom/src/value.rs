//! Geometry as values (spec section 13): curves, areas and solids, what is built from them, lattice patterns and
//! solved sketches. The language calls this module; it knows no syntax and no design.
//!
//! *Coordinates* are whole nanometres. Lines and arcs are kept as such through translations, mirrors, rotations and
//! construction. The set operations and offsets run on [`crate::poly`]: arcs become chords within [`TOLERANCE`], and
//! the result says by its *slack* how far its edges may be from the true ones, which the measures account for.
//!
//! *Snapping.* A coordinate that is computed in floats (a rotation by other than quarter turns, a point on a curve, a
//! solved sketch) is rounded once, when the result is made: to the nearest nanometre, ties away from zero, which
//! keeps mirror images equal ([`snap`]). Quantities become coordinates by [`Nm::round_metres`] instead, ties to even.

mod curve;
mod cut;
mod distance;
mod drawn;
mod error;
mod outline;
mod pattern;
mod region;
mod sketch;
mod solid;
mod transform;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Bound, Interval, Nm, Point2};

use crate::poly::check_point;

pub use curve::Curve;
pub use distance::{Shape, distance};
pub use drawn::Drawn;
pub use error::GeomError;
pub use pattern::{Lattice, Pattern};
pub use region::Region;
pub use sketch::{Entity, Problem, Relation, SolvedSketch, Trouble, Written, solve_sketch};
pub use solid::{ModelFile, Point3, Solid};
pub use transform::{Axis, Motion, Turn};

/// How far chords may lie from the arc or spline they stand for, up to radii of 100 mm.
pub const TOLERANCE: Nm = Nm(1_000);

/// The tolerance for an arc: larger circles are drawn with chords in proportion.
fn tolerance(radius: f64) -> Nm {
    Nm(round_f64_to_i64(radius.abs() / 100_000.0).unwrap_or(i64::MAX)).max(TOLERANCE)
}

/// The declared rounding of a coordinate computed in floats.
pub fn snap(x: f64, y: f64) -> Result<Point2, GeomError> {
    let nm = |v: f64| round_f64_to_i64(v).map(Nm).ok_or_else(GeomError::out_of_range);
    let p = Point2::new(nm(x)?, nm(y)?);
    checked(p)
}

fn checked(p: Point2) -> Result<Point2, GeomError> {
    check_point(p)?;
    Ok(p)
}

/// A number known up to `margin`.
fn about(x: f64, margin: f64) -> Bound {
    Bound::approx(Interval::new(x - margin, x + margin))
}

#[cfg(test)]
mod tests;
