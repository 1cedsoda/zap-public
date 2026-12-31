//! Exact integer geometry of the interactive router: lengths in fixed point, the eight directions, and
//! octagons whose sides run in those directions ([`Oct`]).

use zap_base::num::{Nm, Point2};

/// Path costs are lengths in 1/1024 nm.
pub type Cost = i64;
pub const COST_SHIFT: u32 = 10;

/// `floor(sqrt(2) * 2^40)`.
const SQRT2_40: i128 = 1_554_944_255_987;

pub fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn narrow(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(if v < 0 { i64::MIN / 4 } else { i64::MAX / 4 })
}

/// How far an octagon's diagonal side moves in `x + y` (or `x - y`) when its copper grows by `r`: at least
/// `r * sqrt(2)`, and even, so that half of it is a whole step in x and y.
pub fn diagonal(r: i64) -> i64 {
    let up = narrow((i128::from(r) * SQRT2_40 + (1 << 40)) >> 40) + 1;
    up + (up & 1)
}

/// The length of the straight line from `a` to `b`, rounded down to 1/1024 nm.
pub fn length(a: Point2, b: Point2) -> Cost {
    let (dx, dy) = ((b.x.0 - a.x.0).abs(), (b.y.0 - a.y.0).abs());
    if dx == 0 || dy == 0 {
        return (dx + dy) << COST_SHIFT;
    }
    if dx == dy {
        return narrow((i128::from(dx) * SQRT2_40) >> (40 - COST_SHIFT));
    }
    let sq = i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy);
    narrow((sq << (2 * COST_SHIFT)).isqrt())
}

/// The length of the shortest path from `a` to `b` made of the eight directions.
pub fn octile(a: Point2, b: Point2) -> Cost {
    let (dx, dy) = ((b.x.0 - a.x.0).abs(), (b.y.0 - a.y.0).abs());
    let diag = dx.min(dy);
    ((dx.max(dy) - diag) << COST_SHIFT) + narrow((i128::from(diag) * SQRT2_40) >> (40 - COST_SHIFT))
}

pub fn path_length(points: &[Point2]) -> Cost {
    points.windows(2).map(|w| length(w[0], w[1])).sum()
}

pub fn dist_sq(a: Point2, b: Point2) -> i128 {
    let (dx, dy) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    dx * dx + dy * dy
}

/// The direction index 0..8 (east, counter-clockwise in steps of 45°) from `a` to `b`; `None` when the
/// points are equal or the line runs in none of the eight directions.
pub fn direction(a: Point2, b: Point2) -> Option<u8> {
    let (dx, dy) = (b.x.0 - a.x.0, b.y.0 - a.y.0);
    if dx != 0 && dy != 0 && dx.abs() != dy.abs() {
        return None;
    }
    match (dx.signum(), dy.signum()) {
        (1, 0) => Some(0),
        (1, 1) => Some(1),
        (0, 1) => Some(2),
        (-1, 1) => Some(3),
        (-1, 0) => Some(4),
        (-1, -1) => Some(5),
        (0, -1) => Some(6),
        (1, -1) => Some(7),
        _ => None,
    }
}

/// The step of a direction index.
pub fn unit(dir: u8) -> (i64, i64) {
    [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ][usize::from(dir & 7)]
}

/// The turn between two directions in steps of 45°, 0 to 4.
pub fn turn(a: u8, b: u8) -> u8 {
    let t = (b + 8 - a) & 7;
    t.min(8 - t)
}

/// The number of whole steps along `a b`: positions on it are `a + (b - a) * k / steps`, exact in the eight
/// directions and rounded to the nanometre in any other.
pub fn steps(a: Point2, b: Point2) -> i64 {
    (b.x.0 - a.x.0).abs().max((b.y.0 - a.y.0).abs())
}

