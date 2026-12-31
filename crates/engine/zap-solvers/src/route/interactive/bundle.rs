//! Bundles: one centre line for all members, found with the width of the whole group; the members run beside
//! it at their gaps, and each leaves its place only to reach its own end.

use zap_base::num::{Nm, Point2};

use super::contour::{Shift, beside, trimmed};
use super::exact::{COST_SHIFT, Cost, diagonal, direction, path_length, turn, unit};
use super::gloss::{Extent, gloss};
use super::path::Path;
use super::view::{Against, Mover, View};
use super::walk::{Limits, bend, clear_spots, tidy, walk};
use super::world::Owner;
use super::{Bundle, Kind, Net, Options};

pub struct Laid {
    /// One line per member, in their order.
    pub lines: Vec<Vec<Point2>>,
    pub uncoupled: Vec<Nm>,
    pub reached: bool,
}

/// The mean of the points, on even coordinates.
fn center(points: impl Iterator<Item = Point2> + Clone) -> Point2 {
    let n = i128::try_from(points.clone().count()).unwrap_or(1).max(1);
    let mean = |sum: i128| i64::try_from(sum.div_euclid(n)).unwrap_or(0) & !1;
    super::exact::pt(
        mean(points.clone().map(|p| i128::from(p.x.0)).sum()),
        mean(points.map(|p| i128::from(p.y.0)).sum()),
    )
}

/// Where each member runs beside the centre line, from the left, and the width of the whole.
fn lanes(bundle: &Bundle) -> (Vec<Shift>, i64) {
    let mut at = Shift::default();
    let mut lanes = vec![at];
    for (i, w) in bundle.members.windows(2).enumerate() {
        let gap = bundle.gaps.get(i).or(bundle.gaps.last()).map_or(0, |g| g.0);
        let pitch = gap + (w[0].width.0 + w[1].width.0 + 1) / 2;
        at.straight -= pitch;
        at.diagonal -= diagonal(pitch);
        lanes.push(at);
    }
    let first = bundle.members.first().map_or(0, |m| m.width.0);
    let last = bundle.members.last().map_or(0, |m| m.width.0);
    let total = (first + last + 1) / 2 - at.straight;
    // From the first member's centre line to the middle of the group.
    let middle = Shift {
        straight: total / 2 - first / 2,
        diagonal: diagonal((total / 2 - first / 2).max(0)),
    };
    for lane in &mut lanes {
        lane.straight += middle.straight;
        lane.diagonal += middle.diagonal;
    }
    (lanes, total + 4)
}

/// Whether the members' starts lie in the order of the lanes, seen in direction `dir`.
fn in_order(bundle: &Bundle, dir: u8, points: impl Fn(usize) -> Point2) -> bool {
    let (ux, uy) = unit(dir);
    let (a, b) = (points(0), points(bundle.members.len() - 1));
    // The lanes go from left to right.
    let left = i128::from(b.x.0 - a.x.0) * i128::from(-uy) + i128::from(b.y.0 - a.y.0) * i128::from(ux);
    left <= 0
}

fn length_nm(points: &[Point2]) -> Nm {
    Nm(path_length(points) >> COST_SHIFT)
}

