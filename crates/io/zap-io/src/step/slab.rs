//! The bare board: one solid per region of its own stackup and per stiffener, with the holes that go through. Folded,
//! each flat part and each bend is a product of its own in an assembly, so planes stay planes and bends are cylinders.

use std::collections::BTreeMap;

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};
use zap_geom::board::{Board, PartFootprint, WorldPlacement, slab_color, stiffener_color};
use zap_geom::layers::Side;
use zap_geom::poly::{Shape, stroke_track};
use zap_geom::stack::{BendArc, Folded, Frame};
use zap_model::Path;

use crate::step::board::{UNIT, color};
use crate::step::brep::{self, Profile, Roll, Rolled};
use crate::step::write::{Assembly, Body, Color, Occurrence, Pose, Product};
use crate::step::{codes, mesh};

/// How far the outline of a drill that is cut as a polygon may lie from its circle.
const TOLERANCE: Nm = Nm(1_000);

/// A drilled hole through the slab: what a tool of `radius` leaves on its way from `a` to `b`, the same point for a
/// round hole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Hole {
    a: Point2,
    b: Point2,
    radius: Nm,
}

type Bounds = Option<(Point2, Point2)>;

fn bbox(points: &[Point2]) -> Bounds {
    let first = points.first()?;
    Some(points.iter().fold((*first, *first), |(lo, hi), p| {
        (
            Point2::new(lo.x.min(p.x), lo.y.min(p.y)),
            Point2::new(hi.x.max(p.x), hi.y.max(p.y)),
        )
    }))
}

impl Hole {
    fn bounds(&self) -> Bounds {
        let (lo, hi) = bbox(&[self.a, self.b])?;
        let r = self.radius.0;
        Some((
            Point2::new(Nm(lo.x.0.saturating_sub(r)), Nm(lo.y.0.saturating_sub(r))),
            Point2::new(Nm(hi.x.0.saturating_add(r)), Nm(hi.y.0.saturating_add(r))),
        ))
    }

    fn profile(&self, z: Nm) -> Profile {
        Profile::Round {
            a: [self.a.x.0, self.a.y.0, z.0],
            b: [self.b.x.0, self.b.y.0, z.0],
            radius: self.radius.0,
        }
    }

    fn shape(&self) -> Option<Shape> {
        let round = self.a == self.b;
        let made = if round {
            Shape::circle(self.a, self.radius, TOLERANCE)
        } else {
            stroke_track(&[self.a, self.b], Nm(self.radius.0.saturating_mul(2)), TOLERANCE)
        };
        made.ok()
    }

    /// Whether every point of the segment `p`-`q` is farther than `reach` from the way of the tool.
    fn is_clear(&self, p: Point2, q: Point2, reach: Nm) -> bool {
        let side = |a, b, c| Point2::orientation(a, b, c);
        let (a, b) = (self.a, self.b);
        // Segments that only touch have an end at distance zero.
        let is_crossing = side(a, b, p) != side(a, b, q) && side(p, q, a) != side(p, q, b);
        !is_crossing
            && farther_than(a, p, q, reach)
            && farther_than(b, p, q, reach)
            && farther_than(p, a, b, reach)
            && farther_than(q, a, b, reach)
    }

    /// Whether the hole is on one side of the ring and does not touch it.
    fn is_clear_of(&self, ring: &[Point2]) -> bool {
        (0..ring.len()).all(|k| self.is_clear(ring[k], ring[(k + 1) % ring.len()], self.radius))
    }

    fn is_apart(&self, other: &Hole) -> bool {
        !boxes_touch(self.bounds(), other.bounds())
            || self.is_clear(other.a, other.b, Nm(self.radius.0.saturating_add(other.radius.0)))
    }

    /// Whether the hole lies in the area and touches none of its edges.
    fn is_within(&self, area: &Flat) -> bool {
        inside(self.a, &area.outer)
            && self.is_clear_of(&area.outer)
            && area
                .openings
                .iter()
                .all(|cut| !inside(self.a, cut) && self.is_clear_of(cut))
    }
}

fn boxes_touch(a: Bounds, b: Bounds) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.0.x <= b.1.x && b.0.x <= a.1.x && a.0.y <= b.1.y && b.0.y <= a.1.y,
        _ => true,
    }
}

