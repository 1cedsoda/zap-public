//! The shape of a meander: lobes beside a straight run, in coordinates along it (`u`) and to its left
//! (`v`), and the ways to and from the board.

use zap_base::num::Point2;

use super::super::contour::{Shift, beside};
use super::super::exact::{diagonal, direction, dist_sq, pt, steps, turn, unit};
use super::super::walk::tidy;
use super::super::{Arc, Vertex};
use super::{Corner, Lobe, Shape, Style};

/// `floor(2^40 / sqrt(2))`.
const HALF_SQRT2_40: i128 = 777_472_127_993;
/// `floor((2 - sqrt(2)) * 2^40)`.
const CHAMFER_40: i128 = 644_078_999_565;

fn narrow(v: i128) -> i64 {
    i64::try_from(v).unwrap_or(if v < 0 { i64::MIN / 4 } else { i64::MAX / 4 })
}

/// A straight run as coordinate axis. In the eight directions a step is the least that stays on the grid of
/// whole nanometres (`sqrt(2)` nm on a diagonal), so points are exact; in any other direction it is a
/// nanometre and points are rounded.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    origin: Point2,
    to: Point2,
    dir: Option<u8>,
}

impl Frame {
    pub fn new(a: Point2, b: Point2) -> Option<Frame> {
        (a != b).then(|| Frame {
            origin: a,
            to: b,
            dir: direction(a, b),
        })
    }

    pub fn direction(&self) -> Option<u8> {
        self.dir
    }

    /// The whole steps of the run.
    pub fn len(&self) -> i64 {
        match self.dir {
            Some(_) => steps(self.origin, self.to),
            None => narrow(dist_sq(self.origin, self.to).isqrt()),
        }
    }

    /// The steps that are at least `nm` long.
    pub fn steps(&self, nm: i64) -> i64 {
        match self.dir {
            Some(d) if d & 1 == 1 && nm > 0 => narrow((i128::from(nm) * HALF_SQRT2_40) >> 40) + 1,
            _ => nm,
        }
    }

    pub fn at(&self, u: i64, v: i64) -> Point2 {
        let o = self.origin;
        if let Some(dir) = self.dir {
            let (x, y) = unit(dir);
            return pt(o.x.0 + u * x - v * y, o.y.0 + u * y + v * x);
        }
        let (dx, dy) = (i128::from(self.to.x.0 - o.x.0), i128::from(self.to.y.0 - o.y.0));
        let long = ((dx * dx + dy * dy) << 40).isqrt().max(1);
        let (u, v) = (i128::from(u), i128::from(v));
        let on = |w: i128| narrow(((w << 21) + long).div_euclid(2 * long));
        pt(o.x.0 + on(u * dx - v * dy), o.y.0 + on(u * dy + v * dx))
    }

    /// `u` and `v` of a point times the first number; only in the eight directions.
    pub fn place(&self, p: Point2) -> Option<(i64, i64, i64)> {
        let (x, y) = unit(self.dir?);
        let (dx, dy) = (p.x.0 - self.origin.x.0, p.y.0 - self.origin.y.0);
        Some((x * x + y * y, dx * x + dy * y, dy * x - dx * y))
    }

    /// The same axes with their origin at `origin`, which counts as (`u`, `v`).
    pub fn moved(&self, origin: Point2, u: i64, v: i64) -> Frame {
        let mut out = *self;
        out.origin = origin;
        out.origin = out.at(-u, -v);
        let (dx, dy) = (self.to.x.0 - self.origin.x.0, self.to.y.0 - self.origin.y.0);
        out.to = pt(out.origin.x.0 + dx, out.origin.y.0 + dy);
        out
    }
}

/// How far apart the legs of a lobe are, in steps between centre lines. A pair turns with one member
/// inside the other, so the two differ by which one is inside.
#[derive(Clone, Copy, Debug)]
pub struct Pitch {
    /// Between the legs of a lobe.
    pub inner: i64,
    /// Between a lobe and the next one on its side.
    pub outer: i64,
}

