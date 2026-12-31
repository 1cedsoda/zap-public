//! The drags themselves: from an [`Action`] and the pointer to an [`Outcome`], and the commit.

use zap_base::num::{Nm, Point2};

use super::bundle::lay;
use super::contour::hug;
use super::exact::{Cost, direction, meet, pt};
use super::gloss::{Extent, gloss};
use super::path::Path;
use super::shove::{Shove, Stuck, via_movers};
use super::view::{Against, Mover, View};
use super::walk::{Limits, clear_spots, legs, walk};
use super::world::{Owner, World};
use super::{
    Action, Bundle, Head, Kind, Line, LineId, Mode, Net, Options, Outcome, Rules, Status, Vertex, Via, ViaId,
};

/// Points a search for the line being drawn may expand; bounds the time of a drag on ground without a way.
const NODES: usize = 1_200;
/// How often a push is tried anew with what could not be moved taken as fixed.
const TRIES: usize = 24;
/// How far a pointer on forbidden ground may be from the place the line ends instead.
const REACH: i64 = 50_000_000;

const FREE: Limits = Limits {
    nodes: NODES,
    cost: Cost::MAX / 4,
    heading: None,
    turn: 3,
};

fn corners(points: &[Point2]) -> Vec<Vertex> {
    points.iter().copied().map(Vertex::from).collect()
}

fn head_line(key: u64, net: Net, layer: usize, width: Nm, points: &[Point2]) -> Line {
    Line {
        key,
        net,
        layer,
        width,
        path: corners(points),
        fixed: false,
    }
}

impl World {
    /// What `action` does with the pointer at `pointer`, computed from this world alone.
    pub fn drag(&self, rules: &dyn Rules, action: &Action, pointer: Point2, options: &Options) -> Outcome {
        match action {
            Action::Route(head) => self.route(rules, head, pointer, options),
            Action::Bundle(bundle) => self.bundle(rules, bundle, pointer, options),
            Action::Corner { line, vertex } => self.bend_line(rules, *line, *vertex, false, pointer, options),
            Action::Segment { line, vertex } => self.bend_line(rules, *line, *vertex, true, pointer, options),
            Action::Via(via) => self.drag_via(rules, *via, pointer, options),
        }
    }

    /// Names everything that differs from the world.
    fn collect(&self, view: &View<'_>, outcome: &mut Outcome) {
        for (&line, path) in &view.paths {
            let run = &self.runs[line as usize];
            if *path != run.path {
                let id = LineId {
                    key: run.key,
                    part: run.part,
                };
                outcome.lines.push((id, path.vertices()));
            }
        }
        for (&via, &at) in &view.spots {
            if at != self.vias[via as usize].at {
                outcome.moved_vias.push((ViaId(self.vias[via as usize].key), at));
            }
        }
    }

    /// Runs `place` against what stays, pushes the rest, and takes what cannot be pushed as fixed until it
    /// works. `None` when it does not.
    fn shove<'a, T>(
        &'a self,
        base: &View<'a>,
        options: &Options,
        place: impl Fn(&mut View<'a>) -> Option<T>,
    ) -> Option<(View<'a>, T)> {
        let mut base = base.clone();
        base.allow(options.effort);
        for _ in 0..TRIES {
            if base.exhausted() {
                break;
            }
            let mut view = base.clone();
            let placed = place(&mut view)?;
            match Shove::new(&mut view, *options).run() {
                Ok(()) => return Some((view, placed)),
                Err(Stuck(owner)) => {
                    if base.is_hard(owner) {
                        return None;
                    }
                    base.harden_like(&view);
                    base.harden(owner);
                }
            }
        }
        None
    }

