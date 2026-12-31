//! Whether two bodies are in each other's way. A [`Shell`] is a body as triangles with a tree of boxes over them; two of
//! them [`meet`] where one reaches into the other, or where they come closer than a clearance.
//!
//! Bodies that rest on each other do not collide, and an imported model has chords for its round faces, so what overlaps
//! by less than [`TOUCH`] only touches.

use zap_base::num::math;

use crate::cad::{Model, Pose};
use crate::footprint::{Axis, Body3d, Solid};
use crate::poly::Shape;
use crate::value::Region;
use zap_base::num::{Nm, Point2};

/// Bodies overlap when they do so by more: the chord tolerance of imported models ([`crate::cad::Tessellation`]).
pub const TOUCH: Nm = Nm(50_000);
/// How far inside its body a point is taken that is looked for in the other one.
const INSET: f64 = 1.5 * TOUCH.0 as f64;
/// Triangles in a leaf of the tree.
const LEAF: usize = 4;
/// At most this many points of a body are looked for in the other one.
const PROBES: usize = 2_000;
/// Directions that run along no edge or face a design has.
const RAYS: [V; 3] = [
    [0.537_7, 0.321_4, 0.779_3],
    [-0.411_9, 0.702_1, -0.580_7],
    [0.281_3, -0.813_7, 0.508_9],
];

