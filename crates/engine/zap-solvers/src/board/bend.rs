//! `bend_radius(..)`: the corners of a track as arcs, made anew from its nodes on every build, before the lobes of
//! [`super::tune`]. What is pinned and what is stated is the course with its corners ([`Board::untuned`] keeps it for
//! tools). A corner stays where an arc has no room between its neighbours, would come too near to other copper, or
//! would leave what joins the track there; the relation is then a finding.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::math::{acos, atan2, cos, hypot, sin, tan};
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::CopperGeometry;
use zap_geom::board::relation::tracks::{is_round, runs};
use zap_geom::board::{Board, Footprints};
use zap_model::{BoardLayout, Design, Path, TrackRule};

use crate::board::RouteRules;
use crate::board::spacing::Spacing;
use crate::route::interactive::{Line, Vertex, World, from_board};

#[cfg(test)]
mod tests;

/// How far a chord may lie inside its arc.
const SAGITTA: f64 = 1_000.0;
/// Two headings this near are one, and a turn this near to half a one goes back; in radians.
const STRAIGHT: f64 = 2e-3;

/// A point of a run; at a seam one piece of copper ends and the next one starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stop {
    at: Point2,
    seam: bool,
}

fn long(a: Point2, b: Point2) -> f64 {
    hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64)
}

/// The arc of `radius` into the corner at `b`, from tangent point to tangent point with one in its middle; `None`
/// where the legs have no room for it.
fn arc(a: Point2, b: Point2, c: Point2, radius: f64) -> Option<Vec<Point2>> {
    let heading = |p: Point2, q: Point2| atan2((q.y.0 - p.y.0) as f64, (q.x.0 - p.x.0) as f64);
    let pi = core::f64::consts::PI;
    let (from, to) = (heading(a, b), heading(b, c));
    let mut turn = to - from;
    if turn > pi {
        turn -= 2.0 * pi;
    } else if turn < -pi {
        turn += 2.0 * pi;
    }
    if turn.abs() < STRAIGHT || turn.abs() > pi - STRAIGHT {
        return None;
    }
    let reach = radius * tan(turn.abs() / 2.0);
    if reach > long(a, b) || reach > long(b, c) {
        return None;
    }
    let side = turn.signum();
    let (x, y) = (
        b.x.0 as f64 - reach * cos(from) - side * radius * sin(from),
        b.y.0 as f64 - reach * sin(from) + side * radius * cos(from),
    );
    let step = 2.0 * acos((1.0 - SAGITTA / radius).max(0.5));
    // An even number, so that a point lies in the middle.
    let half = round_f64_to_i64((turn.abs() / step / 2.0).ceil())?.max(1);
    let count = 2 * half;
    let start = from - side * pi / 2.0;
    let points = (0..=count).map(|k| {
        let at = start + turn * k as f64 / count as f64;
        let x = round_f64_to_i64(x + radius * cos(at))?;
        let y = round_f64_to_i64(y + radius * sin(at))?;
        Some(Point2::new(Nm(x), Nm(y)))
    });
    points.collect()
}

/// `course` with its corners as arcs of `radius`, where `fits` takes the arc in the place of the corner.
fn rounded(course: &[Stop], radius: Nm, fits: impl Fn(&[Point2], &[Point2; 3]) -> bool) -> Option<Vec<Stop>> {
    let mut out = course.to_vec();
    let mut changed = false;
    let mut i = 1;
    while i + 1 < out.len() {
        let (a, corner, c) = (out[i - 1].at, out[i], out[i + 1].at);
        let found = (!is_round([a, corner.at, c], radius))
            .then(|| arc(a, corner.at, c, radius.0 as f64))
            .flatten();
        let ends = found.as_ref().and_then(|p| Some((*p.first()?, *p.last()?)));
        if let (Some(points), Some((from, to))) = (found, ends)
            && fits(&points, &[from, corner.at, to])
        {
            let (count, middle) = (points.len(), points.len() / 2);
            let stops = points.into_iter().enumerate().map(|(k, at)| Stop {
                at,
                seam: corner.seam && k == middle,
            });
            out.splice(i..=i, stops);
            changed = true;
            i += count;
        } else {
            i += 1;
        }
    }
    // An arc may start or end at a neighbour of its corner.
    out.dedup_by(|next, kept| {
        let same = next.at == kept.at;
        kept.seam |= same && next.seam;
        same
    });
    changed.then_some(out)
}

