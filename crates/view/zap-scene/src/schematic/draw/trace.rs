//! Traces: rounded and nested turns, hops over crossing lines, and lines laid over what they cross.

use super::painter::HOP_BACKDROP;
use super::*;

/// Corners that turn around one another one square apart, keyed by the corner point and its two arms
/// (unit vectors away from it, sorted), with the radius each is drawn with: one square more for each
/// corner inside it, from a common center, so nested turns stay concentric. Where the room along an
/// arm does not allow that, the whole set turns tighter, or splits into sets that do fit.
pub(crate) type Nest = BTreeMap<(Xy, [Xy; 2]), i64>;

/// The nesting of the corners of all nets' traces (`nets`, each a net's segments), `step` apart; a turn
/// is `step` wide where it has room.
pub(crate) fn nest<'a>(nets: impl Iterator<Item = &'a [(Xy, Xy)]>, step: i64) -> Nest {
    // Each corner with the room its arc has: on each arm, half the way to the next corner or junction,
    // or all of it to a free end, as the traces give it.
    let mut corners: BTreeMap<(Xy, [Xy; 2]), i64> = BTreeMap::new();
    for segments in nets {
        let mut next: BTreeMap<Xy, Vec<Xy>> = BTreeMap::new();
        for &(a, b) in segments.iter().filter(|(a, b)| a != b) {
            next.entry(a).or_default().push(b);
            next.entry(b).or_default().push(a);
        }
        let degree = |p: Xy| next.get(&p).map_or(0, Vec::len);
        // The room along the arm from `p` towards `q`.
        let room = |p: Xy, q: Xy| {
            let d = unit(p, q);
            let mut far = q;
            while degree(far) == 2 {
                let Some(&on) = next
                    .get(&far)
                    .and_then(|v| v.iter().find(|&&r| unit(far, r) == d))
                else {
                    break;
                };
                far = on;
            }
            let len = length(p, far);
            if degree(far) == 1 { len } else { len / 2 }
        };
        for (&p, ends) in &next {
            if let [a, b] = ends[..] {
                let (x, y) = (unit(p, a), unit(p, b));
                if x.0 * y.0 + x.1 * y.1 == 0 {
                    corners.insert((p, sorted_arms(x, y)), room(p, a).min(room(p, b)));
                }
            }
        }
    }
    let mut nest = Nest::new();
    let least = (step / 4).max(1);
    for &(p, arms) in corners.keys() {
        let inward = scale(add(arms[0], arms[1]), step);
        // Start at the innermost corner of each set.
        if corners.contains_key(&(add(p, inward), arms)) {
            continue;
        }
        let outward = (-inward.0, -inward.1);
        let mut chain: Vec<(Xy, i64)> = Vec::new();
        let mut q = p;
        while let Some(&room) = corners.get(&(q, arms)) {
            chain.push((q, room));
            q = add(q, outward);
        }
        // Split into runs whose common inner radius stays at least `least`, and give each its radii.
        let mut start = 0;
        while start < chain.len() {
            let mut inner = step;
            let mut end = start;
            while end < chain.len() {
                let i = i64::try_from(end - start).unwrap_or(0);
                let fits = chain[end].1 - i * step;
                if fits.min(inner) < least {
                    break;
                }
                inner = inner.min(fits);
                end += 1;
            }
            let end = end.max(start + 1);
            if end - start >= 2 {
                for (k, &(c, _)) in chain[start..end].iter().enumerate() {
                    let k = i64::try_from(k).unwrap_or(0);
                    nest.insert((c, arms), inner + k * step);
                }
            }
            start = end;
        }
    }
    nest
}

