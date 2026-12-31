//! A grid router for the nets the column arrangement cannot wire: nets with a pin on a symbol whose
//! position is stated, or with a stated wire. Each net grows one tree: from its stated wires (or its first
//! pin) every other pin is connected by the cheapest orthogonal path, one turn costing as much as a few
//! grid steps.
//!
//! The same promises as the channel router: a path leaves a pin straight away from its body, never enters
//! a symbol, never runs along another net's wire, and never turns, ends or branches on another net's
//! wire, so every drawn crossing is a plain crossing (drawn as a hop) and every touch is a connection.
//! Ties in cost go by cell and direction, so the result is deterministic.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use zap_geom::schematic::Xy;

use super::work;

/// The net something at a grid point belongs to, or nothing there. Small, because a search looks at the points of the
/// whole sheet in no order: at 48 bytes a point it waited for memory most of its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct By(u32);

impl By {
    const NOTHING: By = By(u32::MAX);

    /// `usize::MAX` is a net that is none of the routed ones. Where a `usize` has 32 bits it would be [`By::NOTHING`].
    fn net(net: usize) -> By {
        By(u32::try_from(net).unwrap_or(u32::MAX).min(u32::MAX - 1))
    }

    fn is_some(self) -> bool {
        self != By::NOTHING
    }

    fn is_foreign(self, net: usize) -> bool {
        self.is_some() && self != By::net(net)
    }
}

/// What runs through a grid point, per net.
#[derive(Clone, Copy, Debug)]
struct Use {
    horizontal: By,
    vertical: By,
    /// An end, a turn or a junction.
    node: By,
}

impl Default for Use {
    fn default() -> Use {
        Use {
            horizontal: By::NOTHING,
            vertical: By::NOTHING,
            node: By::NOTHING,
        }
    }
}
/// The squares in front of a pin.
#[derive(Clone, Copy, Debug)]
struct Front {
    net: usize,
    horizontal: bool,
    /// Right at the pin.
    first: bool,
}

#[derive(Clone)]
pub(crate) struct Maze {
    g: i64,
    /// Steps per square of the sheet.
    per_square: i64,
    x0: i64,
    y0: i64,
    nx: i64,
    ny: i64,
    blocked: Vec<bool>,
    /// Where text beside a symbol goes: passable, at a price.
    minded: Vec<bool>,
    uses: Vec<Use>,
    /// The way out of a pin that leads over the point.
    front: Vec<Option<Front>>,
    room: Room,
}

/// What [`Maze::route_to`] writes down by state, kept from one search to the next: clearing what a search wrote costs
/// as much as the search, new lists as much as the whole maze.
#[derive(Debug, Default)]
struct Searched {
    best: Vec<u32>,
    /// The direction a state's predecessor had; its cell is one step back.
    back: Vec<u8>,
    /// The states with a value in `best`.
    written: Vec<usize>,
}

#[derive(Default)]
struct Room(Cell<Searched>);

/// Another maze searches in its own room.
impl Clone for Room {
    fn clone(&self) -> Room {
        Room::default()
    }
}

