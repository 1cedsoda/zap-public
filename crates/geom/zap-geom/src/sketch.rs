//! 2D sketch geometry: entities, anchors, construction geometry, constraints.
//!
//! This crate is the data model and the pure geometry of the sketcher (`docs/07-layout.typ`, "Sketch
//! geometry"). Coordinates are integer nanometers ([`Nm`]), angles integer microdegrees ([`Angle`]). Values
//! that are not representable exactly (an anchor at an angle that is not a multiple of 90°, an intersection
//! point) are rounded to whole nanometers half away from zero, through `zap_base::num::round`; `zap_base::num` owns the
//! generic vector, angle and rounding arithmetic, this crate only sketch-specific helpers. The geometry
//! solver is `zap_geom::solve`; this crate prepares it with the constraint vocabulary, reference validation and
//! degree-of-freedom counting.

mod arith;

mod anchor;
mod constraint;
mod derived;
mod entity;
mod frame;
mod model;
mod validate;
mod value;

pub use anchor::{AnchorFailure, AnchorRole, Compass, CornerSel, EdgePart, EdgeSel};
pub use constraint::{Axis, Constraint, ConstraintKind, Pattern, Ref, Target};
pub use derived::{intersect, nearest, offset, project};
pub use entity::{
    Arc, BBox, Circle, Ellipse, Entity, EntityKind, Point, Polygon, Polyline, Ray, Rect, RoundRect, Segment,
    Slot, TextBox,
};
pub use frame::Frame;
pub use model::{DofReport, ResolveFailure, Resolved, Sketch, SketchEntity, valid_name};
pub use validate::codes;
pub use value::{AnchorValue, Dir, Line, ValueKind};

pub use zap_base::num::{Angle, Nm, Point2, Vec2};