/// The bundle from its members' starts to the pointer (or to their ends).
pub fn lay(
    view: &View<'_>,
    bundle: &Bundle,
    against: Against,
    pointer: Point2,
    options: &Options,
    nodes: usize,
) -> Option<Laid> {
    let count = bundle.members.len();
    let who: Vec<(Net, u64)> = bundle.members.iter().map(|m| (m.net, m.key)).collect();
    let (lanes, total) = lanes(bundle);
    // The copper the members start and end on: the group passes over it as a whole, over other copper of
    // their nets it does not, since that is in the way of the other members.
    let mut joined: Vec<Owner> = Vec::new();
    for p in bundle.members.iter().flat_map(|m| [Some(m.from), m.to]).flatten() {
        view.near(bundle.layer, (p, p), Against::Everything, |prim| {
            if who.iter().any(|w| w.0.is_some() && w.0 == prim.copper.net)
                && prim.within(view.world, p, p, prim.width / 2 + 1)
                && !joined.contains(&prim.owner)
            {
                joined.push(prim.owner);
            }
        });
    }
    let group = Mover {
        kind: Kind::Track,
        layer: bundle.layer,
        width: total,
        who: &who,
        owner: None,
        touches: Some(&joined),
    };
    let ends: Option<Vec<Point2>> = bundle.members.iter().map(|m| m.to).collect();
    let start = center(bundle.members.iter().map(|m| m.from));
    let goal = match &ends {
        Some(ends) => center(ends.iter().copied()),
        None => *clear_spots(view, &[group], against, pointer, 1, 50_000_000).first()?,
    };
    let limits = Limits {
        nodes: nodes / 2,
        cost: Cost::MAX / 4,
        heading: None,
        // The members inside a sharper turn have no room.
        turn: 2,
    };
    let starts: Vec<Point2> = bundle.members.iter().map(|m| m.from).collect();
    let spread = steps_apart(&starts);
    let spread_end = ends.as_ref().map_or(0, |e| steps_apart(e));
    let mut best: Option<(Cost, Laid)> = None;
    // Freely, and straight away from the row of starts to either side.
    let [one, other] = across(starts[0], starts[count - 1]);
    // Something may stand between the starts, for pads of one part often another of its pads: the members
    // then gather beside it.
    let mut gathers = vec![start];
    if !view.clear(&group, start, start, against) {
        gathers.extend(clear_spots(
            view,
            &[group],
            against,
            start,
            3,
            2 * (spread + total),
        ));
    }
    let launches = [None, Some(one), Some(other)];
    for (start, launch) in gathers.iter().flat_map(|g| launches.map(|l| (*g, l))) {
        if best.is_some() && launch.is_none() {
            break;
        }
        let mut way = match launch {
            None => walk(view, &group, against, start, goal, options.posture, limits),
            Some(dir) => {
                let (ux, uy) = unit(dir);
                let far = spread.max(total) / 2 + total;
                let out = super::exact::pt(start.x.0 + ux * far, start.y.0 + uy * far);
                if !view.clear(&group, start, out, against) {
                    continue;
                }
                let limits = Limits {
                    heading: Some(dir),
                    ..limits
                };
                let mut way = walk(view, &group, against, out, goal, options.posture, limits);
                way.points.insert(0, start);
                tidy(&mut way.points);
                way
            }
        };
        if way.points.len() < 2 || (ends.is_some() && !way.reached) {
            continue;
        }
        // Without short jogs, which leave the inner members no run of their own.
        let mut middle = Path::straight(std::mem::take(&mut way.points));
        gloss(view, &group, against, &mut middle, Extent::Full);
        way.points = middle.points().to_vec();
        let Some(dir) = direction(way.points[0], way.points[1]) else {
            continue;
        };
        let mut lanes = lanes.clone();
        if !in_order(bundle, dir, |i| starts[i]) {
            // The members leave the other way: the same order seen from behind.
            for lane in &mut lanes {
                lane.straight = -lane.straight;
                lane.diagonal = -lane.diagonal;
            }
        }
        // A way that ends on the ground of the outer members is taken back a little.
        let backs: &[i64] = if ends.is_some() { &[0] } else { &[0, 1, 3] };
        for back in backs {
            let mut found = false;
            for k in 0..6 {
                // The bundle closes the farther from the pads the wider they lie apart.
                let from = (spread.max(total) * k) / 2;
                let until = if ends.is_some() {
                    (spread_end.max(total) * k) / 2
                } else {
                    total * back
                };
                let Some(middle) = trimmed(&way.points, from, until) else {
                    break;
                };
                let lines = members(
                    view,
                    bundle,
                    against,
                    &middle,
                    &lanes,
                    ends.as_deref(),
                    options,
                    nodes,
                );
                let Some((lines, uncoupled)) = lines else {
                    continue;
                };
                if bundle
                    .max_uncoupled
                    .is_some_and(|max| uncoupled.iter().any(|u| *u > max))
                {
                    continue;
                }
                found = true;
                let reached = way.reached && *back == 0 && (ends.is_some() || goal == pointer);
                // What ends elsewhere than at the goal pays for the rest of the way.
                let rest = way.points.last().map_or(0, |p| super::exact::octile(*p, goal)) * 4;
                let courses: Cost = lines
                    .iter()
                    .map(|l| course_cost(bundle.members[0].width, l))
                    .sum();
                let cost = courses + rest;
                if best.as_ref().is_none_or(|b| cost < b.0) {
                    best = Some((
                        cost,
                        Laid {
                            lines,
                            uncoupled,
                            reached,
                        },
                    ));
                }
            }
            if found {
                break;
            }
        }
    }
    best.map(|b| b.1)
}