impl Pitch {
    /// Of lobes on the left or right of a line whose partner runs `partner` steps to its left (negative:
    /// right; 0: none).
    pub fn of(one: i64, partner: i64, left: bool) -> Pitch {
        let both = one + 2 * partner.abs();
        if partner == 0 || (partner > 0) == left {
            Pitch {
                inner: one,
                outer: both,
            }
        } else {
            Pitch {
                inner: both,
                outer: one,
            }
        }
    }
}

/// The height of a folded lobe.
pub fn folded(folds: u32, pitch: Pitch) -> i64 {
    i64::from(folds) * (pitch.inner + pitch.outer)
}

/// The size a lobe can really have: a corner of a pair needs runs of at least `least` steps.
pub fn settled(shape: Shape, lobe: &Lobe, pitch: Pitch, least: i64) -> i64 {
    let tall = folded(lobe.folds, pitch);
    if lobe.size < least.max(1) {
        0
    } else if shape == Shape::Trombone && lobe.folds > 0 && (tall..tall + least).contains(&lobe.size) {
        tall
    } else {
        lobe.size
    }
}

/// Where a lobe ends.
pub fn end(shape: Shape, lobe: &Lobe, pitch: Pitch) -> i64 {
    lobe.at
        + pitch.inner
        + match shape {
            Shape::Accordion => 0,
            Shape::Sawtooth => 2 * lobe.size,
            Shape::Trombone if lobe.folds == 0 => 0,
            Shape::Trombone => (lobe.size - folded(lobe.folds, pitch)).max(0),
        }
}

/// The course of a lobe with sharp corners, from the run and back to it.
pub fn course(shape: Shape, lobe: &Lobe, pitch: Pitch, out: &mut Vec<Point2>) {
    let side = if lobe.left { 1 } else { -1 };
    let (x, size) = (lobe.at, lobe.size);
    let mut go = |u: i64, v: i64| out.push(pt(u, side * v));
    let far = end(shape, lobe, pitch);
    match shape {
        Shape::Sawtooth => {
            go(x, 0);
            go(x + size, size);
            go(far - size, size);
            go(far, 0);
        }
        Shape::Trombone if lobe.folds > 0 && size > folded(lobe.folds, pitch) => {
            let turn = far - pitch.inner;
            let mut v = 0;
            for _ in 0..lobe.folds {
                go(turn, v);
                v += pitch.outer;
                go(turn, v);
                go(x, v);
                v += pitch.inner;
                go(x, v);
            }
            go(far, v);
            go(far, 0);
        }
        Shape::Accordion | Shape::Trombone => {
            go(x, 0);
            go(x, size);
            go(far, size);
            go(far, 0);
        }
    }
}

/// One line of a meander over a run: where its own lane and its partner's lie.
#[derive(Clone, Copy, Debug)]
pub struct Lane {
    pub frame: Frame,
    /// Steps to the left of the run's axis.
    pub at: i64,
    /// On which side the partner runs: 1 left, -1 right, 0 none.
    pub partner: i64,
}

/// What the outer corner of a pair is larger than the inner one at a distance of `d` steps.
pub fn corner_extra(corner: Corner, d: i64) -> i64 {
    match corner {
        Corner::Square => 0,
        Corner::Chamfer(_) => narrow((i128::from(d) * CHAMFER_40) >> 40),
        Corner::Round(_) => d,
    }
}