/// `segments` with the stretches in `cuts` removed: each cut is a range `[lo, hi]` along the line
/// `x = coord` (vertical) or `y = coord` (horizontal) of a segment.
pub(crate) fn cut_segments(segments: &[(Xy, Xy)], cuts: &[Cut]) -> Vec<(Xy, Xy)> {
    let mut out: Vec<(Xy, Xy)> = segments.to_vec();
    for &(horizontal, coord, lo, hi) in cuts {
        let mut next = Vec::with_capacity(out.len() + 1);
        for (a, b) in out {
            let on = if horizontal {
                a.1 == coord && b.1 == coord
            } else {
                a.0 == coord && b.0 == coord
            };
            if !on || a == b {
                next.push((a, b));
                continue;
            }
            let along = |p: Xy| if horizontal { p.0 } else { p.1 };
            let at = |v: i64| if horizontal { (v, coord) } else { (coord, v) };
            let (s, e) = (along(a).min(along(b)), along(a).max(along(b)));
            if e <= lo || hi <= s {
                next.push((a, b));
                continue;
            }
            if s < lo {
                next.push((at(s), at(lo)));
            }
            if hi < e {
                next.push((at(hi), at(e)));
            }
        }
        out = next;
    }
    out
}

/// The x of every vertical segment in `verticals` (`(x, low, high, net)`, sorted by x) of a net other than
/// `own` that a horizontal run at `y` strictly between `lo` and `hi` crosses.
pub(crate) fn crossings(
    verticals: &[AxisRun],
    own: usize,
    lo: i64,
    hi: i64,
    y: i64,
) -> impl Iterator<Item = i64> + '_ {
    let from = verticals.partition_point(|v| v.0 <= lo);
    let to = verticals.partition_point(|v| v.0 < hi).max(from);
    verticals[from..to]
        .iter()
        .filter(move |v| v.3 != own && v.1 < y && y < v.2)
        .map(|v| v.0)
}

