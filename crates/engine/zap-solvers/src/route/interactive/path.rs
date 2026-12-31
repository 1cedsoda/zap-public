//! The centre line of a track: points, some stretches of which are the chords of an arc.

use zap_base::num::Point2;

use super::exact::{along, dist_sq, nearest_step, pt, steps};
use super::{Arc, Vertex};

/// Chords stay within this of their arc; the copper of a chord counts as wider by [`CHORD_EXTRA`], so a
/// clearance to an arc is never missed and is measured at most this much too small.
const SAGITTA: i64 = 1_000;
/// What a chord's copper width grows by: the sagitta and the rounding of its ends, on both sides.
pub const CHORD_EXTRA: i64 = 2 * (SAGITTA + 2);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Span {
    first: usize,
    last: usize,
    arc: Arc,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Path {
    points: Vec<Point2>,
    /// Point ranges that are arcs, in order, without overlap.
    arcs: Vec<Span>,
}

/// The point of the arc half way from `a` to `b` counter-clockwise around `c`.
fn middle(a: Point2, b: Point2, c: Point2) -> Point2 {
    let (ax, ay) = (i128::from(a.x.0 - c.x.0), i128::from(a.y.0 - c.y.0));
    let (bx, by) = (i128::from(b.x.0 - c.x.0), i128::from(b.y.0 - c.y.0));
    let (mut mx, mut my) = (ax + bx, ay + by);
    let turn = ax * by - ay * bx;
    if turn < 0 {
        (mx, my) = (-mx, -my);
    } else if turn == 0 && ax * bx + ay * by < 0 {
        (mx, my) = (-ay, ax);
    }
    let radius = (((ax * ax + ay * ay) << 20).isqrt() + ((bx * bx + by * by) << 20).isqrt()) / 2;
    let norm = ((mx * mx + my * my) << 20).isqrt().max(1);
    let scale = |v: i128| i64::try_from((v * radius + (norm / 2) * v.signum()) / norm).unwrap_or(0);
    pt(c.x.0 + scale(mx), c.y.0 + scale(my))
}

/// The points strictly between `a` and `b` on the arc around `c`, counter-clockwise.
fn chords(a: Point2, b: Point2, c: Point2, depth: u32, out: &mut Vec<Point2>) {
    let m = middle(a, b, c);
    let half = a.midpoint(b);
    let small = i128::from(SAGITTA) * i128::from(SAGITTA);
    // The first split is unconditional: beyond half a turn the chord's middle says nothing.
    if m == a || m == b || depth == 0 || (depth < 16 && dist_sq(m, half) <= small) {
        return;
    }
    chords(a, m, c, depth - 1, out);
    out.push(m);
    chords(m, b, c, depth - 1, out);
}

impl Path {
    pub fn straight(points: Vec<Point2>) -> Path {
        Path {
            points,
            arcs: Vec::new(),
        }
    }

    pub fn new(vertices: &[Vertex]) -> Path {
        let mut path = Path::default();
        for (i, v) in vertices.iter().enumerate() {
            path.points.push(v.at);
            let (Some(arc), Some(next)) = (v.arc, vertices.get(i + 1)) else {
                continue;
            };
            let first = path.points.len() - 1;
            let mut between = Vec::new();
            if arc.clockwise {
                chords(next.at, v.at, arc.center, 16, &mut between);
                between.reverse();
            } else {
                chords(v.at, next.at, arc.center, 16, &mut between);
            }
            path.points.extend(between);
            path.arcs.push(Span {
                first,
                last: path.points.len(),
                arc,
            });
        }
        path
    }

    pub fn vertices(&self) -> Vec<Vertex> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.points.len() {
            let span = self.arcs.iter().find(|s| s.first == i);
            out.push(Vertex {
                at: self.points[i],
                arc: span.map(|s| s.arc),
            });
            i = span.map_or(i + 1, |s| s.last);
        }
        out
    }

    pub fn points(&self) -> &[Point2] {
        &self.points
    }

    pub fn first(&self) -> Option<Point2> {
        self.points.first().copied()
    }

    pub fn last(&self) -> Option<Point2> {
        self.points.last().copied()
    }

    /// Whether segment `i` (from point `i` to the next) is a chord of an arc.
    pub fn is_chord(&self, i: usize) -> bool {
        self.arcs.iter().any(|s| (s.first..s.last).contains(&i))
    }

    /// Whether point `i` belongs to an arc, its ends included.
    pub fn on_arc(&self, i: usize) -> bool {
        self.arcs.iter().any(|s| (s.first..=s.last).contains(&i))
    }

    /// The point range of the arc whose chord segment `i` is.
    pub fn arc_range(&self, i: usize) -> Option<(usize, usize)> {
        let span = self.arcs.iter().find(|s| (s.first..s.last).contains(&i))?;
        Some((span.first, span.last))
    }

    /// Replaces the points from `first` to `last` (both included). Arcs that lose a chord become the chords
    /// that are left; the others stay arcs.
    pub fn splice(&mut self, first: usize, last: usize, points: &[Point2]) {
        let (removed, added) = (last + 1 - first, points.len());
        self.arcs.retain(|s| s.last <= first || s.first >= last);
        // An arc may keep touching the changed stretch only where the end point stays.
        let (head, tail) = (points.first().copied(), points.last().copied());
        let (old_head, old_tail) = (self.points.get(first).copied(), self.points.get(last).copied());
        self.arcs
            .retain(|s| (s.last != first || head == old_head) && (s.first != last || tail == old_tail));
        for s in &mut self.arcs {
            if s.first >= last {
                s.first = s.first + added - removed;
                s.last = s.last + added - removed;
            }
        }
        self.points.splice(first..=last, points.iter().copied());
    }

    pub fn reverse(&mut self) {
        let end = self.points.len().saturating_sub(1);
        self.points.reverse();
        for s in &mut self.arcs {
            (s.first, s.last) = (end - s.last, end - s.first);
            s.arc.clockwise = !s.arc.clockwise;
        }
        self.arcs.reverse();
    }

    /// The two parts at `p`, a position on segment `i`; on an arc the cut is at the nearest chord end.
    /// `None` when a part would be empty.
    pub fn split(&self, i: usize, p: Point2) -> Option<(Path, Path)> {
        let (a, b) = (*self.points.get(i)?, *self.points.get(i + 1)?);
        let mut whole = self.clone();
        let at = if self.is_chord(i) {
            if nearest_step(p, a, b) * 2 < steps(a, b) {
                i
            } else {
                i + 1
            }
        } else {
            let q = along(a, b, nearest_step(p, a, b));
            if q == a {
                i
            } else if q == b {
                i + 1
            } else {
                whole.splice(i, i + 1, &[a, q, b]);
                i + 1
            }
        };
        if at == 0 || at + 1 >= whole.points.len() {
            return None;
        }
        let mut parts = (Path::default(), Path::default());
        parts.0.points = whole.points[..=at].to_vec();
        parts.1.points = whole.points[at..].to_vec();
        for s in &whole.arcs {
            if s.first < at {
                parts.0.arcs.push(Span {
                    last: s.last.min(at),
                    ..s.clone()
                });
            }
            if s.last > at {
                parts.1.arcs.push(Span {
                    first: s.first.max(at) - at,
                    last: s.last - at,
                    arc: s.arc,
                });
            }
        }
        Some(parts)
    }
}
