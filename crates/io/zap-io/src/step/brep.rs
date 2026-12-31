//! Exact boundary representations of extruded profiles: planar faces bounded by straight edges, and what is round
//! (holes, slots, cans) as cylinders bounded by circles and half circles. Every coordinate is an integer in nanometers and every direction
//! an integer vector, so the solid is exact and the same on every platform; nothing is tessellated.
//!
//! Orientation follows ISO 10303-42: a face's outer loop runs counterclockwise seen against the face's
//! outward normal, its inner loops clockwise, and every edge of a closed shell is used once in each
//! direction.

use std::collections::BTreeMap;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};

mod curl;

pub use curl::{Roll, Rolled, roll};

/// A point or a direction in nanometers.
pub type P3 = [i64; 3];

/// The geometry under an edge.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Curve {
    /// The straight line from the edge's start to its end.
    Line,
    /// The circle in the plane through `center` normal to `axis`, counterclockwise about `axis` from the edge's start
    /// to its end; the whole circle, from `center + radius * x`, where they are the same vertex.
    Circle {
        center: P3,
        axis: P3,
        x: P3,
        radius: i64,
    },
}

/// An edge from vertex `start` to vertex `end` (equal for a whole circle).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Edge {
    pub start: usize,
    pub end: usize,
    pub curve: Curve,
}

/// The surface a face lies on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Surface {
    /// The plane through `origin` with normal `normal`; `x` lies in it.
    Plane { origin: P3, normal: P3, x: P3 },
    /// The cylinder of `radius` about the line through `origin` along `axis`; its normal points away from
    /// the axis.
    Cylinder {
        origin: P3,
        axis: P3,
        x: P3,
        radius: i64,
    },
}

/// A loop of edges, each used forward (`true`) or backward.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bound {
    pub outer: bool,
    pub edges: Vec<(usize, bool)>,
}

/// A face: its surface, whether the face normal agrees with the surface normal, and its loops.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Face {
    pub surface: Surface,
    pub same_sense: bool,
    pub bounds: Vec<Bound>,
}

/// A closed shell bounding one solid.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Brep {
    pub vertices: Vec<P3>,
    pub edges: Vec<Edge>,
    pub faces: Vec<Face>,
}

/// What is extruded: the outer edge or a hole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Profile {
    /// Straight edges, either way round.
    Polygon(Vec<P3>),
    /// Everything at most `radius` from the line between `a` and `b`: a circle where they are the same point, else a
    /// slot with round ends. It is extruded along a coordinate axis.
    Round { a: P3, b: P3, radius: i64 },
    /// Straight sides and arcs in a plane across z, extruded upwards; either way round.
    Rounded(Vec<Side>),
}

/// A side of a rounded profile, from its start to that of the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    pub from: P3,
    /// Of less than half a turn; straight without one.
    pub arc: Option<Turn>,
}

/// The circle an arc lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn {
    pub center: P3,
    pub radius: i64,
    /// Seen from above.
    pub counterclockwise: bool,
}

fn add(a: P3, b: P3) -> P3 {
    [
        a[0].saturating_add(b[0]),
        a[1].saturating_add(b[1]),
        a[2].saturating_add(b[2]),
    ]
}

pub(super) fn sub(a: P3, b: P3) -> P3 {
    [
        a[0].saturating_sub(b[0]),
        a[1].saturating_sub(b[1]),
        a[2].saturating_sub(b[2]),
    ]
}

fn neg(a: P3) -> P3 {
    [
        a[0].saturating_neg(),
        a[1].saturating_neg(),
        a[2].saturating_neg(),
    ]
}