fn i(v: Nm) -> i128 {
    i128::from(v.0)
}

/// Whether the distance from `p` to the segment `a`-`b` is greater than `r` (exact).
fn farther_than(p: Point2, a: Point2, b: Point2, r: Nm) -> bool {
    let (dx, dy) = (i(b.x) - i(a.x), i(b.y) - i(a.y));
    let (px, py) = (i(p.x) - i(a.x), i(p.y) - i(a.y));
    let len2 = dx * dx + dy * dy;
    let t = px * dx + py * dy;
    let r2 = i(r) * i(r);
    if len2 == 0 || t <= 0 {
        return px * px + py * py > r2;
    }
    if t >= len2 {
        let (qx, qy) = (i(p.x) - i(b.x), i(p.y) - i(b.y));
        return qx * qx + qy * qy > r2;
    }
    let cross = px * dy - py * dx;
    // cross² / len2 > r²; both sides stay well inside i128 for board-sized coordinates.
    cross
        .checked_mul(cross)
        .zip(r2.checked_mul(len2))
        .is_some_and(|(c, l)| c > l)
}

/// Whether `p` is inside the ring (crossing number; a point on the boundary may go either way).
fn inside(p: Point2, ring: &[Point2]) -> bool {
    let mut odd = false;
    for k in 0..ring.len() {
        let (a, b) = (ring[k], ring[(k + 1) % ring.len()]);
        if (a.y > p.y) != (b.y > p.y) {
            let side = (i(b.x) - i(a.x)) * (i(p.y) - i(a.y)) - (i(p.x) - i(a.x)) * (i(b.y) - i(a.y));
            if (side > 0) == (b.y > a.y) {
                odd = !odd;
            }
        }
    }
    odd
}

/// The drills through the whole board where they are, without duplicates: those of the placed parts' pads and of the
/// vias from its upper to its lower copper. Any other via is closed or covered on one side.
fn drills(board: &Board, parts: &[(Path, WorldPlacement, PartFootprint)]) -> Vec<Hole> {
    let mut holes = Vec::new();
    for (_, world, part) in parts {
        for pad in &part.footprint.pads {
            let Some((from, to, width)) = pad.bore() else {
                continue;
            };
            if let (Some(a), Some(b)) = (world.frame.apply_point(from), world.frame.apply_point(to)) {
                holes.push(Hole {
                    a: a.min(b),
                    b: a.max(b),
                    radius: Nm(width.0 / 2),
                });
            }
        }
    }
    for via in &board.vias {
        let copper = board.copper_at(via.at);
        let (from, to) = (via.from.min(via.to), via.from.max(via.to));
        let is_through =
            copper.first().is_none_or(|top| from <= *top) && copper.last().is_none_or(|bottom| to >= *bottom);
        if is_through {
            holes.push(Hole {
                a: via.at,
                b: via.at,
                radius: Nm(via.drill.0 / 2),
            });
        }
    }
    holes.retain(|h| h.radius.0 > 0);
    holes.sort();
    holes.dedup();
    holes
}

/// A connected area by its rings.
#[derive(Clone, Debug)]
struct Flat {
    outer: Vec<Point2>,
    openings: Vec<Vec<Point2>>,
}

impl Flat {
    /// The pieces of a shape, without the slivers that rounding leaves along a cut.
    fn all(shape: &Shape) -> Vec<Flat> {
        let wide = |p: &&zap_geom::poly::Polygon| {
            let Some((lo, hi)) = bbox(p.outer().points()) else {
                return false;
            };
            let around = i(hi.x) - i(lo.x) + i(hi.y) - i(lo.y);
            p.double_area() > 40 * around
        };
        let of = |p: &zap_geom::poly::Polygon| Flat {
            outer: p.outer().points().to_vec(),
            openings: p.holes().iter().map(|h| h.points().to_vec()).collect(),
        };
        shape.polygons().iter().filter(wide).map(of).collect()
    }

    fn shape(&self) -> Shape {
        let mut rings = vec![self.outer.clone()];
        rings.extend(self.openings.iter().cloned());
        Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty())
    }
}

/// One plate of the bare board.
struct Plate {
    name: String,
    color: Color,
    area: Vec<Flat>,
    from: Nm,
    to: Nm,
}