/// The copper of a run as one course.
fn course(board: &Board, run: &[usize]) -> Vec<Stop> {
    let mut out: Vec<Stop> = Vec::new();
    for item in run {
        let Some(CopperGeometry::Track { points, .. }) = board.copper.get(*item).map(|c| &c.geometry) else {
            continue;
        };
        if let Some(last) = out.last_mut() {
            last.seam = true;
        }
        let rest = points.iter().skip(usize::from(!out.is_empty()));
        out.extend(rest.map(|at| Stop { at: *at, seam: false }));
    }
    out
}

/// Gives the pieces of a run the points of `course`.
fn put(board: &mut Board, run: &[usize], course: &[Stop]) {
    let mut from = 0;
    for item in run {
        let ends = course.iter().skip(from + 1).position(|s| s.seam);
        let to = ends.map_or(course.len() - 1, |n| from + 1 + n);
        let new: Vec<Point2> = course[from..=to].iter().map(|s| s.at).collect();
        from = to;
        if let Some(CopperGeometry::Track { points, .. }) =
            board.copper.get_mut(*item).map(|c| &mut c.geometry)
            && *points != new
        {
            let old = std::mem::replace(points, new);
            board.untuned.entry(*item).or_insert(old);
        }
    }
}

/// Rounds the corners on `board`, which has no pours yet, as `layout` asks for.
pub(crate) fn lay(
    design: &Design,
    board: &mut Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    rules: &RouteRules,
) {
    let mut asked: BTreeMap<&Path, Nm> = BTreeMap::new();
    for relation in &layout.track_relations {
        if let TrackRule::BendRadius { track, min } = &relation.rule {
            let radius = asked.entry(track).or_insert(*min);
            *radius = (*radius).max(*min);
        }
    }
    // The outer track of a bundle gets room once the corner of the inner one is round.
    for _ in 0..asked.len() {
        let mut changed = false;
        for (track, radius) in asked.iter().filter(|(_, r)| **r > Nm::ZERO) {
            changed |= round(design, board, layout, footprints, rules, (track, *radius));
        }
        if !changed {
            break;
        }
    }
}

/// Whether anything changed.
fn round(
    design: &Design,
    board: &mut Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    rules: &RouteRules,
    (track, radius): (&Path, Nm),
) -> bool {
    let (parts, nets) = from_board(design, board, layout, footprints, rules, |_| false);
    let spacing = Spacing::of(design, layout, &nets, rules, None, board);
    let world = World::new(parts);
    let mut changed = false;
    for run in runs(board, track, None, true) {
        let own: BTreeSet<u64> = run.iter().map(|i| *i as u64).collect();
        let lines = || world.line_ids().filter(|l| own.contains(&l.key));
        let lines: Vec<Line> = lines().filter_map(|l| world.line(l)).collect();
        let Some(line) = lines.iter().max_by_key(|l| l.width) else {
            continue;
        };
        let along = |points: &[Point2]| Line {
            path: points.iter().map(|p| Vertex::from(*p)).collect(),
            ..line.clone()
        };
        let old = course(board, &run);
        let (Some(first), Some(last)) = (old.first(), old.last()) else {
            continue;
        };
        let ends = [first.at, last.at];
        let new = rounded(&old, radius, |arc, legs| {
            world.has_room(&spacing, &along(arc)) && !world.is_joined(&along(legs), &own, ends)
        });
        if let Some(new) = new {
            put(board, &run, &new);
            changed = true;
        }
    }
    changed
}
