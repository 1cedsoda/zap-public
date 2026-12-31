//! The search for a way around: A* over the corners of octagons. From a point the line heads for its goal
//! in both postures; where copper is in the way it stops at the octagon around it and follows the octagon's
//! sides both ways round, trying the goal again from every corner. The first way found is the shortest of
//! these, bends counted.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use zap_base::num::Point2;

use super::Posture;
use super::exact::{COST_SHIFT, Cost, Oct, along, direction, octile, pt, steps, turn};
use super::view::{Against, Mover, View};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How many points the search may expand.
    pub nodes: usize,
    /// The largest cost of a way worth having.
    pub cost: Cost,
    /// The direction the line arrives at its start with, if it has one.
    pub heading: Option<u8>,
    /// The sharpest turn, in steps of 45°.
    pub turn: u8,
}

/// Points a way has to pass on the same side as the course it replaces: a pushed line goes around the free
/// end of its pusher, never over the pad where that one starts. A side is told by how often (odd or even)
/// a course crosses the ray from the point to the right.
#[derive(Clone, Debug, Default)]
pub struct Sides {
    pub posts: Vec<Point2>,
    pub want: u64,
}

impl Sides {
    /// The sides `course` passes the first 64 `posts` on.
    pub fn of(mut posts: Vec<Point2>, course: &[Point2]) -> Sides {
        posts.truncate(64);
        let mut sides = Sides { posts, want: 0 };
        for w in course.windows(2) {
            sides.want ^= sides.crossed(w[0], w[1]);
        }
        sides
    }

    fn crossed(&self, a: Point2, b: Point2) -> u64 {
        let mut mask = 0;
        for (i, p) in self.posts.iter().enumerate() {
            if (a.y > p.y) != (b.y > p.y) {
                let (low, high) = if a.y < b.y { (a, b) } else { (b, a) };
                if Point2::orientation(low, high, *p).is_gt() {
                    mask |= 1 << i;
                }
            }
        }
        mask
    }
}

#[derive(Clone, Debug)]
pub struct Way {
    pub points: Vec<Point2>,
    pub reached: bool,
    /// Not reached, and everything that can be reached within the cost was seen.
    pub closed: bool,
}

/// Following an octagon: the corner to go to next, and which way round.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Follow {
    oct: Oct,
    corner: u8,
    ccw: bool,
}

#[derive(Clone, Copy, Debug)]
struct Node {
    at: Point2,
    dir: Option<u8>,
    follow: Option<Follow>,
    cost: Cost,
    parent: usize,
    /// Which posts were passed so far, see [`Sides`].
    passed: u64,
}

type Key = (Point2, Option<u8>, Option<Follow>, u64);

/// The cost of a bend: what a path may be longer to save it.
pub fn bend(width: i64, from: Option<u8>, to: u8) -> Cost {
    let Some(from) = from else { return 0 };
    let unit = (width / 2 + 50_000) << COST_SHIFT;
    unit * [0, 1, 3, 12, 40][usize::from(turn(from, to))]
}

/// The first legs of the two shortest ways from `a` to `b` in the eight directions, the preferred posture
/// first; one leg when the line is straight.
pub fn legs(a: Point2, b: Point2, posture: Posture) -> Vec<Point2> {
    if a == b || direction(a, b).is_some() {
        return vec![b];
    }
    let (dx, dy) = (b.x.0 - a.x.0, b.y.0 - a.y.0);
    let diag = dx.abs().min(dy.abs());
    let diagonal = pt(a.x.0 + diag * dx.signum(), a.y.0 + diag * dy.signum());
    let straight = pt(b.x.0 - diag * dx.signum(), b.y.0 - diag * dy.signum());
    match posture {
        Posture::Diagonal => vec![diagonal, straight],
        Posture::Straight => vec![straight, diagonal],
    }
}

