//! Curves: chains of lines and arcs.

use zap_base::abi::{self, Segment};
use zap_base::num::{Bound, Nm, Point2, Rational, Vec2, math};

use super::outline::{self, Piece, gap, pieces};
use super::{GeomError, Motion, TOLERANCE, checked, snap, tolerance};
use crate::poly::{Cap, Join, Shape, StrokeStyle, stroke, stroke_closed};

/// A chain of lines and arcs without pieces of length zero. The ends of an arc lie on its circle up to rounding.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Curve {
    start: Point2,
    segments: Vec<Segment>,
    closed: bool,
    slack: Nm,
    construction: bool,
}

/// The most the radii at both ends of an arc differ: its center and ends are rounded each on its own.
const ROUNDING: f64 = 3.0;
/// The most chords between two points of a spline.
const MAX_CHORDS: f64 = 4096.0;

impl Curve {
    /// A curve through validated segments; pieces of length zero are left out.
    pub fn new(start: Point2, segments: &[Segment], closed: bool) -> Result<Curve, GeomError> {
        checked(start)?;
        let mut kept = Vec::with_capacity(segments.len());
        for piece in pieces(start, segments) {
            checked(piece.to)?;
            if let Some((center, _)) = piece.arc {
                checked(center)?;
                let (a, b) = (gap(center, piece.from), gap(center, piece.to));
                if a < 1.0 || b < 1.0 || (a - b).abs() > ROUNDING {
                    return Err(GeomError::not_on_circle());
                }
            } else if piece.from == piece.to {
                continue;
            }
            kept.push(piece.segment());
        }
        let Some(last) = kept.last() else {
            return Err(GeomError::too_few_points());
        };
        if closed && last.end() != start {
            return Err(GeomError::not_closed());
        }
        Ok(Curve {
            start,
            segments: kept,
            closed,
            slack: Nm::ZERO,
            construction: false,
        })
    }

    pub fn segment(a: Point2, b: Point2) -> Result<Curve, GeomError> {
        Curve::new(a, &[Segment::Line { end: b }], false)
    }

    /// Counter-clockwise from `from`; `to` is moved onto the circle along its radius. The whole circle if both are one
    /// point.
    pub fn arc(from: Point2, to: Point2, center: Point2) -> Result<Curve, GeomError> {
        let (radius, reach) = (gap(center, from), gap(center, to));
        if radius < 1.0 || reach < 1.0 {
            return Err(GeomError::not_on_circle());
        }
        if from == to {
            let v = center.checked_sub(from).ok_or_else(GeomError::out_of_range)?;
            let across = center.checked_add(v).ok_or_else(GeomError::out_of_range)?;
            let half = |end| Segment::Arc {
                end,
                center,
                ccw: true,
            };
            return Curve::new(from, &[half(across), half(from)], true);
        }
        let end = if (radius - reach).abs() < 1.0 {
            to
        } else {
            let along = |c: Nm, t: Nm| c.0 as f64 + (t.0 as f64 - c.0 as f64) * (radius / reach);
            snap(along(center.x, to.x), along(center.y, to.y))?
        };
        Curve::new(
            from,
            &[Segment::Arc {
                end,
                center,
                ccw: true,
            }],
            false,
        )
    }

    /// The lines between the points in order.
    pub fn polyline(points: &[Point2]) -> Result<Curve, GeomError> {
        let (start, rest) = points.split_first().ok_or_else(GeomError::too_few_points)?;
        let lines: Vec<Segment> = rest.iter().map(|end| Segment::Line { end: *end }).collect();
        Curve::new(*start, &lines, rest.len() > 2 && rest.last() == Some(start))
    }

