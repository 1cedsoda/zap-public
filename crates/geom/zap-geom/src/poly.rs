//! Polygon kernel on integer coordinates: booleans, offsets, constructed copper and zones.
//!
//! Geometry is [`Shape`]: disjoint polygons with holes in integer nanometers (`zap_base::num::Nm`), always in
//! canonical form (outer rings counter-clockwise, holes clockwise, sorted), so equal regions built the same
//! way are equal values. The engine is `i_overlay` 9.3 on `i64` in integer math mode, deterministic on every
//! platform; its types do not appear in this crate's public API. Coordinates are limited to ±2^60 nm (see
//! [`MAX_COORD`]); input beyond is refused with `poly.coordinate_out_of_range`.
//!
//! Contract violations (bad tolerance, out-of-range input) are [`PolyError`]s; design findings (necks,
//! clearance, split copper, zone islands) are `zap_base::diag::Diagnostic`s.

mod boolean;
mod check;
mod construct;
mod error;
mod flatten;
mod offset;
mod patch;
mod rounded;
mod shape;
mod triangulate;
pub mod work;
mod zone;

pub use boolean::BoolOp;
pub use check::{
    CLEARANCE, MIN_WIDTH, WidthIssue, WidthIssueKind, check_clearance, check_min_width, clearance_violation,
    core_of, half_of, width_issues,
};
pub use construct::{Base, Construction, SPLIT, Step};
pub use error::{PolyError, PolyErrorKind};
pub(crate) use flatten::step_angle;
pub use flatten::{ArcFit, MAX_SEGMENTS_PER_TURN, arc_points, circle_points};
pub use offset::{Cap, Join, StrokeStyle, stroke, stroke_closed, stroke_track};
pub(crate) use patch::Edge;
pub use rounded::{Arc, Side, rounded};
pub use shape::{Contour, Location, MAX_COORD, Polygon, Rect, Shape, check_point};
pub use triangulate::Triangulation;
pub use zone::{ZONE_ISLAND, ZoneFill, fill_zone};
