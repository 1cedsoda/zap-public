//! Where the boundary of a shape comes close to itself, through the shape or outside of it.
//!
//! Growing or shrinking a plane says exactly what is too narrow, and costs a hundred times as much as finding out that
//! nothing can be. Two points of a boundary are the two sides of a narrow place when they are close to each other and far
//! from each other along the boundary; the two edges of a corner are not.

use std::ops::Range;

use zap_base::num::{Nm, Point2, math, round::round_f64_to_i64};
use zap_geom::poly::{Contour, Polygon, Rect, Shape};

use super::index::{Grid, grow};

#[cfg(test)]
mod tests;

/// Grid cells for edges, which are shorter than the pads and tracks they surround.
const CELL: Nm = Nm(500_000);

/// Spurs of a shape are looked into up to this many limits along their boundary.
const SPUR: f64 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Through {
    Shape,
    Outside,
}

type Vector = (f64, f64);

fn minus(a: Vector, b: Vector) -> Vector {
    (a.0 - b.0, a.1 - b.1)
}

/// `a` moved by `by` along `d`.
fn along(a: Vector, d: Vector, by: f64) -> Vector {
    (a.0 + d.0 * by, a.1 + d.1 * by)
}

fn dot(a: Vector, b: Vector) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: Vector, b: Vector) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

/// A piece of a boundary, with the shape on its left.
struct Edge {
    from: Vector,
    /// Of length one.
    way: Vector,
    long: f64,
    ring: usize,
    /// How far along the ring it starts, and how long the ring is.
    start: f64,
    around: f64,
}

/// The length of a ring.
pub fn length(ring: &Contour) -> f64 {
    let points = ring.points();
    let next = points.iter().cycle().skip(1);
    let long = |(a, b): (&Point2, &Point2)| {
        let d = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        math::sqrt(dot(d, d))
    };
    points.iter().zip(next).map(long).sum()
}

impl Edge {
    /// The places on two edges that are closest, as lengths from their starts.
    fn closest(&self, other: &Edge) -> (f64, f64) {
        let onto = |e: &Edge, p: Vector| dot(minus(p, e.from), e.way).clamp(0.0, e.long);
        let ends = [
            (0.0, onto(other, self.from)),
            (self.long, onto(other, along(self.from, self.way, self.long))),
            (onto(self, other.from), 0.0),
            (onto(self, along(other.from, other.way, other.long)), other.long),
        ];
        let far = |&(s, t): &(f64, f64)| {
            let d = minus(along(other.from, other.way, t), along(self.from, self.way, s));
            dot(d, d)
        };
        let first = ends[0];
        ends.into_iter()
            .fold(first, |best, at| if far(&at) < far(&best) { at } else { best })
    }

    /// Of the points that lie `on` from each other, as the length from the start of the other edge less that from the start
    /// of this one, the closest: the length from the start of this edge.
    fn at(&self, other: &Edge, on: f64) -> f64 {
        let (low, high) = ((-on).max(0.0), (other.long - on).min(self.long));
        let d = minus(along(other.from, other.way, on), self.from);
        let both = minus(other.way, self.way);
        let square = dot(both, both);
        let s = if square > 0.0 { -dot(d, both) / square } else { low };
        s.max(low).min(high.max(low))
    }

    fn gap(&self, other: &Edge, (s, t): (f64, f64)) -> Vector {
        minus(along(other.from, other.way, t), along(self.from, self.way, s))
    }

