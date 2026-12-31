//! Push and shove. What is drawn or pushed is *settled*: it stays, and what it comes too close to is
//! re-routed around everything settled and everything fixed, then settles itself and pushes on. Lines are
//! pushed in the order the pusher meets them, so a bus keeps its order; a line that finds no way because
//! one pushed earlier took its place makes that one move again. What cannot move at all stays, and the lines
//! pushed onto it go around it; at the end, lines whose old place is free after all go back. A via moves as
//! a whole with the lines on it. Every step only accepts copper that is legal against all that is settled,
//! so a push that ends has no conflict left; one that does not end within its limits names what could not
//! be moved.

use std::collections::{BTreeMap, VecDeque};

use zap_base::num::{Nm, Point2};

use super::exact::{COST_SHIFT, Cost, along, crosses, meet, octile, path_length, steps};
use super::gloss::{Extent, gloss};
use super::path::Path;
use super::view::{Against, Mover, View, end_at};
use super::walk::{Limits, Sides, clear_spots, walk_beside};
use super::world::{Form, Owner, Prim};
use super::{Kind, Net, Options, Posture};
use crate::route::geom::dist_sq_point_segment;

/// How often one line may be pushed anew within one drag.
const MAX_AGAIN: u32 = 3;
const NODES: usize = 320;
/// How many places for a pushed via are tried.
const SPOTS: usize = 6;
/// [`Detour::from`] the ends of the line.
const ENDS: usize = 3;
/// How much longer a line may get, beyond what it takes to go around the end of what pushes it. Searches
/// that find nothing cost the more the longer the ways they look at.
const SLACK: i64 = 4_000_000;

/// What could not be moved out of the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stuck(pub Owner);

pub struct Shove<'s, 'a> {
    pub view: &'s mut View<'a>,
    options: Options,
    queue: VecDeque<Owner>,
    depth: BTreeMap<Owner, u32>,
    again: BTreeMap<u32, u32>,
    pushed: usize,
    /// Something was pushed anew: some of what moved may have no reason to any more.
    replanned: bool,
}

/// Where on a pusher a victim is met: crossings first, in order along the pusher, then by distance.
type Meeting = (u8, i128, i128);

/// A line pushed out of the way, and the settled lines that have to give way to it.
struct Rerouted {
    path: Path,
    displaced: Vec<u32>,
}

impl<'s, 'a> Shove<'s, 'a> {
    pub fn new(view: &'s mut View<'a>, options: Options) -> Shove<'s, 'a> {
        let queue: VecDeque<Owner> = view.settled().collect();
        Shove {
            depth: queue.iter().map(|o| (*o, 0)).collect(),
            view,
            options,
            queue,
            again: BTreeMap::new(),
            pushed: 0,
            replanned: false,
        }
    }

    /// Pushes until nothing that is settled is too close to anything.
    pub fn run(mut self) -> Result<(), Stuck> {
        while let Some(&pusher) = self.queue.front() {
            if !self.view.is_settled(pusher) {
                self.queue.pop_front();
                continue;
            }
            let Some(victim) = self.next_victim(pusher) else {
                self.queue.pop_front();
                continue;
            };
            let depth = self.depth.get(&pusher).copied().unwrap_or(0) + 1;
            self.pushed += 1;
            if depth > self.options.max_depth
                || self.pushed > self.options.max_pushed
                || self.view.exhausted()
            {
                return Err(Stuck(victim));
            }
            let pushed = match victim {
                Owner::Line(line) => self.push_line(line, depth),
                Owner::Via(via) => self.push_via(via, depth),
                other => Err(Stuck(other)),
            };
            if let Err(Stuck(owner)) = pushed {
                self.give_way(owner)?;
            }
        }
        if self.replanned {
            self.release();
        }
        Ok(())
    }

    fn on_moved_via(&self, line: u32) -> bool {
        let ends = self.view.world.runs[line as usize].ends;
        ends.into_iter()
            .flatten()
            .any(|v| self.view.spots.contains_key(&v))
    }

