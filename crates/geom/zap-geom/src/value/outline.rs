//! The pieces of curves and outlines, and what is computed piece by piece.

use core::f64::consts::{PI, TAU};

use zap_base::abi::Segment;
use zap_base::num::round::isqrt_exact;
use zap_base::num::{Bound, Nm, Point2, Rational, math};

use super::{GeomError, about, snap, tolerance};
use crate::poly::step_angle;

/// A line or an arc between two points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub from: Point2,
    pub to: Point2,
    /// Center and whether it runs counter-clockwise.
    pub arc: Option<(Point2, bool)>,
}

/// An arc in floats, relative to its center.
#[derive(Clone, Copy, Debug)]
pub(super) struct Arc {
    pub center: Point2,
    /// At the start and at the end; rounding makes them differ by a nanometre or two.
    pub radii: (f64, f64),
    pub start: f64,
    /// Positive counter-clockwise, up to one turn. An arc that ends where it starts is a whole turn.
    pub sweep: f64,
}

pub(super) fn delta(a: Point2, b: Point2) -> (i128, i128) {
    let of = |a: Nm, b: Nm| i128::from(b.0) - i128::from(a.0);
    (of(a.x, b.x), of(a.y, b.y))
}

fn float((x, y): (i128, i128)) -> (f64, f64) {
    (x as f64, y as f64)
}

pub(super) fn gap(a: Point2, b: Point2) -> f64 {
    let (x, y) = float(delta(a, b));
    math::hypot(x, y)
}

pub(super) fn pieces(start: Point2, segments: &[Segment]) -> impl Iterator<Item = Piece> + '_ {
    let mut from = start;
    segments.iter().map(move |segment| {
        let piece = match *segment {
            Segment::Line { end } => Piece {
                from,
                to: end,
                arc: None,
            },
            Segment::Arc { end, center, ccw } => Piece {
                from,
                to: end,
                arc: Some((center, ccw)),
            },
        };
        from = piece.to;
        piece
    })
}

impl Arc {
    pub fn angle(&self, part: f64) -> f64 {
        self.start + self.sweep * part
    }

    /// Relative to the center.
    pub fn at(&self, part: f64) -> (f64, f64) {
        let radius = self.radii.0 + (self.radii.1 - self.radii.0) * part;
        let angle = self.angle(part);
        (radius * math::cos(angle), radius * math::sin(angle))
    }

    pub fn point(&self, part: f64) -> Result<Point2, GeomError> {
        let (x, y) = self.at(part);
        snap(self.center.x.0 as f64 + x, self.center.y.0 as f64 + y)
    }

    /// Whether the direction `angle` lies within the arc.
    pub fn covers(&self, angle: f64) -> bool {
        let turn = if self.sweep < 0.0 {
            self.start - angle
        } else {
            angle - self.start
        };
        let turn = turn - TAU * (turn / TAU).floor();
        turn <= self.sweep.abs() + 1e-12 || turn >= TAU - 1e-12
    }

    /// The quarter directions strictly inside, as parts of the arc in its order.
    fn quarters(&self) -> Vec<f64> {
        let (a, b) = (self.start, self.start + self.sweep);
        let (low, high) = (a.min(b), a.max(b));
        let mut out = Vec::new();
        let mut k = (low / (PI / 2.0)).ceil();
        while k * (PI / 2.0) < high {
            let part = (k * (PI / 2.0) - a) / self.sweep;
            if part > 1e-12 && part < 1.0 - 1e-12 {
                out.push(part);
            }
            k += 1.0;
        }
        if self.sweep < 0.0 {
            out.reverse();
        }
        out
    }
}

impl Piece {
    pub fn arc(&self) -> Option<Arc> {
        let (center, ccw) = self.arc?;
        let (u, v) = (delta(center, self.from), delta(center, self.to));
        let cross = u.0 * v.1 - u.1 * v.0;
        let dot = u.0 * v.0 + u.1 * v.1;
        let turn = math::atan2(cross as f64, dot as f64);
        let sweep = match ccw {
            true if turn <= 0.0 => turn + TAU,
            false if turn >= 0.0 => turn - TAU,
            _ => turn,
        };
        let (u, v) = (float(u), float(v));
        Some(Arc {
            center,
            radii: (math::hypot(u.0, u.1), math::hypot(v.0, v.1)),
            start: math::atan2(u.1, u.0),
            sweep,
        })
    }

    pub fn reversed(&self) -> Piece {
        Piece {
            from: self.to,
            to: self.from,
            arc: self.arc.map(|(center, ccw)| (center, !ccw)),
        }
    }

    pub fn segment(&self) -> Segment {
        match self.arc {
            None => Segment::Line { end: self.to },
            Some((center, ccw)) => Segment::Arc {
                end: self.to,
                center,
                ccw,
            },
        }
    }

    pub fn length(&self) -> f64 {
        match self.arc() {
            None => gap(self.from, self.to),
            Some(arc) => (arc.radii.0 + arc.radii.1) / 2.0 * arc.sweep.abs(),
        }
    }

    /// The point at a fraction of the piece.
    pub fn point(&self, part: f64) -> Result<Point2, GeomError> {
        match self.arc() {
            None => {
                let (x, y) = float(delta(self.from, self.to));
                snap(self.from.x.0 as f64 + x * part, self.from.y.0 as f64 + y * part)
            }
            Some(arc) => arc.point(part),
        }
    }