struct Search<'s, 'a> {
    view: &'s View<'a>,
    mover: &'s Mover<'s>,
    against: Against,
    goal: Point2,
    limits: Limits,
    nodes: Vec<Node>,
    open: BinaryHeap<Reverse<(Cost, Cost, usize)>>,
    seen: BTreeMap<Key, Cost>,
    /// Added for the leg that is not the preferred posture: less than a nanometre, it decides between ways
    /// of equal length.
    second: Cost,
    sides: &'s Sides,
    /// The least cost each place was reached with, whatever the direction.
    least: BTreeMap<(Point2, u64), Cost>,
    posture: Posture,
    expanded: usize,
    /// The point nearest to the goal so far: how far it is, and its node.
    nearest: (Cost, usize),
}

enum Step {
    On,
    Reached(usize),
    /// Everything that can be reached within the cost was seen.
    Closed,
    /// The allowance is used up.
    Spent,
}

impl<'s, 'a> Search<'s, 'a> {
    fn new(
        view: &'s View<'a>,
        mover: &'s Mover<'s>,
        against: Against,
        (from, to): (Point2, Point2),
        posture: Posture,
        limits: Limits,
        sides: &'s Sides,
    ) -> Search<'s, 'a> {
        let far = octile(from, to);
        Search {
            view,
            mover,
            against,
            goal: to,
            limits,
            nodes: vec![Node {
                at: from,
                dir: limits.heading,
                follow: None,
                cost: 0,
                parent: 0,
                passed: 0,
            }],
            open: BinaryHeap::from([Reverse((far, far, 0))]),
            seen: BTreeMap::new(),
            second: 0,
            sides,
            least: BTreeMap::new(),
            posture,
            expanded: 0,
            nearest: (far, 0),
        }
    }

    /// Expands the most promising point.
    fn step(&mut self) -> Step {
        let Some(Reverse((_, rest, id))) = self.open.pop() else {
            return Step::Closed;
        };
        let node = self.nodes[id];
        if node.at == self.goal && node.passed == self.sides.want {
            return Step::Reached(id);
        }
        if rest < self.nearest.0 {
            self.nearest = (rest, id);
        }
        self.expanded += 1;
        if self.expanded > self.limits.nodes || !self.view.spend() {
            return Step::Spent;
        }
        for (i, leg) in legs(node.at, self.goal, self.posture).into_iter().enumerate() {
            // Back into the octagon it follows.
            if let (Some(f), Some(d)) = (node.follow, direction(node.at, leg))
                && f.oct.takes(node.at, d)
            {
                continue;
            }
            self.second = if i == 0 { 0 } else { 256 };
            self.go(id, leg, None);
        }
        self.second = 0;
        if let Some(f) = node.follow {
            let corner = f.oct.corners()[usize::from(f.corner)];
            let next = if f.ccw {
                (f.corner + 1) & 7
            } else {
                (f.corner + 7) & 7
            };
            self.go(id, corner, Some(Follow { corner: next, ..f }));
        }
        Step::On
    }

    fn push(&mut self, parent: usize, at: Point2, dir: Option<u8>, follow: Option<Follow>) {
        let from = self.nodes[parent];
        let mut cost = from.cost + self.second;
        if at != from.at {
            cost += octile(from.at, at);
            if let Some(d) = dir {
                cost += bend(self.mover.width, from.dir, d);
            }
        }
        let rest = octile(at, self.goal);
        if cost + rest > self.limits.cost {
            return;
        }
        let passed = from.passed ^ self.sides.crossed(from.at, at);
        let key = (at, dir, follow, passed);
        if self.seen.get(&key).is_some_and(|c| *c <= cost) {
            return;
        }
        // Arriving in a better direction saves one sharp bend at most.
        let least = self.least.entry((at, passed)).or_insert(cost);
        if cost > *least + bend(self.mover.width, Some(0), 2) {
            return;
        }
        *least = cost.min(*least);
        self.seen.insert(key, cost);
        let id = self.nodes.len();
        self.nodes.push(Node {
            at,
            dir,
            follow,
            cost,
            parent,
            passed,
        });
        self.open.push(Reverse((cost + rest, rest, id)));
    }

