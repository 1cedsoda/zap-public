/// The one relation vocabulary (spec section 12.3): sketches, placement, routing, schematics and bodies. The kind
/// of the subjects chooses the consumer. Implied in every facet file.

use std::units::*
use std::geometry::*
use std::layout::{Track, ImpedanceProfile}

enum RelationKind {
  dist, dist_x, dist_y, near, apart, clearance,
  parallel, perpendicular, collinear, tangent, angle, horizontal, vertical, dir,
  coincident, on, inside, outside, midpoint, concentric, fixed, same_side,
  align, symmetric, distribute, order, equal, ratio,
  compact, loop, bundle, profile,
  follow, same_length, path_length, skew, straight, bend_radius, max_vias, no_cross,
}

/// The hard part: every stated bound holds.
struct Bound { eq: Option<Any> = None, min: Option<Any> = None, max: Option<Any> = None }

fact(any) struct Relation {
  kind: RelationKind, subjects: [Subject], hard: Bound = Bound {}, prefer: Option<Prefer<Any>> = None,
  between: Option<(Anchor, Anchor)> = None, within: Option<Region> = None, options: {String: Any} = {},
}

// ---- distance ------------------------------------------------------------------------------------------------------

fn dist(a: Anchor, key b: Anchor, eq: Option<Length> = None, min: Option<Length> = None, max: Option<Length> = None) -> Relation {
  Relation { kind: dist, subjects: [a, b], hard: Bound { eq, min, max } }
}
fn dist_x(a: Anchor, key b: Anchor, eq: Option<Length> = None, min: Option<Length> = None, max: Option<Length> = None) -> Relation {
  Relation { kind: dist_x, subjects: [a, b], hard: Bound { eq, min, max } }
}
fn dist_y(a: Anchor, key b: Anchor, eq: Option<Length> = None, min: Option<Length> = None, max: Option<Length> = None) -> Relation {
  Relation { kind: dist_y, subjects: [a, b], hard: Bound { eq, min, max } }
}
fn near(a: Placeable, key b: Placeable, max: Option<Length> = None, prefer: Prefer<Length> = lower) -> Relation {
  Relation { kind: near, subjects: [a, b], hard: Bound { max }, prefer }
}
fn apart(a: Placeable, key b: Placeable, min: Option<Length> = None, prefer: Prefer<Length> = higher) -> Relation {
  Relation { kind: apart, subjects: [a, b], hard: Bound { min }, prefer }
}
fn clearance(a: Placeable, key b: Placeable, min: Length) -> Relation {
  Relation { kind: clearance, subjects: [a, b], hard: Bound { min } }
}

// ---- direction -------------------------------------------------------------------------------------------------------

fn parallel(a: Directed, key b: Directed, between: Option<(Anchor, Anchor)> = None, within: Option<Region> = None) -> Relation {
  Relation { kind: parallel, subjects: [a, b], between, within }
}
fn perpendicular(a: Directed, key b: Directed) -> Relation { Relation { kind: perpendicular, subjects: [a, b] } }
fn collinear(a: Directed, key b: Directed) -> Relation { Relation { kind: collinear, subjects: [a, b] } }
fn tangent(a: Directed, key b: Directed) -> Relation { Relation { kind: tangent, subjects: [a, b] } }
fn angle(a: Directed, key b: Directed, eq: Angle) -> Relation { Relation { kind: angle, subjects: [a, b], hard: Bound { eq } } }
fn horizontal(a: Directed) -> Relation { Relation { kind: horizontal, subjects: [a] } }
fn vertical(a: Directed) -> Relation { Relation { kind: vertical, subjects: [a] } }
fn dir(a: Directed, eq: Angle) -> Relation { Relation { kind: dir, subjects: [a], hard: Bound { eq } } }

// ---- position ----------------------------------------------------------------------------------------------------------

