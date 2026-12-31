//! The values anchors evaluate to: points, directions, lines and segments.

use zap_base::num::{Angle, Point2, Vec2};

use zap_base::num::round::{gcd_u128, round_f64_to_i64};

use crate::sketch::arith::{QUARTER, angle_of, norm_angle, sin_cos, vec2, wide_delta};
use crate::sketch::entity::Segment;

/// Length of the integer vector that approximates a direction no small vector expresses exactly (2^40, so
/// the direction is accurate to about 1e-12 rad).
const DIR_SCALE: f64 = 1_099_511_627_776.0;

/// A direction: a nonzero integer vector reduced by the gcd of its components, so equal directions are equal
/// values. Axis directions and the four diagonals are exact; other angles are approximated (see
/// [`Dir::from_angle`]). Invariant: no component is `i64::MIN`, so negation never overflows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dir {
    dx: i64,
    dy: i64,
}

impl Dir {
    pub const EAST: Dir = Dir { dx: 1, dy: 0 };
    pub const NORTH: Dir = Dir { dx: 0, dy: 1 };
    pub const WEST: Dir = Dir { dx: -1, dy: 0 };
    pub const SOUTH: Dir = Dir { dx: 0, dy: -1 };

    /// The direction of `(dx, dy)`; `None` for the zero vector.
    pub fn new(dx: i64, dy: i64) -> Option<Dir> {
        Dir::reduce(i128::from(dx), i128::from(dy))
    }

    pub fn of_vec(v: Vec2) -> Option<Dir> {
        Dir::new(v.x.0, v.y.0)
    }

    /// The direction from `from` to `to`; `None` if the points coincide.
    pub fn between(from: Point2, to: Point2) -> Option<Dir> {
        let (x, y) = wide_delta(from, to);
        Dir::reduce(x, y)
    }

    pub(crate) fn reduce(x: i128, y: i128) -> Option<Dir> {
        if x == 0 && y == 0 {
            return None;
        }
        let g = i128::try_from(gcd_u128(x.unsigned_abs(), y.unsigned_abs())).ok()?;
        let dx = i64::try_from(x / g).ok()?;
        let dy = i64::try_from(y / g).ok()?;
        if dx == i64::MIN || dy == i64::MIN {
            return None;
        }
        Some(Dir { dx, dy })
    }

    /// The direction at angle `a` (counterclockwise from +x). Exact for multiples of 45°; otherwise the
    /// reduced integer vector nearest to `2^40 · (cos a, sin a)`.
    pub fn from_angle(a: Angle) -> Dir {
        let n = norm_angle(i128::from(a.0)).0;
        let eighth = QUARTER / 2;
        if n % eighth == 0 {
            let (dx, dy) = match n / eighth {
                0 => (1, 0),
                1 => (1, 1),
                2 => (0, 1),
                3 => (-1, 1),
                4 => (-1, 0),
                5 => (-1, -1),
                6 => (0, -1),
                _ => (1, -1),
            };
            return Dir { dx, dy };
        }
        let (s, c) = sin_cos(a);
        // `(cos, sin)` has length 1 and is finite, so `from_f64` cannot refuse it; east is unreachable.
        Dir::from_f64(c, s).unwrap_or(Dir::EAST)
    }

    /// The direction of a float vector, approximated at [`DIR_SCALE`]; `None` for a zero or non-finite one.
    pub(crate) fn from_f64(x: f64, y: f64) -> Option<Dir> {
        let len = zap_base::num::math::sqrt(x * x + y * y);
        if !len.is_finite() || len <= 0.0 {
            return None;
        }
        let k = DIR_SCALE / len;
        Dir::reduce(
            i128::from(round_f64_to_i64(x * k)?),
            i128::from(round_f64_to_i64(y * k)?),
        )
    }

    pub fn dx(self) -> i64 {
        self.dx
    }

    pub fn dy(self) -> i64 {
        self.dy
    }

    pub fn reversed(self) -> Dir {
        Dir {
            dx: -self.dx,
            dy: -self.dy,
        }
    }

    /// The direction rotated 90° counterclockwise (the left-hand normal).
    pub fn normal(self) -> Dir {
        Dir {
            dx: -self.dy,
            dy: self.dx,
        }
    }

    /// Same or opposite direction, exactly.
    pub fn is_parallel(self, other: Dir) -> bool {
        self.vec().cross(other.vec()) == 0
    }