pub(super) fn cross(a: P3, b: P3) -> [i128; 3] {
    let (a, b) = (a.map(i128::from), b.map(i128::from));
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// `v` divided by the gcd of its components, so a direction fits `i64` (`None` for the zero vector or
/// one that still does not fit).
pub(crate) fn reduce(v: [i128; 3]) -> Option<P3> {
    let g = gcd(gcd(v[0], v[1]), v[2]);
    if g == 0 {
        return None;
    }
    Some([
        i64::try_from(v[0] / g).ok()?,
        i64::try_from(v[1] / g).ok()?,
        i64::try_from(v[2] / g).ok()?,
    ])
}

/// Twice the vector area of a ring (Newell's method): it points along the ring's counterclockwise normal.
pub(super) fn newell(ring: &[P3]) -> [i128; 3] {
    let mut n = [0i128; 3];
    for (i, a) in ring.iter().enumerate() {
        let c = cross(*a, ring[(i + 1) % ring.len()]);
        for k in 0..3 {
            n[k] += c[k];
        }
    }
    n
}

pub(super) fn dot(a: [i128; 3], b: P3) -> i128 {
    a[0] * i128::from(b[0]) + a[1] * i128::from(b[1]) + a[2] * i128::from(b[2])
}

/// The ring without repeated consecutive points and without a closing copy of the first point; `None`
/// if fewer than three remain.
fn clean(ring: &[P3]) -> Option<Vec<P3>> {
    let mut out: Vec<P3> = Vec::with_capacity(ring.len());
    for p in ring {
        if out.last() != Some(p) {
            out.push(*p);
        }
    }
    while out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    (out.len() >= 3).then_some(out)
}

#[derive(Default)]
pub(super) struct Builder {
    pub brep: Brep,
    vertex: BTreeMap<P3, usize>,
    line: BTreeMap<(usize, usize), usize>,
}

impl Builder {
    fn vertex(&mut self, p: P3) -> usize {
        if let Some(&i) = self.vertex.get(&p) {
            return i;
        }
        let i = self.brep.vertices.len();
        self.brep.vertices.push(p);
        self.vertex.insert(p, i);
        i
    }

    /// The straight edge between two points, created once and shared by the two faces that use it.
    fn line(&mut self, a: P3, b: P3) -> (usize, bool) {
        let (a, b) = (self.vertex(a), self.vertex(b));
        let key = (a.min(b), a.max(b));
        let edge = match self.line.get(&key) {
            Some(&e) => e,
            None => {
                let e = self.brep.edges.len();
                self.brep.edges.push(Edge {
                    start: key.0,
                    end: key.1,
                    curve: Curve::Line,
                });
                self.line.insert(key, e);
                e
            }
        };
        (edge, self.brep.edges[edge].start == a)
    }

    /// The loop through `points` in order, closed back to the first.
    pub fn ring(&mut self, points: &[P3]) -> Vec<(usize, bool)> {
        (0..points.len())
            .map(|i| self.line(points[i], points[(i + 1) % points.len()]))
            .collect()
    }

    /// An edge on a circle about `axis`, from one point to another or all the way round.
    fn circle(&mut self, (from, to): (P3, P3), center: P3, axis: P3, x: P3, radius: i64) -> usize {
        let (start, end) = (self.vertex(from), self.vertex(to));
        self.brep.edges.push(Edge {
            start,
            end,
            curve: Curve::Circle {
                center,
                axis,
                x,
                radius,
            },
        });
        self.brep.edges.len() - 1
    }

    fn plane(&mut self, origin: P3, normal: [i128; 3], x: P3, bounds: Vec<Bound>) -> Option<()> {
        self.brep.faces.push(Face {
            surface: Surface::Plane {
                origin,
                normal: reduce(normal)?,
                x: reduce(x.map(i128::from))?,
            },
            same_sense: true,
            bounds,
        });
        Some(())
    }

    /// The side faces along `ring` (counterclockwise about `d` for an outer ring, clockwise for a hole):
    /// the material is on the left of each edge, so the outward normal is `edge x d`.
    fn sides(&mut self, ring: &[P3], d: P3) -> Option<()> {
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let edge = sub(b, a);
            let bounds = vec![Bound {
                outer: true,
                edges: self.ring(&[a, b, add(b, d), add(a, d)]),
            }];
            self.plane(a, cross(edge, d), edge, bounds)?;
        }
        Some(())
    }

    /// The edges of a straight-edged profile and the points its side faces run along.
    fn polygon(&mut self, points: &[P3], d: P3, hole: bool) -> Option<(Rim, Vec<P3>)> {
        let mut ring = clean(points)?;
        let along = dot(newell(&ring), d);
        if along == 0 {
            return None;
        }
        if (along < 0) != hole {
            ring.reverse();
        }
        let top: Vec<P3> = ring.iter().map(|p| add(*p, d)).collect();
        let top = self.ring(&top);
        let mut back = ring.clone();
        back.reverse();
        let rim = Rim {
            origin: ring[0],
            x: sub(ring[1], ring[0]),
            top,
            bottom: self.ring(&back),
        };
        Some((rim, ring))
    }

    /// The edges of a profile of straight sides and arcs, and its side faces. The material is on the left of each side.
    fn rounded(&mut self, sides: &[Side], d: P3, hole: bool) -> Option<(Rim, Vec<Face>)> {
        if d[0] != 0 || d[1] != 0 || d[2] <= 0 || sides.len() < 3 {
            return None;
        }
        let n = sides.len();
        let ends: Vec<P3> = sides.iter().map(|s| s.from).collect();
        let along = dot(newell(&ends), d);
        if along == 0 {
            return None;
        }
        // From, to, arc.
        let mut ring: Vec<(P3, P3, Option<Turn>)> = (0..n)
            .map(|i| (ends[i], ends[(i + 1) % n], sides[i].arc))
            .collect();
        if (along < 0) != hole {
            ring.reverse();
            for (from, to, arc) in &mut ring {
                std::mem::swap(from, to);
                if let Some(arc) = arc {
                    arc.counterclockwise = !arc.counterclockwise;
                }
            }
        }
        let mut faces = Vec::new();
        let (mut low, mut high) = (Vec::new(), Vec::new());
        for (from, to, arc) in ring.iter().copied() {
            let mut edges = [[0; 3], d].map(|up| {
                let (p, q) = (add(from, up), add(to, up));
                let Some(arc) = arc else {
                    return Some(self.line(p, q));
                };
                let center = add(arc.center, up);
                // The seam lies on the far side of the arc.
                let x = reduce(sub(add(center, center), add(p, q)).map(i128::from))?;
                let ends = if arc.counterclockwise { (p, q) } else { (q, p) };
                let edge = self.circle(ends, center, [0, 0, 1], x, arc.radius);
                Some((edge, arc.counterclockwise))
            });
            let (lower, upper) = (edges[0].take()?, edges[1].take()?);
            let (rise, fall) = (self.line(to, add(to, d)), self.line(add(from, d), from));
            low.push(lower);
            high.push(upper);
            let edges = vec![lower, rise, (upper.0, !upper.1), fall];
            let (surface, same_sense) = match arc {
                None => {
                    let edge = sub(to, from);
                    let surface = Surface::Plane {
                        origin: from,
                        normal: reduce(cross(edge, d))?,
                        x: reduce(edge.map(i128::from))?,
                    };
                    (surface, true)
                }
                Some(arc) => {
                    let back = sub(add(arc.center, arc.center), add(from, to));
                    let surface = Surface::Cylinder {
                        origin: arc.center,
                        axis: [0, 0, 1],
                        x: reduce(back.map(i128::from))?,
                        radius: arc.radius,
                    };
                    (surface, arc.counterclockwise)
                }
            };
            faces.push(Face {
                surface,
                same_sense,
                bounds: vec![Bound { outer: true, edges }],
            });
        }
        low.reverse();
        let rim = Rim {
            origin: ends[0],
            x: [1, 0, 0],
            top: high,
            bottom: low.into_iter().map(|(e, forward)| (e, !forward)).collect(),
        };
        Some((rim, faces))
    }

    /// The edges of a round profile, and its side faces.
    fn round(&mut self, (a, b, radius): (P3, P3, i64), d: P3, hole: bool) -> Option<(Rim, Vec<Face>)> {
        let axis = unit(d)?;
        if radius <= 0 {
            return None;
        }
        // The loops of an outer wall seen from outside; a hole is seen from the other side.
        let seen = |mut edges: Vec<(usize, bool)>, turned: bool| {
            if turned {
                edges.reverse();
                edges.iter_mut().for_each(|(_, forward)| *forward = !*forward);
            }
            vec![Bound { outer: true, edges }]
        };
        let cylinder = |origin: P3, x: P3, edges: Vec<(usize, bool)>| Face {
            surface: Surface::Cylinder {
                origin,
                axis,
                x,
                radius,
            },
            same_sense: !hole,
            bounds: seen(edges, hole),
        };
        let mut faces = Vec::new();
        let (origin, x, lower, upper): (P3, P3, Vec<_>, Vec<_>);
        if a == b {
            let across = [axis[2].abs(), axis[0].abs(), axis[1].abs()];
            let start = add(a, across.map(|v| v * radius));
            let low = self.circle((start, start), a, axis, across, radius);
            let end = add(start, d);
            let high = self.circle((end, end), add(a, d), axis, across, radius);
            let (seam, up) = self.line(start, end);
            faces.push(cylinder(
                a,
                across,
                vec![(low, true), (seam, up), (high, false), (seam, !up)],
            ));
            (origin, x) = (a, across);
            (lower, upper) = (vec![(low, true)], vec![(high, true)]);
        } else {
            let (go, back) = (sub(b, a), sub(a, b));
            if dot(go.map(i128::from), axis) != 0 {
                return None;
            }
            let side = scaled(cross(axis, go), radius)?;
            let corners = [sub(a, side), sub(b, side), add(b, side), add(a, side)];
            // The end around `b`, then that around `a`. The seam of a cylinder (`x`) is opposite of its half.
            let (ends, seams) = ([b, a], [back, go].map(|x| reduce(x.map(i128::from))));
            let mut rims = [Vec::new(), Vec::new()];
            for (rim, up) in rims.iter_mut().zip([[0; 3], d]) {
                let at = corners.map(|p| add(p, up));
                for k in 0..2 {
                    rim.push(self.line(at[2 * k], at[2 * k + 1]));
                    let to = at[(2 * k + 2) % 4];
                    let arc = self.circle((at[2 * k + 1], to), add(ends[k], up), axis, seams[k]?, radius);
                    rim.push((arc, true));
                }
            }
            [lower, upper] = rims;
            for k in 0..4 {
                let (from, to) = (corners[k], corners[(k + 1) % 4]);
                let ((low, forward), (high, along)) = (lower[k], upper[k]);
                let ((rise, up), (fall, down)) = (self.line(to, add(to, d)), self.line(add(from, d), from));
                let edges = vec![(low, forward), (rise, up), (high, !along), (fall, down)];
                if k % 2 == 1 {
                    faces.push(cylinder(ends[k / 2], seams[k / 2]?, edges));
                    continue;
                }
                let edge = sub(to, from);
                let normal = cross(edge, d);
                faces.push(Face {
                    surface: Surface::Plane {
                        origin: from,
                        normal: reduce(if hole { normal.map(|v| -v) } else { normal })?,
                        x: reduce(edge.map(i128::from))?,
                    },
                    same_sense: true,
                    bounds: seen(edges, hole),
                });
            }
            (origin, x) = (corners[0], go);
        }
        let edges = |rim, turned| seen(rim, turned).swap_remove(0).edges;
        let rim = Rim {
            origin,
            x,
            top: edges(upper, hole),
            bottom: edges(lower, !hole),
        };
        Some((rim, faces))
    }
}

