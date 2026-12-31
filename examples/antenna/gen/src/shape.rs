//! From the path to outlines. Floats are nanometres; only the outlines are rounded.

use core::cmp::Ordering;
use core::f64::consts::{PI, TAU};

use zap_guest::num::math::{atan2, cos, hypot, sin};
use zap_guest::num::{Nm, Point2};
use zap_guest::{Curve, Region, Segment};

use crate::resonance::Meander;

type Vector = (f64, f64);

/// Arcs become lines of at most this angle.
const ARC_STEP: f64 = PI / 36.0;

enum Piece {
    Line {
        start: Vector,
        dir: Vector,
    },
    Arc {
        center: Vector,
        radius: f64,
        from: f64,
        sign: f64,
    },
}

/// The path by its length.
pub struct Spine {
    /// With the distance at which each starts.
    pieces: Vec<(f64, Piece)>,
    length: f64,
}

fn vector(p: Point2) -> Vector {
    (p.x.get() as f64, p.y.get() as f64)
}

impl Spine {
    pub fn new(path: &Curve) -> Result<Spine, String> {
        if path.closed {
            return Err("`path` must be open: it leads from the feed to the end of the antenna".to_owned());
        }
        let (mut pieces, mut length) = (Vec::new(), 0.0);
        let mut start = path.start;
        for segment in &path.segments {
            let (from, to) = (vector(start), vector(segment.end()));
            let (size, piece) = match segment {
                Segment::Line { .. } => {
                    let size = hypot(to.0 - from.0, to.1 - from.1);
                    let dir = ((to.0 - from.0) / size, (to.1 - from.1) / size);
                    (size, Piece::Line { start: from, dir })
                }
                Segment::Arc { center, ccw, .. } => {
                    let center = vector(*center);
                    let angle = |p: Vector| atan2(p.1 - center.1, p.0 - center.0);
                    let sign = if *ccw { 1.0 } else { -1.0 };
                    let mut sweep = sign * (angle(to) - angle(from));
                    if sweep <= 0.0 {
                        // Also from a point to itself: the full circle.
                        sweep += TAU;
                    }
                    let radius = hypot(from.0 - center.0, from.1 - center.1);
                    let piece = Piece::Arc {
                        center,
                        radius,
                        from: angle(from),
                        sign,
                    };
                    (sweep * radius, piece)
                }
            };
            if size > 0.0 {
                pieces.push((length, piece));
                length += size;
            }
            start = segment.end();
        }
        if pieces.is_empty() {
            return Err("`path` has no length".to_owned());
        }
        Ok(Spine { pieces, length })
    }

    pub fn length(&self) -> f64 {
        self.length
    }

    /// The point at `distance` and the direction of the path there.
    fn at(&self, distance: f64) -> (Vector, Vector) {
        let next = self.pieces.partition_point(|(start, _)| *start <= distance);
        // The first piece starts at zero and there is one.
        let (start, piece) = &self.pieces[next.max(1) - 1];
        let along = distance - start;
        match piece {
            Piece::Line { start, dir } => ((start.0 + dir.0 * along, start.1 + dir.1 * along), *dir),
            Piece::Arc {
                center,
                radius,
                from,
                sign,
            } => {
                let angle = from + sign * along / radius;
                let (x, y) = (cos(angle), sin(angle));
                (
                    (center.0 + radius * x, center.1 + radius * y),
                    (-sign * y, sign * x),
                )
            }
        }
    }

    /// The path from one distance to another, both ends included, arcs as lines.
    fn between(&self, from: f64, to: f64) -> Vec<Vector> {
        let mut points = vec![self.at(from).0];
        let ends = self
            .pieces
            .iter()
            .skip(1)
            .map(|(start, _)| *start)
            .chain([self.length]);
        for ((start, piece), end) in self.pieces.iter().zip(ends) {
            let (start, end) = (start.max(from), end.min(to));
            if start >= end {
                continue;
            }
            let steps = match piece {
                Piece::Line { .. } => 1.0,
                Piece::Arc { radius, .. } => ((end - start) / radius / ARC_STEP).ceil(),
            };
            let mut step = 1.0;
            while step < steps {
                points.push(self.at(start + (end - start) * step / steps).0);
                step += 1.0;
            }
            points.push(self.at(end).0);
        }
        points
    }

    /// The path, longer by `by` at its end.
    pub fn extended(&self, by: f64) -> Vec<Vector> {
        let mut points = self.between(0.0, self.length);
        let (end, dir) = self.at(self.length);
        points.push((end.0 + dir.0 * by, end.1 + dir.1 * by));
        points
    }