fn plates(board: &Board) -> Vec<Plate> {
    let outline = Flat {
        outer: board.outline.outer.clone(),
        openings: board.outline.holes.clone(),
    };
    let stack = board.stack();
    let whole = outline.shape();
    let divided = board.is_divided();
    let (mut out, mut glued) = (Vec::new(), Vec::new());
    for (index, region) in stack.regions.iter().enumerate() {
        let low = stack.offset(index);
        let high = Nm(low.0.saturating_add(region.stack.stackup().thickness().0));
        let area = if divided {
            Flat::all(&region.area.intersection(&whole))
        } else {
            vec![outline.clone()]
        };
        let name = if divided {
            region.name.clone()
        } else {
            "board".to_owned()
        };
        for (k, plate) in region.stiffeners.iter().enumerate() {
            let thickness = plate.thickness.0;
            let (from, to) = match plate.side {
                Side::Top => (high, Nm(high.0.saturating_add(thickness))),
                Side::Bottom => (Nm(low.0.saturating_sub(thickness)), low),
            };
            glued.push(Plate {
                name: format!("{name} stiffener {}", k + 1),
                color: color(stiffener_color(plate.material)),
                area: Flat::all(&plate.area.intersection(&whole)),
                from,
                to,
            });
        }
        out.push(Plate {
            name,
            color: color(slab_color(region.stack.kind)),
            area,
            from: low,
            to: high,
        });
    }
    out.append(&mut glued);
    out.retain(|p| p.to > p.from);
    out
}

/// What is cut from an area: the areas left, each with the holes that lie apart from every edge. A drill across an edge
/// or another drill becomes part of the edge, as a polygon.
fn cut(area: &[Flat], drills: &[Hole], skipped: &mut Vec<Hole>) -> Vec<(Flat, Vec<Hole>)> {
    let bounds: Vec<Bounds> = area.iter().map(|f| bbox(&f.outer)).collect();
    let near: Vec<Hole> = drills
        .iter()
        .filter(|h| bounds.iter().any(|b| boxes_touch(*b, h.bounds())))
        .copied()
        .collect();
    let is_whole = |hole: &Hole| {
        area.iter().any(|f| hole.is_within(f))
            && near.iter().all(|other| other == hole || hole.is_apart(other))
    };
    let (whole, ragged): (Vec<Hole>, Vec<Hole>) = near.iter().partition(|h| is_whole(h));
    let ragged = Shape::union_all(ragged.iter().filter_map(Hole::shape).collect::<Vec<_>>().iter());
    let left = if area.iter().any(|f| f.shape().overlaps(&ragged)) {
        area.iter()
            .flat_map(|f| Flat::all(&f.shape().difference(&ragged)))
            .collect()
    } else {
        area.to_vec()
    };
    let mut out: Vec<(Flat, Vec<Hole>)> = left.into_iter().map(|f| (f, Vec::new())).collect();
    for hole in whole {
        match out.iter_mut().find(|(f, _)| hole.is_within(f)) {
            Some((_, holes)) => holes.push(hole),
            None => skipped.push(hole),
        }
    }
    out
}

/// A ring at height `z`, with the arcs its chords were made from.
fn profile(ring: &[Point2], z: Nm) -> Profile {
    let sides = zap_geom::poly::rounded(ring);
    if sides.iter().all(|s| s.arc.is_none()) {
        return Profile::Polygon(brep::lift(ring, z));
    }
    let lift = |p: Point2| [p.x.0, p.y.0, z.0];
    let side = |s: &zap_geom::poly::Side| brep::Side {
        from: lift(s.from),
        arc: s.arc.map(|arc| brep::Turn {
            center: lift(arc.center),
            radius: arc.radius.0,
            counterclockwise: arc.counterclockwise,
        }),
    };
    Profile::Rounded(sides.iter().map(side).collect())
}

fn whole(v: f64) -> i64 {
    round_f64_to_i64(v).unwrap_or(0)
}

/// A pose moved by a frame of the folded board.
pub(super) fn moved(pose: &Pose, frame: &Frame) -> Pose {
    let turn = |d: [i64; 3]| {
        let d = d.map(|v| v as f64);
        frame
            .rotation
            .map(|row| whole(row[0] * d[0] + row[1] * d[1] + row[2] * d[2]))
    };
    // A short direction loses its angle when it is rounded.
    let long = |d: [i64; 3]| {
        if d.iter().all(|v| v.abs() <= 1) {
            d.map(|v| v * UNIT)
        } else {
            d
        }
    };
    Pose {
        origin: frame.apply(pose.origin.map(|v| v as f64)).map(whole),
        z: turn(long(pose.z)),
        x: turn(long(pose.x)),
    }
}

