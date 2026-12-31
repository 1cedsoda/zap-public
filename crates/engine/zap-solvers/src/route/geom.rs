//! Exact integer distance tests.

use zap_base::num::{Nm, Point2};
use zap_geom::board::apart::Prepared;
use zap_geom::board::distances::{Apart, Distances, Group};
use zap_geom::board::zones::TOLERANCE;

use crate::route::Obstacle;

/// An obstacle's copper.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// A segment of round width `2 * half_width` (a track piece, a round pad when `a == b`).
    Segment { a: Point2, b: Point2, half_width: Nm },
    /// A filled simple polygon (a pad, an area).
    Polygon(Vec<Point2>),
}

fn sub(a: Point2, b: Point2) -> (i128, i128) {
    (
        i128::from(a.x.0) - i128::from(b.x.0),
        i128::from(a.y.0) - i128::from(b.y.0),
    )
}

/// The squared distance from `p` to the segment `a b`, as the fraction `num / den` (`den > 0`), exact.
fn seg_dist_frac(p: Point2, a: Point2, b: Point2) -> (i128, i128) {
    let (abx, aby) = sub(b, a);
    let (apx, apy) = sub(p, a);
    let len = abx * abx + aby * aby;
    let ap2 = apx * apx + apy * apy;
    if len == 0 {
        return (ap2, 1);
    }
    let t = apx * abx + apy * aby;
    if t <= 0 {
        return (ap2, 1);
    }
    if t >= len {
        let (bpx, bpy) = sub(p, b);
        return (bpx * bpx + bpy * bpy, 1);
    }
    (ap2 * len - t * t, len)
}

/// The squared distance from `p` to the segment `a b`, rounded down.
pub fn dist_sq_point_segment(p: Point2, a: Point2, b: Point2) -> i128 {
    let (num, den) = seg_dist_frac(p, a, b);
    num / den
}

/// `p` is closer than `r` to the segment `a b`.
fn seg_within(p: Point2, a: Point2, b: Point2, r: i128) -> bool {
    // Up to about a metre the products fit `i64`, but for one comparison: `num` of [`seg_dist_frac`] is the
    // square of the cross product.
    const NEAR: i64 = 1 << 30;
    let (abx, aby) = (b.x.0.wrapping_sub(a.x.0), b.y.0.wrapping_sub(a.y.0));
    let (apx, apy) = (p.x.0.wrapping_sub(a.x.0), p.y.0.wrapping_sub(a.y.0));
    let small = |v: i64| (-NEAR..NEAR).contains(&v);
    if small(abx) && small(aby) && small(apx) && small(apy) && r < i128::from(NEAR) {
        let r = r as i64;
        let len = abx * abx + aby * aby;
        let t = apx * abx + apy * aby;
        if len == 0 || t <= 0 {
            return apx * apx + apy * apy < r * r;
        }
        if t >= len {
            let (bpx, bpy) = (apx - abx, apy - aby);
            return bpx * bpx + bpy * bpy < r * r;
        }
        let cross = i128::from(apx * aby - apy * abx);
        return cross * cross < i128::from(r * r) * i128::from(len);
    }
    let (num, den) = seg_dist_frac(p, a, b);
    num < r * r * den
}

