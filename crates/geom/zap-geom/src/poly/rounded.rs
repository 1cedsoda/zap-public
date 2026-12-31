use core::f64::consts::PI;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};

/// How far a corner of a polygon may lie off the circle it was rounded from: its own rounding and that of the center.
const SLACK: f64 = 2.5;
/// Chords that turn by more are the sides of a polygon.
const MAX_TURN: f64 = 13.0 * PI / 180.0;
/// Fewer chords may lie on a circle by chance.
const MIN_CHORDS: usize = 3;
/// No arc is longer, so its ends and center are never in line.
const MAX_ARC: f64 = PI / 2.0;

/// A side of a rounded ring, from its start to that of the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Side {
    pub from: Point2,
    /// Straight without one.
    pub arc: Option<Arc>,
}

/// The circle under a side, at most a quarter of which it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Arc {
    pub center: Point2,
    pub radius: Nm,
    pub counterclockwise: bool,
}

struct Circle {
    center: [f64; 2],
    radius: f64,
}

/// The arcs a ring of chords was made from. The polygon kernel knows straight sides only, and what is written for
/// mechanical design should have the corners as they were drawn: a run of short chords whose ends lie on one circle, as
/// [`crate::poly::arc_points`] makes them, becomes one arc.
pub fn rounded(ring: &[Point2]) -> Vec<Side> {
    let n = ring.len();
    let straight = |from: Point2| Side { from, arc: None };
    if n <= MIN_CHORDS {
        return ring.iter().copied().map(straight).collect();
    }
    let at = |i: usize| ring[i % n];
    // Not in the middle of a run: at a corner where the chords before and after are on no common circle.
    let start = (0..n).find(|i| run(ring, i + n - 1, 2).is_none()).unwrap_or(0);
    let mut out = Vec::new();
    let mut i = start;
    while i < start + n {
        let left = start + n - i;
        let mut chords = MIN_CHORDS;
        let mut found = None;
        while chords <= left {
            let Some(circle) = run(ring, i, chords) else { break };
            found = Some((chords, circle));
            chords += 1;
        }
        let Some((chords, circle)) = found else {
            out.push(straight(at(i)));
            i += 1;
            continue;
        };
        split(ring, (i, chords), &circle, &mut out);
        i += chords;
    }
    out
}

/// The circle through the ends of `chords` chords from the corner `from`; `None` where there is no such one.
fn run(ring: &[Point2], from: usize, chords: usize) -> Option<Circle> {
    let n = ring.len();
    if chords > n {
        return None;
    }
    let point = |i: usize| {
        let p = ring[(from + i) % n];
        [p.x.0 as f64, p.y.0 as f64]
    };
    let origin = point(0);
    let of = |i: usize| {
        let p = point(i);
        [p[0] - origin[0], p[1] - origin[1]]
    };
    // All around, the first and the last corner are the same.
    let last = if chords == n { chords * 2 / 3 } else { chords };
    let (b, c) = (of(last / 2), of(last));
    let cross = 2.0 * (b[0] * c[1] - b[1] * c[0]);
    if cross.abs() < 1.0 {
        return None;
    }
    let (bb, cc) = (b[0] * b[0] + b[1] * b[1], c[0] * c[0] + c[1] * c[1]);
    let center = [(c[1] * bb - b[1] * cc) / cross, (b[0] * cc - c[0] * bb) / cross];
    let radius = math::hypot(center[0], center[1]);
    let longest = 2.0 * radius * math::sin(MAX_TURN / 2.0);
    let turns_left = cross > 0.0;
    for i in 0..=chords {
        let p = of(i);
        if (math::hypot(p[0] - center[0], p[1] - center[1]) - radius).abs() > SLACK {
            return None;
        }
        if i == 0 {
            continue;
        }
        let q = of(i - 1);
        let turn = (q[0] - center[0]) * (p[1] - center[1]) - (q[1] - center[1]) * (p[0] - center[0]);
        if math::hypot(p[0] - q[0], p[1] - q[1]) > longest || (turn > 0.0) != turns_left {
            return None;
        }
    }
    Some(Circle {
        center: [center[0] + origin[0], center[1] + origin[1]],
        radius,
    })
}

/// The arc over a run of chords, in parts of at most [`MAX_ARC`] that end at its corners.
fn split(ring: &[Point2], (from, chords): (usize, usize), circle: &Circle, out: &mut Vec<Side>) {
    let at = |i: usize| ring[(from + i) % ring.len()];
    let angle = |i: usize| {
        let p = at(i);
        math::atan2(p.y.0 as f64 - circle.center[1], p.x.0 as f64 - circle.center[0])
    };
    let whole = |v: f64| Nm(round_f64_to_i64(v).unwrap_or(0));
    let center = Point2::new(whole(circle.center[0]), whole(circle.center[1]));
    let turn = |a: f64, b: f64| {
        let d = b - a;
        if d > PI {
            d - 2.0 * PI
        } else if d < -PI {
            d + 2.0 * PI
        } else {
            d
        }
    };
    let mut start = 0;
    let mut swept = 0.0;
    for i in 1..=chords {
        let step = turn(angle(i - 1), angle(i));
        let next = if i < chords {
            turn(angle(i), angle(i + 1))
        } else {
            0.0
        };
        swept += step;
        if i < chords && (swept + next).abs() <= MAX_ARC + 1e-6 {
            continue;
        }
        out.push(Side {
            from: at(start),
            arc: Some(Arc {
                center,
                radius: whole(circle.radius),
                counterclockwise: swept > 0.0,
            }),
        });
        (start, swept) = (i, 0.0);
    }
}

#[cfg(test)]
mod tests;