/// One routing step direction: 0 right, 1 up, 2 left, 3 down.
const STEPS: [Xy; 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

fn step_of(d: Xy) -> usize {
    STEPS.iter().position(|s| *s == d).unwrap_or(0)
}

/// The cost of one turn, in squares of the sheet.
pub(super) const TURN: i64 = 4;

/// The cost of crossing another net's wire: less than the two turns of a way around it that is no longer.
const CROSSING: i64 = 3;

/// The cost of passing right in front of another net's pin, which may leave that net no way out.
const FRONT: i64 = 6;

/// The cost per square of running along the way out of another net's pin, and how many squares that way has.
const ALONG: i64 = 2;
const WAY_OUT: i64 = 6;

/// The cost per step of running through the place of a symbol's name and value.
const MINDED: i64 = 5;

impl Maze {
    /// A grid with pitch `g` covering `min..=max` (on the grid).
    pub fn new(g: i64, min: Xy, max: Xy) -> Maze {
        let nx = (max.0 - min.0) / g + 1;
        let ny = (max.1 - min.1) / g + 1;
        let cells = usize::try_from(nx.max(0) * ny.max(0)).unwrap_or(0);
        work::did(cells);
        Maze {
            g,
            per_square: 1,
            x0: min.0,
            y0: min.1,
            nx,
            ny,
            blocked: vec![false; cells],
            minded: vec![false; cells],
            uses: vec![Use::default(); cells],
            front: vec![None; cells],
            room: Room::default(),
        }
    }

    /// The router steps by a `1 / per_square` part of a square: a turn costs as many squares as before.
    pub fn stepping(mut self, per_square: i64) -> Maze {
        self.per_square = per_square;
        self
    }

    /// The length of a square of the sheet.
    pub fn square(&self) -> i64 {
        self.g * self.per_square
    }
    fn index(&self, p: Xy) -> Option<usize> {
        let (dx, dy) = (p.0 - self.x0, p.1 - self.y0);
        if dx % self.g != 0 || dy % self.g != 0 {
            return None;
        }
        let (ix, iy) = (dx / self.g, dy / self.g);
        if ix < 0 || iy < 0 || ix >= self.nx || iy >= self.ny {
            return None;
        }
        usize::try_from(iy * self.nx + ix).ok()
    }

    fn at(&self, i: usize) -> Xy {
        let i = i64::try_from(i).unwrap_or(0);
        (self.x0 + (i % self.nx) * self.g, self.y0 + (i / self.nx) * self.g)
    }

    /// Blocks every grid point strictly inside `min..max`.
    pub fn block(&mut self, min: Xy, max: Xy) {
        for i in self.inside(min, max) {
            self.blocked[i] = true;
        }
    }

    /// Has wires rather not run strictly inside `min..max`.
    pub fn mind(&mut self, min: Xy, max: Xy) {
        for i in self.inside(min, max) {
            self.minded[i] = true;
        }
    }

    /// The grid points strictly inside `min..max`.
    fn inside(&self, min: Xy, max: Xy) -> Vec<usize> {
        let g = self.g;
        // Clamped to the grid, a square beyond it.
        let far = (self.x0 + self.nx * g, self.y0 + self.ny * g);
        let (min, max) = (
            (min.0.max(self.x0 - g), min.1.max(self.y0 - g)),
            (max.0.min(far.0), max.1.min(far.1)),
        );
        let mut out = Vec::new();
        let mut y = min.1.div_euclid(g) * g + g;
        while y < max.1 {
            let mut x = min.0.div_euclid(g) * g + g;
            while x < max.0 {
                out.extend(self.index((x, y)));
                x += g;
            }
            y += g;
        }
        out
    }
    /// Reserves the connection point `p` of a pin that leaves along `out` for `net`: other nets neither pass
    /// nor end there, and rather not right in front of it.
    pub fn pin(&mut self, net: usize, p: Xy, out: Xy) {
        for k in (1..=WAY_OUT * self.per_square)
            .rev()
            .filter(|_| net != usize::MAX)
        {
            if let Some(i) = self.index((p.0 + out.0 * k * self.g, p.1 + out.1 * k * self.g)) {
                self.front[i] = Some(Front {
                    net,
                    horizontal: out.0 != 0,
                    first: k <= self.per_square,
                });
            }
        }
        if let Some(i) = self.index(p) {
            let u = &mut self.uses[i];
            u.node = By::net(net);
            u.horizontal = By::net(net);
            u.vertical = By::net(net);
        }
    }
    /// Records a wire segment of `net` (axis-parallel, ends on the grid).
    pub fn occupy(&mut self, net: usize, a: Xy, b: Xy) {
        let d = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        let mut p = a;
        loop {
            if let Some(i) = self.index(p) {
                let u = &mut self.uses[i];
                if p == a || p == b {
                    u.node = By::net(net);
                }
                if d.0 != 0 {
                    u.horizontal = By::net(net);
                } else {
                    u.vertical = By::net(net);
                }
            }
            if p == b || d == (0, 0) {
                break;
            }
            p = (p.0 + d.0 * self.g, p.1 + d.1 * self.g);
        }
    }

    /// Nothing at all at the point.
    pub fn free(&self, p: Xy) -> bool {
        self.index(p).is_some_and(|i| {
            let u = self.uses[i];
            !self.blocked[i] && [u.horizontal, u.vertical, u.node] == [By::NOTHING; 3]
        })
    }

    /// Nothing at the point but a straight wire of `net`.
    pub fn only(&self, p: Xy, net: usize) -> bool {
        self.index(p).is_some_and(|i| {
            let u = self.uses[i];
            !u.node.is_some() && (u.horizontal.is_some() != u.vertical.is_some()) && self.clean(i, net)
        })
    }

    /// Something joins the wire at the point: no other wire crosses or joins it there.
    pub fn close(&mut self, p: Xy) {
        if let Some(i) = self.index(p) {
            self.uses[i].node = By::net(usize::MAX);
        }
    }

    /// Whether a wire of `net` may end on one of its own at the point: nothing of another net is there.
    pub fn joins(&self, p: Xy, net: usize) -> bool {
        self.index(p).is_some_and(|i| self.clean(i, net))
    }
    /// Nothing of another net at the point.
    fn clean(&self, i: usize, net: usize) -> bool {
        let u = self.uses[i];
        [u.horizontal, u.vertical, u.node]
            .into_iter()
            .all(|by| !by.is_foreign(net))
    }

    fn passable(&self, i: usize, net: usize, step: usize) -> bool {
        let u = self.uses[i];
        let along = if step.is_multiple_of(2) {
            u.horizontal
        } else {
            u.vertical
        };
        !self.blocked[i] && !u.node.is_foreign(net) && !along.is_foreign(net)
    }

    /// The points a path may end at, for [`Maze::route_to`]: each with the direction the path must arrive in (`None`:
    /// any, joining a wire of the net there).
    pub fn goals(&self, targets: &BTreeMap<Xy, Option<Xy>>) -> Goals {
        let mut goals = self.no_goals();
        let mut cells: Vec<usize> = Vec::new();
        for (i, d) in targets.iter().filter_map(|(p, d)| Some((self.index(*p)?, *d))) {
            goals.at[i] = Goal::of(d);
            cells.push(i);
        }
        goals.open = cells.len();
        goals.away = match cells.len() {
            0..=FEW => Away::From(cells.iter().map(|i| self.column_row(*i)).collect()),
            _ => Away::Map(self.distances(cells.into_iter())),
        };
        goals
    }

    /// None yet ([`Maze::aim`]).
    pub fn no_goals(&self) -> Goals {
        Goals {
            at: vec![Goal::No; self.uses.len()],
            open: 0,
            away: Away::From(Vec::new()),
        }
    }
    /// Makes the point a goal that a path arrives at along the direction, or none any more.
    pub fn aim(&self, goals: &mut Goals, at: Xy, along: Option<Xy>) {
        if let Some(cell) = self.index(at) {
            let new = along.map_or(Goal::No, |d| Goal::of(Some(d)));
            let old = std::mem::replace(&mut goals.at[cell], new);
            goals.open += usize::from(new != Goal::No);
            goals.open -= usize::from(old != Goal::No);
        }
    }

    /// The points on the way from `a` to `b`, both of them too.
    pub fn points(&self, a: Xy, b: Xy) -> impl Iterator<Item = Xy> + use<> {
        let (g, d) = (self.g, ((b.0 - a.0).signum(), (b.1 - a.1).signum()));
        let steps = ((b.0 - a.0).abs() + (b.1 - a.1).abs()) / g;
        (0..=steps).map(move |k| (a.0 + d.0 * k * g, a.1 + d.1 * k * g))
    }

    /// What the ways of `net` to the nearest of `targets` cost from everywhere, found by a search back from them.
    pub fn ahead(&self, net: usize, targets: impl Iterator<Item = (Xy, Option<Xy>)>) -> Ahead {
        let mut is_goal = vec![false; self.uses.len()];
        let mut costs = vec![u32::MAX; self.uses.len() * 4];
        let mut queue: Vec<Vec<usize>> = vec![Vec::new()];
        for (i, d) in targets.filter_map(|(p, d)| Some((self.index(p)?, d.map(step_of)))) {
            is_goal[i] = true;
            for dir in (0..4).filter(|dir| d.is_none_or(|d| d == *dir)) {
                if costs[i * 4 + dir] != 0 {
                    costs[i * 4 + dir] = 0;
                    queue[0].push(i * 4 + dir);
                }
            }
        }
        let mut looked = 0;
        let turning = self.squares(TURN);
        let mut level = 0;
        while level < queue.len() {
            let Some(state) = queue[level].pop() else {
                level += 1;
                continue;
            };
            let cost = costs[state];
            if usize::try_from(cost) != Ok(level) {
                continue;
            }
            looked += 1;
            let (cell, dir) = (state / 4, state % 4);
            if !is_goal[cell] && !self.passable(cell, net, dir) {
                continue;
            }
            let Some(before) = self.beside(cell, (dir + 2) % 4) else {
                continue;
            };
            let clean = self.clean(before, net);
            let step = self.step_cost(cell, dir, net);
            for came in (0..4).filter(|came| *came == dir || (clean && *came != (dir + 2) % 4)) {
                let c = cost + step + if came == dir { 0 } else { turning };
                let n = before * 4 + came;
                if c < costs[n] {
                    costs[n] = c;
                    let at = usize::try_from(c).unwrap_or(usize::MAX);
                    if queue.len() <= at {
                        queue.resize_with(at + 1, Vec::new);
                    }
                    queue[at].push(n);
                }
            }
        }
        work::did(looked);
        Ahead {
            costs,
            spent: Cell::new(0),
        }
    }

    /// `n` squares of the sheet in steps.
    fn squares(&self, n: i64) -> u32 {
        u32::try_from(n * self.per_square).unwrap_or(u32::MAX)
    }

    /// The cell one step from `cell`.
    fn beside(&self, cell: usize, dir: usize) -> Option<usize> {
        let row = usize::try_from(self.nx).ok()?;
        match dir {
            0 => (cell % row + 1 < row).then_some(cell + 1),
            1 => Some(cell + row).filter(|c| *c < self.uses.len()),
            2 => (!cell.is_multiple_of(row)).then(|| cell - 1),
            _ => cell.checked_sub(row),
        }
    }

    /// What the step of `net` in the direction `dir` to `next` costs, a turn before it apart.
    fn step_cost(&self, next: usize, dir: usize, net: usize) -> u32 {
        let each = |step: i64| u32::try_from(step).unwrap_or(u32::MAX);
        let u = self.uses[next];
        let crossed = u.horizontal.is_foreign(net) || u.vertical.is_foreign(net);
        1 + if self.minded[next] { each(MINDED) } else { 0 }
            + if crossed { self.squares(CROSSING) } else { 0 }
            + match self.front[next] {
                Some(f) if f.net != net && f.first => self.squares(FRONT),
                Some(f) if f.net != net && f.horizontal == dir.is_multiple_of(2) => each(ALONG),
                _ => 0,
            }
    }
    /// The column and row of a cell.
    fn column_row(&self, i: usize) -> (i64, i64) {
        let i = i64::try_from(i).unwrap_or(0);
        (i % self.nx, i / self.nx)
    }

    /// How many steps each cell is from the nearest of `cells`, whatever is in the way.
    fn distances(&self, cells: impl Iterator<Item = usize>) -> Vec<u32> {
        work::did(self.uses.len());
        let mut away = vec![u32::MAX; self.uses.len()];
        for i in cells {
            away[i] = 0;
        }
        let row = usize::try_from(self.nx).unwrap_or(1).max(1);
        let from = |away: &mut [u32], i: usize, by: usize| {
            away[i] = away[i].min(away[by].saturating_add(1));
        };
        for i in 0..away.len() {
            if i >= row {
                from(&mut away, i, i - row);
            }
            if i % row > 0 {
                from(&mut away, i, i - 1);
            }
        }
        for i in (0..away.len()).rev() {
            if i + row < away.len() {
                from(&mut away, i, i + row);
            }
            if i % row + 1 < row {
                from(&mut away, i, i + 1);
            }
        }
        away
    }

    /// [`Maze::route_to`] one of `targets` ([`Maze::goals`]).
    pub fn route(
        &self,
        net: usize,
        from: Xy,
        out: Xy,
        targets: &BTreeMap<Xy, Option<Xy>>,
    ) -> Option<Vec<Xy>> {
        self.route_to(net, from, out, &self.goals(targets))
    }

    /// The cheapest path for `net` from the pin at `from`, leaving along `out`, to one of `goals`. Returns the path's
    /// corner points from `from` to the goal, or `None` when there is none.
    ///
    /// The search looks first where the least is left to go (A*), so it stays near the path. Of several cheapest paths
    /// it takes the one a search in order of cost, cell and direction finds: the lowest goal, and back from it over the
    /// cheapest and then lowest state each. For that it looks at every state that a cheapest path may lead through
    /// before it ends.
    pub fn route_to(&self, net: usize, from: Xy, out: Xy, goals: &Goals) -> Option<Vec<Xy>> {
        let mut room = self.room.0.take();
        room.best.resize(self.uses.len() * 4, u32::MAX);
        room.back.resize(self.uses.len() * 4, u8::MAX);
        let path = self.search(net, (from, out), goals, &mut room);
        for state in room.written.drain(..) {
            room.best[state] = u32::MAX;
            room.back[state] = u8::MAX;
        }
        self.room.0.set(room);
        path
    }

    fn search(
        &self,
        net: usize,
        (from, out): (Xy, Xy),
        goals: &Goals,
        room: &mut Searched,
    ) -> Option<Vec<Xy>> {
        let start = self.index(from)?;
        if goals.open == 0 {
            return None;
        }
        let first = step_of(out);
        let turning = self.squares(TURN);
        let base = self.away(goals, start * 4 + first);
        if base == u32::MAX {
            return None;
        }

        let Searched { best, back, written } = room;
        // States by the least a path through them costs, from that of the start on.
        let mut queue: Vec<Vec<(u32, usize)>> = Vec::new();
        best[start * 4 + first] = 0;
        written.push(start * 4 + first);
        queue.push(vec![(0, start * 4 + first)]);
        let mut found: Option<(u32, usize)> = None;
        let (mut level, mut looked) = (0, 0);
        while level < queue.len() {
            let Some((cost, state)) = queue[level].pop() else {
                level += 1;
                if found.is_some() {
                    break;
                }
                continue;
            };
            if cost > best[state] {
                continue;
            }
            looked += 1;
            let (cell, dir) = (state / 4, state % 4);
            if cell != start && goals.at[cell] != Goal::No {
                let any = goals.at[cell] == Goal::Any;
                let arrives = any || goals.at[cell] == Goal::Along(dir);
                // Joining a wire there makes a junction: nothing of another net may be at that point.
                if arrives && (!any || self.clean(cell, net)) {
                    found = Some(found.map_or((cost, state), |f| f.min((cost, state))));
                    continue;
                }
            }
            for next_dir in 0..STEPS.len() {
                if next_dir == (dir + 2) % 4 || (cell == start && next_dir != first) {
                    continue;
                }
                let turn = next_dir != dir;
                if turn && !self.clean(cell, net) {
                    continue;
                }
                let Some(next) = self.beside(cell, next_dir) else {
                    continue;
                };
                match goals.at[next] {
                    Goal::No if !self.passable(next, net, next_dir) => continue,
                    Goal::Any if self.blocked[next] => continue,
                    _ => {}
                }
                let n = next * 4 + next_dir;
                let left = self.away(goals, n);
                if left == u32::MAX {
                    continue;
                }
                let c = cost + self.step_cost(next, next_dir, net) + if turn { turning } else { 0 };
                let came = u8::try_from(dir).unwrap_or(u8::MAX);
                if c < best[n] {
                    if best[n] == u32::MAX {
                        written.push(n);
                    }
                    best[n] = c;
                    back[n] = came;
                    // Never below the level: a step costs at least what it brings the goal nearer.
                    let at = usize::try_from((c + left).saturating_sub(base)).ok()?;
                    if queue.len() <= at {
                        queue.resize_with(at + 1, Vec::new);
                    }
                    queue[at].push((c, n));
                } else if c == best[n] && back[n] != u8::MAX {
                    let known = usize::from(back[n]);
                    if (cost, dir) < (best[cell * 4 + known], known) {
                        back[n] = came;
                    }
                }
            }
        }
        work::did(looked);
        if let Away::Known(ahead) = &goals.away {
            ahead.spent.set(ahead.spent.get() + looked);
        }
        let mut state = found?.1;
        let mut cells = vec![(state / 4, state % 4)];
        while back[state] != u8::MAX {
            let before = self.beside(state / 4, (state % 4 + 2) % 4)?;
            state = before * 4 + usize::from(back[state]);
            cells.push((state / 4, state % 4));
        }
        cells.reverse();
        // Corner points: the start, every change of direction, the end.
        let mut points = vec![self.at(cells[0].0)];
        for w in cells.windows(2) {
            if w[1].1 != w[0].1 {
                points.push(self.at(w[0].0));
            }
        }
        points.push(self.at(cells[cells.len() - 1].0));
        points.dedup();
        Some(points)
    }
    /// No more than what a path in `state` still costs to the nearest goal, and no step brings it down by more than it
    /// costs; `u32::MAX` where no way leads to one.
    fn away(&self, goals: &Goals, state: usize) -> u32 {
        match &goals.away {
            Away::Known(ahead) => ahead.costs[state],
            Away::Map(away) => away[state / 4],
            Away::From(cells) => {
                let (x, y) = self.column_row(state / 4);
                let away = cells.iter().map(|(a, b)| (a - x).abs() + (b - y).abs()).min();
                away.and_then(|d| u32::try_from(d).ok()).unwrap_or(0)
            }
        }
    }
}

/// Up to this many goals are measured one by one rather than for every cell.
const FEW: usize = 6;

/// Whether a path may end at a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    No,
    /// From any side, joining a wire of the net there.
    Any,
    /// Arriving in this direction.
    Along(usize),
}