/// Nanometres.
type V = [f64; 3];
type Triangle = [V; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn along(a: V, d: V, t: f64) -> V {
    [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `None` for a triangle without an area.
fn normal(t: &Triangle) -> Option<V> {
    let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
    let length = math::sqrt(dot(n, n));
    (length > 1.0).then(|| n.map(|v| v / length))
}

/// A box around something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extent {
    pub min: V,
    pub max: V,
}

impl Extent {
    fn of(points: impl IntoIterator<Item = V>) -> Option<Extent> {
        let ends = points.into_iter().map(|p| Extent { min: p, max: p });
        ends.reduce(Extent::with)
    }

    fn with(self, other: Extent) -> Extent {
        Extent {
            min: [0, 1, 2].map(|k| self.min[k].min(other.min[k])),
            max: [0, 1, 2].map(|k| self.max[k].max(other.max[k])),
        }
    }

    /// The square of the distance between two boxes, 0 where they overlap.
    fn apart(&self, other: &Extent) -> f64 {
        let gaps = [0, 1, 2].map(|k| {
            (self.min[k] - other.max[k])
                .max(other.min[k] - self.max[k])
                .max(0.0)
        });
        dot(gaps, gaps)
    }

    fn holds(&self, p: V) -> bool {
        (0..3).all(|k| self.min[k] <= p[k] && p[k] <= self.max[k])
    }

    /// Whether the line from `from` along `d` passes through.
    fn is_hit(&self, from: V, d: V) -> bool {
        let (mut near, mut far) = (0.0_f64, f64::INFINITY);
        for k in 0..3 {
            let (a, b) = ((self.min[k] - from[k]) / d[k], (self.max[k] - from[k]) / d[k]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        near <= far
    }
}

#[derive(Clone, Debug)]
struct Node {
    extent: Extent,
    /// The triangles below it.
    from: usize,
    to: usize,
    /// The two nodes it is split into.
    halves: Option<(usize, usize)>,
}

/// A body as triangles that look outwards.
#[derive(Clone, Debug, Default)]
pub struct Shell {
    triangles: Vec<Triangle>,
    /// Whether each triangle is of a closed surface, which has an inside.
    closed: Vec<bool>,
    /// The first is the root.
    nodes: Vec<Node>,
}

/// How two bodies are in each other's way, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Meeting {
    Overlap { at: V },
    Near { gap: Nm, at: V },
}

/// The triangles of `area` between two heights; `place` puts them in space and `mirrored` says that it swaps left and
/// right.
fn extruded(area: &Shape, (low, high): (Nm, Nm), mirrored: bool, place: impl Fn(V) -> V) -> Vec<Triangle> {
    let (low, high) = (low.min(high), low.max(high));
    if low == high {
        return Vec::new();
    }
    let at = |p: Point2, z: Nm| place([p.x.0 as f64, p.y.0 as f64, z.0 as f64]);
    let mut out = Vec::new();
    let caps = area.triangulate();
    for t in &caps.triangles {
        let [a, b, c] = t.map(|i| caps.points[i as usize]);
        out.push([at(a, low), at(c, low), at(b, low)]);
        out.push([at(a, high), at(b, high), at(c, high)]);
    }
    for polygon in area.polygons() {
        for ring in std::iter::once(polygon.outer()).chain(polygon.holes()) {
            let points = ring.points();
            for (i, &p) in points.iter().enumerate() {
                let q = points[(i + 1) % points.len()];
                out.push([at(p, low), at(q, low), at(q, high)]);
                out.push([at(p, low), at(q, high), at(p, high)]);
            }
        }
    }
    if mirrored {
        out.iter_mut().for_each(|t| t.swap(1, 2));
    }
    out
}

fn posed(pose: &Pose) -> impl Fn(V) -> V + use<> {
    let (m, at) = (pose.matrix(), pose.at.map(|v| v.0 as f64));
    move |p| [0, 1, 2].map(|r| at[r] + dot(m[r], p))
}

fn of_solid(solid: &Solid) -> Vec<Triangle> {
    let polygon = |points: &[Point2]| Shape::polygon(points).unwrap_or_else(|_| Shape::empty());
    match solid {
        Solid::Box { min, max } => {
            let area = Shape::rect(Point2::new(min[0], min[1]), Point2::new(max[0], max[1]));
            extruded(
                &area.unwrap_or_else(|_| Shape::empty()),
                (min[2], max[2]),
                false,
                |p| p,
            )
        }
        Solid::Prism {
            axis,
            profile,
            from,
            to,
        } => {
            let area = polygon(profile);
            match axis {
                Axis::X => extruded(&area, (*from, *to), false, |[u, v, w]| [w, u, v]),
                // Two axes trade places.
                Axis::Y => extruded(&area, (*from, *to), true, |[u, v, w]| [u, w, v]),
                Axis::Z => extruded(&area, (*from, *to), false, |p| p),
            }
        }
        Solid::Swept {
            outer,
            holes,
            from,
            to,
            pose,
        } => {
            let rings: Vec<Vec<Point2>> = std::iter::once(outer).chain(holes).cloned().collect();
            let area = Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty());
            extruded(&area, (*from, *to), false, posed(pose))
        }
        Solid::Cylinder {
            center,
            radius,
            from,
            to,
            pose,
        } => {
            let disc = Region::circle(*center, *radius).and_then(|r| r.shape());
            let area = disc.unwrap_or_else(|_| Shape::empty());
            extruded(&area, (*from, *to), false, posed(pose))
        }
    }
}

/// Whether every edge is used as often in one direction as in the other.
fn is_closed(triangles: &[Triangle]) -> bool {
    let key = |p: V| p.map(|v| v.to_bits());
    let mut edges = Vec::with_capacity(3 * triangles.len());
    for t in triangles {
        for k in 0..3 {
            let (a, b) = (key(t[k]), key(t[(k + 1) % 3]));
            edges.push(if a < b { ((a, b), 1) } else { ((b, a), -1) });
        }
    }
    edges.sort_unstable();
    edges
        .chunk_by(|a, b| a.0 == b.0)
        .all(|same| same.iter().map(|(_, way)| way).sum::<i32>() == 0)
}

fn of_model(model: &Model, place: impl Fn(V) -> V) -> Vec<(Vec<Triangle>, bool)> {
    // The kernel splits a solid by color; the pieces follow each other under its name.
    let solids = model
        .parts
        .chunk_by(|a, b| !a.name.is_empty() && a.name == b.name);
    let of = |parts: &[crate::cad::ModelPart]| {
        let mut out = Vec::new();
        for part in parts {
            let at = |i: u32| part.positions[i as usize].map(|v| v.0 as f64);
            out.extend(part.indices.as_chunks::<3>().0.iter().map(|t| t.map(at)));
        }
        let closed = is_closed(&out);
        for t in &mut out {
            *t = t.map(&place);
        }
        (out, closed)
    };
    solids.map(of).collect()
}

impl Shell {
    pub fn of(body: &Body3d, pose: &Pose) -> Shell {
        let place = posed(pose);
        let mut parts: Vec<(Vec<Triangle>, bool)> = Vec::new();
        for part in &body.parts {
            let mut made = of_solid(&part.solid);
            made.iter_mut().for_each(|t| *t = t.map(&place));
            parts.push((made, true));
        }
        for placed in &body.models {
            let own = posed(&placed.pose);
            parts.extend(of_model(&placed.model, |p| place(own(p))));
        }
        Shell::new(parts)
    }

    /// An area between two heights, each point moved by `place`, which keeps left and right.
    pub fn plate(area: &Shape, heights: (Nm, Nm), place: impl Fn(V) -> V) -> Shell {
        Shell::new(vec![(extruded(area, heights, false, place), true)])
    }

    fn new(parts: Vec<(Vec<Triangle>, bool)>) -> Shell {
        let all = parts
            .into_iter()
            .flat_map(|(triangles, closed)| triangles.into_iter().map(move |t| (t, closed)));
        let mut all: Vec<(Triangle, bool)> = all.filter(|(t, _)| normal(t).is_some()).collect();
        let mut nodes = Vec::new();
        if !all.is_empty() {
            let count = all.len();
            split(&mut all, 0, count, &mut nodes);
        }
        let (triangles, closed) = all.into_iter().unzip();
        Shell {
            triangles,
            closed,
            nodes,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    pub fn extent(&self) -> Option<Extent> {
        self.nodes.first().map(|n| n.extent)
    }

    pub(crate) fn triangles(&self) -> &[Triangle] {
        &self.triangles
    }

    /// Whether a point is inside one of the closed surfaces.
    fn holds(&self, p: V) -> bool {
        if !self.extent().is_some_and(|e| e.holds(p)) {
            return false;
        }
        RAYS.iter().filter(|d| self.leaves(p, **d) > 0).count() >= 2
    }

    /// How many more surfaces a ray leaves than it enters.
    fn leaves(&self, p: V, d: V) -> i32 {
        let mut sum = 0;
        let mut open = vec![0];
        while let Some(node) = open.pop().and_then(|i| self.nodes.get(i)) {
            if !node.extent.is_hit(p, d) {
                continue;
            }
            if let Some((a, b)) = node.halves {
                open.extend([a, b]);
                continue;
            }
            for i in node.from..node.to {
                if !self.closed[i] {
                    continue;
                }
                let [a, b, c] = self.triangles[i].map(|v| sub(v, p));
                // The volumes that the ray spans with each edge; all of one sign where it passes through.
                let sides = [dot(d, cross(b, c)), dot(d, cross(c, a)), dot(d, cross(a, b))];
                let way = if sides.iter().all(|s| *s > 0.0) {
                    1
                } else if sides.iter().all(|s| *s < 0.0) {
                    -1
                } else {
                    continue;
                };
                let n = cross(sub(b, a), sub(c, a));
                if dot(a, n) / dot(d, n) > 0.0 {
                    sum += way;
                }
            }
        }
        sum
    }
}

/// Builds the tree over `all[from..to]` and returns the index of its node.
fn split(all: &mut [(Triangle, bool)], from: usize, to: usize, nodes: &mut Vec<Node>) -> usize {
    let none = Extent {
        min: [0.0; 3],
        max: [0.0; 3],
    };
    let extent = Extent::of(all[from..to].iter().flat_map(|(t, _)| *t)).unwrap_or(none);
    let index = nodes.len();
    nodes.push(Node {
        extent,
        from,
        to,
        halves: None,
    });
    if to - from > LEAF {
        let size = sub(extent.max, extent.min);
        let axis = (0..3).fold(0, |best, k| if size[k] > size[best] { k } else { best });
        let middle = |t: &Triangle| t[0][axis] + t[1][axis] + t[2][axis];
        all[from..to].sort_by(|(a, _), (b, _)| middle(a).total_cmp(&middle(b)));
        let half = from.midpoint(to);
        let a = split(all, from, half, nodes);
        let b = split(all, half, to, nodes);
        nodes[index].halves = Some((a, b));
    }
    index
}

/// Where an edge of `t` goes through `u`, well away from the ends of both.
fn pierced(t: &Triangle, u: &Triangle) -> Option<V> {
    let n = normal(u)?;
    let touch = TOUCH.0 as f64;
    let heights = t.map(|p| dot(n, sub(p, u[0])));
    if heights.iter().all(|h| *h <= touch) || heights.iter().all(|h| *h >= -touch) {
        return None;
    }
    (0..3).find_map(|k| {
        let (a, b) = (heights[k], heights[(k + 1) % 3]);
        if a.min(b) >= -touch || a.max(b) <= touch {
            return None;
        }
        let p = along(t[k], sub(t[(k + 1) % 3], t[k]), a / (a - b));
        let is_inside = (0..3).all(|k| {
            let edge = sub(u[(k + 1) % 3], u[k]);
            let inwards = cross(n, edge);
            dot(inwards, sub(p, u[k])) > touch * math::sqrt(dot(inwards, inwards))
        });
        is_inside.then_some(p)
    })
}

/// The nearest points of two segments.
fn between_segments((a, b): (V, V), (c, d): (V, V)) -> (V, V) {
    let (u, v, w) = (sub(b, a), sub(d, c), sub(a, c));
    let (uu, uv, vv, uw, vw) = (dot(u, u), dot(u, v), dot(v, v), dot(u, w), dot(v, w));
    let det = uu * vv - uv * uv;
    let mut s = if det > 1e-9 * uu * vv {
        ((uv * vw - vv * uw) / det).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = if vv > 0.0 { (uv * s + vw) / vv } else { 0.0 };
    if !(0.0..=1.0).contains(&t) {
        t = t.clamp(0.0, 1.0);
        s = if uu > 0.0 {
            ((uv * t - uw) / uu).clamp(0.0, 1.0)
        } else {
            0.0
        };
    }
    (along(a, u, s), along(c, v, t))
}

/// The point of a triangle above or below `p`.
fn foot(p: V, t: &Triangle) -> Option<V> {
    let n = normal(t)?;
    let q = along(p, n, -dot(n, sub(p, t[0])));
    let is_inside = (0..3).all(|k| dot(cross(n, sub(t[(k + 1) % 3], t[k])), sub(q, t[k])) >= 0.0);
    is_inside.then_some(q)
}

/// The square of the distance between two triangles that do not cross, and the middle between their nearest points.
fn between(t: &Triangle, u: &Triangle) -> (f64, V) {
    let edge = |t: &Triangle, k: usize| (t[k], t[(k + 1) % 3]);
    let edges = (0..9).map(|i| between_segments(edge(t, i / 3), edge(u, i % 3)));
    let down = t.iter().filter_map(|p| Some((*p, foot(*p, u)?)));
    let up = u.iter().filter_map(|p| Some((*p, foot(*p, t)?)));
    let mut best = (f64::INFINITY, t[0]);
    for (p, q) in edges.chain(down).chain(up) {
        let d = sub(p, q);
        if dot(d, d) < best.0 {
            best = (dot(d, d), along(q, d, 0.5));
        }
    }
    best
}

/// Calls `see` with the triangles of the leaves whose boxes are closer than the reach it returned last (squared).
fn leaves(a: &Shell, b: &Shell, reach: f64, mut see: impl FnMut(&Triangle, &Triangle) -> Option<f64>) {
    let mut reach = reach;
    let mut open = vec![(0, 0)];
    while let Some((i, j)) = open.pop() {
        let (Some(m), Some(n)) = (a.nodes.get(i), b.nodes.get(j)) else {
            continue;
        };
        if m.extent.apart(&n.extent) > reach {
            continue;
        }
        let larger = m.to - m.from >= n.to - n.from;
        match (m.halves, n.halves) {
            (Some((x, y)), other) if larger || other.is_none() => open.extend([(x, j), (y, j)]),
            (_, Some((x, y))) => open.extend([(i, x), (i, y)]),
            _ => {
                for t in &a.triangles[m.from..m.to] {
                    for u in &b.triangles[n.from..n.to] {
                        match see(t, u) {
                            Some(next) => reach = next,
                            None => return,
                        }
                    }
                }
            }
        }
    }
}

/// A point inside both bodies, close under the surface of `a`.
fn enclosed(a: &Shell, b: &Shell) -> Option<V> {
    let around = b.extent()?;
    let near: Vec<usize> = (0..a.triangles.len())
        .filter(|i| a.closed[*i])
        .filter(|i| {
            let t = a.triangles[*i];
            Extent::of(t).is_some_and(|e| e.apart(&around) <= 0.0)
        })
        .collect();
    near.iter()
        .step_by(near.len().div_ceil(PROBES).max(1))
        .find_map(|i| {
            let t = &a.triangles[*i];
            let middle = [0, 1, 2].map(|k| (t[0][k] + t[1][k] + t[2][k]) / 3.0);
            let p = along(middle, normal(t)?, -INSET);
            (b.holds(p) && a.holds(p)).then_some(p)
        })
}

/// Whether two bodies overlap, or come closer than `below`.
pub fn meet(a: &Shell, b: &Shell, below: Nm) -> Option<Meeting> {
    let (whole, other) = (a.extent()?, b.extent()?);
    let limit = below.0.max(0) as f64;
    if whole.apart(&other) > limit * limit {
        return None;
    }
    let mut found = None;
    leaves(a, b, 0.0, |t, u| {
        found = pierced(t, u).or_else(|| pierced(u, t));
        found.is_none().then_some(0.0)
    });
    if let Some(at) = found.or_else(|| enclosed(a, b)).or_else(|| enclosed(b, a)) {
        return Some(Meeting::Overlap { at });
    }
    if below <= Nm::ZERO {
        return None;
    }
    let mut best: Option<(f64, V)> = None;
    leaves(a, b, limit * limit, |t, u| {
        let (distance, at) = between(t, u);
        let least = best.map_or(limit * limit, |(d, _)| d);
        if distance < least {
            best = Some((distance, at));
        }
        Some(least.min(distance))
    });
    best.map(|(distance, at)| {
        let gap = zap_base::num::round::round_f64_to_i64(math::sqrt(distance));
        Meeting::Near {
            gap: Nm(gap.unwrap_or(0)),
            at,
        }
    })
}

/// The highest point of a body above `area`, and where it is; the body stands in the frame of the area.
pub fn highest_over(shell: &Shell, area: &Shape) -> Option<(Nm, Point2)> {
    let around = area.bbox()?;
    let around = Extent {
        min: [around.min.x.0 as f64, around.min.y.0 as f64, f64::NEG_INFINITY],
        max: [around.max.x.0 as f64, around.max.y.0 as f64, f64::INFINITY],
    };
    let round = |v: f64| Nm(zap_base::num::round::round_f64_to_i64(v).unwrap_or(0));
    let mut best: Option<(f64, Point2)> = None;
    for t in shell.triangles() {
        let top = t.iter().map(|p| p[2]).fold(f64::NEG_INFINITY, f64::max);
        let is_near = Extent::of(*t)
            .is_some_and(|e| (0..2).all(|k| e.min[k] <= around.max[k] && around.min[k] <= e.max[k]));
        if !is_near || best.is_some_and(|(z, _)| z >= top) {
            continue;
        }
        // One that stands upright ends where others lie that do not.
        let Some(n) = normal(t).filter(|n| n[2].abs() > 1e-6) else {
            continue;
        };
        let Ok(flat) = Shape::polygon(&t.map(|p| Point2::new(round(p[0]), round(p[1])))) else {
            continue;
        };
        for polygon in flat.intersection(area).polygons() {
            for p in polygon.outer().points() {
                let (dx, dy) = (p.x.0 as f64 - t[0][0], p.y.0 as f64 - t[0][1]);
                let z = (t[0][2] - (n[0] * dx + n[1] * dy) / n[2]).min(top);
                if best.is_none_or(|(b, _)| z > b) {
                    best = Some((z, *p));
                }
            }
        }
    }
    best.map(|(z, p)| (round(z), p))
}

#[cfg(test)]
mod tests;