    fn route(&self, rules: &dyn Rules, head: &Head, pointer: Point2, options: &Options) -> Outcome {
        let who = [(head.net, head.key)];
        let mover = Mover {
            kind: Kind::Track,
            layer: head.layer,
            width: head.width.0,
            who: &who,
            owner: Some(Owner::Head(0)),
            touches: None,
        };
        let mut view = View::new(self, rules);
        // The line starts on these vias: they stay.
        for (i, via) in self.vias.iter().enumerate() {
            if via.at == head.from && via.net == head.net {
                view.harden(Owner::Via(i as u32));
            }
        }
        let mut movers = vec![mover];
        if let Some(v) = head.via {
            let owner = Some(Owner::HeadVia);
            movers.extend(via_movers(
                v.from,
                v.to,
                v.diameter,
                v.drill,
                &who,
                owner,
                self.layers,
            ));
        }
        let new_via = |at: Point2| {
            head.via.map(|v| Via {
                key: v.key,
                net: head.net,
                at,
                diameter: v.diameter,
                drill: v.drill,
                from: v.from,
                to: v.to,
                fixed: false,
            })
        };
        let finish = |points: &[Point2], reached: bool, view: &View<'_>| {
            let mut out = Outcome::new(if reached { Status::Reached } else { Status::Short });
            if points.len() < 2 {
                out.status = Status::Blocked;
                return out;
            }
            out.heads
                .push(head_line(head.key, head.net, head.layer, head.width, points));
            // A via belongs only where the line really arrives.
            let arrived = movers.iter().all(|m| {
                let end = points[points.len() - 1];
                view.clear(m, end, end, Against::Everything)
            });
            if arrived || options.mode == Mode::Highlight {
                out.via = points.last().and_then(|p| new_via(*p));
            }
            self.collect(view, &mut out);
            out
        };
        // To the pointer, or to the nearest place the end may take.
        let search = |view: &View<'_>, against: Against| -> Option<(Vec<Point2>, bool)> {
            let goal = *clear_spots(view, &movers, against, pointer, 1, REACH).first()?;
            let way = walk(view, &mover, against, head.from, goal, options.posture, FREE);
            Some((way.points, way.reached && goal == pointer))
        };
        match options.mode {
            Mode::Highlight => {
                let mut points = vec![head.from, legs(head.from, pointer, options.posture)[0], pointer];
                super::walk::tidy(&mut points);
                let mut out = finish(&points, true, &view);
                view.conflicts(&mover, &points, Some(0), &mut out.conflicts);
                for m in &movers[1..] {
                    view.conflicts(m, &[pointer], None, &mut out.conflicts);
                }
                return out;
            }
            Mode::Hug => {
                let along = hug(
                    &view,
                    &mover,
                    head.from,
                    pointer,
                    options.reach.0,
                    options.posture,
                    NODES,
                );
                if let Some(points) = along {
                    let mut out = finish(&points, true, &view);
                    out.keep_course = true;
                    return out;
                }
            }
            Mode::Shove => {
                let pushed = self.shove(&view, options, |view| {
                    let (points, reached) = search(view, Against::Settled)?;
                    if points.len() < 2 {
                        return None;
                    }
                    view.put_head(0, &Path::straight(points.clone()), &mover);
                    let end = *points.last()?;
                    let clear = |m: &Mover<'_>| view.clear(m, end, end, Against::Settled);
                    if let (true, Some(via)) = (movers.iter().all(clear), new_via(end)) {
                        view.put_head_via(&via);
                    }
                    Some((points, reached))
                });
                if let Some((view, (points, reached))) = pushed {
                    return finish(&points, reached, &view);
                }
            }
            Mode::Walkaround => {}
        }
        view.allow(usize::MAX);
        let mut out = match search(&view, Against::Everything) {
            Some((points, reached)) => finish(&points, reached, &view),
            None => Outcome::new(Status::Blocked),
        };
        out.fell_back = options.mode == Mode::Shove;
        out
    }

    fn bundle(&self, rules: &dyn Rules, bundle: &Bundle, pointer: Point2, options: &Options) -> Outcome {
        if bundle.members.is_empty() {
            return Outcome::new(Status::Blocked);
        }
        let mut view = View::new(self, rules);
        for (i, via) in self.vias.iter().enumerate() {
            if bundle
                .members
                .iter()
                .any(|m| m.net == via.net && (m.from == via.at || m.to == Some(via.at)))
            {
                view.harden(Owner::Via(i as u32));
            }
        }
        let who: Vec<[(Net, u64); 1]> = bundle.members.iter().map(|m| [(m.net, m.key)]).collect();
        let mover = |i: usize| Mover {
            kind: Kind::Track,
            layer: bundle.layer,
            width: bundle.members[i].width.0,
            who: &who[i],
            owner: Some(Owner::Head(i as u32)),
            touches: None,
        };
        let finish = |laid: super::bundle::Laid, view: &View<'_>| {
            let mut out = Outcome::new(if laid.reached {
                Status::Reached
            } else {
                Status::Short
            });
            for (m, points) in bundle.members.iter().zip(&laid.lines) {
                out.heads
                    .push(head_line(m.key, m.net, bundle.layer, m.width, points));
            }
            out.uncoupled = laid.uncoupled;
            out.keep_course = true;
            self.collect(view, &mut out);
            out
        };
        match options.mode {
            Mode::Highlight => {
                // As on an empty board; what is hit is only reported.
                let bare = World::new(super::Parts {
                    layers: self.layers,
                    ..super::Parts::default()
                });
                let empty = View::new(&bare, rules);
                let Some(laid) = lay(&empty, bundle, Against::Everything, pointer, options, NODES) else {
                    return Outcome::new(Status::Blocked);
                };
                let mut conflicts = Vec::new();
                for (i, points) in laid.lines.iter().enumerate() {
                    view.conflicts(&mover(i), points, Some(i), &mut conflicts);
                }
                let mut out = finish(laid, &view);
                out.conflicts = conflicts;
                return out;
            }
            Mode::Shove => {
                let pushed = self.shove(&view, options, |view| {
                    let laid = lay(view, bundle, Against::Settled, pointer, options, NODES)?;
                    for (i, points) in laid.lines.iter().enumerate() {
                        view.put_head(i as u32, &Path::straight(points.clone()), &mover(i));
                    }
                    Some(laid)
                });
                if let Some((view, laid)) = pushed {
                    return finish(laid, &view);
                }
            }
            Mode::Walkaround | Mode::Hug => {}
        }
        view.allow(options.effort);
        let mut out = match lay(&view, bundle, Against::Everything, pointer, options, NODES) {
            Some(laid) => finish(laid, &view),
            None => Outcome::new(Status::Blocked),
        };
        out.fell_back = options.mode == Mode::Shove;
        out
    }

    /// Drags a corner or a straight piece of a line.
    fn bend_line(
        &self,
        rules: &dyn Rules,
        id: LineId,
        vertex: usize,
        segment: bool,
        pointer: Point2,
        options: &Options,
    ) -> Outcome {
        let blocked = Outcome::new(Status::Blocked);
        let Some(line) = self.run_of(id) else {
            return blocked;
        };
        let run = &self.runs[line as usize];
        let vertices = run.path.vertices();
        let count = vertices.len();
        if run.fixed || vertex + usize::from(segment) >= count || count < 2 {
            return blocked;
        }
        // Corners of the source and points of the path differ where arcs are.
        let index = |v: usize| {
            run.path
                .points()
                .iter()
                .position(|p| *p == vertices[v].at)
                .unwrap_or(0)
        };
        let who = [(run.net, run.key)];
        let mover = Mover {
            kind: Kind::Track,
            layer: run.layer,
            width: run.width,
            who: &who,
            owner: Some(Owner::Line(line)),
            touches: None,
        };
        let (left, right) = (vertex, vertex + usize::from(segment));
        let shifted = if segment {
            parallel(&vertices, vertex, pointer)
        } else {
            None
        };
        let place = |view: &View<'_>, against: Against| -> Option<(Path, bool)> {
            if let Some((at, points)) = &shifted
                && view.path_clear(&mover, points, against)
            {
                let mut path = run.path.clone();
                path.splice(index(at.0), index(at.1), points);
                return Some((path, true));
            }
            let goal = *clear_spots(view, &[mover], against, pointer, 1, REACH).first()?;
            for wider in [1, 2, count] {
                let (a, b) = (left.saturating_sub(wider), (right + wider).min(count - 1));
                let (from, to) = (vertices[a].at, vertices[b].at);
                let one = walk(view, &mover, against, from, goal, options.posture, FREE);
                let two = walk(view, &mover, against, to, goal, options.posture, FREE);
                if one.reached && two.reached {
                    let mut points = one.points;
                    points.extend(two.points.into_iter().rev());
                    let mut path = run.path.clone();
                    path.splice(index(a), index(b), &points);
                    gloss(view, &mover, against, &mut path, Extent::KeepCourse);
                    return Some((path, goal == pointer));
                }
            }
            None
        };
        let base = View::new(self, rules);
        let status = |reached: bool| if reached { Status::Reached } else { Status::Short };
        match options.mode {
            Mode::Highlight => {
                let mut path = run.path.clone();
                let (at, points) = shifted.clone().unwrap_or_else(|| {
                    let (a, b) = (left.saturating_sub(1), (right + 1).min(count - 1));
                    let mut points = vec![vertices[a].at];
                    points.push(legs(vertices[a].at, pointer, options.posture)[0]);
                    points.push(pointer);
                    points.push(legs(vertices[b].at, pointer, options.posture)[0]);
                    points.push(vertices[b].at);
                    super::walk::tidy(&mut points);
                    ((a, b), points)
                });
                path.splice(index(at.0), index(at.1), &points);
                let mut view = base;
                let mut out = Outcome::new(Status::Reached);
                view.conflicts(&mover, path.points(), None, &mut out.conflicts);
                view.put_line(line, path, true);
                self.collect(&view, &mut out);
                return out;
            }
            Mode::Shove => {
                let pushed = self.shove(&base, options, |view| {
                    let (path, reached) = place(view, Against::Settled)?;
                    view.put_line(line, path, true);
                    Some(reached)
                });
                if let Some((view, reached)) = pushed {
                    let mut out = Outcome::new(status(reached));
                    self.collect(&view, &mut out);
                    return out;
                }
            }
            Mode::Walkaround | Mode::Hug => {}
        }
        base.allow(options.effort);
        let Some((path, reached)) = place(&base, Against::Everything) else {
            return blocked;
        };
        let mut view = base;
        view.put_line(line, path, true);
        let mut out = Outcome::new(status(reached));
        out.fell_back = options.mode == Mode::Shove;
        self.collect(&view, &mut out);
        out
    }

    /// Drags a via with the lines on it. Without pushing, everything else counts as fixed.
    fn drag_via(&self, rules: &dyn Rules, id: ViaId, pointer: Point2, options: &Options) -> Outcome {
        let blocked = Outcome::new(Status::Blocked);
        let Some(via) = self.via_of(id) else {
            return blocked;
        };
        let v = self.vias[via as usize];
        if v.fixed {
            return blocked;
        }
        let who = [(v.net, v.key)];
        let movers = via_movers(
            v.from,
            v.to,
            v.diameter,
            v.drill,
            &who,
            Some(Owner::Via(via)),
            self.layers,
        );
        let attached = &self.attached[via as usize];
        let mut fixed = View::new(self, rules);
        for i in (0..self.runs.len() as u32).filter(|i| !attached.contains(i)) {
            fixed.harden(Owner::Line(i));
        }
        for i in (0..self.vias.len() as u32).filter(|i| *i != via) {
            fixed.harden(Owner::Via(i));
        }
        let attempt = |base: &View<'_>| -> Option<Outcome> {
            let mut base = base.clone();
            base.allow(options.effort);
            for _ in 0..TRIES {
                let mut stuck = None;
                for at in clear_spots(&base, &movers, Against::Settled, pointer, 4, REACH) {
                    let mut view = base.clone();
                    let mut shove = Shove::new(&mut view, *options);
                    if !shove.move_via(via, at, 0) {
                        continue;
                    }
                    match shove.run() {
                        Ok(()) => {
                            let status = if at == pointer {
                                Status::Reached
                            } else {
                                Status::Short
                            };
                            let mut out = Outcome::new(status);
                            self.collect(&view, &mut out);
                            return Some(out);
                        }
                        Err(Stuck(owner)) => stuck = stuck.or(Some(owner)),
                    }
                }
                let owner = stuck?;
                if base.is_hard(owner) || owner == Owner::Via(via) {
                    return None;
                }
                base.harden(owner);
            }
            None
        };
        if options.mode == Mode::Highlight {
            // The lines follow with straight ends; what is hit is only reported.
            let mut view = View::new(self, rules);
            let mut out = Outcome::new(Status::Reached);
            for m in &movers {
                view.conflicts(m, &[pointer], None, &mut out.conflicts);
            }
            view.put_via(via, pointer);
            for &line in attached {
                let run = &self.runs[line as usize];
                let mut path = run.path.clone();
                let last = super::view::end_at(path.points(), v.at) == Some(true);
                if !last {
                    path.reverse();
                }
                let end = path.points().len() - 1;
                let start = path.points()[end - 1];
                let start_index = path.arc_range(end - 1).map_or(end - 1, |r| r.0);
                let start = if start_index == end - 1 {
                    start
                } else {
                    path.points()[start_index]
                };
                let mut points = vec![start, legs(start, pointer, options.posture)[0], pointer];
                super::walk::tidy(&mut points);
                path.splice(start_index, end, &points);
                if !last {
                    path.reverse();
                }
                let who = [(run.net, run.key)];
                let mover = Mover {
                    kind: Kind::Track,
                    layer: run.layer,
                    width: run.width,
                    who: &who,
                    owner: Some(Owner::Line(line)),
                    touches: None,
                };
                view.conflicts(&mover, path.points(), None, &mut out.conflicts);
                view.put_line(line, path, true);
            }
            self.collect(&view, &mut out);
            return out;
        }
        if options.mode == Mode::Shove
            && let Some(out) = attempt(&View::new(self, rules))
        {
            return out;
        }
        let mut out = attempt(&fixed).unwrap_or(blocked);
        out.fell_back = options.mode == Mode::Shove;
        out
    }

    /// Ends a drag: smooths what it changed and returns the board with it, and the outcome as smoothed.
    pub fn commit(&self, rules: &dyn Rules, outcome: &Outcome) -> (World, Outcome) {
        let world = self.with(outcome);
        let mut done = outcome.clone();
        let mut view = View::new(&world, rules);
        // Smoothing one line makes room for the next; a second round uses it.
        for _ in 0..2 {
            let mut changed = false;
            type Moved = (u64, Vec<Vertex>, Option<(Point2, Point2)>);
            let heads = done.heads.iter().map(|h| (h.key, h.path.clone(), None));
            // Of a line that was there, what the drag left alone was put there by somebody: it stays.
            let moved = outcome
                .lines
                .iter()
                .zip(&done.lines)
                .filter_map(|((id, dragged), (_, path))| {
                    let was = self.line(*id)?.path;
                    Some((id.key, path.clone(), Some(stretch(&was, dragged)?)))
                });
            let all: Vec<Moved> = heads.chain(moved).collect();
            for (key, path, within) in all {
                for line in world.pieces(key, &path) {
                    let drawn = outcome.heads.is_empty() || outcome.heads.iter().any(|h| h.key == key);
                    let course = outcome.keep_course && drawn;
                    let extent = if course { Extent::KeepCourse } else { Extent::Full };
                    changed |= smooth(&mut view, line, extent, within);
                }
            }
            if !changed {
                break;
            }
        }
        // Back from the pieces of the new board to the lines the outcome names.
        for head in &mut done.heads {
            head.path = world.joined(&view, head.key, &head.path);
        }
        for (id, path) in &mut done.lines {
            *path = world.joined(&view, id.key, path);
        }
        let after = self.with(&done);
        (after, done)
    }

    /// The lines of this world with key `key` that lie on `path`.
    fn pieces(&self, key: u64, path: &[Vertex]) -> Vec<u32> {
        let whole = Path::new(path);
        let mut out: Vec<(usize, u32)> = Vec::new();
        for (i, run) in self.runs.iter().enumerate().filter(|(_, r)| r.key == key) {
            // A piece begins at a corner of the line or at a cut, which then is a point on it.
            let on = |p: Point2| {
                whole.points().windows(2).position(|w| {
                    crate::route::geom::dist_sq_point_segment(p, w[0], w[1]) <= 1 && p != w[1] || p == w[0]
                })
            };
            let last = whole.last();
            if let (Some(a), Some(b)) = (run.path.first(), run.path.last())
                && let Some(at) = on(a)
                && (on(b).is_some() || Some(b) == last)
                && run
                    .path
                    .points()
                    .iter()
                    .all(|p| Some(*p) == last || on(*p).is_some())
            {
                out.push((at, i as u32));
            }
        }
        out.sort_unstable();
        out.into_iter().map(|(_, i)| i).collect()
    }

    /// The pieces of `path` as they lie in `view`, as one line again.
    fn joined(&self, view: &View<'_>, key: u64, path: &[Vertex]) -> Vec<Vertex> {
        let mut out: Vec<Vertex> = Vec::new();
        for line in self.pieces(key, path) {
            let next = view.path(line).vertices();
            if out.last().map(|v| v.at) == next.first().map(|v| v.at) {
                out.pop();
            }
            out.extend(next);
        }
        let ends = |v: &[Vertex]| (v.first().map(|p| p.at), v.last().map(|p| p.at));
        if ends(&out) == ends(path) {
            out
        } else {
            path.to_vec()
        }
    }

    /// Smooths lines on demand; the outcome names those that changed.
    pub fn gloss(&self, rules: &dyn Rules, lines: &[LineId]) -> Outcome {
        let mut view = View::new(self, rules);
        for _ in 0..2 {
            let mut changed = false;
            for line in lines.iter().filter_map(|l| self.run_of(*l)) {
                changed |= !self.runs[line as usize].fixed && smooth(&mut view, line, Extent::Full, None);
            }
            if !changed {
                break;
            }
        }
        let mut out = Outcome::new(Status::Reached);
        self.collect(&view, &mut out);
        out
    }

    /// Everything on the board that is too close to something else: each pair once.
    pub fn conflicts(&self, rules: &dyn Rules) -> Vec<(LineId, super::Conflict)> {
        let view = View::new(self, rules);
        let mut out = Vec::new();
        for (i, run) in self.runs.iter().enumerate() {
            let who = [(run.net, run.key)];
            let mover = Mover {
                kind: Kind::Track,
                layer: run.layer,
                width: run.width,
                who: &who,
                owner: Some(Owner::Line(i as u32)),
                touches: None,
            };
            let mut found = Vec::new();
            view.conflicts(&mover, run.path.points(), None, &mut found);
            let id = LineId {
                key: run.key,
                part: run.part,
            };
            out.extend(found.into_iter().map(|c| (id, c)));
        }
        out
    }
}

