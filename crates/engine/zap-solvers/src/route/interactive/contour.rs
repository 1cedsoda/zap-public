//! Lines beside lines: the course at a fixed distance next to another one. Bundles run their members beside
//! a common centre line, hugging runs a line beside the copper next to the pointer.

use zap_base::num::Point2;

use super::exact::{
    Cost, Oct, along, diagonal, direction, dist_sq, nearest_step, octile, path_length, pt, steps, turn, unit,
};
use super::view::{Against, Mover, View};
use super::walk::{Limits, tidy, walk};
use super::world::{Owner, Prim};
use super::{Kind, Posture};
use crate::route::geom::dist_sq_point_segment;

/// A distance to the left of a course (negative: to the right), for its horizontal and vertical runs and,
/// in `x + y`, for its diagonal ones.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shift {
    pub straight: i64,
    pub diagonal: i64,
}

impl Shift {
    pub fn by(distance: i64) -> Shift {
        Shift {
            straight: distance,
            diagonal: diagonal(distance.abs()) * distance.signum(),
        }
    }
}

/// What a line in direction `dir` holds constant: y, `x - y`, x or `x + y`.
fn measure(dir: u8, p: Point2) -> i64 {
    match dir & 3 {
        0 => p.y.0,
        1 => p.x.0 - p.y.0,
        2 => p.x.0,
        _ => p.x.0 + p.y.0,
    }
}

fn shifted(dir: u8, p: Point2, by: Shift) -> Point2 {
    let (ux, uy) = unit(dir);
    let d = if dir & 1 == 0 {
        by.straight
    } else {
        by.diagonal / 2
    };
    pt(p.x.0 - uy * d, p.y.0 + ux * d)
}

fn cross_at(a: (u8, i64), b: (u8, i64)) -> Option<Point2> {
    let ((ka, va), (kb, vb)) = ((a.0 & 3, a.1), (b.0 & 3, b.1));
    let (lo, hi, vl, vh) = if ka < kb {
        (ka, kb, va, vb)
    } else {
        (kb, ka, vb, va)
    };
    match (lo, hi) {
        (0, 1) => Some(pt(vh + vl, vl)),
        (0, 2) => Some(pt(vh, vl)),
        (0, 3) => Some(pt(vh - vl, vl)),
        (1, 2) => Some(pt(vh, vh - vl)),
        (1, 3) => Some(pt((vh + vl).div_euclid(2), (vh - vl).div_euclid(2))),
        (2, 3) => Some(pt(vl, vh - vl)),
        _ => None,
    }
}

/// The course beside `points`, which run in the eight directions; with `round`, outer corners of 90° and
/// more are cut at the same distance instead of running to a point. `None` for other lines and where there
/// is no room for the course.
pub fn beside(points: &[Point2], by: Shift, round: bool) -> Option<Vec<Point2>> {
    let mut dirs: Vec<(u8, i64)> = Vec::new();
    for w in points.windows(2) {
        let dir = direction(w[0], w[1])?;
        if let (true, Some((last, _))) = (round, dirs.last().copied()) {
            let turned = (dir + 8 - last) & 7;
            // To the left of a right turn is its outside.
            let outer = if by.straight > 0 {
                turned > 4
            } else {
                (1..4).contains(&turned)
            };
            for k in 1..turn(last, dir) {
                if outer {
                    let between = if turned > 4 { last + 8 - k } else { last + k } & 7;
                    dirs.push((between, measure(between, shifted(between, w[0], by))));
                }
            }
        }
        dirs.push((dir, measure(dir, shifted(dir, w[0], by))));
    }
    let first = shifted(dirs.first()?.0, points[0], by);
    let last = shifted(dirs.last()?.0, *points.last()?, by);
    'again: loop {
        dirs.dedup();
        let mut out = vec![first];
        for w in dirs.windows(2) {
            out.push(cross_at(w[0], w[1])?);
        }
        out.push(last);
        for (i, (w, (dir, _))) in out.windows(2).zip(&dirs).enumerate() {
            let (ux, uy) = unit(*dir);
            let ahead = (w[1].x.0 - w[0].x.0) * ux + (w[1].y.0 - w[0].y.0) * uy;
            if ahead < 0 {
                // An inner run shorter than the corners at its ends: its neighbours meet instead.
                if i == 0 || i + 1 == dirs.len() {
                    return None;
                }
                dirs.remove(i);
                continue 'again;
            }
        }
        tidy(&mut out);
        return Some(out);
    }
}

/// The part of `points` from length `from` on, and up to `until` before the end, in nanometres of steps
/// along x or y (whichever is longer on each run), so that cuts are exact.
pub fn trimmed(points: &[Point2], from: i64, until: i64) -> Option<Vec<Point2>> {
    let cut = |points: &[Point2], mut skip: i64| -> Option<Vec<Point2>> {
        for (i, w) in points.windows(2).enumerate() {
            let n = steps(w[0], w[1]);
            if skip < n {
                let mut out = vec![along(w[0], w[1], skip)];
                out.extend(&points[i + 1..]);
                return Some(out);
            }
            skip -= n;
        }
        None
    };
    let mut out = cut(points, from)?;
    out.reverse();
    let mut out = cut(&out, until)?;
    out.reverse();
    Some(out)
}

