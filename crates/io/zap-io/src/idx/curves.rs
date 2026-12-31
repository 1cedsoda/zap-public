//! Curves of a file as closed rings of lines and arcs. Lengths are nanometres in floats until a ring is closed.

use core::f64::consts::PI;

use zap_base::num::{Nm, Point2, math};
use zap_geom::mech::exchange::Ring;
use zap_geom::poly::{Arc, Side};
use zap_geom::value::snap;

type Xy = (f64, f64);

/// Ends that are nearer than this are one point. Tools write four to six digits of a millimetre.
const JOIN: f64 = 10_000.0;
/// The chords of a whole ellipse, which is no arc.
const CHORDS: u32 = 180;

/// A line or an arc between two points, with the angle it turns by in radians, counter-clockwise if positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub from: Xy,
    pub to: Xy,
    pub sweep: f64,
}

impl Span {
    pub fn line(from: Xy, to: Xy) -> Span {
        Span { from, to, sweep: 0.0 }
    }

    fn reversed(self) -> Span {
        Span {
            from: self.to,
            to: self.from,
            sweep: -self.sweep,
        }
    }

    /// Center and radius.
    fn circle(&self) -> Option<(Xy, f64)> {
        let (dx, dy) = (self.to.0 - self.from.0, self.to.1 - self.from.1);
        let chord = math::hypot(dx, dy);
        let half = self.sweep / 2.0;
        if chord < 1.0 || half.abs() < 1e-9 {
            return None;
        }
        let away = 0.5 / math::tan(half);
        let mid = ((self.from.0 + self.to.0) / 2.0, (self.from.1 + self.to.1) / 2.0);
        let center = (mid.0 - dy * away, mid.1 + dx * away);
        Some((center, chord / (2.0 * math::sin(half).abs())))
    }

    fn map(self, by: &impl Fn(Xy) -> Xy, flips: bool) -> Span {
        Span {
            from: by(self.from),
            to: by(self.to),
            sweep: if flips { -self.sweep } else { self.sweep },
        }
    }
}

/// What a curve of the file is.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Curve {
    Spans(Vec<Span>),
    Circle { center: Xy, radius: f64 },
}

impl Curve {
    pub fn polyline(points: &[Xy]) -> Curve {
        Curve::Spans(points.windows(2).map(|w| Span::line(w[0], w[1])).collect())
    }

    pub fn ellipse(center: Xy, a: f64, b: f64) -> Curve {
        let at = |i: u32| {
            let (sin, cos) = math::sin_cos(2.0 * PI * f64::from(i % CHORDS) / f64::from(CHORDS));
            (center.0 + a * cos, center.1 + b * sin)
        };
        let points: Vec<Xy> = (0..=CHORDS).map(at).collect();
        Curve::polyline(&points)
    }

    /// The arc of the standard: 360 degrees is a circle around `from` through `to`.
    pub fn arc(from: Xy, to: Xy, degrees: f64) -> Curve {
        if degrees.abs() >= 360.0 {
            return Curve::Circle {
                center: from,
                radius: math::hypot(to.0 - from.0, to.1 - from.1),
            };
        }
        let sweep = degrees * PI / 180.0;
        Curve::Spans(vec![Span { from, to, sweep }])
    }

    /// The circle through three points.
    pub fn through(p: Xy, q: Xy, r: Xy) -> Option<Curve> {
        let (b, c) = ((q.0 - p.0, q.1 - p.1), (r.0 - p.0, r.1 - p.1));
        let cross = 2.0 * (b.0 * c.1 - b.1 * c.0);
        if cross.abs() < 1.0 {
            return None;
        }
        let (bb, cc) = (b.0 * b.0 + b.1 * b.1, c.0 * c.0 + c.1 * c.1);
        let own = ((c.1 * bb - b.1 * cc) / cross, (b.0 * cc - c.0 * bb) / cross);
        Some(Curve::Circle {
            center: (p.0 + own.0, p.1 + own.1),
            radius: math::hypot(own.0, own.1),
        })
    }

    /// Moved by a map without scale; `flips` says whether it mirrors.
    pub fn map(self, by: &impl Fn(Xy) -> Xy, flips: bool) -> Curve {
        match self {
            Curve::Spans(spans) => Curve::Spans(spans.into_iter().map(|s| s.map(by, flips)).collect()),
            Curve::Circle { center, radius } => Curve::Circle {
                center: by(center),
                radius,
            },
        }
    }
}

/// The rings that curves close, and whether some were left open. A tool may write the sides of a ring in any
/// direction, and most write them in order.
pub(super) fn rings(curves: &[Curve]) -> (Vec<Ring>, bool) {
    let mut out = Vec::new();
    let mut open = false;
    let mut left: Vec<Span> = Vec::new();
    for curve in curves {
        match curve {
            Curve::Circle { center, radius } => match circle(*center, *radius) {
                Some(ring) => out.push(ring),
                None => open = true,
            },
            Curve::Spans(spans) => left.extend(spans),
        }
    }
    let near = |a: Xy, b: Xy| math::hypot(a.0 - b.0, a.1 - b.1) <= JOIN;
    left.retain(|s| !near(s.from, s.to) || s.sweep.abs() > PI);
    left.reverse();
    while let Some(first) = left.pop() {
        let mut ring = vec![first];
        let mut end = first.to;
        while !near(end, first.from) {
            // The next in order most of the time.
            let found = left.iter().rposition(|s| near(s.from, end) || near(s.to, end));
            let Some(at) = found else { break };
            let next = left.remove(at);
            let next = if near(next.from, end) {
                next
            } else {
                next.reversed()
            };
            end = next.to;
            ring.push(next);
        }
        let closed = near(end, first.from).then(|| closed(&ring)).flatten();
        open |= closed.is_none();
        out.extend(closed);
    }
    (out, open)
}

fn circle(center: Xy, radius: f64) -> Option<Ring> {
    let center = snap(center.0, center.1).ok()?;
    let diameter = snap(radius * 2.0, 0.0).ok()?.x;
    (diameter > Nm(1)).then(|| Ring::circle(center, diameter))
}

fn closed(spans: &[Span]) -> Option<Ring> {
    let point = |p: Xy| snap(p.0, p.1).ok();
    let mut sides: Vec<Side> = Vec::new();
    for span in spans {
        let Some((center, radius)) = span.circle() else {
            sides.push(Side {
                from: point(span.from)?,
                arc: None,
            });
            continue;
        };
        let arc = Arc {
            center: point(center)?,
            radius: snap(radius, 0.0).ok()?.x,
            counterclockwise: span.sweep > 0.0,
        };
        let parts = quarters(span.sweep);
        let start = math::atan2(span.from.1 - center.1, span.from.0 - center.0);
        for i in 0..parts {
            let from = if i == 0 {
                point(span.from)?
            } else {
                let turned = start + span.sweep * f64::from(i) / f64::from(parts);
                let (sin, cos) = math::sin_cos(turned);
                point((center.0 + radius * cos, center.1 + radius * sin))?
            };
            sides.push(Side { from, arc: Some(arc) });
        }
    }
    let corners: Vec<Point2> = sides.iter().map(|s| s.from).collect();
    let is_area = sides.iter().any(|s| s.arc.is_some()) || corners.len() >= 3;
    is_area.then(|| Ring::new(sides))
}

/// Into how many arcs of at most a quarter turn a sweep of less than a turn is split.
fn quarters(sweep: f64) -> u32 {
    let turned = sweep.abs() / (PI / 2.0) - 1e-6;
    [1.0, 2.0, 3.0].iter().filter(|n| turned > **n).count() as u32 + 1
}
