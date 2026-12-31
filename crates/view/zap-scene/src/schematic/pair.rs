//! Differential pairs drawn twisted: where the two nets of a pair run side by side one square apart,
//! straight or around corners nested in one another, their two tracks give way to one twist.

use std::collections::{BTreeMap, BTreeSet};

use crate::schematic::draw::{Cut, Nest, Twist};
use zap_geom::schematic::{AxisRun, Metrics, Xy, add, chord, length, scale, sorted_arms, turn_points, unit};

/// One twist and what it replaces of the first and the second net's tracks.
pub(crate) struct Found {
    pub twist: Twist,
    pub cuts: (Vec<Cut>, Vec<Cut>),
}

/// The coordinate of `p` along the axis of `d`.
fn along(p: Xy, d: Xy) -> i64 {
    if d.0 != 0 { p.0 } else { p.1 }
}

/// The coordinate of `p` across the axis of `d`.
fn across(p: Xy, d: Xy) -> i64 {
    if d.0 != 0 { p.1 } else { p.0 }
}

/// The point at `along` / `across` of the axis of `d`.
fn at_axis(d: Xy, along: i64, across: i64) -> Xy {
    if d.0 != 0 {
        (along, across)
    } else {
        (across, along)
    }
}

fn left(d: Xy) -> Xy {
    (-d.1, d.0)
}