/// The edges of a profile in the two end faces of an extrusion, with a point and a direction in the lower one.
struct Rim {
    origin: P3,
    x: P3,
    top: Vec<(usize, bool)>,
    bottom: Vec<(usize, bool)>,
}

/// The coordinate axis `d` runs along, with its sign.
fn unit(d: P3) -> Option<P3> {
    (d.iter().filter(|v| **v != 0).count() == 1).then(|| d.map(i64::signum))
}

/// `v` with the length `to`, rounded to whole nanometers; exact along an axis.
fn scaled(v: [i128; 3], to: i64) -> Option<P3> {
    let v = v.map(|c| c as f64);
    let length = math::hypot(math::hypot(v[0], v[1]), v[2]);
    let part = v.map(|c| round_f64_to_i64(c / length * to as f64));
    Some([part[0]?, part[1]?, part[2]?])
}

/// The solid swept by the profile `outer` without the `holes`, moved by `d`. `None` for a degenerate profile (fewer
/// than three distinct points, no area, `d` in the profile's plane, a round one along no coordinate axis); a degenerate
/// hole is left out.
///
/// The caller keeps the holes inside the outer edge and apart from each other: nothing here checks it.
pub fn extrude(outer: &Profile, holes: &[Profile], d: P3) -> Option<Brep> {
    enum Walls {
        Along(Vec<P3>),
        Faces(Vec<Face>),
    }
    let mut b = Builder::default();
    let rim = |b: &mut Builder, profile: &Profile, hole: bool| match profile {
        Profile::Polygon(points) => {
            let (rim, ring) = b.polygon(points, d, hole)?;
            Some((rim, Walls::Along(ring)))
        }
        Profile::Round { a, b: to, radius } => {
            let (rim, faces) = b.round((*a, *to, *radius), d, hole)?;
            Some((rim, Walls::Faces(faces)))
        }
        Profile::Rounded(sides) => {
            let (rim, faces) = b.rounded(sides, d, hole)?;
            Some((rim, Walls::Faces(faces)))
        }
    };
    let (first, walls) = rim(&mut b, outer, false)?;
    let (origin, x) = (first.origin, first.x);
    let mut walls = vec![walls];
    let bound = |outer, edges| Bound { outer, edges };
    let mut top = vec![bound(true, first.top)];
    let mut bottom = vec![bound(true, first.bottom)];
    for hole in holes {
        let Some((of, wall)) = rim(&mut b, hole, true) else {
            continue;
        };
        top.push(bound(false, of.top));
        bottom.push(bound(false, of.bottom));
        walls.push(wall);
    }
    b.plane(add(origin, d), d.map(i128::from), x, top)?;
    b.plane(origin, neg(d).map(i128::from), x, bottom)?;
    for wall in walls {
        match wall {
            Walls::Along(ring) => b.sides(&ring, d)?,
            Walls::Faces(faces) => b.brep.faces.extend(faces),
        }
    }
    Some(b.brep)
}

/// A profile in the board plane at height `z`.
pub fn lift(points: &[Point2], z: Nm) -> Vec<P3> {
    points.iter().map(|p| [p.x.0, p.y.0, z.0]).collect()
}

#[cfg(test)]
pub(crate) mod tests;