    /// What is settled too close to something that stays where the world has it.
    fn crowding(&self, owner: Owner) -> Vec<Owner> {
        let mut out = Vec::new();
        let mut note = |p: &Prim, _: i64| {
            if self.view.is_settled(p.owner) && !out.contains(&p.owner) {
                out.push(p.owner);
            }
        };
        match owner {
            Owner::Line(line) => {
                let run = &self.view.world.runs[line as usize];
                let who = [(run.net, run.key)];
                let mover = self.line_mover(line, &who);
                for w in self.view.path(line).points().windows(2) {
                    self.view
                        .violations(&mover, w[0], w[1], Against::Settled, &mut note);
                }
            }
            Owner::Via(via) => {
                let (at, who) = (self.view.spot(via), self.via_who(via));
                for mover in self.via_movers(via, &who) {
                    self.view.violations(&mover, at, at, Against::Settled, &mut note);
                }
            }
            _ => {}
        }
        out.sort_unstable();
        out
    }

    /// `owner` cannot be moved: it stays, and lines pushed onto it go around it instead. What then has no way
    /// stays as well, and so on back along the push. Fails when that reaches what is drawn or dragged, which
    /// has to be placed anew.
    fn give_way(&mut self, owner: Owner) -> Result<(), Stuck> {
        self.replanned = true;
        let mut stays = vec![owner];
        while let Some(owner) = stays.pop() {
            match owner {
                Owner::Line(line) if !self.on_moved_via(line) => self.view.restore_line(line),
                Owner::Via(via) if !self.view.spots.contains_key(&via) => {}
                _ => return Err(Stuck(owner)),
            }
            self.view.harden(owner);
            for near in self.crowding(owner) {
                let depth = self.depth.get(&near).copied().unwrap_or(0);
                let Owner::Line(line) = near else {
                    return Err(Stuck(owner));
                };
                if depth == 0 || self.on_moved_via(line) || self.view.exhausted() {
                    return Err(Stuck(owner));
                }
                self.view.restore_line(line);
                self.queue = self.view.settled().collect();
                let again = self.again.entry(line).or_default();
                *again += 1;
                let path = self.view.path(line).clone();
                let done = if *again > MAX_AGAIN {
                    None
                } else {
                    self.reroute(line, &path)
                };
                match done {
                    Some(done) => self.accept(line, done, depth).ok_or(Stuck(near))?,
                    None => stays.push(near),
                }
            }
        }
        Ok(())
    }

    /// Puts pushed lines back whose old place is free after all.
    fn release(&mut self) {
        loop {
            let back = self.view.settled().find(|o| {
                let Owner::Line(line) = *o else { return false };
                let run = &self.view.world.runs[line as usize];
                let who = [(run.net, run.key)];
                self.depth.get(o).is_some_and(|d| *d > 0)
                    && !self.on_moved_via(line)
                    && self.view.path_clear(
                        &self.line_mover(line, &who),
                        run.path.points(),
                        Against::Everything,
                    )
            });
            let Some(Owner::Line(line)) = back else { return };
            self.view.restore_line(line);
        }
    }

    /// The copper `pusher` meets first among what is too close to it and not settled.
    fn next_victim(&self, pusher: Owner) -> Option<Owner> {
        let mut best: Option<(Meeting, Owner)> = None;
        let mut spot_hit: Option<Owner> = None;
        for (index, (layer, prim)) in self.view.prims_of(pusher).iter().enumerate() {
            let Form::Segment(a, b) = prim.form else { continue };
            let who = [(prim.copper.net, prim.copper.key)];
            let mover = Mover {
                kind: prim.copper.kind,
                layer: *layer,
                width: prim.width,
                who: &who,
                owner: Some(pusher),
                touches: None,
            };
            self.view
                .violations(&mover, a, b, Against::Everything, |other, _| {
                    if self.view.is_settled(other.owner) || self.view.is_hard(other.owner) {
                        return;
                    }
                    let found = (self.meeting(index, a, b, other), other.owner);
                    if best.is_none_or(|b| found < b) {
                        best = Some(found);
                    }
                });
        }
        let (_, victim) = best?;
        // A line whose via is hit moves with the via.
        if let Owner::Line(line) = victim {
            for via in self.view.world.runs[line as usize].ends.into_iter().flatten() {
                let owner = Owner::Via(via);
                if !self.view.is_settled(owner) && !self.view.is_hard(owner) && self.via_hit(via) {
                    spot_hit = Some(owner);
                    break;
                }
            }
        }
        Some(spot_hit.unwrap_or(victim))
    }