impl Goal {
    fn of(along: Option<Xy>) -> Goal {
        along.map_or(Goal::Any, |d| Goal::Along(step_of(d)))
    }
}

/// Where a path may end ([`Maze::goals`], [`Maze::aim`]).
#[derive(Debug)]
pub(crate) struct Goals {
    /// By cell: a search asks at every step.
    at: Vec<Goal>,
    /// How many there are.
    open: usize,
    away: Away,
}
#[derive(Debug)]
enum Away {
    /// From these columns and rows, whatever is in the way.
    From(Vec<(i64, i64)>),
    /// By cell, whatever is in the way.
    Map(Vec<u32>),
    Known(Rc<Ahead>),
}

/// What is left to go by state ([`Maze::ahead`]), for many searches of one net. It leads them right as long as the maze
/// only fills up and goals only go: then no way becomes cheaper.
#[derive(Debug)]
pub(crate) struct Ahead {
    costs: Vec<u32>,
    /// The states looked at by the searches it led.
    spent: Cell<usize>,
}

impl Ahead {
    /// The searches have looked at as many states as finding it anew does.
    pub fn is_spent(&self) -> bool {
        self.spent.get() > self.costs.len()
    }
}

impl Goals {
    /// Has `ahead` lead the next searches: the goals have to be among those it was found for.
    pub fn lead(&mut self, ahead: &Rc<Ahead>) {
        self.away = Away::Known(Rc::clone(ahead));
    }
}