/// Where a rolled strip lies on the flat board, and its frame there: the x axis along the bend, z away from its center.
struct Lying {
    arc: BendArc,
    along: [f64; 2],
    /// Whether the board curls up, so that its lower face is outside.
    up: bool,
}

impl Lying {
    fn new(arc: BendArc) -> Lying {
        let [x, y] = arc.out;
        let up = arc.angle > 0.0;
        Lying {
            arc,
            along: if up { [-y, x] } else { [y, -x] },
            up,
        }
    }

    fn radius(&self) -> f64 {
        self.arc.length / self.arc.angle.abs()
    }

    fn pose(&self) -> Pose {
        let side = if self.up { 1.0 } else { -1.0 };
        let [x, y] = self.arc.start;
        let center = self.arc.neutral + side * self.radius();
        Pose {
            origin: [whole(x), whole(y), whole(center)],
            z: [0, 0, if self.up { -UNIT } else { UNIT }],
            x: [
                whole(self.along[0] * UNIT as f64),
                whole(self.along[1] * UNIT as f64),
                0,
            ],
        }
    }

    fn strip(&self, flat: &Flat, (from, to): (Nm, Nm)) -> Rolled {
        let place = |p: &Point2| {
            let d = [p.x.0 as f64 - self.arc.start[0], p.y.0 as f64 - self.arc.start[1]];
            let on = |axis: [f64; 2]| whole(d[0] * axis[0] + d[1] * axis[1]);
            [on(self.along), on(self.arc.out)]
        };
        let ring = |points: &Vec<Point2>| points.iter().map(place).collect();
        let radius = |z: Nm| {
            let above = z.0 as f64 - self.arc.neutral;
            whole(self.radius() + if self.up { -above } else { above })
        };
        let (a, b) = (radius(from), radius(to));
        Rolled {
            rings: std::iter::once(&flat.outer)
                .chain(&flat.openings)
                .map(ring)
                .collect(),
            length: self.arc.length,
            angle: self.arc.angle.abs(),
            inner: a.min(b).max(0),
            outer: a.max(b),
        }
    }
}

struct Cutter<'a> {
    drills: &'a [Hole],
    skipped: Vec<Hole>,
}

impl Cutter<'_> {
    /// The solids of the plates in one flat part.
    fn flat(&mut self, plates: &[Plate], within: Option<&Shape>) -> Vec<Body> {
        let mut out = Vec::new();
        for plate in plates {
            let area = clipped(&plate.area, within);
            let mut solids = Vec::new();
            for (flat, holes) in cut(&area, self.drills, &mut self.skipped) {
                let openings = flat.openings.iter().map(|ring| profile(ring, plate.from));
                let drilled = holes.iter().map(|h| h.profile(plate.from));
                let openings: Vec<Profile> = openings.chain(drilled).collect();
                let up = [0, 0, plate.to.0 - plate.from.0];
                solids.extend(brep::extrude(&profile(&flat.outer, plate.from), &openings, up));
            }
            out.extend(named(&plate.name, solids).map(|(name, solid)| Body::solid(name, solid, plate.color)));
        }
        out
    }

    /// The solids of the plates in one bend, in the frame of the roll.
    fn bent(&mut self, plates: &[Plate], within: &Shape, lying: &Lying) -> Vec<Body> {
        let mut out = Vec::new();
        for plate in plates {
            let area = clipped(&plate.area, Some(within));
            let holes = Shape::union_all(
                self.drills
                    .iter()
                    .filter(|h| area.iter().any(|f| boxes_touch(bbox(&f.outer), h.bounds())))
                    .filter_map(Hole::shape)
                    .collect::<Vec<_>>()
                    .iter(),
            );
            let mut solids = Vec::new();
            for flat in &area {
                let left = if holes.is_empty() {
                    vec![flat.clone()]
                } else {
                    Flat::all(&flat.shape().difference(&holes))
                };
                for flat in left {
                    match brep::roll(&lying.strip(&flat, (plate.from, plate.to))) {
                        Some(Roll::Exact(solid)) => solids.push((solid, true)),
                        Some(Roll::Facets(part)) => {
                            let shells = mesh::of_solid(std::slice::from_ref(&part));
                            solids.extend(shells.into_iter().map(|s| (s.brep, s.closed)));
                        }
                        None => {}
                    }
                }
            }
            for (name, (solid, closed)) in named(&plate.name, solids) {
                let mut body = Body::solid(name, solid, plate.color);
                body.open = !closed;
                out.push(body);
            }
        }
        out
    }
}