    fn meeting(&self, index: usize, a: Point2, b: Point2, other: &Prim) -> Meeting {
        let index = index as i128;
        if let Form::Segment(c, d) = other.form
            && crosses(a, b, c, d)
        {
            let at = meet(a, b, c, d).unwrap_or(a);
            return (0, index, i128::from(steps(a, at)));
        }
        let near = other
            .dist_sq(self.view.world, a)
            .min(other.dist_sq(self.view.world, b));
        let near = match other.form {
            Form::Segment(c, d) => near
                .min(crate::route::geom::dist_sq_point_segment(c, a, b))
                .min(crate::route::geom::dist_sq_point_segment(d, a, b)),
            _ => near,
        };
        (1, near, index)
    }

    /// Whether via `via` is too close to anything that stays.
    fn via_hit(&self, via: u32) -> bool {
        let at = self.view.spot(via);
        let who = self.via_who(via);
        self.via_movers(via, &who)
            .iter()
            .any(|m| !self.view.clear(m, at, at, Against::Settled))
    }

    fn via_who(&self, via: u32) -> [(Net, u64); 1] {
        let v = &self.view.world.vias[via as usize];
        [(v.net, v.key)]
    }

    fn via_movers<'w>(&self, via: u32, who: &'w [(Net, u64)]) -> Vec<Mover<'w>> {
        let v = &self.view.world.vias[via as usize];
        via_movers(
            v.from,
            v.to,
            v.diameter,
            v.drill,
            who,
            Some(Owner::Via(via)),
            self.view.world.layers,
        )
    }

    fn settle(&mut self, owner: Owner, depth: u32) {
        self.depth.insert(owner, depth);
        self.queue.push_back(owner);
    }

    fn push_line(&mut self, line: u32, depth: u32) -> Result<(), Stuck> {
        let stuck = Stuck(Owner::Line(line));
        let current = self.view.path(line).clone();
        let done = self.reroute(line, &current).ok_or(stuck)?;
        self.accept(line, done, depth).ok_or(stuck)
    }

    /// Settles a re-routed line; what it displaces starts over from where the world has it.
    fn accept(&mut self, line: u32, done: Rerouted, depth: u32) -> Option<()> {
        if !done.displaced.is_empty() {
            self.replanned = true;
            // What starts over may be in the way of copper that had pushed it before.
            self.queue = self.view.settled().collect();
        }
        for other in done.displaced {
            let again = self.again.entry(other).or_default();
            *again += 1;
            if *again > MAX_AGAIN {
                return None;
            }
            if self.on_moved_via(other) {
                self.view.unsettle(Owner::Line(other));
            } else {
                self.view.restore_line(other);
            }
        }
        self.view.put_line(line, done.path, true);
        self.settle(Owner::Line(line), depth);
        Some(())
    }

    /// `path` of line `line`, led around everything that stays.
    fn reroute(&self, line: u32, path: &Path) -> Option<Rerouted> {
        let run = &self.view.world.runs[line as usize];
        let who = [(run.net, run.key)];
        let mover = self.line_mover(line, &who);
        let most = self.options.max_detour;
        let posts = self.posts(self.view, line);
        let tight = Detour::new(self.view, &mover, path, most, &posts);
        let alone = |path| {
            Some(Rerouted {
                path,
                displaced: Vec::new(),
            })
        };
        if let Some(path) = tight.close() {
            return alone(path);
        }
        // Another line may stand where this one has to go: go where there is room without the pushed
        // lines, and let those be pushed again.
        let mut loose = self.view.clone();
        let pushed: Vec<u32> = self
            .view
            .settled()
            .filter_map(|o| match o {
                Owner::Line(l) if l != line && !self.view.is_hard(o) && self.depth.get(&o) != Some(&0) => {
                    Some(l)
                }
                _ => None,
            })
            .collect();
        for l in &pushed {
            loose.unsettle(Owner::Line(*l));
        }
        let posts = self.posts(&loose, line);
        let free = Detour::new(&loose, &mover, path, most, &posts);
        // Without a way among fewer lines there is none among all.
        if !pushed.is_empty() && free.hopeless() {
            return None;
        }
        if let Some(path) = tight.wide() {
            return alone(path);
        }
        if pushed.is_empty() {
            return None;
        }
        let path = free.close().or_else(|| free.wide())?;
        let mut displaced = Vec::new();
        for w in path.points().windows(2) {
            self.view
                .violations(&mover, w[0], w[1], Against::Settled, |p, _| {
                    if let Owner::Line(l) = p.owner
                        && pushed.contains(&l)
                        && !displaced.contains(&l)
                    {
                        displaced.push(l);
                    }
                });
        }
        Some(Rerouted { path, displaced })
    }

    fn line_mover<'w>(&self, line: u32, who: &'w [(Net, u64)]) -> Mover<'w> {
        let run = &self.view.world.runs[line as usize];
        Mover {
            kind: Kind::Track,
            layer: run.layer,
            width: run.width,
            who,
            owner: Some(Owner::Line(line)),
            touches: None,
        }
    }

    /// Where the settled lines end, but for the free end of a line being drawn.
    fn posts(&self, view: &View<'_>, line: u32) -> Vec<Point2> {
        let mut out = Vec::new();
        for owner in view.settled() {
            match owner {
                Owner::Head(_) => {
                    if let Some((_, first)) = view.prims_of(owner).first()
                        && let Form::Segment(a, _) = first.form
                    {
                        out.push(a);
                    }
                }
                Owner::Line(l) if l != line => {
                    out.extend(view.path(l).first());
                    out.extend(view.path(l).last());
                }
                _ => {}
            }
        }
        out
    }

    /// Moves a via to the nearest place that is clear of everything that stays, with its lines.
    fn push_via(&mut self, via: u32, depth: u32) -> Result<(), Stuck> {
        let from = self.view.spot(via);
        let who = self.via_who(via);
        let movers = self.via_movers(via, &who);
        let reach = self.options.max_detour.0;
        for at in clear_spots(self.view, &movers, Against::Settled, from, SPOTS, reach) {
            if self.move_via(via, at, depth) {
                return Ok(());
            }
        }
        Err(Stuck(Owner::Via(via)))
    }

    /// Puts a via at `at` and re-routes the lines on it; nothing changes when one of them finds no way.
    pub fn move_via(&mut self, via: u32, at: Point2, depth: u32) -> bool {
        let from = self.view.spot(via);
        if self.view.leaves_board(from, at) {
            return false;
        }
        let kept = (
            self.view.clone(),
            self.again.clone(),
            self.queue.clone(),
            self.depth.clone(),
        );
        self.view.put_via(via, at);
        self.settle(Owner::Via(via), depth);
        let lines = self.view.world.attached[via as usize].clone();
        for line in lines {
            let current = self.view.path(line).clone();
            let pulled = self.pull(line, &current, from, at).and_then(|path| {
                // A loop back to the via comes along with both ends.
                if end_at(path.points(), from).is_some() {
                    self.pull(line, &path, from, at)
                } else {
                    Some(path)
                }
            });
            let moved = !self.view.is_hard(Owner::Line(line))
                && pulled.is_some_and(|path| {
                    let whole = self.reroute(line, &path);
                    whole.is_some_and(|done| self.accept(line, done, depth).is_some())
                });
            if !moved {
                (*self.view, self.again, self.queue, self.depth) = kept;
                return false;
            }
        }
        true
    }

    /// Line `line` with its end moved from `from` to `at`: as much of its course as possible is kept.
    fn pull(&self, line: u32, path: &Path, from: Point2, at: Point2) -> Option<Path> {
        let mut path = path.clone();
        let last = end_at(path.points(), from)?;
        if !last {
            path.reverse();
        }
        let run = &self.view.world.runs[line as usize];
        let who = [(run.net, run.key)];
        let mover = self.line_mover(line, &who);
        let end = path.points().len() - 1;
        let slack = Cost::from(self.options.max_detour.0.min(SLACK)) << COST_SHIFT;
        let mut found = None;
        let mut hopeless = false;
        // Right after the nearest corner the whole line: without a way from its far end there is none.
        let mut order: Vec<usize> = (0..end).rev().take(4).collect();
        order.insert(order.len().min(1), 0);
        for keep in order {
            if hopeless {
                break;
            }
            // An arc is given up as a whole.
            let keep = path.arc_range(keep).map_or(keep, |(first, _)| first);
            let start = path.points()[keep];
            let limits = Limits {
                nodes: NODES,
                cost: octile(start, at) + slack,
                heading: None,
                turn: 3,
            };
            let mut course = path.points()[keep..].to_vec();
            course.push(at);
            let sides = Sides::of(self.posts(self.view, line), &course);
            let way = walk_beside(
                self.view,
                &mover,
                Against::Settled,
                start,
                at,
                Posture::Diagonal,
                limits,
                &sides,
            );
            if way.reached {
                // From the far end only when nothing keeps more of the course.
                if keep > 0 || found.is_none() {
                    found = Some((keep, way.points));
                }
                if keep > 0 || end == 1 {
                    break;
                }
            } else {
                hopeless = keep == 0 && way.closed;
            }
        }
        let (keep, mut points) = found?;
        if points.len() == 1 {
            points.push(points[0]);
        }
        path.splice(keep, end, &points);
        gloss(self.view, &mover, Against::Settled, &mut path, Extent::Full);
        if !last {
            path.reverse();
        }
        Some(path)
    }
}

