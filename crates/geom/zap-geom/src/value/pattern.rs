//! Lattice patterns (spec section 13.3): points by the coordinates that count them, so a point that is left out changes
//! no key of the others. Every point is rounded on its own from the exact pitch; errors do not add up.

use zap_base::num::{Bound, Nm, Point2, Rational, Vec2};

use super::{Curve, GeomError, Region, Turn, checked};

pub type Lattice = Vec<i64>;
/// The first and the last of a range of columns or rows.
pub type Lines = (i64, i64);

/// Points with their keys, ascending.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pattern {
    points: Vec<(Lattice, Point2)>,
}

/// `length` metres as nanometres of a vector.
fn vector(x: &Bound, y: &Bound) -> Result<Vec2, GeomError> {
    let nm = |v| {
        Nm::round_metres(v)
            .map(|(nm, _)| nm)
            .ok_or_else(GeomError::out_of_range)
    };
    Ok(Vec2::new(nm(x)?, nm(y)?))
}

fn from(origin: Point2, by: Vec2) -> Result<Point2, GeomError> {
    checked(origin.checked_add(by).ok_or_else(GeomError::out_of_range)?)
}

/// How many lattice lines `pitch` metres apart, counted from `origin`, lie in `low..=high`: the first and the last.
fn lines(origin: Nm, pitch: &Bound, low: Nm, high: Nm) -> Result<Lines, GeomError> {
    let step = pitch.to_f64() * 1e9;
    if step.abs() < 1.0 {
        return Err(GeomError::not_positive());
    }
    let at = |v: Nm| (v.0 as f64 - origin.0 as f64) / step;
    let (a, b) = (at(low), at(high));
    // One more on each side: the points themselves are tested exactly.
    Ok((
        (a.min(b).floor() as i64).saturating_sub(1),
        (a.max(b).ceil() as i64).saturating_add(1),
    ))
}

impl Pattern {
    /// Of points that are counted from 0.
    fn row(points: Vec<Point2>) -> Pattern {
        let points = points.into_iter().enumerate();
        Pattern {
            points: points.map(|(i, p)| (vec![i as i64], p)).collect(),
        }
    }

    /// Any points with keys.
    pub fn new(mut points: Vec<(Lattice, Point2)>) -> Pattern {
        points.sort_by(|a, b| a.0.cmp(&b.0));
        Pattern { points }
    }

    pub fn points(&self) -> &[(Lattice, Point2)] {
        &self.points
    }

    /// `n` points on a line; the pitch in metres.
    pub fn axis(n: usize, pitch: &Bound, dir: &Turn, origin: Point2) -> Result<Pattern, GeomError> {
        let points = (0..n as i64).map(|i| {
            let (x, y) = dir.along(&pitch.mul(&Bound::from(i)));
            from(origin, vector(&x, &y)?)
        });
        Ok(Pattern::row(points.collect::<Result<_, _>>()?))
    }

    fn lattice(
        pitch: (&Bound, &Bound),
        origin: Point2,
        (i, j): (i64, i64),
    ) -> Result<(Lattice, Point2), GeomError> {
        let by = vector(&pitch.0.mul(&Bound::from(i)), &pitch.1.mul(&Bound::from(j)))?;
        Ok((vec![i, j], from(origin, by)?))
    }

    /// Columns times rows from the origin on; the pitch in metres.
    pub fn grid(
        pitch: (&Bound, &Bound),
        (columns, rows): (i64, i64),
        origin: Point2,
    ) -> Result<Pattern, GeomError> {
        let keys = (0..columns).flat_map(|i| (0..rows).map(move |j| (i, j)));
        let points = keys.map(|key| Pattern::lattice(pitch, origin, key));
        Ok(Pattern {
            points: points.collect::<Result<_, _>>()?,
        })
    }

    /// The columns and rows a grid over `extent` has to look at, first and last of each.
    pub fn span(
        pitch: (&Bound, &Bound),
        extent: &Region,
        origin: Point2,
    ) -> Result<(Lines, Lines), GeomError> {
        let bounds = extent.bbox()?;
        Ok((
            lines(origin.x, pitch.0, bounds.min.x, bounds.max.x)?,
            lines(origin.y, pitch.1, bounds.min.y, bounds.max.y)?,
        ))
    }

    /// Every point of the lattice through the origin inside the extent or on its edge.
    pub fn fill(pitch: (&Bound, &Bound), extent: &Region, origin: Point2) -> Result<Pattern, GeomError> {
        if extent.is_empty() {
            return Ok(Pattern::default());
        }
        let (columns, rows) = Pattern::span(pitch, extent, origin)?;
        let mut points = Vec::new();
        for i in columns.0..=columns.1 {
            for j in rows.0..=rows.1 {
                let (key, p) = Pattern::lattice(pitch, origin, (i, j))?;
                if extent.contains(p) {
                    points.push((key, p));
                }
            }
        }
        Ok(Pattern { points })
    }

    /// `n` points on a curve with both ends.
    pub fn spread(curve: &Curve, n: usize) -> Result<Pattern, GeomError> {
        Ok(Pattern::row(curve.spread(n)?))
    }

    /// `n` points on a curve from its start on; the pitch in nanometres.
    pub fn steps(curve: &Curve, pitch: f64, n: usize) -> Result<Pattern, GeomError> {
        Ok(Pattern::row(curve.steps(pitch, n)?))
    }

    /// `n` points on a circle, counter-clockwise from the angle `start` in degrees; the diameter in metres.
    pub fn polar(center: Point2, d: &Bound, n: usize, start: &Bound) -> Result<Pattern, GeomError> {
        let half = Rational::new(1, 2).unwrap_or(Rational::ZERO);
        let radius = d.mul(&Bound::Exact(half));
        let points = (0..n as i64).map(|k| {
            let part = Rational::new(360 * i128::from(k), n as i128).unwrap_or(Rational::ZERO);
            let turn = Turn::degrees(&start.add(&Bound::Exact(part)));
            let (x, y) = turn.along(&radius);
            from(center, vector(&x, &y)?)
        });
        Ok(Pattern::row(points.collect::<Result<_, _>>()?))
    }

    /// Every point of this one moved by every point of the other, with the keys joined.
    pub fn product(&self, other: &Pattern) -> Result<Pattern, GeomError> {
        let mut points = Vec::with_capacity(self.points.len() * other.points.len());
        for (a, p) in &self.points {
            for (b, q) in &other.points {
                let key = a.iter().chain(b).copied().collect();
                points.push((key, from(*p, Vec2::new(q.x, q.y))?));
            }
        }
        Ok(Pattern::new(points))
    }

    /// The points inside the area or on its edge, with their keys.
    pub fn clip(&self, inside: &Region) -> Pattern {
        let kept = self.points.iter().filter(|(_, p)| inside.contains(*p));
        Pattern {
            points: kept.cloned().collect(),
        }
    }
}