    /// Goes from node `id` straight to `to`, or as far as the first octagon and then both ways round it.
    fn go(&mut self, id: usize, to: Point2, follow: Option<Follow>) {
        let node = self.nodes[id];
        if to == node.at {
            if follow.is_some() {
                self.push(id, to, node.dir, follow);
            }
            return;
        }
        let dir = direction(node.at, to);
        if let (Some(a), Some(b)) = (node.dir, dir)
            && turn(a, b) > self.limits.turn
        {
            return;
        }
        let Some(hit) = self.view.block(self.mover, node.at, to, self.against) else {
            self.push(id, to, dir, follow);
            return;
        };
        let at = along(node.at, to, hit.step);
        let Some(side) = hit.side else {
            for exit in hit.oct.exits(node.at) {
                if exit != node.at && self.view.clear(self.mover, node.at, exit, self.against) {
                    self.push(id, exit, direction(node.at, exit), None);
                }
            }
            return;
        };
        // Diagonals meet diagonal sides on every other step only; the side goes through the last one.
        let oct = hit.oct.through(side, at);
        let dir = if at == node.at { node.dir } else { dir };
        let next = (side as u8 + 1) & 7;
        for (corner, ccw) in [(next, true), (side as u8, false)] {
            self.push(id, at, dir, Some(Follow { oct, corner, ccw }));
        }
    }

    fn way(&self, mut id: usize, reached: bool) -> Way {
        let mut points = vec![self.nodes[id].at];
        while self.nodes[id].parent != id {
            id = self.nodes[id].parent;
            points.push(self.nodes[id].at);
        }
        points.reverse();
        tidy(&mut points);
        Way {
            points,
            reached,
            closed: false,
        }
    }
}

/// Drops repeated points and points in the middle of a straight run.
pub fn tidy(points: &mut Vec<Point2>) {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len());
    for &p in points.iter() {
        if out.last() == Some(&p) {
            continue;
        }
        while let [.., a, b] = out[..]
            && direction(a, b).is_some()
            && direction(a, b) == direction(b, p)
        {
            out.pop();
        }
        out.push(p);
    }
    *points = out;
}

/// The way from `from` to `to`, or to the point nearest to it that was found. The start is taken as it is.
pub fn walk(
    view: &View<'_>,
    mover: &Mover<'_>,
    against: Against,
    from: Point2,
    to: Point2,
    posture: Posture,
    limits: Limits,
) -> Way {
    walk_beside(view, mover, against, from, to, posture, limits, &Sides::default())
}

/// [`walk`], passing the posts of `sides` on the side they ask for.
#[allow(clippy::too_many_arguments)]
pub fn walk_beside(
    view: &View<'_>,
    mover: &Mover<'_>,
    against: Against,
    from: Point2,
    to: Point2,
    posture: Posture,
    limits: Limits,
    sides: &Sides,
) -> Way {
    let mut search = Search::new(view, mover, against, (from, to), posture, limits, sides);
    loop {
        match search.step() {
            Step::On => {}
            Step::Reached(id) => return search.way(id, true),
            Step::Closed => {
                return Way {
                    closed: true,
                    ..search.way(search.nearest.1, false)
                };
            }
            Step::Spent => return search.way(search.nearest.1, false),
        }
    }
}

/// Places near `from` where all `movers` are clear (one per layer the copper is on), nearest first, at most
/// `count`: straight out of whatever is in the way, repeatedly.
pub fn clear_spots(
    view: &View<'_>,
    movers: &[Mover<'_>],
    against: Against,
    from: Point2,
    count: usize,
    reach: i64,
) -> Vec<Point2> {
    let mut open = BinaryHeap::from([Reverse((0, from))]);
    let mut seen = BTreeMap::from([(from, ())]);
    let mut out = Vec::new();
    let mut tried = 0;
    while let Some(Reverse((_, p))) = open.pop() {
        tried += 1;
        if tried > 96 || out.len() >= count {
            break;
        }
        let hit = movers.iter().find_map(|m| view.block(m, p, p, against));
        let Some(hit) = hit else {
            out.push(p);
            continue;
        };
        for exit in hit.oct.exits(p) {
            if steps(from, exit) <= reach && seen.insert(exit, ()).is_none() {
                open.push(Reverse((octile(from, exit), exit)));
            }
        }
    }
    out
}