fn clipped(area: &[Flat], within: Option<&Shape>) -> Vec<Flat> {
    match within {
        None => area.to_vec(),
        Some(within) => area
            .iter()
            .flat_map(|f| Flat::all(&f.shape().intersection(within)))
            .collect(),
    }
}

/// The name for each of several solids.
fn named<T>(name: &str, solids: Vec<T>) -> impl Iterator<Item = (String, T)> {
    solids.into_iter().enumerate().map(move |(k, solid)| {
        let name = if k == 0 {
            name.to_owned()
        } else {
            format!("{name} {}", k + 1)
        };
        (name, solid)
    })
}

/// Adds the bare board to an assembly, and says what could not be written.
pub(super) fn add(
    assembly: &mut Assembly,
    board: &Board,
    parts: &[(Path, WorldPlacement, PartFootprint)],
    folded: Option<&Folded>,
) -> Vec<Diagnostic> {
    let drills = drills(board, parts);
    let mut cutter = Cutter {
        drills: &drills,
        skipped: Vec::new(),
    };
    let plates = plates(board);
    let mut pieces: Vec<(Vec<Body>, Pose)> = Vec::new();
    match folded {
        None => pieces.push((cutter.flat(&plates, None), Pose::IDENTITY)),
        Some(folded) => {
            for facet in &folded.facets {
                let pose = moved(&Pose::IDENTITY, &facet.frame);
                pieces.push((cutter.flat(&plates, Some(&facet.area)), pose));
            }
            for curl in &folded.curls {
                if curl.arc.angle.abs() < 1e-9 {
                    let pose = moved(&Pose::IDENTITY, &curl.frame);
                    pieces.push((cutter.flat(&plates, Some(&curl.area)), pose));
                    continue;
                }
                let lying = Lying::new(curl.arc);
                let bodies = cutter.bent(&plates, &curl.area, &lying);
                pieces.push((bodies, moved(&lying.pose(), &curl.frame)));
            }
        }
    }
    pieces.retain(|(bodies, _)| !bodies.is_empty());

    let name = format!("{}-pcb", assembly.name);
    let mut whole = Product {
        name: name.clone(),
        ..Product::default()
    };
    if pieces.len() == 1 && pieces[0].1 == Pose::IDENTITY {
        whole.bodies = pieces.swap_remove(0).0;
    }
    for (k, (bodies, pose)) in pieces.into_iter().enumerate() {
        whole.parts.push(Occurrence {
            name: format!("PCB-{}", k + 1),
            product: assembly.products.len(),
            pose,
        });
        assembly.products.push(Product {
            name: format!("{name}-{}", k + 1),
            bodies,
            parts: Vec::new(),
        });
    }
    let mut out = Vec::new();
    if whole.bodies.is_empty() && whole.parts.is_empty() {
        out.push(Diagnostic::error(
            codes::NO_SLAB,
            Span::DETACHED,
            "the board has no outline with an area or no thickness; the STEP file has no board",
        ));
    } else {
        assembly.occurrences.push(Occurrence {
            name: "PCB".to_owned(),
            product: assembly.products.len(),
            pose: Pose::IDENTITY,
        });
        assembly.products.push(whole);
    }
    let skipped: BTreeMap<Hole, ()> = cutter.skipped.into_iter().map(|h| (h, ())).collect();
    for hole in skipped.keys() {
        let at = hole.a.midpoint(hole.b);
        out.push(Diagnostic::warning(
            codes::HOLE_SKIPPED,
            Span::DETACHED,
            format!(
                "the drill at ({}, {}) mm touches the edge of another one; the STEP file keeps it closed",
                crate::step::write::mm(at.x.0),
                crate::step::write::mm(at.y.0)
            ),
        ));
    }
    out
}