    pub fn is_perpendicular(self, other: Dir) -> bool {
        self.vec().dot(other.vec()) == 0
    }

    /// The reduced direction vector itself.
    pub fn vec(self) -> Vec2 {
        vec2(self.dx, self.dy)
    }

    /// The angle if the direction is one of the eight exact compass directions.
    pub fn exact_angle(self) -> Option<Angle> {
        let eighth = QUARTER / 2;
        let k = match (
            self.dx.signum(),
            self.dy.signum(),
            self.dx.unsigned_abs() == self.dy.unsigned_abs(),
        ) {
            (1, 0, _) => 0,
            (1, 1, true) => 1,
            (0, 1, _) => 2,
            (-1, 1, true) => 3,
            (-1, 0, _) => 4,
            (-1, -1, true) => 5,
            (0, -1, _) => 6,
            (1, -1, true) => 7,
            _ => return None,
        };
        Some(Angle(k * eighth))
    }

    /// The angle counterclockwise from +x in `0 <= a < 360°`; exact for the compass directions, rounded to
    /// microdegrees otherwise.
    pub fn to_angle(self) -> Angle {
        match self.exact_angle() {
            Some(a) => a,
            // A direction is never the zero vector and its components fit f64, so `atan2` is finite and
            // `angle_of` cannot refuse it; `0` is unreachable.
            None => angle_of(self.dx as f64, self.dy as f64).unwrap_or(Angle(0)),
        }
    }

    /// Rotated counterclockwise by `a`; exact for multiples of 90°.
    pub fn rotated(self, a: Angle) -> Dir {
        match a.quarter_turns() {
            Some(q) => {
                let v = vec2(self.dx, self.dy).rotate_quarter(q);
                Dir::new(v.x.0, v.y.0).unwrap_or(self)
            }
            None => {
                let (ux, uy) = self.unit_f64();
                let (s, c) = sin_cos(a);
                Dir::from_f64(ux * c - uy * s, ux * s + uy * c).unwrap_or(self)
            }
        }
    }

    pub(crate) fn wide(self) -> (i128, i128) {
        (i128::from(self.dx), i128::from(self.dy))
    }

    pub(crate) fn unit_f64(self) -> (f64, f64) {
        let len = vec2(self.dx, self.dy).length_f64();
        (self.dx as f64 / len, self.dy as f64 / len)
    }
}

/// An infinite line through a point, with an orientation (its `dir`), so "left of the line" is defined.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Line {
    pub through: Point2,
    pub dir: Dir,
}

/// What an anchor evaluates to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorValue {
    Point(Point2),
    Dir(Dir),
    Line(Line),
    /// A bounded straight piece with its own anchors (an edge of a rectangle or polygon).
    Segment(Segment),
}

/// The type of an anchor value, known before evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ValueKind {
    Point,
    Dir,
    Line,
    Segment,
}

impl ValueKind {
    pub fn name(self) -> &'static str {
        match self {
            ValueKind::Point => "point",
            ValueKind::Dir => "direction",
            ValueKind::Line => "line",
            ValueKind::Segment => "segment",
        }
    }
}

impl AnchorValue {
    pub fn kind(&self) -> ValueKind {
        match self {
            AnchorValue::Point(_) => ValueKind::Point,
            AnchorValue::Dir(_) => ValueKind::Dir,
            AnchorValue::Line(_) => ValueKind::Line,
            AnchorValue::Segment(_) => ValueKind::Segment,
        }
    }

    pub fn point(&self) -> Option<Point2> {
        match self {
            AnchorValue::Point(p) => Some(*p),
            _ => None,
        }
    }

    /// The direction of a direction, line or (non-degenerate) segment.
    pub fn dir(&self) -> Option<Dir> {
        match self {
            AnchorValue::Dir(d) => Some(*d),
            AnchorValue::Line(l) => Some(l.dir),
            AnchorValue::Segment(s) => Dir::between(s.start, s.end),
            AnchorValue::Point(_) => None,
        }
    }

    /// The line itself, or the carrier line of a segment.
    pub fn line(&self) -> Option<Line> {
        match self {
            AnchorValue::Line(l) => Some(*l),
            AnchorValue::Segment(s) => Some(Line {
                through: s.start,
                dir: Dir::between(s.start, s.end)?,
            }),
            _ => None,
        }
    }
}