/// The ends of what a drag changed of a line: the last corner before it and the first behind it that are where they were.
/// `None` when nothing changed.
fn stretch(was: &[Vertex], now: &[Vertex]) -> Option<(Point2, Point2)> {
    if was == now {
        return None;
    }
    let least = was.len().min(now.len());
    let front = was.iter().zip(now).take_while(|(a, b)| a == b).count();
    let back = was.iter().rev().zip(now.iter().rev());
    let back = back.take(least - front).take_while(|(a, b)| a == b).count();
    let first = now.get(front.saturating_sub(1))?;
    let last = now.get(now.len() - back.max(1))?;
    Some((first.at, last.at))
}

/// Smooths a line, or only what lies between two of its corners.
fn smooth(view: &mut View<'_>, line: u32, extent: Extent, within: Option<(Point2, Point2)>) -> bool {
    let run = &view.world.runs[line as usize];
    let who = [(run.net, run.key)];
    let mover = Mover {
        kind: Kind::Track,
        layer: run.layer,
        width: run.width,
        who: &who,
        owner: Some(Owner::Line(line)),
        touches: None,
    };
    let mut path = view.path(line).clone();
    let changed = if let Some((a, b)) = within {
        // A piece that was cut at a joint has only a part of the stretch.
        let all = path.vertices();
        let from = all.iter().position(|v| v.at == a).unwrap_or(0);
        let to = all
            .iter()
            .rposition(|v| v.at == b)
            .unwrap_or(all.len().saturating_sub(1));
        if from >= to {
            return false;
        }
        let mut middle = all[from..=to].to_vec();
        middle[to - from].arc = None;
        let mut middle = Path::new(&middle);
        let changed = gloss(view, &mover, Against::Everything, &mut middle, extent);
        let mut whole = all[..from].to_vec();
        whole.extend(middle.vertices());
        whole.pop();
        whole.extend(&all[to..]);
        path = Path::new(&whole);
        changed
    } else {
        gloss(view, &mover, Against::Everything, &mut path, extent)
    };
    if changed {
        view.put_line(line, path, true);
    }
    changed
}