    /// The cubic spline through the points with natural ends, over the distances between them, as chords.
    pub fn spline(points: &[Point2]) -> Result<Curve, GeomError> {
        let mut points = points.to_vec();
        points.dedup();
        if points.len() < 3 {
            return Curve::polyline(&points);
        }
        let widths: Vec<f64> = points.windows(2).map(|w| gap(w[0], w[1])).collect();
        let xs: Vec<f64> = points.iter().map(|p| p.x.0 as f64).collect();
        let ys: Vec<f64> = points.iter().map(|p| p.y.0 as f64).collect();
        let (bend_x, bend_y) = (bends(&widths, &xs), bends(&widths, &ys));
        let mut out = vec![points[0]];
        for (i, h) in widths.iter().enumerate() {
            let bend = math::hypot(bend_x[i], bend_y[i]).max(math::hypot(bend_x[i + 1], bend_y[i + 1]));
            let count = (h * math::sqrt(bend / (8.0 * TOLERANCE.0 as f64)))
                .ceil()
                .max(1.0);
            if count > MAX_CHORDS {
                return Err(GeomError::too_fine());
            }
            let at = |values: &[f64], bends: &[f64], b: f64| {
                let a = 1.0 - b;
                a * values[i]
                    + b * values[i + 1]
                    + ((a * a * a - a) * bends[i] + (b * b * b - b) * bends[i + 1]) * h * h / 6.0
            };
            let mut k = 1.0;
            while k < count {
                out.push(snap(at(&xs, &bend_x, k / count), at(&ys, &bend_y, k / count))?);
                k += 1.0;
            }
            out.push(points[i + 1]);
        }
        let mut curve = Curve::polyline(&out)?;
        curve.slack = TOLERANCE;
        Ok(curve)
    }

    pub fn start(&self) -> Point2 {
        self.start
    }

    pub fn end(&self) -> Point2 {
        self.segments.last().map_or(self.start, Segment::end)
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// How far the true curve may lie from this one: 0 except for splines.
    pub fn slack(&self) -> Nm {
        self.slack
    }

    /// Takes part in constraints and is never manufactured.
    pub fn is_construction(&self) -> bool {
        self.construction
    }

    pub fn as_construction(mut self) -> Curve {
        self.construction = true;
        self
    }

    pub(super) fn with(mut self, slack: Nm, construction: bool) -> Curve {
        self.slack = slack;
        self.construction = construction;
        self
    }

    pub(super) fn pieces(&self) -> impl Iterator<Item = Piece> + '_ {
        pieces(self.start, &self.segments)
    }

    /// The center of an arc or of a circle.
    pub fn center(&self) -> Option<Point2> {
        let mut found = None;
        for piece in self.pieces() {
            let (center, _) = piece.arc?;
            if found.is_some_and(|c| c != center) {
                return None;
            }
            found = Some(center);
        }
        found
    }

    /// The vector of 1 mm to the left of the direction the curve starts in.
    pub fn normal(&self) -> Result<Vec2, GeomError> {
        let first = self.pieces().next().ok_or_else(GeomError::too_few_points)?;
        // Of a line the direction, of an arc the radius outward: the left of a tangent is a quarter turn on.
        let (from, to, quarters) = match first.arc {
            None => (first.from, first.to, 1),
            Some((center, true)) => (center, first.from, 2),
            Some((center, false)) => (center, first.from, 0),
        };
        let v = to.checked_sub(from).ok_or_else(GeomError::out_of_range)?;
        let v = v.rotate_quarter(quarters);
        let length = gap(from, to);
        let p = snap(v.x.0 as f64 / length * 1e6, v.y.0 as f64 / length * 1e6)?;
        Ok(Vec2::new(p.x, p.y))
    }

    pub fn length(&self) -> Bound {
        outline::length(self.pieces(), self.slack)
    }

    /// The point at the fraction `t` of the length.
    pub fn at(&self, t: &Bound) -> Result<Point2, GeomError> {
        let part = t.to_f64();
        if !(0.0..=1.0).contains(&part) {
            return Err(GeomError::outside_curve());
        }
        if let ([Segment::Line { end }], Some(t)) = (self.segments.as_slice(), t.exact())
            && let Some(p) = self.start.lerp(*end, t.numerator(), t.denominator())
        {
            return Ok(p);
        }
        let total: f64 = self.pieces().map(|p| p.length()).sum();
        self.along(part * total)
    }

    /// The point `away` nanometres along the curve.
    fn along(&self, away: f64) -> Result<Point2, GeomError> {
        let mut rest = away;
        for piece in self.pieces() {
            let length = piece.length();
            if rest <= length {
                return piece.point((rest / length).clamp(0.0, 1.0));
            }
            rest -= length;
        }
        Ok(self.end())
    }