fn coincident(a: Anchor, key b: Anchor) -> Relation { Relation { kind: coincident, subjects: [a, b] } }
fn on(a: Anchor, key curve: Directed) -> Relation { Relation { kind: on, subjects: [a, curve] } }
fn inside(self: Placeable, key area: Region, margin: Length = 0mm) -> Relation {
  Relation { kind: inside, subjects: [self], within: area, hard: Bound { min: margin } }
}
fn outside(self: Placeable, key area: Region, margin: Length = 0mm) -> Relation {
  Relation { kind: outside, subjects: [self], within: area, hard: Bound { min: margin } }
}
fn midpoint(a: Anchor, key of: Directed) -> Relation { Relation { kind: midpoint, subjects: [a, of] } }
fn concentric(a: Anchor, key b: Anchor) -> Relation { Relation { kind: concentric, subjects: [a, b] } }
fn fixed(a: Anchor) -> Relation { Relation { kind: fixed, subjects: [a] } }
fn same_side(a: Placeable, key b: Placeable) -> Relation { Relation { kind: same_side, subjects: [a, b] } }

// ---- arrangement ---------------------------------------------------------------------------------------------------------

enum Arrangement { row, column, circle, grid }

/// A row, column, circle or grid; without `shape`, one common `axis`.
fn align(xs: [Placeable], axis: Option<Axis> = None, shape: Option<Arrangement> = None, pitch: Option<Length> = None) -> Relation {
  Relation { kind: align, subjects: xs, options: {"axis": axis, "shape": shape, "pitch": pitch} }
}
fn symmetric(a: Placeable, key b: Placeable, about: Directed) -> Relation { Relation { kind: symmetric, subjects: [a, b, about] } }
fn distribute(xs: [Placeable], axis: Axis) -> Relation { Relation { kind: distribute, subjects: xs, options: {"axis": axis} } }
fn order(xs: [Placeable], axis: Axis) -> Relation { Relation { kind: order, subjects: xs, options: {"axis": axis} } }
fn equal(a: Directed, key b: Directed) -> Relation { Relation { kind: equal, subjects: [a, b] } }
fn ratio(a: Directed, key b: Directed, eq: Ratio) -> Relation { Relation { kind: ratio, subjects: [a, b], hard: Bound { eq } } }

// ---- groups -----------------------------------------------------------------------------------------------------------------

fn compact(group: Placeable, max: Option<Area> = None, prefer: Prefer<Area> = lower) -> Relation {
  Relation { kind: compact, subjects: [group], hard: Bound { max }, prefer }
}
/// The current loop through pins, in order. A two-pin part stands for its two pins, and `(part, pin)` alone for
/// the loop part, pin, return pin of the pin's part, part.
fn loop(..at: [Placeable], max: Option<Area> = None, prefer: Prefer<Area> = lower) -> Relation {
  Relation { kind: loop, subjects: at, hard: Bound { max }, prefer }
}
fn bundle(tracks: [Track], spacing: Length = 0.2mm, order: [Track] = tracks) -> Relation {
  Relation { kind: bundle, subjects: tracks, options: {"spacing": spacing, "order": order} }
}
fn profile(tracks: [Track], key to: ImpedanceProfile) -> Relation {
  Relation { kind: profile, subjects: tracks, options: {"profile": to} }
}

// ---- tracks ---------------------------------------------------------------------------------------------------------------

fn follow(t: Track, key other: Track, offset: Length, between: Option<(Anchor, Anchor)> = None) -> Relation {
  Relation { kind: follow, subjects: [t, other], hard: Bound { eq: offset }, between }
}
fn same_length(group: [Track], tol: Length) -> Relation { Relation { kind: same_length, subjects: group, hard: Bound { max: tol } } }
/// The length of copper between two nodes or ends of one track.
fn path_length(a: Anchor, key b: Anchor, eq: Option<Length> = None, min: Option<Length> = None, max: Option<Length> = None) -> Relation {
  Relation { kind: path_length, subjects: [a, b], hard: Bound { eq, min, max } }
}
fn skew(a: Track, key b: Track, max: Length) -> Relation { Relation { kind: skew, subjects: [a, b], hard: Bound { max } } }
fn straight(t: Track, between: Option<(Anchor, Anchor)> = None, within: Option<Region> = None) -> Relation {
  Relation { kind: straight, subjects: [t], between, within }
}
fn bend_radius(t: Track, min: Length) -> Relation { Relation { kind: bend_radius, subjects: [t], hard: Bound { min } } }
fn max_vias(t: Subject, n: Int) -> Relation { Relation { kind: max_vias, subjects: [t], hard: Bound { max: n } } }
fn no_cross(a: Track, key b: Track) -> Relation { Relation { kind: no_cross, subjects: [a, b] } }
