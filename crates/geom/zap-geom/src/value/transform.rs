//! Motions of the plane.

use core::f64::consts::{FRAC_1_SQRT_2, PI};

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Angle, Bound, Nm, Point2, Rational, Vec2, math};

use super::{GeomError, checked, snap};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Axis {
    X,
    Y,
}

/// A rotation: whole quarter turns, which are exact, and the cosine and sine of the rest. Angles that differ by quarter
/// turns or mirror each other in a diagonal give mirror images down to the bit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    quarters: u8,
    rest: Option<(f64, f64)>,
}

impl Turn {
    /// From an angle in degrees.
    pub fn degrees(angle: &Bound) -> Turn {
        let exact = angle.exact().and_then(|r| {
            let quarters = r.numerator().div_euclid(r.denominator().checked_mul(90)?);
            let rest = r.checked_sub(Rational::new(quarters.checked_mul(90)?, 1)?)?;
            Some((quarters.rem_euclid(4) as u8, rest))
        });
        let (quarters, rest, half) = match exact {
            Some((quarters, rest)) if rest.is_zero() => {
                return Turn { quarters, rest: None };
            }
            Some((quarters, rest)) => (quarters, rest.to_f64(), rest == Rational::int(45)),
            None => {
                let quarters = (angle.to_f64() / 90.0).floor();
                let rest = angle.to_f64() - quarters * 90.0;
                ((quarters - 4.0 * (quarters / 4.0).floor()) as u8, rest, false)
            }
        };
        let rest = if half {
            (FRAC_1_SQRT_2, FRAC_1_SQRT_2)
        } else if rest > 45.0 {
            let other = (90.0 - rest) * (PI / 180.0);
            (math::sin(other), math::cos(other))
        } else {
            let rest = rest * (PI / 180.0);
            (math::cos(rest), math::sin(rest))
        };
        Turn {
            quarters: quarters % 4,
            rest: Some(rest),
        }
    }

    /// The angle, to the microdegree.
    pub fn angle(&self) -> Angle {
        let rest = self
            .rest
            .map_or(0.0, |(cos, sin)| math::atan2(sin, cos) * (180.0 / PI));
        let rest = round_f64_to_i64(rest * 1e6).unwrap_or(0);
        Angle(i64::from(self.quarters) * 90_000_000 + rest)
    }

    pub fn is_exact(&self) -> bool {
        self.rest.is_none()
    }

    pub(super) fn apply(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (x, y) = match self.rest {
            None => (x, y),
            Some((cos, sin)) => (x * cos - y * sin, x * sin + y * cos),
        };
        match self.quarters {
            0 => (x, y),
            1 => (-y, x),
            2 => (-x, -y),
            _ => (y, -x),
        }
    }

    pub fn vector(&self, v: Vec2) -> Result<Vec2, GeomError> {
        if self.is_exact() {
            return Ok(v.rotate_quarter(self.quarters));
        }
        let (x, y) = self.apply((v.x.0 as f64, v.y.0 as f64));
        let p = snap(x, y)?;
        Ok(Vec2::new(p.x, p.y))
    }

    /// `length` in this direction from the x axis, as quantities: exact for quarter turns.
    pub(super) fn along(&self, length: &Bound) -> (Bound, Bound) {
        match (self.rest, self.quarters) {
            (None, 0) => (*length, Bound::ZERO),
            (None, 1) => (Bound::ZERO, *length),
            (None, 2) => (length.neg(), Bound::ZERO),
            (None, _) => (Bound::ZERO, length.neg()),
            _ => {
                let (x, y) = self.apply((length.to_f64(), 0.0));
                (Bound::from(x), Bound::from(y))
            }
        }
    }
}

/// What `translate`, `rotate` and `mirror` do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    Translate(Vec2),
    Rotate {
        turn: Turn,
        about: Point2,
    },
    /// About the axis: `Y` changes the sign of x.
    Mirror(Axis),
}

impl Motion {
    pub fn point(&self, p: Point2) -> Result<Point2, GeomError> {
        let moved = match self {
            Motion::Translate(v) => p.checked_add(*v),
            Motion::Rotate { turn, about } => {
                let v = p.checked_sub(*about).ok_or_else(GeomError::out_of_range)?;
                about.checked_add(turn.vector(v)?)
            }
            Motion::Mirror(axis) => {
                let neg = |v: Nm| v.checked_neg();
                match axis {
                    Axis::X => neg(p.y).map(|y| Point2::new(p.x, y)),
                    Axis::Y => neg(p.x).map(|x| Point2::new(x, p.y)),
                }
            }
        };
        checked(moved.ok_or_else(GeomError::out_of_range)?)
    }

    /// Whether left becomes right.
    pub fn flips(&self) -> bool {
        matches!(self, Motion::Mirror(_))
    }

    /// Whether every coordinate stays a whole number of nanometres by itself.
    pub fn is_exact(&self) -> bool {
        !matches!(self, Motion::Rotate { turn, .. } if !turn.is_exact())
    }
}