/// The position `k` of [`steps`] along `a b`.
pub fn along(a: Point2, b: Point2, k: i64) -> Point2 {
    let n = steps(a, b);
    if n == 0 || k <= 0 {
        return a;
    }
    if k >= n {
        return b;
    }
    a.lerp(b, i128::from(k), i128::from(n)).unwrap_or(a)
}

/// The position on `a b` nearest to `p`, as a step number.
pub fn nearest_step(p: Point2, a: Point2, b: Point2) -> i64 {
    let (dx, dy) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let len = dx * dx + dy * dy;
    if len == 0 {
        return 0;
    }
    let t = (i128::from(p.x.0 - a.x.0) * dx + i128::from(p.y.0 - a.y.0) * dy).clamp(0, len);
    let n = i128::from(steps(a, b));
    narrow((t * n + len / 2) / len)
}

/// Whether the open segments `a b` and `c d` cross in one interior point.
pub fn crosses(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let side = |o: Point2, p: Point2, q: Point2| Point2::orientation(o, p, q) as i8;
    side(c, d, a) * side(c, d, b) < 0 && side(a, b, c) * side(a, b, d) < 0
}

/// Where the lines through two crossing segments meet, rounded to the nanometre.
pub fn meet(a: Point2, b: Point2, c: Point2, d: Point2) -> Option<Point2> {
    let (rx, ry) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let (sx, sy) = (i128::from(d.x.0 - c.x.0), i128::from(d.y.0 - c.y.0));
    let den = rx * sy - ry * sx;
    if den == 0 {
        return None;
    }
    let num = i128::from(c.x.0 - a.x.0) * sy - i128::from(c.y.0 - a.y.0) * sx;
    a.lerp(b, num, den)
}

/// An octagon with sides in the eight directions: bounds on x, y, `x + y` and `x - y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Oct {
    pub x: (i64, i64),
    pub y: (i64, i64),
    pub sum: (i64, i64),
    pub diff: (i64, i64),
}

impl Oct {
    /// The smallest octagon around `points` (at least one).
    pub fn around(points: &[Point2]) -> Oct {
        let mut o = Oct {
            x: (i64::MAX, i64::MIN),
            y: (i64::MAX, i64::MIN),
            sum: (i64::MAX, i64::MIN),
            diff: (i64::MAX, i64::MIN),
        };
        let widen = |r: &mut (i64, i64), v: i64| *r = (r.0.min(v), r.1.max(v));
        for p in points {
            widen(&mut o.x, p.x.0);
            widen(&mut o.y, p.y.0);
            widen(&mut o.sum, p.x.0 + p.y.0);
            widen(&mut o.diff, p.x.0 - p.y.0);
        }
        o
    }

    /// The smallest octagon around both.
    pub fn hull(self, other: Oct) -> Oct {
        let wide = |a: (i64, i64), b: (i64, i64)| (a.0.min(b.0), a.1.max(b.1));
        Oct {
            x: wide(self.x, other.x),
            y: wide(self.y, other.y),
            sum: wide(self.sum, other.sum),
            diff: wide(self.diff, other.diff),
        }
    }

    /// Whether the two lie at least `r` from each other along one of the eight directions; `false` says
    /// nothing.
    pub fn apart(&self, other: &Oct, r: i64) -> bool {
        let gap = |a: (i64, i64), b: (i64, i64)| (a.0 - b.1).max(b.0 - a.1);
        if gap(self.x, other.x) >= r || gap(self.y, other.y) >= r {
            return r > 0;
        }
        gap(self.sum, other.sum).max(gap(self.diff, other.diff)) >= diagonal(r) && r > 0
    }

    /// The octagon around everything nearer than `r` to this one's points: a point on its boundary is at
    /// least `r` away from them.
    pub fn grown(self, r: i64) -> Oct {
        let q = diagonal(r);
        Oct {
            x: (self.x.0 - r, self.x.1 + r),
            y: (self.y.0 - r, self.y.1 + r),
            sum: (self.sum.0 - q, self.sum.1 + q),
            diff: (self.diff.0 - q, self.diff.1 + q),
        }
    }