/// Axis-parallel segments drawn as traces, one smooth stroke per branch (from end, junction or pin to
/// the next): where a branch turns it turns on an arc of up to radius `r`; ends and junctions stay flat
/// and square. A horizontal run crossing a vertical segment of another net (`others`, sorted as
/// [`crossings`] takes them, `own` the net drawn) rises over it in a low, smooth bump, crossings close
/// together in one longer raised run, so a crossing is never read as a connection. Returns the box of
/// every turn, which is no place for a label, and the arcs of the turns crossing another net's line,
/// which the caller lays over it (see [`lay_over`]) once it knows all of them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn traces(
    painter: &mut Painter,
    layer: LayerId,
    segments: &[(Xy, Xy)],
    (others, own): (&[AxisRun], usize),
    across: &[AxisRun],
    (nest, step): (&Nest, i64),
    r: i64,
    width: i64,
    color: Rgba,
    pick: Option<PickId>,
) -> (Vec<(Xy, Xy)>, Vec<Vec<Xy>>) {
    let mut degree: BTreeMap<Xy, usize> = BTreeMap::new();
    for (a, b) in segments {
        *degree.entry(*a).or_default() += 1;
        *degree.entry(*b).or_default() += 1;
    }
    let free = |p: Xy| degree.get(&p).copied() == Some(1);
    let hop = r * 6 / 5;
    let rise = r / 2;
    // A ramp is half a cosine wave, (1 + cos(pi * k / 16)) / 2 of the rise at step k of 16: a symmetric
    // S, level and tangent where it leaves the straight and where it reaches the top, bending alike at
    // both ends.
    const STEPS: i64 = 16;
    let mut bumps: Vec<(i64, Vec<Xy>)> = Vec::new();
    let mut turned: Vec<(Xy, Xy)> = Vec::new();
    let mut over_turns: Vec<Vec<Xy>> = Vec::new();
    for branch in crate::schematic::fields::branches(segments, &std::collections::BTreeSet::new()) {
        // A straight run split into pieces (the router ends a segment where it bent once) is one
        // segment here: a hop at the seam would otherwise end on the spot and drop straight down.
        let mut merged: Vec<(Xy, Xy)> = Vec::with_capacity(branch.len());
        for (a, b) in branch {
            match merged.last_mut() {
                Some(last) if unit(last.0, last.1) == unit(a, b) => last.1 = b,
                _ => merged.push((a, b)),
            }
        }
        let branch = merged;
        // The radius of the turn after each segment: half of each neighbour, or all of a segment whose
        // far end is free (the half square from a pin's lead to its connection point).
        let room = |k: usize, at_end: bool| {
            let (a, b) = branch[k];
            let far = if at_end { a } else { b };
            if free(far) { length(a, b) } else { length(a, b) / 2 }
        };
        let turns: Vec<i64> = (0..branch.len().saturating_sub(1))
            .map(|k| {
                let (din, dout) = (
                    unit(branch[k].0, branch[k].1),
                    unit(branch[k + 1].0, branch[k + 1].1),
                );
                if din == dout {
                    0
                } else {
                    let arms = sorted_arms((-din.0, -din.1), dout);
                    // A full square where there is room, twice the outline radius; nested turns as their
                    // set gives them.
                    let wanted = nest.get(&(branch[k].1, arms)).copied().unwrap_or(step);
                    wanted.min(room(k, true)).min(room(k + 1, false))
                }
            })
            .collect();
        let n = branch.len();
        let dir = |k: usize| unit(branch[k].0, branch[k].1);
        let horizontal = |k: usize| dir(k).1 == 0 && dir(k).0 != 0;
        // Where the straight part of each segment begins and ends between its turns.
        let straight = |turns: &[i64], k: usize| {
            let (a, b) = branch[k];
            let d = dir(k);
            let s = if k > 0 { add(a, scale(d, turns[k - 1])) } else { a };
            let e = if k + 1 < n { add(b, scale(d, -turns[k])) } else { b };
            (s, e)
        };
        // The crossings of each horizontal segment in its direction, turns included, those close
        // together grouped into one raised run: up before the first, along, and down after the last.
        let groups: Vec<Vec<(i64, i64)>> = {
            (0..n)
                .map(|k| {
                    if !horizontal(k) {
                        return Vec::new();
                    }
                    // All of the segment, its turns included: a crossing within a turn's arc still
                    // needs its hop (or a raised turn).
                    let (s, e) = branch[k];
                    let (lo, hi) = (s.0.min(e.0), s.0.max(e.0));
                    let mut xs: Vec<i64> = crossings(others, own, lo, hi, branch[k].0.1).collect();
                    xs.sort_unstable();
                    xs.dedup();
                    if dir(k).0 < 0 {
                        xs.reverse();
                    }
                    let mut groups: Vec<(i64, i64)> = Vec::new();
                    for x in xs {
                        match groups.last_mut() {
                            Some(group) if (x - group.1).abs() <= 2 * hop + r => group.1 = x,
                            _ => groups.push((x, x)),
                        }
                    }
                    groups
                })
                .collect()
        };
        // A hop close to a turn does not come down to the turn's level first (nor rise from it right
        // after the turn): the turn itself rises to the hop's raised level and turns there, on the usual
        // small arc (one square), or smaller where there is less room.
        // Per turn: (the arc's radius, whether the horizontal comes first).
        let mut raised: Vec<Option<(i64, bool)>> = vec![None; n.saturating_sub(1)];
        for c in 0..n.saturating_sub(1) {
            if turns[c] == 0 {
                continue;
            }
            let corner = branch[c].1;
            let previous = c.checked_sub(1).and_then(|o| raised[o]);
            for (h, v, before) in [(c, c + 1, true), (c + 1, c, false)] {
                if !horizontal(h) || horizontal(v) {
                    continue;
                }
                let group = if before {
                    groups[h].last()
                } else {
                    groups[h].first()
                };
                let Some(&(first, last)) = group else {
                    continue;
                };
                // One raised run cannot turn at both of its ends (the later turn is checked when it
                // comes). A vertical may take raised turns at both ends: both lift it alike.
                let shared = before && previous.is_some_and(|o| !o.1 && groups[h].len() == 1);
                if shared {
                    continue;
                }
                let both = !before && previous.is_some_and(|o| o.1);
                let near = if before { last } else { first };
                let dist = (corner.0 - near).abs();
                if dist >= 2 * hop + turns[c] {
                    continue;
                }
                // How far along the vertical the arc reaches from the corner: the raised level is above
                // the horizontal, so more when the vertical lies above.
                let side = if before { dir(v).1 } else { -dir(v).1 };
                let far_turn = if before {
                    if v + 1 < n { turns[v] } else { 0 }
                } else if v > 0 {
                    turns[v - 1]
                } else {
                    0
                };
                let length = length(branch[v].0, branch[v].1);
                // Raised at both ends, the vertical keeps its length; else its far end is not lifted.
                let room = match previous {
                    Some((prr, _)) if both => length - prr,
                    _ => length - far_turn - rise * side,
                };
                // As large as the horizontal and the vertical allow.
                let rr = (dist - (hop / 2).min(dist / 3)).min(step).min(room);
                if rr < r / 2 || rr + rise * side < 0 {
                    continue;
                }
                raised[c] = Some((rr, before));
                break;
            }
        }
        let mut points: Vec<Xy> = Vec::new();
        for k in 0..n {
            let (a, b) = branch[k];
            let d = dir(k);
            let (mut start, mut end) = straight(&turns, k);
            let before = if k > 0 { raised[k - 1] } else { None };
            let after = if k + 1 < n { raised[k] } else { None };
            // The raised turns: their arcs turn at the point above the corner, at the raised level.
            match before {
                Some((rr, false)) => start = (a.0 + d.0 * rr, a.1 + rise),
                Some((rr, true)) => start = (a.0, a.1 + rise + d.1 * rr),
                None => {}
            }
            match after {
                Some((rr, true)) => end = (b.0 - d.0 * rr, b.1 + rise),
                Some((rr, false)) => end = (b.0, b.1 + rise - d.1 * rr),
                None => {}
            }
            points.push(start);
            let count = groups[k].len();
            for (gi, &(first, last)) in groups[k].iter().enumerate() {
                let up_in = gi == 0 && before.is_some_and(|h| !h.1);
                let up_out = gi + 1 == count && after.is_some_and(|h| h.1);
                // Every other crossing gets its hop, also one close to where the run ends: there the
                // ramp is shortened to the room left.
                let level = |k: i64| a.1 + rise * (10_000 + cos_pi(k.abs(), STEPS)) / 20_000;
                let mut bump: Vec<Xy> = Vec::with_capacity(18);
                // A raised hop carries its turn's arc along, so its gap reaches the crossing right at
                // the turn and only stops short of where the arc meets the straight on its other side.
                let raised_arc = |c: usize| {
                    raised[c].map_or_else(Vec::new, |(rr, _)| {
                        let corner = branch[c].1;
                        turn_points((corner.0, corner.1 + rise), dir(c), dir(c + 1), rr)
                    })
                };
                if up_in {
                    bump.extend(raised_arc(k - 1));
                    bump.push((start.0, a.1 + rise));
                } else {
                    let ramp_in = hop.min((first - start.0) * d.0).max(1);
                    for k in -STEPS..=0 {
                        bump.push((first + d.0 * k * ramp_in / STEPS, level(k)));
                    }
                }
                if up_out {
                    bump.push((last, a.1 + rise));
                    bump.push((end.0, a.1 + rise));
                    bump.extend(raised_arc(k));
                } else {
                    let ramp_out = hop.min((end.0 - last) * d.0).max(1);
                    for k in 0..=STEPS {
                        bump.push((last + d.0 * k * ramp_out / STEPS, level(k)));
                    }
                }
                bump.dedup();
                // The trace itself takes the bump without the arcs, which it draws as its turns.
                points.extend(
                    bump.iter()
                        .copied()
                        .filter(|p| (p.0 - start.0) * d.0 >= 0 && (end.0 - p.0) * d.0 >= 0),
                );
                bumps.push((a.1, bump));
            }
            points.push(end);
            if k + 1 < n && turns[k] > 0 {
                let arc = match raised[k] {
                    Some((rr, _)) => turn_points((b.0, b.1 + rise), d, dir(k + 1), rr),
                    None => turn_points(b, d, dir(k + 1), turns[k]),
                };
                if let (Some(&p), Some(&q)) = (arc.first(), arc.last()) {
                    let (lo, hi) = ((p.0.min(q.0), p.1.min(q.1)), (p.0.max(q.0), p.1.max(q.1)));
                    turned.push((lo, hi));
                    // Another net's line running through the turn's box crosses its arc.
                    let through = |lines: &[AxisRun], (l0, l1): (i64, i64), (s0, s1): (i64, i64)| {
                        let from = lines.partition_point(|v| v.0 <= l0);
                        let to = lines.partition_point(|v| v.0 < l1).max(from);
                        lines[from..to].iter().any(|v| v.3 != own && v.1 < s1 && s0 < v.2)
                    };
                    if through(others, (lo.0, hi.0), (lo.1, hi.1))
                        || through(across, (lo.1, hi.1), (lo.0, hi.0))
                    {
                        over_turns.push(arc.clone());
                    }
                }
                points.extend(arc);
            }
        }
        points.dedup();
        if points.len() >= 2 {
            painter.push(layer, line(&points, width, color), pick);
        }
        // The bumps once more above every trace, on a gap cut into what they cross: a hop always lies
        // over the line it crosses, whichever net is drawn later. The gap stops short of the ramps'
        // ends, where the hop rejoins its own straight.
        for (_, bump) in bumps.drain(..) {
            lay_over(
                painter,
                crate::schematic::layers::BUMPS,
                &bump,
                width,
                color,
                pick,
            );
        }
    }
    (turned, over_turns)
}

