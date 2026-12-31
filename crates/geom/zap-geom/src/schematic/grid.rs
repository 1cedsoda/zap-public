//! Integer plane geometry in sheet coordinates (nanometers, y up): points, axis steps, arcs and the
//! outlines of boxes.

use zap_base::num::{Nm, Point2};

pub type Xy = (i64, i64);

/// A run of a trace along an axis: `(coord, low, high, net)`, its fixed coordinate (the x of a vertical,
/// the y of a horizontal), its extent along the axis and its net.
pub type AxisRun = (i64, i64, i64, usize);

pub fn point(xy: Xy) -> Point2 {
    Point2::new(Nm(xy.0), Nm(xy.1))
}

pub fn add(a: Xy, b: Xy) -> Xy {
    (a.0 + b.0, a.1 + b.1)
}

pub fn scale(d: Xy, k: i64) -> Xy {
    (d.0 * k, d.1 * k)
}

/// Rounds up to a multiple of `step` (`step > 0`).
pub fn round_up(value: i64, step: i64) -> i64 {
    value.div_euclid(step) * step + if value.rem_euclid(step) == 0 { 0 } else { step }
}

/// Rounds down to a multiple of `step` (`step > 0`).
pub fn round_down(value: i64, step: i64) -> i64 {
    value.div_euclid(step) * step
}

/// `p` mirrored left to right about the vertical axis through the origin.
pub fn mirror_x(p: Xy) -> Xy {
    (-p.0, p.1)
}
/// `p` turned a quarter counterclockwise `quarter` times about the origin.
pub fn turn(p: Xy, quarter: u8) -> Xy {
    match quarter % 4 {
        1 => (-p.1, p.0),
        2 => (-p.0, -p.1),
        3 => (p.1, -p.0),
        _ => p,
    }
}

/// A mirror left to right (when `mirror`), then a quarter turn counterclockwise `quarter` times, then a
/// translation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Xf {
    pub quarter: u8,
    pub off: Xy,
    pub mirror: bool,
}

impl Xf {
    pub fn apply(self, p: Xy) -> Xy {
        let p = if self.mirror { mirror_x(p) } else { p };
        add(turn(p, self.quarter), self.off)
    }

    /// The area from `a` to `b`, moved: its lower left and upper right corners.
    pub fn area(self, a: Xy, b: Xy) -> (Xy, Xy) {
        let (a, b) = (self.apply(a), self.apply(b));
        ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)))
    }
}
/// The axis step from `a` towards `b`: each coordinate's sign.
pub fn unit(a: Xy, b: Xy) -> Xy {
    ((b.0 - a.0).signum(), (b.1 - a.1).signum())
}

/// The length of an axis-parallel segment (the Manhattan distance).
pub fn length(a: Xy, b: Xy) -> i64 {
    (b.0 - a.0).abs() + (b.1 - a.1).abs()
}

/// cos of 0, 11.25, ..., 90 degrees in ten-thousandths: a quarter turn in eight steps.
const QUARTER: [i64; 9] = [10_000, 9_808, 9_239, 8_315, 7_071, 5_556, 3_827, 1_951, 0];

/// The points of a quarter arc of radius `r` turning at `corner` from direction `din` (arriving) to
/// `dout` (leaving), from the tangent point on the way in to the one on the way out.
pub fn turn_points(corner: Xy, din: Xy, dout: Xy, r: i64) -> Vec<Xy> {
    let center = add(add(corner, scale(din, -r)), scale(dout, r));
    (0..QUARTER.len())
        .map(|k| {
            let (c, s) = (QUARTER[k], QUARTER[QUARTER.len() - 1 - k]);
            add(
                center,
                add(scale(dout, -r * c / 10_000), scale(din, r * s / 10_000)),
            )
        })
        .collect()
}

