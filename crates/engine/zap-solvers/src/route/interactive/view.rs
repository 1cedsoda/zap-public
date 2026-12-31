//! The board during one drag: the world, over it the copper that has moved or is new, and the questions the
//! searches ask about both.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;

use zap_base::num::{Nm, Point2};

use super::exact::{Oct, along, crosses, dist_sq, steps};
use super::path::Path;
use super::world::{Owner, Prim, World, boxes_touch, path_prims, via_prims};
use super::{Conflict, Copper, Kind, Net, Rules, Via};
use crate::route::geom::point_in_polygon;

/// Long lines are tested in pieces, from the near end.
const CHUNK: i64 = 3_000_000;

/// What is being placed: copper of one width on one layer, for one net or for all nets of a bundle.
#[derive(Clone, Copy, Debug)]
pub struct Mover<'a> {
    pub kind: Kind,
    pub layer: usize,
    pub width: i64,
    /// `(net, key)` of each line the copper stands for.
    pub who: &'a [(Net, u64)],
    pub owner: Option<Owner>,
    /// What a group may touch although only one of its lines is on that net; `None` is all copper of its nets.
    pub touches: Option<&'a [Owner]>,
}

/// Which copper counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Against {
    Everything,
    /// Not what can still be pushed.
    Settled,
}

#[derive(Clone, Debug)]
struct Item {
    settled: bool,
    prims: Rc<[(usize, Prim)]>,
    area: (Point2, Point2),
}

const REPLACED: u8 = 1;
const HARD: u8 = 2;

#[derive(Clone)]
pub struct View<'a> {
    pub world: &'a World,
    pub rules: &'a dyn Rules,
    over: BTreeMap<Owner, Item>,
    pub paths: BTreeMap<u32, Path>,
    pub spots: BTreeMap<u32, Point2>,
    line_flags: Vec<u8>,
    via_flags: Vec<u8>,
    /// What is left of [`super::Options::effort`], shared by all copies made during one drag.
    effort: Rc<Cell<usize>>,
}

/// What stops a line: where it has to stop, and the octagon in the way.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub step: i64,
    /// The side of the octagon the line would enter through; `None` when it starts inside.
    pub side: Option<usize>,
    pub oct: Oct,
}

fn area_of(prims: &[(usize, Prim)]) -> (Point2, Point2) {
    let points: Vec<Point2> = prims
        .iter()
        .flat_map(|(_, p)| [p.copper.min, p.copper.max])
        .collect();
    if points.is_empty() {
        return (Point2::ORIGIN, Point2::ORIGIN);
    }
    let o = Oct::around(&points);
    (
        Point2::new(Nm(o.x.0), Nm(o.y.0)),
        Point2::new(Nm(o.x.1), Nm(o.y.1)),
    )
}

fn span(a: Point2, b: Point2, grow: i64) -> (Point2, Point2) {
    (
        Point2::new(Nm(a.x.0.min(b.x.0) - grow), Nm(a.y.0.min(b.y.0) - grow)),
        Point2::new(Nm(a.x.0.max(b.x.0) + grow), Nm(a.y.0.max(b.y.0) + grow)),
    )
}