/// Draws `points` on `layer`, in `color`, above a gap faded into everything on lower layers: a line lying
/// over what it crosses (a twist on [`crate::schematic::layers::TWISTS`], a turn or a twist's front strand on
/// [`crate::schematic::layers::HOPS`], a hop on [`crate::schematic::layers::BUMPS`], each over the ones before).
pub(crate) fn lay_over(
    painter: &mut Painter,
    layer: LayerId,
    points: &[Xy],
    width: i64,
    color: Rgba,
    pick: Option<PickId>,
) {
    // The gap belongs to the line that lies on it.
    let outer = painter.made_by;
    painter.made_by = outer.or(pick.map(SourceId::from));
    over(painter, layer, points, width);
    painter.made_by = outer;
    painter.push(layer, line(points, width, color), pick);
}

/// The gap under a line of `width` along `points` that lies over others: subtler and closer than a
/// text's backdrop, a wide, strongly blurred band, so it reads as a glow of the line rather than a cut.
/// It stops short of both ends, by its own half width and blur, so it never fades the line's own
/// continuation below, where the copy above ends.
pub(super) fn over(painter: &mut Painter, layer: LayerId, points: &[Xy], width: i64) {
    let blur = (width * 2 / 3).max(1);
    let gap_points = trimmed(points, width * 3 / 2 + blur);
    if gap_points.len() < 2 {
        return;
    }
    let gap = line(&gap_points, width * 3, style::BACKGROUND.with_alpha(HOP_BACKDROP));
    let gap_style = gap.style;
    painter.push(
        layer,
        gap.with_style(Style {
            cutout: Some(Nm(blur)),
            ..gap_style
        }),
        None,
    );
}

/// A stretch `[lo, hi]` cut out of a net's segments on the line `y = coord` (horizontal) or `x = coord`.
pub(crate) type Cut = (bool, i64, i64, i64);
