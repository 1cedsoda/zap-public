//! The gap between shapes.

use zap_base::num::round::isqrt_exact;
use zap_base::num::{Bound, Nm, Point2, Rational, math};

use super::outline::{Arc, Piece, delta, gap};
use super::{Curve, GeomError, Region, about};

/// What a distance is measured from.
#[derive(Clone, Copy, Debug)]
pub enum Shape<'a> {
    Point(Point2),
    Curve(&'a Curve),
    Region(&'a Region),
}

impl Shape<'_> {
    fn pieces(&self) -> Vec<Piece> {
        match self {
            Shape::Point(p) => vec![Piece {
                from: *p,
                to: *p,
                arc: None,
            }],
            Shape::Curve(c) => c.pieces().collect(),
            Shape::Region(r) => r.pieces().collect(),
        }
    }

    fn slack(&self) -> Nm {
        match self {
            Shape::Point(_) => Nm::ZERO,
            Shape::Curve(c) => c.slack(),
            Shape::Region(r) => r.slack(),
        }
    }

    fn holds(&self, other: &[Piece]) -> bool {
        matches!((self, other.first()), (Shape::Region(r), Some(first)) if r.contains(first.from))
    }
}

/// Between two shapes in nanometres, 0 where they touch or overlap; exact where only straight edges and points are
/// nearest and the result is rational.
pub fn distance(a: Shape<'_>, b: Shape<'_>) -> Result<Bound, GeomError> {
    let (x, y) = (a.pieces(), b.pieces());
    if x.is_empty() || y.is_empty() {
        return Err(GeomError::no_area());
    }
    if a.holds(&y) || b.holds(&x) {
        return Ok(Bound::ZERO);
    }
    let mut least = Gap::far();
    for p in &x {
        for q in &y {
            least.take(between(p, q));
        }
    }
    let slack = (a.slack().0 + b.slack().0) as f64;
    if slack <= 0.0
        && let Some(root) = least.square.and_then(root)
    {
        return Ok(Bound::Exact(root));
    }
    // The least distance is not negative, however loosely it is known.
    let margin = slack + least.margin + least.nm * 1e-12;
    let (low, high) = ((least.nm - margin).max(0.0), least.nm + margin);
    Ok(about((low + high) / 2.0, (high - low) / 2.0))
}

/// A distance, with its square where that is rational.
#[derive(Clone, Copy, Debug)]
struct Gap {
    nm: f64,
    square: Option<Rational>,
    margin: f64,
}

impl Gap {
    fn far() -> Gap {
        Gap {
            nm: f64::INFINITY,
            square: None,
            margin: 0.0,
        }
    }

    fn zero() -> Gap {
        Gap {
            nm: 0.0,
            square: Some(Rational::ZERO),
            margin: 0.0,
        }
    }

    /// Involves an arc, whose ends are rounded.
    fn round(nm: f64) -> Gap {
        Gap {
            nm: nm.abs(),
            square: None,
            margin: 2.0,
        }
    }

    fn take(&mut self, other: Gap) {
        if other.nm < self.nm {
            *self = other;
        }
    }
}

fn root(square: Rational) -> Option<Rational> {
    Rational::new(
        isqrt_exact(square.numerator())?,
        isqrt_exact(square.denominator())?,
    )
}

fn between(a: &Piece, b: &Piece) -> Gap {
    match (a.arc(), b.arc()) {
        (None, None) => lines(a, b),
        (Some(arc), None) => line_arc(b, a, &arc),
        (None, Some(arc)) => line_arc(a, b, &arc),
        (Some(x), Some(y)) => arcs((a, &x), (b, &y)),
    }
}

fn points(a: Point2, b: Point2) -> Gap {
    let (x, y) = delta(a, b);
    let square = x.checked_mul(x).and_then(|x| x.checked_add(y.checked_mul(y)?));
    Gap {
        nm: gap(a, b),
        square: square.and_then(|s| Rational::new(s, 1)),
        margin: 0.0,
    }
}