    /// The closest points of two edges that are the sides of a place narrower than `below`, at least `apart` from each
    /// other along the boundary. `other` comes later on the same ring, or is on another one.
    fn faces(&self, other: &Edge, below: f64, apart: f64, through: Through) -> Option<(f64, f64)> {
        let mut at = self.closest(other);
        if self.ring == other.ring {
            // From a point of this edge on to the other one it is `ahead - s + t`, and the rest the other way around.
            let ahead = other.start - self.start;
            let (least, most) = (apart - ahead, self.around - apart - ahead);
            if least > most || least > other.long || most < -self.long {
                return None;
            }
            // The distance is convex, so where the closest points are too near along the boundary, the closest of the
            // others are just far enough.
            let closest = at.1 - at.0;
            if !(least..=most).contains(&closest) {
                let on = closest.max(least).min(most);
                let s = self.at(other, on);
                at = (s, s + on);
            }
        }
        let gap = self.gap(other, at);
        if dot(gap, gap) >= below * below {
            return None;
        }
        // Left of both edges is the shape. A nanometre of rounding decides nothing, nor do edges in one line.
        let inward = match through {
            Through::Shape => 1.0,
            Through::Outside => -1.0,
        };
        let sides = [inward * cross(self.way, gap), -inward * cross(other.way, gap)];
        let is_none = dot(gap, gap) <= 1.0;
        let is_side = sides.iter().all(|side| *side >= -1.0) && sides.iter().any(|side| *side > 1.0);
        (is_none || is_side).then_some(at)
    }

    /// The last points from `on` towards `end` that are closer than `below`.
    fn last_close(&self, other: &Edge, on: f64, end: f64, below: f64) -> (f64, f64) {
        let is_close = |on: f64| {
            let s = self.at(other, on);
            let gap = self.gap(other, (s, s + on));
            dot(gap, gap) < below * below
        };
        let (mut close, mut far) = (on, end);
        if is_close(end) {
            close = end;
        } else {
            for _ in 0..12 {
                let middle = f64::midpoint(close, far);
                if is_close(middle) {
                    close = middle;
                } else {
                    far = middle;
                }
            }
            // On the far side, so that nothing close is left out.
            close = far;
        }
        let s = self.at(other, close);
        (s, s + close)
    }
}

/// The boundary of a shape, edge by edge.
struct Boundary {
    edges: Vec<Edge>,
    boxes: Vec<Rect>,
    /// The edges of each ring.
    rings: Vec<Range<usize>>,
}

impl Boundary {
    fn of<'a>(rings: impl Iterator<Item = &'a Contour>) -> Boundary {
        let mut out = Boundary {
            edges: Vec::new(),
            boxes: Vec::new(),
            rings: Vec::new(),
        };
        for (ring, contour) in rings.enumerate() {
            let points = contour.points();
            let first = out.edges.len();
            let mut start = 0.0;
            for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                let from = (a.x.0 as f64, a.y.0 as f64);
                let whole = minus((b.x.0 as f64, b.y.0 as f64), from);
                let long = math::sqrt(dot(whole, whole));
                out.edges.push(Edge {
                    from,
                    way: (whole.0 / long, whole.1 / long),
                    long,
                    ring,
                    start,
                    around: 0.0,
                });
                out.boxes.push(Rect {
                    min: Point2::new(a.x.min(b.x), a.y.min(b.y)),
                    max: Point2::new(a.x.max(b.x), a.y.max(b.y)),
                });
                start += long;
            }
            out.edges[first..].iter_mut().for_each(|e| e.around = start);
            out.rings.push(first..out.edges.len());
        }
        out
    }

    /// The pairs of edges with two sides of a place narrower than `below`. A place beside which there is only a corner or
    /// a spur, up to `spur` along the boundary, into which no disc that wide fits, is none.
    fn narrow(&self, below: Nm, apart: Nm, spur: f64, through: Through) -> Vec<(usize, usize)> {
        let (near, far) = (below.0 as f64, apart.0 as f64);
        let mut pairs = Grid::new(&self.boxes, below, CELL).pairs(&self.boxes, below);
        pairs.retain(|&(i, j)| {
            let (a, b) = (&self.edges[i], &self.edges[j]);
            a.faces(b, near, far, through)
                .is_some_and(|at| a.ring != b.ring || !self.is_spur((i, j), at, near, spur))
        });
        pairs
    }

    fn is_spur(&self, (i, j): (usize, usize), (s, t): (f64, f64), below: f64, most: f64) -> bool {
        let (a, b) = (&self.edges[i], &self.edges[j]);
        let ahead = b.start - a.start;
        // The boundary between the points, both ways around.
        let on = a.last_close(b, t - s, b.long, below);
        let back = a.last_close(b, t - s, -a.long, below);
        let ring = self.rings[a.ring].clone();
        let way_on = ahead - on.0 + on.1;
        let way_back = a.around - ahead + back.0 - back.1;
        let corner = |k: usize| self.edges[k].from;
        let place = |e: &Edge, by: f64| along(e.from, e.way, by);
        (way_on <= most && {
            let mut points = vec![place(a, on.0)];
            points.extend((i + 1..=j).map(corner));
            points.push(place(b, on.1));
            is_filled(&points, below)
        }) || (way_back <= most && {
            let mut points = vec![place(b, back.1)];
            points.extend((j + 1..ring.end).chain(ring.start..=i).map(corner));
            points.push(place(a, back.0));
            is_filled(&points, below)
        })
    }
}