/// A net's segments merged through straight joints (points where exactly two collinear segments meet).
fn straights(segments: &[(Xy, Xy)]) -> Vec<(Xy, Xy)> {
    let segs: Vec<(Xy, Xy)> = segments.iter().copied().filter(|(a, b)| a != b).collect();
    let mut ends: BTreeMap<Xy, Vec<usize>> = BTreeMap::new();
    for (k, &(a, b)) in segs.iter().enumerate() {
        ends.entry(a).or_default().push(k);
        ends.entry(b).or_default().push(k);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    for k in 0..segs.len() {
        if used[k] {
            continue;
        }
        used[k] = true;
        let (mut a, mut b) = segs[k];
        let d = unit(a, b);
        for forward in [true, false] {
            let mut came = k;
            loop {
                let tip = if forward { b } else { a };
                let Some(there) = ends.get(&tip) else { break };
                let [x, y] = there[..] else { break };
                let next = if x == came { y } else { x };
                let (p, q) = segs[next];
                let far = if p == tip { q } else { p };
                let way = if forward { d } else { (-d.0, -d.1) };
                if used[next] || unit(tip, far) != way {
                    break;
                }
                used[next] = true;
                came = next;
                if forward {
                    b = far;
                } else {
                    a = far;
                }
            }
        }
        out.push((a, b));
    }
    out
}

/// Where both nets run side by side one square apart: segment `a` of the first, `b` of the second,
/// on the axis `d` (positive), between `lo` and `hi` on it, the middle line at `mid` across it.
#[derive(Clone, Copy)]
struct Run {
    a: usize,
    b: usize,
    d: Xy,
    mid: i64,
    lo: i64,
    hi: i64,
}

/// The twists of the pair whose nets have the drawn segments `la` and `lb`: `others` holds every net's
/// vertical segments (as [`draw::crossings`] takes them) to keep twists off crossings, `ia`/`ib` are
/// the pair's own nets.
pub(crate) fn twists(
    la: &[(Xy, Xy)],
    lb: &[(Xy, Xy)],
    (others, ia, ib): (&[AxisRun], usize, usize),
    nest: &Nest,
    m: Metrics,
) -> Vec<Found> {
    let g = m.g;
    let (sa, sb) = (straights(la), straights(lb));
    let mut runs: Vec<Run> = Vec::new();
    for (ka, &(a0, a1)) in sa.iter().enumerate() {
        for (kb, &(b0, b1)) in sb.iter().enumerate() {
            let (da, db) = (unit(a0, a1), unit(b0, b1));
            let d = (da.0.abs(), da.1.abs());
            if d != (db.0.abs(), db.1.abs()) || (across(a0, d) - across(b0, d)).abs() != g {
                continue;
            }
            let lo = along(a0, d).min(along(a1, d)).max(along(b0, d).min(along(b1, d)));
            let hi = along(a0, d).max(along(a1, d)).min(along(b0, d).max(along(b1, d)));
            if hi > lo {
                let mid = (across(a0, d) + across(b0, d)) / 2;
                runs.push(Run {
                    a: ka,
                    b: kb,
                    d,
                    mid,
                    lo,
                    hi,
                });
            }
        }
    }
    let by_segs: BTreeMap<(usize, usize), usize> =
        runs.iter().enumerate().map(|(k, r)| ((r.a, r.b), k)).collect();
    // The two segments of a net meeting at a corner `p` (perpendicular, nothing else there).
    let corner = |segs: &[(Xy, Xy)], p: Xy| -> Option<[usize; 2]> {
        let at: Vec<usize> = (0..segs.len())
            .filter(|&k| segs[k].0 == p || segs[k].1 == p)
            .collect();
        let [x, y] = at[..] else { return None };
        let (u, v) = (arm(segs[x], p), arm(segs[y], p));
        (u.0 * v.0 + u.1 * v.1 == 0).then_some([x, y])
    };
    // Links between runs around nested corners: (run, at its high end) -> (run, at its high end, the
    // middle line's corner point, the radius it turns on).
    let mut links: BTreeMap<(usize, bool), (usize, bool, Xy, i64)> = BTreeMap::new();
    for (k, r) in runs.iter().enumerate() {
        for high in [false, true] {
            let end = |(p, q): (Xy, Xy)| {
                if (along(p, r.d) > along(q, r.d)) == high {
                    p
                } else {
                    q
                }
            };
            let (pa, pb) = (end(sa[r.a]), end(sb[r.b]));
            let (Some(ca), Some(cb)) = (corner(&sa, pa), corner(&sb, pb)) else {
                continue;
            };
            let other = |c: [usize; 2], own: usize| if c[0] == own { c[1] } else { c[0] };
            let (na, nb) = (other(ca, r.a), other(cb, r.b));
            let arms = sorted_arms(arm(sa[r.a], pa), arm(sa[na], pa));
            if arms != sorted_arms(arm(sb[r.b], pb), arm(sb[nb], pb)) {
                continue;
            }
            let inward = scale(add(arms[0], arms[1]), g);
            let inner = if pb == add(pa, inward) {
                pb
            } else if pa == add(pb, inward) {
                pa
            } else {
                continue;
            };
            let Some(&next) = by_segs.get(&(na, nb)) else {
                continue;
            };
            let n = runs[next];
            let corner_at = ((pa.0 + pb.0) / 2, (pa.1 + pb.1) / 2);
            let next_high = along(corner_at, n.d) * 2 > n.lo + n.hi;
            let radius = nest.get(&(inner, arms)).copied().unwrap_or(g) + g / 2;
            links.insert((k, high), (next, next_high, corner_at, radius));
        }
    }
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut found = Vec::new();
    for start in 0..runs.len() {
        // Chains start at a run's end that links nowhere; closed loops stay two tracks.
        let Some(high) = [false, true]
            .into_iter()
            .find(|&h| !links.contains_key(&(start, h)))
        else {
            continue;
        };
        if !seen.insert(start) {
            continue;
        }
        let r0 = runs[start];
        let point = |r: Run, high: bool| at_axis(r.d, if high { r.hi } else { r.lo }, r.mid);
        let mut points = vec![point(r0, high)];
        let mut radii = vec![0];
        let (mut k, mut exit) = (start, !high);
        while let Some(&(next, entry, c, radius)) = links.get(&(k, exit)) {
            if !seen.insert(next) {
                break;
            }
            points.push(c);
            radii.push(radius);
            k = next;
            exit = !entry;
        }
        points.push(point(runs[k], exit));
        radii.push(0);
        // The first net's side of the middle line, seen along it.
        let l0 = left(unit(points[0], points[1]));
        let a_off = across(sa[r0.a].0, r0.d) - r0.mid;
        let side = (a_off * (l0.0 + l0.1)).signum();
        found.extend(chain_twists(&points, &radii, side, (others, ia, ib), m));
    }
    found
}

/// The unit vector from `p` along segment `s`, which ends at `p`.
fn arm(s: (Xy, Xy), p: Xy) -> Xy {
    if s.0 == p { unit(s.0, s.1) } else { unit(s.1, s.0) }
}

/// A straight stretch of the rounded middle line: its piece, its arc length range and end points.
struct Straight {
    piece: usize,
    s: (i64, i64),
    p: (Xy, Xy),
}

/// The twists along one chain of the middle line through `points` (turning on arcs of `radii` at the
/// inner points), the first net on `side`.
fn chain_twists(
    points: &[Xy],
    radii: &[i64],
    side: i64,
    (others, ia, ib): (&[AxisRun], usize, usize),
    m: Metrics,
) -> Vec<Found> {
    let g = m.g;
    if points.len() < 2 || side == 0 {
        return Vec::new();
    }
    let pieces = points.len() - 1;
    let dirs: Vec<Xy> = points.windows(2).map(|w| unit(w[0], w[1])).collect();
    if dirs.contains(&(0, 0)) {
        return Vec::new();
    }
    // Radii fitted to the pieces: half of a piece between two turns, all of an end piece.
    let room = |piece: usize| {
        let len = length(points[piece], points[piece + 1]);
        if piece == 0 || piece + 1 == pieces {
            len
        } else {
            len / 2
        }
    };
    let mut r = radii.to_vec();
    for (k, rk) in r.iter_mut().enumerate().take(pieces).skip(1) {
        *rk = (*rk).min(room(k - 1)).min(room(k));
    }
    let mut mid: Vec<Xy> = Vec::new();
    let mut s_at: Vec<i64> = Vec::new();
    let mut straights: Vec<Straight> = Vec::new();
    let mut arcs: Vec<(i64, i64)> = Vec::new();
    let mut s = 0;
    for (k, &d) in dirs.iter().enumerate() {
        let start = add(points[k], scale(d, r[k]));
        let end = add(points[k + 1], scale(d, -r[k + 1]));
        if k == 0 {
            mid.push(start);
            s_at.push(0);
        }
        let len = length(start, end);
        straights.push(Straight {
            piece: k,
            s: (s, s + len),
            p: (start, end),
        });
        s += len;
        mid.push(end);
        s_at.push(s);
        if k + 1 < pieces && r[k + 1] > 0 {
            let arc_from = s;
            let mut prev = end;
            for p in turn_points(points[k + 1], d, dirs[k + 1], r[k + 1])
                .into_iter()
                .skip(1)
            {
                s += chord(prev, p);
                mid.push(p);
                s_at.push(s);
                prev = p;
            }
            arcs.push((arc_from, s));
        }
    }
    let total = s;
    // Clear of the chain's ends and of crossings on its horizontal stretches (which hop over it).
    let hop = m.corner() * 6 / 5;
    let mut blocked: Vec<(i64, i64)> = vec![(i64::MIN, g), (total - g, i64::MAX)];
    for st in &straights {
        if dirs[st.piece].1 != 0 {
            continue;
        }
        let (x0, x1) = (st.p.0.0.min(st.p.1.0), st.p.0.0.max(st.p.1.0));
        let y = st.p.0.1;
        let from = others.partition_point(|v| v.0 <= x0);
        let to = others.partition_point(|v| v.0 < x1).max(from);
        for v in &others[from..to] {
            let crosses = [y - g / 2, y + g / 2].iter().any(|&ty| v.1 < ty && ty < v.2);
            if v.3 != ia && v.3 != ib && crosses {
                let at = st.s.0 + (v.0 - st.p.0.0).abs();
                blocked.push((at - hop - g / 2, at + hop + g / 2));
            }
        }
    }
    blocked.sort_unstable();
    let mut free: Vec<(i64, i64)> = Vec::new();
    let mut from = i64::MIN;
    for (b0, b1) in blocked {
        if b0 > from {
            free.push((from, b0));
        }
        from = from.max(b1);
    }
    let at_s = |u: i64| -> Xy {
        let j = s_at
            .partition_point(|&v| v <= u)
            .saturating_sub(1)
            .min(mid.len().saturating_sub(2));
        let len = (s_at[j + 1] - s_at[j]).max(1);
        let (a, b) = (mid[j], mid[j + 1]);
        let f = u - s_at[j];
        (a.0 + (b.0 - a.0) * f / len, a.1 + (b.1 - a.1) * f / len)
    };
    // Where the track on `sign`'s side turns at the middle line's corner `k`.
    let track_corner = |k: usize, sign: i64| -> Xy {
        let n = add(left(dirs[k - 1]), left(dirs[k]));
        add(points[k], scale(n, sign * g / 2))
    };
    let mut out = Vec::new();
    for (mut s0, mut s1) in free {
        // Twists begin and end on straight stretches, where they meet the tracks level.
        for &(a0, a1) in &arcs {
            if a0 < s0 && s0 < a1 {
                s0 = a1;
            }
            if a0 < s1 && s1 < a1 {
                s1 = a0;
            }
        }
        if mid.len() < 2 || s1 - s0 < 4 * g {
            continue;
        }
        let mut twist_mid = vec![at_s(s0)];
        twist_mid.extend(
            s_at.iter()
                .zip(&mid)
                .filter(|(u, _)| s0 < **u && **u < s1)
                .map(|(_, p)| *p),
        );
        twist_mid.push(at_s(s1));
        twist_mid.dedup();
        // Each track is cut along every straight stretch the twist covers, through to the track's
        // corner where the twist goes on around it.
        let cuts_for = |sign: i64| -> Vec<Cut> {
            straights
                .iter()
                .filter(|st| st.s.1 > s0 && st.s.0 < s1)
                .map(|st| {
                    let k = st.piece;
                    let d = dirs[k];
                    let line = across(add(points[k], scale(left(d), sign * g / 2)), d);
                    let a = if s0 >= st.s.0 {
                        along(at_s(s0), d)
                    } else {
                        along(track_corner(k, sign), d)
                    };
                    let b = if s1 <= st.s.1 {
                        along(at_s(s1), d)
                    } else {
                        along(track_corner(k + 1, sign), d)
                    };
                    (d.1 == 0, line, a.min(b), a.max(b))
                })
                .collect()
        };
        out.push(Found {
            twist: Twist { mid: twist_mid, side },
            cuts: (cuts_for(side), cuts_for(-side)),
        });
    }
    out
}