/// Whether the polylines `a` and `b` cross or touch anywhere.
pub fn polylines_cross(a: &[Xy], b: &[Xy]) -> bool {
    let side = |p: Xy, q: Xy, r: Xy| {
        let v = i128::from(q.0 - p.0) * i128::from(r.1 - p.1) - i128::from(q.1 - p.1) * i128::from(r.0 - p.0);
        v.signum()
    };
    // Whether `r`, on the line through `p` and `q`, lies between them.
    let within = |p: Xy, q: Xy, r: Xy| {
        p.0.min(q.0) <= r.0 && r.0 <= p.0.max(q.0) && p.1.min(q.1) <= r.1 && r.1 <= p.1.max(q.1)
    };
    a.windows(2).any(|s| {
        b.windows(2).any(|t| {
            let (p, q, r, u) = (s[0], s[1], t[0], t[1]);
            let (d1, d2, d3, d4) = (side(r, u, p), side(r, u, q), side(p, q, r), side(p, q, u));
            (d1 * d2 < 0 && d3 * d4 < 0)
                || (d1 == 0 && within(r, u, p))
                || (d2 == 0 && within(r, u, q))
                || (d3 == 0 && within(p, q, r))
                || (d4 == 0 && within(p, q, u))
        })
    })
}

pub fn sorted_arms(x: Xy, y: Xy) -> [Xy; 2] {
    if x <= y { [x, y] } else { [y, x] }
}

/// cos(pi * k / 64), k = 0..=64, in ten-thousandths.
const COS64: [i64; 65] = [
    10000, 9988, 9952, 9892, 9808, 9700, 9569, 9415, 9239, 9040, 8819, 8577, 8315, 8032, 7730, 7410, 7071,
    6716, 6344, 5957, 5556, 5141, 4714, 4276, 3827, 3369, 2903, 2430, 1951, 1467, 980, 491, 0, -491, -980,
    -1467, -1951, -2430, -2903, -3369, -3827, -4276, -4714, -5141, -5556, -5957, -6344, -6716, -7071, -7410,
    -7730, -8032, -8315, -8577, -8819, -9040, -9239, -9415, -9569, -9700, -9808, -9892, -9952, -9988, -10000,
];

/// cos(pi * num / den) in ten-thousandths, `num, den >= 0`, interpolated between table steps.
pub fn cos_pi(num: i64, den: i64) -> i64 {
    let den = den.max(1);
    let (k, rem) = ((num * 64) / den, (num * 64) % den);
    let at = |k: i64| {
        let q = k.rem_euclid(128);
        COS64[usize::try_from(if q <= 64 { q } else { 128 - q }).unwrap_or(0)]
    };
    at(k) + (at(k + 1) - at(k)) * rem / den
}

/// The length of the chord from `a` to `b`, rounded down.
pub fn chord(a: Xy, b: Xy) -> i64 {
    let (dx, dy) = (i128::from(b.0 - a.0), i128::from(b.1 - a.1));
    i64::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(i64::MAX)
}

/// `v` scaled to length 10 000 (a unit vector in ten-thousandths); zero stays zero.
pub fn normalized(v: Xy) -> Xy {
    let l = chord((0, 0), v);
    if l == 0 {
        v
    } else {
        (v.0 * 10_000 / l, v.1 * 10_000 / l)
    }
}

/// `points` with `by` (measured along it) taken off both ends; empty when nothing is left.
pub fn trimmed(points: &[Xy], by: i64) -> Vec<Xy> {
    let total: i64 = points.windows(2).map(|w| chord(w[0], w[1])).sum();
    if total <= 2 * by {
        return Vec::new();
    }
    let (lo, hi) = (by, total - by);
    let mut out = Vec::new();
    let mut s = 0;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = chord(a, b);
        let at = |u: i64| {
            let f = (u - s).clamp(0, len);
            if len == 0 {
                a
            } else {
                (a.0 + (b.0 - a.0) * f / len, a.1 + (b.1 - a.1) * f / len)
            }
        };
        if s + len > lo && s < hi {
            out.push(at(lo.max(s)));
            out.push(at(hi.min(s + len)));
        }
        s += len;
    }
    out.dedup();
    out
}

/// The outline of a box from `min` to `max` with corners rounded by `r`, counterclockwise from the
/// right end of the top side.
pub fn rounded_outline(min: Xy, max: Xy, r: i64) -> Vec<Xy> {
    let corners = [
        ((max.0, max.1), (0, 1), (-1, 0)),
        ((min.0, max.1), (-1, 0), (0, -1)),
        ((min.0, min.1), (0, -1), (1, 0)),
        ((max.0, min.1), (1, 0), (0, 1)),
    ];
    let mut points = Vec::new();
    for (corner, din, dout) in corners {
        if r > 0 {
            points.extend(turn_points(corner, din, dout, r));
        } else {
            points.push(corner);
        }
    }
    points.dedup();
    points
}