/// The copper of a via on each of its layers, and its hole.
pub fn via_movers<'w>(
    from: usize,
    to: usize,
    diameter: Nm,
    drill: Nm,
    who: &'w [(Net, u64)],
    owner: Option<Owner>,
    holes: usize,
) -> Vec<Mover<'w>> {
    let on = |layer: usize, width: Nm| Mover {
        kind: Kind::Via,
        layer,
        width: width.0,
        who,
        owner,
        touches: None,
    };
    (from.min(to)..=from.max(to))
        .map(|l| on(l, diameter))
        .chain([on(holes, drill)])
        .collect()
}

/// A position on a path: segment and step on it.
type Place = (usize, i64);

/// How one try to lead a line around ended.
enum Try {
    Found(Path),
    /// There is no way at all from this far out.
    Closed,
    /// Not found, or not looked for to the end.
    No,
}

/// A line that comes too close to what stays, and the stretch of it that does.
pub struct Detour<'d, 'a> {
    view: &'d View<'a>,
    mover: &'d Mover<'d>,
    path: &'d Path,
    /// How much longer the line may get.
    slack: Cost,
    posts: &'d [Point2],
    /// `None` when nothing is hit.
    hit: Option<(Place, Place)>,
}

impl<'d, 'a> Detour<'d, 'a> {
    pub fn new(
        view: &'d View<'a>,
        mover: &'d Mover<'d>,
        path: &'d Path,
        max_detour: Nm,
        posts: &'d [Point2],
    ) -> Detour<'d, 'a> {
        let points = path.points();
        let mut hits: Option<(Place, Place)> = None;
        // How far past the line what hits it reaches; around that and back is twice the way.
        let mut depth = 0;
        let beyond = |p: Point2| {
            let near = points
                .windows(2)
                .map(|w| dist_sq_point_segment(p, w[0], w[1]))
                .min();
            2 * i64::try_from(near.unwrap_or(0).isqrt()).unwrap_or(i64::MAX / 4)
        };
        for (i, w) in points.windows(2).enumerate() {
            let total = steps(w[0], w[1]);
            let mut stretch: Option<(i64, i64)> = None;
            view.violations(mover, w[0], w[1], Against::Settled, |prim, need| {
                if let Form::Segment(c, d) = prim.form {
                    depth = [c, d]
                        .into_iter()
                        .map(beyond)
                        .filter(|b| *b <= max_detour.0)
                        .fold(depth, i64::max);
                }
                for oct in prim.octagons(view.world, need) {
                    let (enter, _) = oct.entry(w[0], w[1]);
                    let (leave, _) = oct.entry(w[1], w[0]);
                    let (enter, leave) = (enter, (total - leave).max(enter));
                    stretch = Some(stretch.map_or((enter, leave), |(a, b)| (a.min(enter), b.max(leave))));
                }
            });
            if let Some((enter, leave)) = stretch {
                hits = Some((hits.map_or((i, enter), |h| h.0), (i, leave)));
            }
        }
        // An arc is left at its ends only.
        let hit = hits.map(|(first, last)| {
            let first = path.arc_range(first.0).map_or(first, |(start, _)| (start, 0));
            let last = path
                .arc_range(last.0)
                .map_or(last, |(_, end)| (end - 1, steps(points[end - 1], points[end])));
            (first, last)
        });
        Detour {
            view,
            mover,
            path,
            slack: Cost::from((depth + SLACK).min(max_detour.0)) << COST_SHIFT,
            posts,
            hit,
        }
    }