    /// The corners counter-clockwise; side `i` runs from corner `i` to corner `i + 1` and lies on, in order,
    /// `x.1`, `sum.1`, `y.1`, `diff.0`, `x.0`, `sum.0`, `y.0`, `diff.1`.
    pub fn corners(&self) -> [Point2; 8] {
        [
            pt(self.x.1, self.x.1 - self.diff.1),
            pt(self.x.1, self.sum.1 - self.x.1),
            pt(self.sum.1 - self.y.1, self.y.1),
            pt(self.diff.0 + self.y.1, self.y.1),
            pt(self.x.0, self.x.0 - self.diff.0),
            pt(self.x.0, self.sum.0 - self.x.0),
            pt(self.sum.0 - self.y.0, self.y.0),
            pt(self.diff.1 + self.y.0, self.y.0),
        ]
    }

    fn slabs(&self) -> [((i64, i64), usize, usize); 4] {
        [
            (self.x, 4, 0),
            (self.y, 6, 2),
            (self.sum, 5, 1),
            (self.diff, 3, 7),
        ]
    }

    fn measures(p: Point2) -> [i64; 4] {
        [p.x.0, p.y.0, p.x.0 + p.y.0, p.x.0 - p.y.0]
    }

    /// The last step along `a b` that is still outside, and the side that is entered next; no side when `a`
    /// is inside already. Meant for lines that are known to enter.
    pub fn entry(&self, a: Point2, b: Point2) -> (i64, Option<usize>) {
        let n = i128::from(steps(a, b));
        let (from, to) = (Oct::measures(a), Oct::measures(b));
        let mut best: (i64, Option<usize>) = (0, None);
        for (i, ((lo, hi), lo_side, hi_side)) in self.slabs().into_iter().enumerate() {
            let (v, dv) = (from[i], i128::from(to[i] - from[i]));
            let (gap, side) = if v <= lo {
                (lo - v, lo_side)
            } else if v >= hi {
                (v - hi, hi_side)
            } else {
                continue;
            };
            let k = if dv == 0 {
                0
            } else {
                narrow(i128::from(gap) * n / dv.abs())
            };
            if best.1.is_none() || k > best.0 {
                best = (k, Some(side));
            }
        }
        best
    }

    /// Whether the first step from `p` in direction `dir` leads inside.
    pub fn takes(&self, p: Point2, dir: u8) -> bool {
        let (dx, dy) = unit(dir);
        let q = Oct::measures(pt(p.x.0 + dx, p.y.0 + dy));
        self.slabs()
            .iter()
            .zip(q)
            .all(|(((lo, hi), _, _), v)| *lo < v && v < *hi)
    }

    /// This octagon with `side` moved out (or in) to run through `p`.
    pub fn through(mut self, side: usize, p: Point2) -> Oct {
        let [x, y, sum, diff] = Oct::measures(p);
        match side {
            0 => self.x.1 = x,
            1 => self.sum.1 = sum,
            2 => self.y.1 = y,
            3 => self.diff.0 = diff,
            4 => self.x.0 = x,
            5 => self.sum.0 = sum,
            6 => self.y.0 = y,
            _ => self.diff.1 = diff,
        }
        self
    }

    /// The straight ways out from `p` inside, one per side.
    pub fn exits(&self, p: Point2) -> [Point2; 8] {
        let [x, y, sum, diff] = Oct::measures(p);
        let half = |v: i64| (v + 1).div_euclid(2);
        let (a, b) = (half(self.sum.1 - sum), half(sum - self.sum.0));
        let (c, d) = (half(self.diff.1 - diff), half(diff - self.diff.0));
        [
            pt(self.x.1, y),
            pt(x + a, y + a),
            pt(x, self.y.1),
            pt(x - d, y + d),
            pt(self.x.0, y),
            pt(x - b, y - b),
            pt(x, self.y.0),
            pt(x + c, y - c),
        ]
    }
}