/// The place on a course nearest to `p`: segment and step.
pub fn nearest_place(points: &[Point2], p: Point2) -> Option<(usize, i64)> {
    let i = (0..points.len().checked_sub(1)?)
        .min_by_key(|i| (dist_sq_point_segment(p, points[*i], points[i + 1]), *i))?;
    Some((i, nearest_step(p, points[i], points[i + 1])))
}

fn stretch(points: &[Point2], a: (usize, i64), b: (usize, i64)) -> Vec<Point2> {
    if a > b {
        let mut out = stretch(points, b, a);
        out.reverse();
        return out;
    }
    let mut out = vec![along(points[a.0], points[a.0 + 1], a.1)];
    out.extend(&points[a.0 + 1..=b.0]);
    out.push(along(points[b.0], points[b.0 + 1], b.1));
    out
}

/// The contour of the copper nearest to `pointer` that a new line can follow, from the place nearest to
/// `from` to the place nearest to the pointer.
fn contour(
    view: &View<'_>,
    mover: &Mover<'_>,
    from: Point2,
    pointer: Point2,
    reach: i64,
) -> Option<Vec<Point2>> {
    let area = (
        pt(pointer.x.0 - reach, pointer.y.0 - reach),
        pt(pointer.x.0 + reach, pointer.y.0 + reach),
    );
    let mut best: Option<(i128, Owner, Prim, i64)> = None;
    view.near(mover.layer, area, Against::Everything, |prim| {
        if prim.copper.kind == Kind::Edge {
            return;
        }
        let Some(need) = view.need(mover, area, prim) else {
            return;
        };
        let gap = prim.dist_sq(view.world, pointer);
        if gap <= i128::from(reach) * i128::from(reach)
            && best
                .as_ref()
                .is_none_or(|(g, o, _, _)| (gap, prim.owner) < (*g, *o))
        {
            best = Some((gap, prim.owner, *prim, need));
        }
    });
    let (_, owner, prim, need) = best?;
    if let Owner::Line(line) = owner {
        let points = view.path(line).points();
        let (i, k) = nearest_place(points, pointer)?;
        let foot = along(points[i], points[i + 1], k);
        // Beyond an end or outside a corner the foot is a corner: both runs there say the side.
        let side = [i, i + usize::from(k > 0 && i + 2 < points.len())]
            .into_iter()
            .map(|s| Point2::orientation(points[s], points[s + 1], pointer) as i64)
            .find(|s| *s != 0)
            .unwrap_or(1);
        if dist_sq(foot, pointer) > 0
            && let Some(course) = beside(points, Shift::by(need * side), true)
        {
            let (a, b) = (nearest_place(&course, from)?, nearest_place(&course, pointer)?);
            return Some(stretch(&course, a, b));
        }
    }
    // Round copper, pads and slanted lines: around the octagon, the shorter way.
    let whole = prim.octagons(view.world, need).into_iter().reduce(Oct::hull)?;
    let mut ring = whole.corners().to_vec();
    ring.extend(whole.corners());
    ring.push(ring[0]);
    let once = &ring[..9];
    let (a, b) = (nearest_place(once, from)?, nearest_place(once, pointer)?);
    let later = |p: (usize, i64)| (p.0 + 8, p.1);
    let ways = if a <= b {
        [stretch(&ring, a, b), stretch(&ring, later(a), b)]
    } else {
        [stretch(&ring, a, b), stretch(&ring, a, later(b))]
    };
    ways.into_iter().min_by_key(|w| path_length(w))
}

/// A line from `from` along the contour next to the pointer, ending beside the pointer; around whatever
/// else is in the way. `None` when there is no contour within `reach` or no way to it.
pub fn hug(
    view: &View<'_>,
    mover: &Mover<'_>,
    from: Point2,
    pointer: Point2,
    reach: i64,
    posture: Posture,
    nodes: usize,
) -> Option<Vec<Point2>> {
    let mut course = contour(view, mover, from, pointer, reach)?;
    tidy(&mut course);
    let limits = Limits {
        nodes,
        cost: Cost::MAX / 4,
        heading: None,
        turn: 3,
    };
    // Where the contour itself is blocked the line leaves it and comes back at the next free corner.
    let mut line = vec![from];
    for (i, &p) in course.iter().enumerate() {
        if !view.clear(mover, p, p, Against::Everything) {
            continue;
        }
        let at = *line.last()?;
        if i > 0 && direction(at, p).is_some() && view.clear(mover, at, p, Against::Everything) {
            line.push(p);
            continue;
        }
        let way = walk(view, mover, Against::Everything, at, p, posture, limits);
        if way.reached {
            line.extend(way.points.into_iter().skip(1));
        }
    }
    tidy(&mut line);
    // The approach can reach the contour behind the point where it already follows it.
    let whole = path_length(&line);
    (line.len() > 1 && whole < octile(from, pointer).saturating_mul(8)).then_some(line)
}