/// From a point to a straight piece.
fn to_line(p: Point2, line: &Piece) -> Gap {
    let (dx, dy) = delta(line.from, line.to);
    let (px, py) = delta(line.from, p);
    let wide = |a: i128, b: i128, c: i128, d: i128| a.checked_mul(b)?.checked_add(c.checked_mul(d)?);
    let ends = || {
        let mut near = points(p, line.from);
        near.take(points(p, line.to));
        near
    };
    let (Some(along), Some(square), Some(cross)) =
        (wide(px, dx, py, dy), wide(dx, dx, dy, dy), wide(dx, py, -dy, px))
    else {
        return ends();
    };
    if along <= 0 || along >= square {
        return ends();
    }
    let ratio = Rational::new(cross, square);
    Gap {
        nm: (cross as f64).abs() / math::sqrt(square as f64),
        square: ratio.and_then(|r| r.checked_mul(Rational::new(cross, 1)?)),
        margin: 0.0,
    }
}

fn lines(a: &Piece, b: &Piece) -> Gap {
    let turn = |p, q, r| Point2::orientation(p, q, r);
    let apart = |x: core::cmp::Ordering, y: core::cmp::Ordering| x.is_ne() && y.is_ne() && x != y;
    if apart(turn(a.from, a.to, b.from), turn(a.from, a.to, b.to))
        && apart(turn(b.from, b.to, a.from), turn(b.from, b.to, a.to))
    {
        return Gap::zero();
    }
    let mut near = to_line(a.from, b);
    near.take(to_line(a.to, b));
    near.take(to_line(b.from, a));
    near.take(to_line(b.to, a));
    near
}

fn to_arc(p: Point2, piece: &Piece, arc: &Arc) -> Gap {
    let (x, y) = delta(arc.center, p);
    let (x, y) = (x as f64, y as f64);
    let mut near = points(p, piece.from);
    near.take(points(p, piece.to));
    let away = math::hypot(x, y);
    if away <= 0.0 || arc.covers(math::atan2(y, x)) {
        near.take(Gap::round(away - arc.radii.0));
    }
    near
}

fn line_arc(line: &Piece, piece: &Piece, arc: &Arc) -> Gap {
    let mut near = to_arc(line.from, piece, arc);
    near.take(to_arc(line.to, piece, arc));
    near.take(to_line(piece.from, line));
    near.take(to_line(piece.to, line));
    let (dx, dy) = delta(line.from, line.to);
    let (dx, dy) = (dx as f64, dy as f64);
    let length = math::hypot(dx, dy);
    if length <= 0.0 {
        return near;
    }
    let (ux, uy) = (dx / length, dy / length);
    let (cx, cy) = delta(line.from, arc.center);
    let (cx, cy) = (cx as f64, cy as f64);
    // The foot of the center on the line, and where the line meets the circle.
    let (foot, away) = (cx * ux + cy * uy, cx * uy - cy * ux);
    let on_line = |t: f64| (0.0..=length).contains(&t);
    let facing = |t: f64| arc.covers(math::atan2(uy * t - cy, ux * t - cx));
    let r = arc.radii.0;
    if away.abs() <= r {
        let half = math::sqrt(r * r - away * away);
        if [foot - half, foot + half]
            .into_iter()
            .any(|t| on_line(t) && facing(t))
        {
            return Gap::zero();
        }
    } else if on_line(foot) && facing(foot) {
        near.take(Gap::round(away.abs() - r));
    }
    near
}

fn arcs((a, x): (&Piece, &Arc), (b, y): (&Piece, &Arc)) -> Gap {
    let mut near = to_arc(a.from, b, y);
    near.take(to_arc(a.to, b, y));
    near.take(to_arc(b.from, a, x));
    near.take(to_arc(b.to, a, x));
    let (dx, dy) = delta(x.center, y.center);
    let (dx, dy) = (dx as f64, dy as f64);
    let d = math::hypot(dx, dy);
    let (r, s) = (x.radii.0, y.radii.0);
    if d <= 0.0 {
        // Around one center an end of one faces the other, or they do not face each other.
        return near;
    }
    let toward = math::atan2(dy, dx);
    if d <= r + s && d >= (r - s).abs() {
        // Where the circles meet, seen from the first center.
        let along = (d * d + r * r - s * s) / (2.0 * d);
        let half = math::sqrt((r * r - along * along).max(0.0));
        for side in [half, -half] {
            let angle = toward + math::atan2(side, along);
            let other = math::atan2(r * math::sin(angle) - dy, r * math::cos(angle) - dx);
            if x.covers(angle) && y.covers(other) {
                return Gap::zero();
            }
        }
    }
    let back = toward + core::f64::consts::PI;
    for (p, at) in [(toward, r), (back, -r)] {
        for (q, on) in [(toward, d + s), (back, d - s)] {
            if x.covers(p) && y.covers(q) {
                near.take(Gap::round(on - at));
            }
        }
    }
    near
}