/// Segment `vertex` moved parallel to itself through `pointer`, its neighbours lengthened or shortened to
/// meet it: the corners it replaces and the new points. `None` at a fixed end, next to an arc, or where the
/// neighbours do not meet it.
fn parallel(vertices: &[Vertex], vertex: usize, pointer: Point2) -> Option<((usize, usize), Vec<Point2>)> {
    let first = vertex.checked_sub(1)?;
    let last = vertex + 2;
    let v = vertices.get(first..=last)?;
    if v[..3].iter().any(|p| p.arc.is_some()) {
        return None;
    }
    let [a, b, c, d] = [v[0].at, v[1].at, v[2].at, v[3].at];
    let through = pt(pointer.x.0 + c.x.0 - b.x.0, pointer.y.0 + c.y.0 - b.y.0);
    let p = meet(a, b, pointer, through)?;
    let q = meet(c, d, pointer, through)?;
    // Beyond the far end of a neighbour the line would fold back.
    let same = |u: Point2, v: Point2, x: Point2, y: Point2| match (direction(u, v), direction(x, y)) {
        (Some(m), Some(n)) => m == n,
        _ => {
            let dot = i128::from(v.x.0 - u.x.0) * i128::from(y.x.0 - x.x.0)
                + i128::from(v.y.0 - u.y.0) * i128::from(y.y.0 - x.y.0);
            dot > 0
        }
    };
    (same(a, b, a, p) && same(b, c, p, q) && same(c, d, q, d)).then(|| ((first, last), vec![a, p, q, d]))
}