impl<'a> View<'a> {
    pub fn new(world: &'a World, rules: &'a dyn Rules) -> View<'a> {
        View {
            world,
            rules,
            over: BTreeMap::new(),
            paths: BTreeMap::new(),
            spots: BTreeMap::new(),
            line_flags: vec![0; world.runs.len()],
            via_flags: vec![0; world.vias.len()],
            effort: Rc::new(Cell::new(usize::MAX)),
        }
    }

    /// Sets how many points the searches from here on may expand together.
    pub fn allow(&self, effort: usize) {
        self.effort.set(effort);
    }

    /// Takes one point from the effort; `false` when none is left.
    pub fn spend(&self) -> bool {
        let left = self.effort.get();
        self.effort.set(left.saturating_sub(1));
        left > 0
    }

    pub fn exhausted(&self) -> bool {
        self.effort.get() == 0
    }

    fn flag(&mut self, owner: Owner, bit: u8, on: bool) {
        let slot = match owner {
            Owner::Line(i) => self.line_flags.get_mut(i as usize),
            Owner::Via(i) => self.via_flags.get_mut(i as usize),
            _ => None,
        };
        if let Some(slot) = slot {
            *slot = if on { *slot | bit } else { *slot & !bit };
        }
    }

    fn has(&self, owner: Owner, bit: u8) -> bool {
        match owner {
            Owner::Line(i) => self.line_flags[i as usize] & bit != 0,
            Owner::Via(i) => self.via_flags[i as usize] & bit != 0,
            _ => false,
        }
    }

    /// From now on `owner` counts as something that never moves.
    pub fn harden(&mut self, owner: Owner) {
        self.flag(owner, HARD, true);
    }

    /// Takes over what `other` found to be immovable.
    pub fn harden_like(&mut self, other: &View<'_>) {
        for (mine, theirs) in self.line_flags.iter_mut().zip(&other.line_flags) {
            *mine |= theirs & HARD;
        }
        for (mine, theirs) in self.via_flags.iter_mut().zip(&other.via_flags) {
            *mine |= theirs & HARD;
        }
    }

    pub fn is_hard(&self, owner: Owner) -> bool {
        match owner {
            Owner::Line(i) => self.has(owner, HARD) || self.world.runs[i as usize].fixed,
            Owner::Via(i) => self.has(owner, HARD) || self.world.vias[i as usize].fixed,
            _ => true,
        }
    }

    pub fn is_settled(&self, owner: Owner) -> bool {
        self.over.get(&owner).is_some_and(|i| i.settled)
    }

    fn put(&mut self, owner: Owner, settled: bool, prims: Vec<(usize, Prim)>) {
        self.flag(owner, REPLACED, true);
        let area = area_of(&prims);
        let prims = prims.into();
        self.over.insert(owner, Item { settled, prims, area });
    }

    pub fn put_line(&mut self, line: u32, path: Path, settled: bool) {
        let run = &self.world.runs[line as usize];
        let who = (Kind::Track, run.net, run.key);
        let layer = run.layer;
        let prims = path_prims(&path, run.width, Owner::Line(line), true, who);
        self.put(
            Owner::Line(line),
            settled,
            prims.into_iter().map(|p| (layer, p)).collect(),
        );
        self.paths.insert(line, path);
    }

    /// Puts a line back where the world has it.
    pub fn restore_line(&mut self, line: u32) {
        self.over.remove(&Owner::Line(line));
        self.paths.remove(&line);
        self.flag(Owner::Line(line), REPLACED, false);
    }

    pub fn unsettle(&mut self, owner: Owner) {
        if let Some(item) = self.over.get_mut(&owner) {
            item.settled = false;
        }
    }

    pub fn put_via(&mut self, via: u32, at: Point2) {
        let prims = via_prims(
            &self.world.vias[via as usize],
            at,
            Owner::Via(via),
            self.world.layers,
        );
        self.put(Owner::Via(via), true, prims);
        self.spots.insert(via, at);
    }

    pub fn put_head(&mut self, index: u32, path: &Path, mover: &Mover<'_>) {
        let (net, key) = mover.who.first().copied().unwrap_or((None, 0));
        let who = (Kind::Track, net, key);
        let prims = path_prims(path, mover.width, Owner::Head(index), false, who);
        let layer = mover.layer;
        self.put(
            Owner::Head(index),
            true,
            prims.into_iter().map(|p| (layer, p)).collect(),
        );
    }

    pub fn put_head_via(&mut self, via: &Via) {
        let prims = via_prims(via, via.at, Owner::HeadVia, self.world.layers);
        self.put(Owner::HeadVia, true, prims);
    }

    pub fn path(&self, line: u32) -> &Path {
        self.paths
            .get(&line)
            .unwrap_or(&self.world.runs[line as usize].path)
    }

    pub fn spot(&self, via: u32) -> Point2 {
        self.spots
            .get(&via)
            .copied()
            .unwrap_or(self.world.vias[via as usize].at)
    }

    /// The copper of what has been put over the world.
    pub fn prims_of(&self, owner: Owner) -> &[(usize, Prim)] {
        self.over.get(&owner).map_or(&[], |i| &i.prims[..])
    }

    pub fn settled(&self) -> impl Iterator<Item = Owner> + '_ {
        self.over.iter().filter(|(_, i)| i.settled).map(|(o, _)| *o)
    }

    /// Every primitive on `layer` that counts and whose box touches `area`.
    pub fn near(&self, layer: usize, area: (Point2, Point2), against: Against, mut f: impl FnMut(&Prim)) {
        self.world.near(layer, area, |prim| {
            let owner = prim.owner;
            if self.has(owner, REPLACED)
                || (against == Against::Settled && prim.movable && !self.has(owner, HARD))
            {
                return;
            }
            f(prim);
        });
        for (owner, item) in &self.over {
            if !boxes_touch(area, item.area)
                || (against == Against::Settled && !item.settled && !self.is_hard(*owner))
            {
                continue;
            }
            for (l, prim) in item.prims.iter() {
                if *l == layer && boxes_touch(area, (prim.copper.min, prim.copper.max)) {
                    f(prim);
                }
            }
        }
    }

    /// The gap the rules ask for between a mover's piece and `prim`; `None` when they may touch.
    pub fn gap(&self, m: &Mover<'_>, area: (Point2, Point2), prim: &Prim) -> Option<i64> {
        if m.owner == Some(prim.owner) {
            return None;
        }
        let holes = m.layer == self.world.layers;
        if prim.copper.kind == Kind::NoVias {
            return (m.kind == Kind::Via).then_some(0);
        }
        let same = |(net, _): &(Net, u64)| net.is_some() && *net == prim.copper.net;
        let touches = m.touches.is_none_or(|t| t.contains(&prim.owner));
        if !holes && touches && m.who.iter().any(same) {
            // A pushed via does not end up in a pad of its own net.
            return (m.kind == Kind::Via && prim.copper.kind == Kind::Pad).then_some(0);
        }
        m.who
            .iter()
            .filter(|w| holes || !same(w))
            .map(|&(net, key)| {
                let copper = Copper {
                    kind: m.kind,
                    net,
                    key,
                    min: area.0,
                    max: area.1,
                };
                if holes {
                    self.rules.hole_to_hole(&copper, &prim.copper).0
                } else {
                    self.rules.clearance(&copper, &prim.copper, m.layer).0
                }
            })
            .max()
    }

    /// How far apart the centre lines have to be; `None` when they may touch.
    pub fn need(&self, m: &Mover<'_>, area: (Point2, Point2), prim: &Prim) -> Option<i64> {
        Some(self.gap(m, area, prim)? + (m.width + prim.width + 1) / 2)
    }

    /// Calls `f` with every primitive the centre line `a b` comes too close to, and the distance needed.
    pub fn violations(
        &self,
        m: &Mover<'_>,
        a: Point2,
        b: Point2,
        against: Against,
        mut f: impl FnMut(&Prim, i64),
    ) {
        let copper = span(a, b, m.width / 2 + 1);
        let most = self.rules.max_clearance().0;
        let area = span(a, b, m.width / 2 + 2 + most);
        let hull = Oct::around(&[a, b]);
        self.near(m.layer, area, against, |prim| {
            // Most of what a box holds lies apart along x, y or a diagonal: cheaper than a rule or a distance.
            if prim.apart(&hull, most + (m.width + prim.width + 1) / 2) {
                return;
            }
            if let Some(need) = self.need(m, copper, prim)
                && prim.within(self.world, a, b, need)
            {
                f(prim, need);
            }
        });
    }

    pub fn clear(&self, m: &Mover<'_>, a: Point2, b: Point2, against: Against) -> bool {
        self.block(m, a, b, against).is_none()
    }

    pub fn path_clear(&self, m: &Mover<'_>, points: &[Point2], against: Against) -> bool {
        points.windows(2).all(|w| self.clear(m, w[0], w[1], against))
    }

    /// The first thing in the way from `a` to `b`.
    pub fn block(&self, m: &Mover<'_>, a: Point2, b: Point2, against: Against) -> Option<Block> {
        let total = steps(a, b);
        let mut from = 0;
        loop {
            let to = (from + CHUNK).min(total);
            let (p, q) = (along(a, b, from), along(a, b, to));
            let mut best: Option<Block> = None;
            self.violations(m, p, q, against, |prim, need| {
                let mut octagons = prim.octagons(self.world, need);
                if octagons.len() > 1 {
                    // Of a slanted segment only the pieces the line runs into count.
                    let whole = octagons.iter().copied().reduce(Oct::hull);
                    octagons.retain(|o| oct_meets(o, p, q));
                    if octagons.is_empty() {
                        octagons.extend(whole);
                    }
                }
                for oct in octagons {
                    let (step, side) = oct.entry(p, q);
                    if best.is_none_or(|b| (step, side.is_some(), oct) < (b.step, b.side.is_some(), b.oct)) {
                        best = Some(Block { step, side, oct });
                    }
                }
            });
            if let Some(mut hit) = best {
                hit.step += from;
                return Some(hit);
            }
            if to >= total {
                return None;
            }
            from = to;
        }
    }

    /// Whether the ring holds no foreign copper that counts: a line may move across it without changing
    /// sides with anything.
    pub fn nothing_inside(&self, m: &Mover<'_>, ring: &[Point2], against: Against) -> bool {
        if ring.len() < 3 {
            return true;
        }
        let o = Oct::around(ring);
        let area = (
            Point2::new(Nm(o.x.0), Nm(o.y.0)),
            Point2::new(Nm(o.x.1), Nm(o.y.1)),
        );
        let mut free = true;
        self.near(m.layer, area, against, |prim| {
            if free && self.gap(m, area, prim).is_some() {
                let center = prim.copper.min.midpoint(prim.copper.max);
                free = !point_in_polygon(center, ring);
            }
        });
        free
    }

    /// Everything the path comes too close to, each other owner once per layer, for display.
    pub fn conflicts(&self, m: &Mover<'_>, points: &[Point2], head: Option<usize>, out: &mut Vec<Conflict>) {
        let mut seen: BTreeMap<Owner, Conflict> = BTreeMap::new();
        let single = [points[0], points[0]];
        let pieces: Vec<&[Point2]> = if points.len() == 1 {
            vec![&single[..]]
        } else {
            points.windows(2).collect()
        };
        for w in pieces {
            self.violations(m, w[0], w[1], Against::Everything, |prim, need| {
                seen.entry(prim.owner).or_insert(Conflict {
                    head,
                    with: prim.copper,
                    layer: m.layer,
                    need: Nm(need - (m.width + prim.width + 1) / 2),
                });
            });
        }
        out.extend(seen.into_values());
    }

    /// Whether the way from `a` to `b` crosses the board outline.
    pub fn leaves_board(&self, a: Point2, b: Point2) -> bool {
        let mut out = false;
        for layer in 0..self.world.layers {
            self.world.near(layer, span(a, b, 1), |prim| {
                if let super::world::Form::Segment(c, d) = prim.form {
                    out |= prim.copper.kind == Kind::Edge && crosses(a, b, c, d);
                }
            });
        }
        out
    }
}

/// Whether the segment passes through the octagon (its closed sides excluded).
fn oct_meets(o: &Oct, a: Point2, b: Point2) -> bool {
    let n = steps(a, b).max(1);
    let (step, _) = o.entry(a, b);
    let p = along(a, b, (step + 1).min(n));
    let inside = |p: Point2| {
        let (s, d) = (p.x.0 + p.y.0, p.x.0 - p.y.0);
        o.x.0 <= p.x.0
            && p.x.0 <= o.x.1
            && o.y.0 <= p.y.0
            && p.y.0 <= o.y.1
            && o.sum.0 <= s
            && s <= o.sum.1
            && o.diff.0 <= d
            && d <= o.diff.1
    };
    inside(p)
}

/// The end of `points` that lies on `spot`.
pub fn end_at(points: &[Point2], spot: Point2) -> Option<bool> {
    let (first, last) = (points.first()?, points.last()?);
    if dist_sq(*first, spot) == 0 {
        return Some(false);
    }
    (dist_sq(*last, spot) == 0).then_some(true)
}