/// The segments `a b` and `c d` come closer than `r` (or cross).
pub(crate) fn segs_within(a: Point2, b: Point2, c: Point2, d: Point2, r: i128) -> bool {
    // Boxes farther apart than `r` along x or y.
    let apart = |a: i64, b: i64, c: i64, d: i64| {
        i128::from(a.min(b)) - i128::from(c.max(d)) >= r || i128::from(c.min(d)) - i128::from(a.max(b)) >= r
    };
    if r > 0 && (apart(a.x.0, b.x.0, c.x.0, d.x.0) || apart(a.y.0, b.y.0, c.y.0, d.y.0)) {
        return false;
    }
    let cross = |o: Point2, p: Point2, q: Point2| {
        let (px, py) = sub(p, o);
        let (qx, qy) = sub(q, o);
        (px * qy - py * qx).signum()
    };
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if d1 * d2 < 0 && d3 * d4 < 0 {
        return true;
    }
    seg_within(a, c, d, r) || seg_within(b, c, d, r) || seg_within(c, a, b, r) || seg_within(d, a, b, r)
}
/// The segments `a b` and `c d` cross between their ends.
pub(crate) fn segs_cross(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let side = |o: Point2, p: Point2, q: Point2| {
        let ((px, py), (qx, qy)) = (sub(p, o), sub(q, o));
        (px * qy - py * qx).signum()
    };
    side(c, d, a) * side(c, d, b) < 0 && side(a, b, c) * side(a, b, d) < 0
}
/// `p` lies inside the polygon (even-odd; points on the boundary count as inside).
pub fn point_in_polygon(p: Point2, ring: &[Point2]) -> bool {
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        if seg_within(p, a, b, 1) {
            return true;
        }
        let (ay, by, py) = (a.y.0, b.y.0, p.y.0);
        if (ay > py) != (by > py) {
            // x of the edge at py, compared without division: (px - ax) * (by - ay) < (bx - ax) * (py - ay)
            let lhs = (i128::from(p.x.0) - i128::from(a.x.0)) * (i128::from(by) - i128::from(ay));
            let rhs = (i128::from(b.x.0) - i128::from(a.x.0)) * (i128::from(py) - i128::from(ay));
            let crosses = if by > ay { lhs < rhs } else { lhs > rhs };
            if crosses {
                inside = !inside;
            }
        }
    }
    inside
}

impl Shape {
    /// `p` is closer than `r` to the copper.
    pub fn within(&self, p: Point2, r: Nm) -> bool {
        let r = i128::from(r.0.max(0));
        match self {
            Shape::Segment { a, b, half_width } => seg_within(p, *a, *b, r + i128::from(half_width.0.max(0))),
            Shape::Polygon(ring) => {
                point_in_polygon(p, ring)
                    || (0..ring.len()).any(|i| seg_within(p, ring[i], ring[(i + 1) % ring.len()], r))
            }
        }
    }

    /// Some point of the segment `a b` is closer than `r` to the copper (exact).
    pub fn segment_within(&self, a: Point2, b: Point2, r: Nm) -> bool {
        let r = i128::from(r.0.max(0));
        match self {
            Shape::Segment {
                a: c,
                b: d,
                half_width,
            } => segs_within(a, b, *c, *d, r + i128::from(half_width.0.max(0))),
            Shape::Polygon(ring) => {
                point_in_polygon(a, ring)
                    || point_in_polygon(b, ring)
                    || (0..ring.len()).any(|i| segs_within(a, b, ring[i], ring[(i + 1) % ring.len()], r))
            }
        }
    }
    /// The bounding box `(min, max)` grown by `r`; `None` for an empty polygon.
    pub fn bounds(&self, r: Nm) -> Option<(Point2, Point2)> {
        let (pts, extra): (Vec<Point2>, i64) = match self {
            Shape::Segment { a, b, half_width } => (vec![*a, *b], half_width.0.max(0)),
            Shape::Polygon(ring) => (ring.clone(), 0),
        };
        let grow = r.0.max(0).saturating_add(extra);
        let min_x = pts.iter().map(|p| p.x.0).min()?.saturating_sub(grow);
        let min_y = pts.iter().map(|p| p.y.0).min()?.saturating_sub(grow);
        let max_x = pts.iter().map(|p| p.x.0).max()?.saturating_add(grow);
        let max_y = pts.iter().map(|p| p.y.0).max()?.saturating_add(grow);
        Some((
            Point2::new(Nm(min_x), Nm(min_y)),
            Point2::new(Nm(max_x), Nm(max_y)),
        ))
    }
}