/// Splits the segments of one net where an end of another segment of it lies inside them, so every
/// connection is at segment ends; drops repeats.
pub(crate) fn normalize(segments: &[(Xy, Xy)]) -> Vec<(Xy, Xy)> {
    let ends: BTreeSet<Xy> = segments.iter().flat_map(|(a, b)| [*a, *b]).collect();
    let mut out: BTreeSet<(Xy, Xy)> = BTreeSet::new();
    for &(a, b) in segments {
        if a == b {
            continue;
        }
        let horizontal = a.1 == b.1;
        let (lo, hi) = if horizontal {
            (a.0.min(b.0), a.0.max(b.0))
        } else {
            (a.1.min(b.1), a.1.max(b.1))
        };
        let mut cuts: Vec<i64> = ends
            .iter()
            .filter(|p| {
                if horizontal {
                    p.1 == a.1 && p.0 > lo && p.0 < hi
                } else {
                    p.0 == a.0 && p.1 > lo && p.1 < hi
                }
            })
            .map(|p| if horizontal { p.0 } else { p.1 })
            .collect();
        cuts.push(lo);
        cuts.push(hi);
        cuts.sort_unstable();
        for w in cuts.windows(2) {
            let (p, q) = if horizontal {
                ((w[0], a.1), (w[1], a.1))
            } else {
                ((a.0, w[0]), (a.0, w[1]))
            };
            out.insert((p, q));
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests;