fn course_cost(width: Nm, line: &[Point2]) -> Cost {
    let bends: Cost = line
        .windows(3)
        .filter_map(|w| Some((direction(w[0], w[1])?, direction(w[1], w[2])?)))
        .map(|(a, b)| bend(width.0, Some(a), b))
        .sum();
    path_length(line) + bends
}

fn steps_apart(points: &[Point2]) -> i64 {
    points
        .windows(2)
        .map(|w| super::exact::steps(w[0], w[1]))
        .sum::<i64>()
        .max(1)
}

/// The two directions across the line from `a` to `b`.
fn across(a: Point2, b: Point2) -> [u8; 2] {
    let (dx, dy) = (b.x.0 - a.x.0, b.y.0 - a.y.0);
    if dx.abs() >= 2 * dy.abs() {
        [2, 6]
    } else if dy.abs() >= 2 * dx.abs() {
        [0, 4]
    } else if dx.signum() == dy.signum() {
        [3, 7]
    } else {
        [1, 5]
    }
}

/// Each member beside `middle`, led from its start and to its end.
#[allow(clippy::too_many_arguments)]
fn members(
    view: &View<'_>,
    bundle: &Bundle,
    against: Against,
    middle: &[Point2],
    lanes: &[Shift],
    ends: Option<&[Point2]>,
    options: &Options,
    nodes: usize,
) -> Option<(Vec<Vec<Point2>>, Vec<Nm>)> {
    let courses: Vec<Vec<Point2>> = lanes
        .iter()
        .map(|lane| beside(middle, *lane, false))
        .collect::<Option<_>>()?;
    // The members keep clear of each other's places from the start.
    let mut all = view.clone();
    let who: Vec<[(Net, u64); 1]> = bundle.members.iter().map(|m| [(m.net, m.key)]).collect();
    let mover = |i: usize| Mover {
        kind: Kind::Track,
        layer: bundle.layer,
        width: bundle.members[i].width.0,
        who: &who[i],
        owner: Some(super::world::Owner::Head(i as u32)),
        touches: None,
    };
    for (i, course) in courses.iter().enumerate() {
        all.put_head(i as u32, &Path::straight(course.clone()), &mover(i));
    }
    let limits = Limits {
        nodes: nodes / 4,
        cost: Cost::MAX / 4,
        heading: None,
        turn: 3,
    };
    let mut lines = Vec::new();
    let mut uncoupled = Vec::new();
    for (i, course) in courses.iter().enumerate() {
        let m = mover(i);
        if !all.path_clear(&m, course, against) {
            return None;
        }
        let member = &bundle.members[i];
        let lead = walk(&all, &m, against, member.from, course[0], options.posture, limits);
        if !lead.reached {
            return None;
        }
        let mut free = length_nm(&lead.points).0;
        let mut line = lead.points;
        line.extend(course.iter().skip(1));
        if let Some(ends) = ends {
            let out = walk(
                &all,
                &m,
                against,
                *course.last()?,
                ends[i],
                options.posture,
                limits,
            );
            if !out.reached {
                return None;
            }
            free += length_nm(&out.points).0;
            line.extend(out.points.iter().skip(1));
        }
        tidy(&mut line);
        let folds = line.windows(3).any(|w| {
            matches!((direction(w[0], w[1]), direction(w[1], w[2])), (Some(a), Some(b)) if turn(a, b) > 2)
        });
        if folds {
            return None;
        }
        all.put_head(i as u32, &Path::straight(line.clone()), &m);
        lines.push(line);
        uncoupled.push(Nm(free));
    }
    Some((lines, uncoupled))
}