/// The polyline `path` of copper width `width` keeps `clearance` to `shape`, checked at the vertices and
/// every `step` along each segment (a test aid and a coarse check, not a DRC).
pub fn segment_clearance_ok(path: &[Point2], width: Nm, clearance: Nm, shape: &Shape, step: Nm) -> bool {
    let r = Nm(width.0 / 2 + clearance.0);
    let step = step.0.max(1);
    for pair in path.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (dx, dy) = (b.x.0 - a.x.0, b.y.0 - a.y.0);
        let n = (dx.abs().max(dy.abs()) / step).max(1);
        for k in 0..=n {
            let p = Point2::new(Nm(a.x.0 + dx * k / n), Nm(a.y.0 + dy * k / n));
            if shape.within(p, r) {
                return false;
            }
        }
    }
    true
}

impl Shape {
    /// For measuring along the surface.
    pub(crate) fn prepared(&self) -> Prepared {
        let shape = match self {
            Shape::Segment { a, b, half_width } if half_width.0 <= 0 => return Prepared::line(*a, *b),
            Shape::Segment { a, b, half_width } if a == b => {
                zap_geom::poly::Shape::circle(*a, *half_width, TOLERANCE)
            }
            Shape::Segment { a, b, half_width } => {
                zap_geom::poly::stroke_track(&[*a, *b], Nm(2 * half_width.0), TOLERANCE)
            }
            Shape::Polygon(ring) => zap_geom::poly::Shape::polygon(ring),
        };
        Prepared::new(&shape.unwrap_or_else(|_| zap_geom::poly::Shape::empty()))
    }
}

/// What the voltages ask between a route of `track` and an obstacle; nothing for an area that is no copper of a net.
pub(crate) fn asked_of(distances: Option<&Distances>, track: Group, obstacle: &Obstacle) -> Apart {
    match (distances, &obstacle.net) {
        (Some(d), Some(net)) => d.from_track(
            track,
            d.group(Some(net)),
            d.is_inside(obstacle.layer),
            obstacle.pad,
        ),
        _ => Apart::default(),
    }
}

/// Of the first of the nets that anything is asked for.
pub(crate) fn group_of(distances: Option<&Distances>, nets: &[String]) -> Group {
    let groups = nets.iter().filter_map(|n| Some(distances?.group(Some(n))));
    groups.max().unwrap_or(0)
}

/// The edge of a board and what copper keeps to it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Edge<'a> {
    /// A simple polygon, either orientation.
    pub outline: &'a [Point2],
    /// Holes in the board, simple polygons as well.
    pub cutouts: &'a [Vec<Point2>],
    /// The least gap between copper and the edge, whatever clearance a request keeps to copper: an edge carries no voltage.
    pub clearance: Nm,
}

impl<'a> Edge<'a> {
    /// An outline without cutouts that copper keeps 0.2 mm from.
    pub fn new(outline: &'a [Point2]) -> Edge<'a> {
        Edge {
            outline,
            cutouts: &[],
            clearance: Nm(200_000),
        }
    }

    /// Every side of the outline and of the cutouts.
    pub fn sides(&self) -> impl Iterator<Item = (Point2, Point2)> + use<'a> {
        let rings = std::iter::once(self.outline).chain(self.cutouts.iter().map(Vec::as_slice));
        rings.flat_map(|ring| {
            let next = ring.iter().cycle().skip(1);
            ring.iter().copied().zip(next.copied())
        })
    }

    pub fn contains(&self, p: Point2) -> bool {
        point_in_polygon(p, self.outline) && !self.cutouts.iter().any(|c| point_in_polygon(p, c))
    }

    /// Whether the segment `a b` lies on the board and nowhere closer than `r` to its edge.
    pub fn allows(&self, a: Point2, b: Point2, r: Nm) -> bool {
        let r = i128::from(r.0.max(0));
        self.contains(a) && self.sides().all(|(c, d)| !segs_within(a, b, c, d, r))
    }
}