/// The lanes over the run from `lo` to `hi` with `lobes` in order; only what differs from the straight run.
/// `None` where there is no room for a shape like this.
pub fn lay(
    style: &Style,
    lobes: &[(Lobe, Pitch)],
    (lo, hi): (i64, i64),
    lanes: &[Lane],
) -> Option<Vec<Vec<Vertex>>> {
    let mut axis = vec![pt(lo, 0)];
    for (lobe, pitch) in lobes {
        course(style.shape, lobe, *pitch, &mut axis);
    }
    axis.push(pt(hi, 0));
    tidy(&mut axis);
    let courses: Vec<Vec<Point2>> = lanes
        .iter()
        .map(|lane| {
            if lane.at == 0 {
                return Some(axis.clone());
            }
            let by = Shift {
                straight: lane.at,
                diagonal: diagonal(lane.at.abs()) * lane.at.signum(),
            };
            beside(&axis, by, false)
        })
        .collect::<Option<_>>()?;
    let apart = lanes.iter().map(|l| l.at.abs()).max().unwrap_or(0);
    let extra = corner_extra(style.corner, apart);
    let wanted = match style.corner {
        Corner::Square => 0,
        Corner::Chamfer(c) | Corner::Round(c) => lanes[0].frame.steps(c.0.max(0)),
    };
    // The members of a pair share the size of their corners, so that they stay parallel through them.
    let mut shared = wanted;
    if lanes.len() > 1 && wanted > 0 {
        for (lane, course) in lanes.iter().zip(&courses) {
            for i in 1..course.len().saturating_sub(2) {
                let grown = [i, i + 1]
                    .into_iter()
                    .filter_map(|k| bend(course, k))
                    .map(|left| if outer(lane, left) { extra } else { 0 });
                let more: i64 = grown.sum();
                shared = shared.min((steps(course[i], course[i + 1]) - more) / 2);
            }
        }
        // Neither end of the run may be cut into.
        for (lane, course) in lanes.iter().zip(&courses) {
            let last = course.len() - 1;
            for (i, k) in [(0, 1), (last.saturating_sub(1), last.saturating_sub(1))] {
                if let Some(left) = bend(course, k) {
                    let more = if outer(lane, left) { extra } else { 0 };
                    shared = shared.min(steps(course[i], course[i + 1]) - more);
                }
            }
        }
        if shared < 0 {
            return None;
        }
    }
    let out = lanes
        .iter()
        .zip(&courses)
        .map(|(lane, course)| {
            let size = |i: usize, left: bool| {
                if lanes.len() > 1 {
                    return shared + if outer(lane, left) { extra } else { 0 };
                }
                let runs = steps(course[i - 1], course[i]).min(steps(course[i], course[i + 1]));
                wanted.min(runs / 2)
            };
            let on = |p: Point2| lane.frame.at(p.x.0, p.y.0 - lane.at);
            let mut out = Vec::with_capacity(2 * course.len());
            for i in 1..course.len().saturating_sub(1) {
                let p = course[i];
                let c = match bend(course, i) {
                    Some(left) if wanted > 0 => size(i, left),
                    _ => 0,
                };
                let (Some(a), Some(b)) = (direction(course[i - 1], p), direction(p, course[i + 1])) else {
                    continue;
                };
                if c == 0 {
                    out.push(Vertex::from(on(p)));
                    continue;
                }
                let ((ax, ay), (bx, by)) = (unit(a), unit(b));
                let from = pt(p.x.0 - ax * c, p.y.0 - ay * c);
                let arc = matches!(style.corner, Corner::Round(_)).then(|| Arc {
                    center: on(pt(from.x.0 + bx * c, from.y.0 + by * c)),
                    clockwise: ax * by - ay * bx < 0,
                });
                out.push(Vertex { at: on(from), arc });
                out.push(Vertex::from(on(pt(p.x.0 + bx * c, p.y.0 + by * c))));
            }
            // Two corners may meet in the middle of a run.
            let mut merged: Vec<Vertex> = Vec::with_capacity(out.len());
            for v in out {
                match merged.last_mut() {
                    Some(last) if last.at == v.at => *last = v,
                    _ => merged.push(v),
                }
            }
            merged
        })
        .collect();
    Some(out)
}

/// Whether a square corner turns left; `None` for anything else.
fn bend(course: &[Point2], i: usize) -> Option<bool> {
    let (a, b) = (
        direction(*course.get(i.checked_sub(1)?)?, *course.get(i)?)?,
        direction(*course.get(i)?, *course.get(i + 1)?)?,
    );
    (turn(a, b) == 2).then(|| (b + 8 - a) & 7 == 2)
}

/// Whether the lane runs outside its partner through a turn to the left or right.
fn outer(lane: &Lane, left: bool) -> bool {
    lane.partner == if left { 1 } else { -1 }
}