    /// Leaves the line right at the octagons (0), or from its corners farther and farther out (up to 3, its
    /// ends).
    fn from(&self, wider: usize) -> Try {
        let Some((first, last)) = self.hit else {
            return Try::Found(self.path.clone());
        };
        let (view, mover, points) = (self.view, self.mover, self.path.points());
        let end = points.len() - 1;
        let (a, b) = match wider {
            0 => (first, last),
            1 => ((first.0, 0), (last.0 + 1, 0)),
            2 => ((first.0.saturating_sub(1), 0), ((last.0 + 2).min(end), 0)),
            _ => ((0, 0), (end, 0)),
        };
        let place = |p: Place| {
            if p.0 >= end {
                points[end]
            } else {
                along(points[p.0], points[p.0 + 1], p.1)
            }
        };
        let (from, to) = (place(a), place(b));
        if !view.clear(mover, from, from, Against::Settled) || !view.clear(mover, to, to, Against::Settled) {
            return if wider == ENDS { Try::Closed } else { Try::No };
        }
        let until = if b.1 == 0 { b.0 } else { b.0 + 1 };
        let mut old = vec![from];
        old.extend(&points[a.0 + 1..until.max(a.0 + 1)]);
        old.push(to);
        let limits = Limits {
            nodes: NODES,
            cost: path_length(&old).saturating_add(self.slack),
            heading: None,
            turn: 3,
        };
        let sides = Sides::of(self.posts.to_vec(), &old);
        let way = walk_beside(
            view,
            mover,
            Against::Settled,
            from,
            to,
            Posture::Diagonal,
            limits,
            &sides,
        );
        if !way.reached {
            return if way.closed { Try::Closed } else { Try::No };
        }
        let mut new = vec![points[a.0]];
        new.extend(way.points);
        new.push(points[until]);
        let mut led = self.path.clone();
        led.splice(a.0, until, &new);
        gloss(view, mover, Against::Settled, &mut led, Extent::KeepCourse);
        if view.path_clear(mover, led.points(), Against::Settled) {
            Try::Found(led)
        } else {
            Try::No
        }
    }

    /// The line led around with as much of its course as possible, or right at the hit only.
    pub fn close(&self) -> Option<Path> {
        match self.from(0) {
            Try::Found(path) => Some(path),
            _ => None,
        }
    }

    /// Whether there is no way even from end to end.
    pub fn hopeless(&self) -> bool {
        matches!(self.from(ENDS), Try::Closed)
    }

    /// After [`Detour::close`]: from farther out. The ends come first, since most lines without a way have
    /// none from there either.
    pub fn wide(&self) -> Option<Path> {
        let ends = match self.from(ENDS) {
            Try::Closed => return None,
            Try::Found(path) => Some(path),
            Try::No => None,
        };
        for wider in 1..ENDS {
            if let Try::Found(path) = self.from(wider) {
                return Some(path);
            }
        }
        ends
    }
}