    /// The middle of the copper: the turns lie in the middle of the path, what is left of it at both ends.
    pub fn meander(&self, meander: &Meander) -> Vec<Vector> {
        let Meander {
            turns, pitch, depth, ..
        } = *meander;
        if depth <= 0.0 {
            return self.between(0.0, self.length);
        }
        let lead = (self.length - turns * pitch) / 2.0;
        let mut points = self.between(0.0, lead);
        let (mut turn, mut side) = (0.0, 1.0);
        while turn < turns {
            for distance in [lead + turn * pitch, lead + (turn + 1.0) * pitch] {
                let (p, dir) = self.at(distance);
                let across = side * depth / 2.0;
                points.push((p.0 - dir.1 * across, p.1 + dir.0 * across));
            }
            turn += 1.0;
            side = -side;
        }
        points.extend(self.between(self.length - lead, self.length));
        points
    }
}

pub fn length(points: &[Vector]) -> f64 {
    points
        .windows(2)
        .map(|pair| hypot(pair[1].0 - pair[0].0, pair[1].1 - pair[0].1))
        .sum()
}

/// The area within `width / 2` of the line through `points`, with sharp corners and flat ends. `None` if its outline
/// would cross or touch itself.
pub fn stroke(points: &[Vector], width: f64) -> Option<Region> {
    let mut dirs: Vec<Vector> = Vec::new();
    let mut kept: Vec<Vector> = Vec::new();
    for p in points {
        if let Some(last) = kept.last() {
            let (dx, dy) = (p.0 - last.0, p.1 - last.1);
            let size = hypot(dx, dy);
            // Rounding leaves two copies of a point less than a nanometre apart.
            if size < 1.0 {
                continue;
            }
            dirs.push((dx / size, dy / size));
        }
        kept.push(*p);
    }
    let (mut right, mut left) = (Vec::new(), Vec::new());
    for (i, p) in kept.iter().enumerate() {
        let before = dirs.get(i.wrapping_sub(1)).or(dirs.first())?;
        let after = dirs.get(i).or(dirs.last())?;
        let (sum, dot) = (
            (before.0 + after.0, before.1 + after.1),
            before.0 * after.0 + before.1 * after.1,
        );
        // Both edges meet at this distance along the sum of the normals; a turn back has no corner.
        if dot < -0.9 {
            return None;
        }
        let scale = width / 2.0 / (1.0 + dot);
        let (x, y) = (-sum.1 * scale, sum.0 * scale);
        left.push(round(p.0 + x, p.1 + y)?);
        right.push(round(p.0 - x, p.1 - y)?);
    }
    // Along the right side and back along the left one is counter-clockwise.
    let mut outline: Vec<Point2> = right.into_iter().chain(left.into_iter().rev()).collect();
    simplify(&mut outline);
    if outline.len() < 3 || crosses(&outline) {
        return None;
    }
    Curve::polyline(&outline, true).map(|outline| Region(vec![outline]))
}

fn round(x: f64, y: f64) -> Option<Point2> {
    let nm = |v: f64| zap_guest::num::round::round_f64_to_i64(v).map(Nm);
    Some(Point2::new(nm(x)?, nm(y)?))
}

/// Drops the points that lie straight between their neighbours.
fn simplify(outline: &mut Vec<Point2>) {
    outline.dedup();
    let mut i = 0;
    while i < outline.len() && outline.len() > 3 {
        let n = outline.len();
        let (a, b, c) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
        if Point2::orientation(a, b, c) == Ordering::Equal && within(a, c, b) {
            outline.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Whether `p`, on the line through `a` and `b`, lies between them.
fn within(a: Point2, b: Point2, p: Point2) -> bool {
    let between = |a: Nm, b: Nm, p: Nm| a.min(b) <= p && p <= a.max(b);
    between(a.x, b.x, p.x) && between(a.y, b.y, p.y)
}

/// Whether two edges without a common corner meet.
fn crosses(outline: &[Point2]) -> bool {
    let n = outline.len();
    let edge = |i: usize| (outline[i], outline[(i + 1) % n]);
    (0..n).any(|i| {
        (i + 2..n)
            .filter(|j| (j + 1) % n != i)
            .any(|j| meet(edge(i), edge(j)))
    })
}

fn meet((a, b): (Point2, Point2), (c, d): (Point2, Point2)) -> bool {
    let turn = Point2::orientation;
    let (abc, abd, cda, cdb) = (turn(a, b, c), turn(a, b, d), turn(c, d, a), turn(c, d, b));
    (abc != abd && cda != cdb)
        || (abc == Ordering::Equal && within(a, b, c))
        || (abd == Ordering::Equal && within(a, b, d))
        || (cda == Ordering::Equal && within(c, d, a))
        || (cdb == Ordering::Equal && within(c, d, b))
}