/// Whether no disc nearly as wide as `below` fits into a ring.
fn is_filled(points: &[Vector], below: f64) -> bool {
    let radius = 0.45 * below;
    let from = points[0];
    let next = points.iter().skip(1).chain(points.first());
    let double_area: f64 = points
        .iter()
        .zip(next)
        .map(|(a, b)| cross(minus(*a, from), minus(*b, from)))
        .sum();
    if double_area.abs() / 2.0 < 3.1 * radius * radius {
        return true;
    }
    let whole = |v: f64| Nm(round_f64_to_i64(v).unwrap_or(0));
    let ring = points.iter().map(|p| Point2::new(whole(p.0), whole(p.1)));
    let ring = Shape::polygon(&ring.collect::<Vec<_>>());
    ring.and_then(|s| s.shrink(whole(radius), Nm(1_000)))
        .is_ok_and(|s| s.is_empty())
}

/// The boxes of all places outside of `rings` that are narrower than `below`, with sides at least `apart` from each other
/// along the boundary. Corners are none, nor are slots up to `spur` along the boundary.
pub fn gaps<'a>(rings: impl Iterator<Item = &'a Contour>, below: Nm, apart: Nm, spur: f64) -> Vec<Rect> {
    let boundary = Boundary::of(rings);
    let pairs = boundary.narrow(below, apart, spur, Through::Outside).into_iter();
    let grown = |i: usize| grow(&boundary.boxes[i], below);
    pairs
        .map(|(i, j)| {
            let (a, b) = (grown(i), grown(j));
            Rect {
                min: Point2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y)),
                max: Point2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y)),
            }
        })
        .collect()
}

/// A boundary around a disc of some width and across a place narrower than it is more than twice as long as it is wide.
pub fn around_a_disc(below: Nm) -> Nm {
    Nm(below.0.saturating_mul(2))
}

/// Whether shrinking by half of `below` can take a piece apart or make it vanish.
pub fn may_be_narrow(piece: &Polygon, below: Nm) -> bool {
    let rings = std::iter::once(piece.outer()).chain(piece.holes());
    let limit = below.0 as f64;
    let narrow = || {
        let boundary = Boundary::of(rings);
        boundary.narrow(below, around_a_disc(below), SPUR * limit, Through::Shape)
    };
    // A small piece may be a spur all over.
    length(piece.outer()) < 4.0 * SPUR * limit || !narrow().is_empty()
}

/// Whether a ring of a shape is a hole that is narrower than `below` all along.
pub fn is_narrow_hole(ring: &Contour, below: Nm) -> bool {
    let points = ring.points();
    let next = points.iter().cycle().skip(1);
    let cross = |(a, b): (&Point2, &Point2)| {
        i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0)
    };
    let double_area: i128 = points.iter().zip(next).map(cross).sum();
    let narrow = round_f64_to_i64(below.0 as f64 * length(ring)).unwrap_or(i64::MAX);
    double_area < 0 && -double_area < i128::from(narrow)
}