    /// The chords from after `from` up to and including `to`.
    pub fn flatten(&self, out: &mut Vec<Point2>) -> Result<(), GeomError> {
        if let Some(arc) = self.arc() {
            let radius = arc.radii.0.max(arc.radii.1);
            let whole = Nm((radius.round() as i64).max(1));
            let step = step_angle(whole, tolerance(radius))?;
            let count = (arc.sweep.abs() / step).ceil().max(1.0);
            let mut k = 1.0;
            while k < count {
                out.push(arc.point(k / count)?);
                k += 1.0;
            }
        }
        out.push(self.to);
        Ok(())
    }

    /// Pieces that rise or fall over their whole length, as height at both ends and the arc with its middle part.
    fn monotone(&self) -> Vec<Rise> {
        let (from, to) = (self.from.y.0 as f64, self.to.y.0 as f64);
        let Some(arc) = self.arc() else {
            return vec![Rise {
                from,
                to,
                right: false,
            }];
        };
        let mut out = Vec::new();
        let mut parts = arc.quarters();
        parts.push(1.0);
        let (mut before, mut height) = (0.0, from);
        for part in parts {
            let end = if part < 1.0 {
                self.center_y() + arc.at(part).1
            } else {
                to
            };
            let middle = arc.angle((before + part) / 2.0);
            out.push(Rise {
                from: height,
                to: end,
                right: math::cos(middle) > 0.0,
            });
            (before, height) = (part, end);
        }
        out
    }

    fn center_y(&self) -> f64 {
        self.arc.map_or(0.0, |(c, _)| c.y.0 as f64)
    }

    /// How often a ray from `p` to the right crosses the piece. The ray runs half a nanometre above `p`, so it meets no
    /// end of a piece.
    pub fn crossings(&self, p: Point2) -> usize {
        let y = p.y.0 as f64 + 0.5;
        let mut count = 0;
        for rise in self.monotone() {
            if (rise.from < y) == (rise.to < y) {
                continue;
            }
            let x = match self.arc() {
                None => {
                    let (dx, dy) = float(delta(self.from, self.to));
                    self.from.x.0 as f64 + dx * ((y - rise.from) / dy)
                }
                Some(arc) => {
                    let (r, h) = (arc.radii.0, y - self.center_y());
                    let half = math::sqrt((r * r - h * h).max(0.0));
                    arc.center.x.0 as f64 + if rise.right { half } else { -half }
                }
            };
            count += usize::from(x > p.x.0 as f64);
        }
        count
    }

    /// The points that bound it.
    pub fn extremes(&self) -> Result<Vec<Point2>, GeomError> {
        let mut out = vec![self.from, self.to];
        if let Some(arc) = self.arc() {
            for part in arc.quarters() {
                out.push(arc.point(part)?);
            }
        }
        Ok(out)
    }
}

/// See [`Piece::monotone`].
struct Rise {
    from: f64,
    to: f64,
    /// On the right half of the circle.
    right: bool,
}

/// The length of pieces whose edges lie within `slack` of the true curve.
pub(super) fn length(pieces: impl Iterator<Item = Piece>, slack: Nm) -> Bound {
    let mut exact = (slack == Nm::ZERO).then_some(0i128);
    let (mut sum, mut margin) = (0.0, 0.0);
    let slack = slack.0 as f64;
    for piece in pieces {
        let length = piece.length();
        sum += length;
        margin += length * 1e-12;
        if let Some(arc) = piece.arc() {
            margin += 2.0 * arc.sweep.abs().max(1.0);
            exact = None;
            continue;
        }
        if slack > 0.0 {
            // What an arc over a chord `l` with the height `s` is longer than it, and the rounding of its ends.
            margin += (6.0 * slack * slack / length.max(1.0)).min(2.0 * slack) + 2.0;
        }
        let (x, y) = delta(piece.from, piece.to);
        exact = exact.and_then(|sum| {
            let square = x.checked_mul(x)?.checked_add(y.checked_mul(y)?)?;
            sum.checked_add(isqrt_exact(square)?)
        });
    }
    match exact.and_then(|n| Rational::new(n, 1)) {
        Some(n) => Bound::Exact(n),
        None => about(sum, margin),
    }
}

/// Twice the signed area of closed pieces and the first moments of the area, relative to `origin`.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Moments {
    /// Of the polygon through the ends: twice the area, six times the moments.
    pub polygon: (i128, i128, i128),
    /// Between the chords and the arcs: area and moments.
    pub arcs: (f64, f64, f64),
    pub has_arcs: bool,
}

impl Moments {
    pub fn add(&mut self, piece: &Piece, origin: Point2) -> Option<()> {
        let (ax, ay) = delta(origin, piece.from);
        let (bx, by) = delta(origin, piece.to);
        let cross = ax.checked_mul(by)?.checked_sub(ay.checked_mul(bx)?)?;
        let (area, mx, my) = &mut self.polygon;
        *area = area.checked_add(cross)?;
        *mx = mx.checked_add((ax + bx).checked_mul(cross)?)?;
        *my = my.checked_add((ay + by).checked_mul(cross)?)?;
        if let Some(arc) = piece.arc() {
            self.has_arcs = true;
            let r = (arc.radii.0 + arc.radii.1) / 2.0;
            let area = r * r / 2.0 * (arc.sweep - math::sin(arc.sweep));
            let s = math::sin(arc.sweep / 2.0);
            let away = 2.0 / 3.0 * r * r * r * s * s * s;
            let middle = arc.angle(0.5);
            let (cx, cy) = float(delta(origin, arc.center));
            self.arcs.0 += area;
            self.arcs.1 += area * cx + away * math::cos(middle);
            self.arcs.2 += area * cy + away * math::sin(middle);
        }
        Some(())
    }

    pub fn area(&self) -> f64 {
        self.polygon.0 as f64 / 2.0 + self.arcs.0
    }
}