    /// `n` points at equal distances with both ends; on a closed curve the start stands for both.
    pub fn spread(&self, n: usize) -> Result<Vec<Point2>, GeomError> {
        let steps = if self.closed { n } else { n.saturating_sub(1) };
        (0..n)
            .map(|k| {
                let part = Rational::new(k as i128, steps.max(1) as i128).ok_or_else(GeomError::too_fine)?;
                self.at(&Bound::Exact(part))
            })
            .collect()
    }

    /// How many points `pitch` nanometres apart the curve holds, from its start on.
    pub fn count(&self, pitch: f64) -> Result<usize, GeomError> {
        if pitch < 1.0 {
            return Err(GeomError::not_positive());
        }
        let total: f64 = self.pieces().map(|p| p.length()).sum();
        // A length that is a multiple of the pitch up to the noise of floats holds its last point.
        let steps = total / pitch + 1e-9;
        let whole = steps.floor();
        // On a closed curve the last point must not fall on the first.
        let double = self.closed && whole > 0.0 && steps - whole < 2e-9;
        Ok(whole as usize + usize::from(!double))
    }

    /// The first `n` points `pitch` nanometres apart.
    pub fn steps(&self, pitch: f64, n: usize) -> Result<Vec<Point2>, GeomError> {
        (0..n).map(|k| self.along(pitch * k as f64)).collect()
    }

    pub fn map(&self, motion: &Motion) -> Result<Curve, GeomError> {
        let flips = motion.flips();
        let segments = self
            .segments
            .iter()
            .map(|segment| {
                Ok(match *segment {
                    Segment::Line { end } => Segment::Line {
                        end: motion.point(end)?,
                    },
                    Segment::Arc { end, center, ccw } => Segment::Arc {
                        end: motion.point(end)?,
                        center: motion.point(center)?,
                        ccw: ccw != flips,
                    },
                })
            })
            .collect::<Result<Vec<_>, GeomError>>()?;
        Ok(Curve {
            start: motion.point(self.start)?,
            segments,
            ..*self
        })
    }

    pub fn reversed(&self) -> Curve {
        let mut back: Vec<Piece> = self.pieces().map(|p| p.reversed()).collect();
        back.reverse();
        Curve {
            start: self.end(),
            segments: back.iter().map(Piece::segment).collect(),
            ..*self
        }
    }

    /// The area of a round pen of `width` that follows the curve.
    pub fn drawn(&self, width: Nm) -> Result<Shape, GeomError> {
        let points = self.flatten()?;
        let style = StrokeStyle {
            width,
            cap: Cap::Round,
            join: Join::Round,
        };
        let fine = tolerance(width.0 as f64 / 2.0);
        Ok(match points.as_slice() {
            [_, ring @ ..] if self.is_closed() => stroke_closed(ring, style, fine)?,
            line => stroke(line, style, fine)?,
        })
    }

    /// The curve as chords with both ends.
    pub fn flatten(&self) -> Result<Vec<Point2>, GeomError> {
        let mut out = vec![self.start];
        for piece in self.pieces() {
            piece.flatten(&mut out)?;
        }
        Ok(out)
    }
}

/// The second derivatives of the natural cubic spline through `values`.
fn bends(widths: &[f64], values: &[f64]) -> Vec<f64> {
    let n = values.len();
    let mut bend = vec![0.0; n];
    let mut above = vec![0.0; n];
    for i in 1..n - 1 {
        let (h0, h1) = (widths[i - 1], widths[i]);
        let slope = (values[i + 1] - values[i]) / h1 - (values[i] - values[i - 1]) / h0;
        let pivot = 2.0 * (h0 + h1) - h0 * above[i - 1];
        above[i] = h1 / pivot;
        bend[i] = (6.0 * slope - h0 * bend[i - 1]) / pivot;
    }
    for i in (1..n - 1).rev() {
        bend[i] -= above[i] * bend[i + 1];
    }
    bend
}

impl From<&Curve> for abi::Curve {
    fn from(curve: &Curve) -> abi::Curve {
        abi::Curve {
            start: curve.start,
            segments: curve.segments.clone(),
            closed: curve.closed,
        }
    }
}

impl TryFrom<&abi::Curve> for Curve {
    type Error = GeomError;
    fn try_from(curve: &abi::Curve) -> Result<Curve, GeomError> {
        Curve::new(curve.start, &curve.segments, curve.closed)
    }
}
