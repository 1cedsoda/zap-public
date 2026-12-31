//! The board as the router sees it: lines between fixed points, vias, everything that never moves, and a
//! grid of buckets per layer to find what is near.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};

use super::exact::{Oct, along, dist_sq, nearest_step, pt, steps};
use super::path::{CHORD_EXTRA, Path};
use super::shove::via_movers;
use super::view::{Against, Mover, View};
use super::{Copper, Kind, Line, LineId, Net, Outcome, Rules, Solid, SolidShape, Via, ViaId};
use crate::route::geom::{Shape, dist_sq_point_segment, point_in_polygon, segs_within};

/// The bucket size; a board larger than [`MAX_SIDE`] buckets gets larger ones.
const CELL: i64 = 1_000_000;
const MAX_SIDE: i64 = 256;
/// Diagonal copper longer than this is stored in pieces, so that its boxes stay small.
const PIECE: i64 = 4_000_000;
/// An octagon may lie this far outside its copper; what is farther off is walked around piece by piece.
const SNUG: i64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    Line(u32),
    Via(u32),
    Solid(u32),
    /// A line being drawn.
    Head(u32),
    /// The via at the end of the line being drawn.
    HeadVia,
}

#[derive(Clone, Copy, Debug)]
pub enum Form {
    Segment(Point2, Point2),
    /// A polygon of [`World::polygons`] its octagon fits well.
    Polygon(u32),
    /// Only the inside of a polygon; its outline is stored as segments.
    Inside(u32),
}

/// One piece of copper on one layer.
#[derive(Clone, Copy, Debug)]
pub struct Prim {
    pub form: Form,
    pub owner: Owner,
    pub movable: bool,
    /// Twice the radius around a segment, 0 for polygons.
    pub width: i64,
    pub copper: Copper,
    /// The octagon around the centre line or the polygon.
    hull: Oct,
}

fn bounds(points: &[Point2], grow: i64) -> (Point2, Point2) {
    let o = Oct::around(points);
    (pt(o.x.0 - grow, o.y.0 - grow), pt(o.x.1 + grow, o.y.1 + grow))
}

pub fn boxes_touch(a: (Point2, Point2), b: (Point2, Point2)) -> bool {
    a.0.x <= b.1.x && b.0.x <= a.1.x && a.0.y <= b.1.y && b.0.y <= a.1.y
}

impl Prim {
    pub fn segment(
        a: Point2,
        b: Point2,
        width: i64,
        owner: Owner,
        movable: bool,
        who: (Kind, Net, u64),
    ) -> Prim {
        let (min, max) = bounds(&[a, b], width / 2 + 1);
        Prim {
            form: Form::Segment(a, b),
            owner,
            movable,
            width,
            hull: Oct::around(&[a, b]),
            copper: Copper {
                kind: who.0,
                net: who.1,
                key: who.2,
                min,
                max,
            },
        }
    }

    /// Whether everything within `hull` is at least `r` away for certain.
    pub fn apart(&self, hull: &Oct, r: i64) -> bool {
        hull.apart(&self.hull, r)
    }

    /// Whether the centre line `a b` comes nearer than `r` to this copper's centre line or outline (exact).
    pub fn within(&self, world: &World, a: Point2, b: Point2, r: i64) -> bool {
        if Oct::around(&[a, b]).apart(&self.hull, r) {
            return false;
        }
        match self.form {
            Form::Segment(c, d) => segs_within(a, b, c, d, i128::from(r)),
            Form::Polygon(i) => world.polygons[i as usize].segment_within(a, b, Nm(r)),
            Form::Inside(i) => match &world.polygons[i as usize] {
                Shape::Polygon(ring) => point_in_polygon(a, ring),
                Shape::Segment { .. } => false,
            },
        }
    }

    /// Octagons that together hold everything nearer than `r`.
    pub fn octagons(&self, world: &World, r: i64) -> Vec<Oct> {
        match self.form {
            Form::Segment(a, b) => {
                let (dx, dy) = ((b.x.0 - a.x.0).abs(), (b.y.0 - a.y.0).abs());
                // The gap between a slanted segment and its octagon grows with the smaller of the two
                // distances to the next of the eight directions.
                let off = dx.min(dy).min((dx - dy).abs());
                let n = if off <= SNUG { 1 } else { (off / SNUG + 1).min(400) };
                let total = steps(a, b);
                (0..n)
                    .map(|i| {
                        Oct::around(&[along(a, b, total * i / n), along(a, b, total * (i + 1) / n)]).grown(r)
                    })
                    .collect()
            }
            Form::Polygon(i) | Form::Inside(i) => match &world.polygons[i as usize] {
                Shape::Polygon(ring) => vec![Oct::around(ring).grown(r)],
                Shape::Segment { a, b, .. } => vec![Oct::around(&[*a, *b]).grown(r)],
            },
        }
    }

    /// The squared distance from `p` to the centre line or the polygon, rounded down.
    pub fn dist_sq(&self, world: &World, p: Point2) -> i128 {
        match self.form {
            Form::Segment(a, b) => dist_sq_point_segment(p, a, b),
            Form::Polygon(i) | Form::Inside(i) => match &world.polygons[i as usize] {
                Shape::Polygon(ring) if !point_in_polygon(p, ring) => (0..ring.len())
                    .map(|k| dist_sq_point_segment(p, ring[k], ring[(k + 1) % ring.len()]))
                    .min()
                    .unwrap_or(0),
                _ => 0,
            },
        }
    }
}

/// The copper of `path` as primitives.
pub fn path_prims(path: &Path, width: i64, owner: Owner, movable: bool, who: (Kind, Net, u64)) -> Vec<Prim> {
    let points = path.points();
    let mut out = Vec::with_capacity(points.len());
    for (i, w) in points.windows(2).enumerate() {
        let width = if path.is_chord(i) {
            width + CHORD_EXTRA
        } else {
            width
        };
        let (dx, dy) = ((w[1].x.0 - w[0].x.0).abs(), (w[1].y.0 - w[0].y.0).abs());
        let n = if dx == dy { dx / PIECE + 1 } else { 1 };
        for k in 0..n {
            let (a, b) = (along(w[0], w[1], dx * k / n), along(w[0], w[1], dx * (k + 1) / n));
            let (a, b) = if n == 1 { (w[0], w[1]) } else { (a, b) };
            out.push(Prim::segment(a, b, width, owner, movable, who));
        }
    }
    if points.len() == 1 {
        out.push(Prim::segment(points[0], points[0], width, owner, movable, who));
    }
    out
}

/// The copper of a via per layer, and its hole on the layer after the last.
pub fn via_prims(via: &Via, at: Point2, owner: Owner, holes: usize) -> Vec<(usize, Prim)> {
    let who = (Kind::Via, via.net, via.key);
    let movable = !via.fixed;
    let mut out: Vec<(usize, Prim)> = (via.from.min(via.to)..=via.from.max(via.to))
        .map(|l| (l, Prim::segment(at, at, via.diameter.0, owner, movable, who)))
        .collect();
    out.push((holes, Prim::segment(at, at, via.drill.0, owner, movable, who)));
    out
}

/// A line of the world: a run of one track between two points that stay (a pad, a junction, a node with a
/// relation) or a via.
#[derive(Clone, Debug)]
pub struct Run {
    pub key: u64,
    pub part: u32,
    pub net: Net,
    pub layer: usize,
    pub width: i64,
    pub path: Path,
    pub fixed: bool,
    /// The vias at the two ends.
    pub ends: [Option<u32>; 2],
}

#[derive(Clone, Debug)]
struct Grid {
    prims: Vec<Prim>,
    cells: Vec<Vec<u32>>,
    /// The bucket each primitive's box begins in.
    first: Vec<(i64, i64)>,
}

/// The parts of a [`World`]: what the caller hands over.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    /// Copper layers, numbered from 0 in stack order.
    pub layers: usize,
    pub lines: Vec<Line>,
    pub vias: Vec<Via>,
    pub solids: Vec<Solid>,
}

/// An immutable board. A drag is always computed from it, never from the previous pointer position, so
/// neighbours spring back exactly; a commit makes a new one ([`World::with`]).
#[derive(Clone, Debug)]
pub struct World {
    pub(super) layers: usize,
    pub(super) runs: Vec<Run>,
    pub(super) vias: Vec<Via>,
    /// The lines that end on each via.
    pub(super) attached: Vec<Vec<u32>>,
    pub(super) polygons: Vec<Shape>,
    solids: Vec<Solid>,
    /// Copper per layer, then the holes, which keep their distance on every net.
    grids: Vec<Grid>,
    origin: Point2,
    cell: i64,
    side: (i64, i64),
}

impl World {
    /// The world of `parts`. Lines are cut where other copper of their net joins them (the end of another
    /// line, a via, a pad), so that a push never pulls a line off its junction; the pieces keep the key and
    /// are told apart by [`LineId::part`].
    pub fn new(parts: Parts) -> World {
        let runs = cut_at_joints(&parts);
        let mut corners: Vec<Point2> = Vec::new();
        for r in &runs {
            corners.extend(r.path.points());
        }
        corners.extend(parts.vias.iter().map(|v| v.at));
        for s in &parts.solids {
            match &s.shape {
                SolidShape::Segment { a, b, .. } => corners.extend([*a, *b]),
                SolidShape::Polygon(ring) => corners.extend(ring),
            }
        }
        if corners.is_empty() {
            corners.push(Point2::ORIGIN);
        }
        let (origin, far) = bounds(&corners, 0);
        let extent = (far.x.0 - origin.x.0).max(far.y.0 - origin.y.0);
        let cell = CELL.max(extent / MAX_SIDE + 1);
        let side = (
            (far.x.0 - origin.x.0) / cell + 1,
            (far.y.0 - origin.y.0) / cell + 1,
        );
        let cells = usize::try_from(side.0 * side.1).unwrap_or(1);
        let mut world = World {
            layers: parts.layers,
            runs: Vec::new(),
            attached: vec![Vec::new(); parts.vias.len()],
            polygons: Vec::new(),
            solids: Vec::new(),
            grids: vec![
                Grid {
                    prims: Vec::new(),
                    first: Vec::new(),
                    cells: vec![Vec::new(); cells]
                };
                parts.layers + 1
            ],
            vias: parts.vias,
            origin,
            cell,
            side,
        };
        for (i, solid) in parts.solids.iter().enumerate() {
            world.add_solid(i as u32, solid);
        }
        world.solids = parts.solids;
        for i in 0..world.vias.len() {
            let via = world.vias[i];
            for (layer, prim) in via_prims(&via, via.at, Owner::Via(i as u32), world.layers) {
                world.insert(layer, prim);
            }
        }
        let mut spots: BTreeMap<Point2, Vec<u32>> = BTreeMap::new();
        for (i, via) in (0u32..).zip(&world.vias) {
            spots.entry(via.at).or_default().push(i);
        }
        for run in runs {
            world.add_run(run, &spots);
        }
        for prim in world.grids.iter_mut().flat_map(|g| &mut g.prims) {
            if let Owner::Via(via) = prim.owner {
                prim.movable &= !world.vias[via as usize].fixed;
            }
        }
        world
    }

    fn add_run(&mut self, mut run: Run, spots: &BTreeMap<Point2, Vec<u32>>) {
        let id = self.runs.len() as u32;
        let ends = [run.path.first(), run.path.last()];
        for (slot, end) in run.ends.iter_mut().zip(ends) {
            let here = end.and_then(|p| spots.get(&p)).map_or(&[][..], Vec::as_slice);
            *slot = here.iter().copied().find(|v| {
                let v = &self.vias[*v as usize];
                v.net == run.net && (v.from.min(v.to)..=v.from.max(v.to)).contains(&run.layer)
            });
        }
        for via in run.ends.into_iter().flatten() {
            if !self.attached[via as usize].contains(&id) {
                self.attached[via as usize].push(id);
            }
            // A line that may not change holds its via.
            self.vias[via as usize].fixed |= run.fixed;
        }
        let who = (Kind::Track, run.net, run.key);
        for prim in path_prims(&run.path, run.width, Owner::Line(id), !run.fixed, who) {
            self.insert(run.layer, prim);
        }
        self.runs.push(run);
    }

    fn add_solid(&mut self, id: u32, solid: &Solid) {
        let who = (solid.kind, solid.net, solid.key);
        let owner = Owner::Solid(id);
        let mut prims = Vec::new();
        match &solid.shape {
            SolidShape::Segment { a, b, width } => {
                prims.push(Prim::segment(*a, *b, width.0, owner, false, who));
            }
            SolidShape::Polygon(ring) if ring.len() >= 3 => {
                let index = self.polygons.len() as u32;
                let shape = Shape::Polygon(ring.clone());
                let snug = Oct::around(ring)
                    .corners()
                    .iter()
                    .all(|c| shape.within(*c, Nm(SNUG)));
                self.polygons.push(shape);
                let (min, max) = bounds(ring, 0);
                let copper = Copper {
                    kind: solid.kind,
                    net: solid.net,
                    key: solid.key,
                    min,
                    max,
                };
                let form = if snug {
                    Form::Polygon(index)
                } else {
                    Form::Inside(index)
                };
                prims.push(Prim {
                    form,
                    owner,
                    movable: false,
                    width: 0,
                    hull: Oct::around(ring),
                    copper,
                });
                if !snug {
                    for i in 0..ring.len() {
                        let next = ring[(i + 1) % ring.len()];
                        prims.push(Prim::segment(ring[i], next, 0, owner, false, who));
                    }
                }
            }
            SolidShape::Polygon(_) => {}
        }
        let layers = self.layers;
        for &layer in solid.layers.iter().filter(|l| **l < layers) {
            for prim in &prims {
                self.insert(layer, *prim);
            }
        }
        if let Some(hole) = solid.hole {
            let prim = Prim::segment(hole.a, hole.b, hole.width.0, owner, false, who);
            self.insert(self.layers, prim);
        }
    }

    fn cell_of(&self, p: Point2) -> (i64, i64) {
        (
            ((p.x.0 - self.origin.x.0).div_euclid(self.cell)).clamp(0, self.side.0 - 1),
            ((p.y.0 - self.origin.y.0).div_euclid(self.cell)).clamp(0, self.side.1 - 1),
        )
    }

    fn insert(&mut self, layer: usize, prim: Prim) {
        let (lo, hi) = (self.cell_of(prim.copper.min), self.cell_of(prim.copper.max));
        let side = self.side.0;
        let Some(grid) = self.grids.get_mut(layer) else {
            return;
        };
        let id = grid.prims.len() as u32;
        grid.prims.push(prim);
        grid.first.push(lo);
        for y in lo.1..=hi.1 {
            for x in lo.0..=hi.0 {
                grid.cells[(y * side + x) as usize].push(id);
            }
        }
    }

    /// Calls `f` for every primitive on `layer` whose box touches the given one, each once, in a fixed order.
    pub fn near(&self, layer: usize, area: (Point2, Point2), mut f: impl FnMut(&Prim)) {
        let Some(grid) = self.grids.get(layer) else {
            return;
        };
        let (lo, hi) = (self.cell_of(area.0), self.cell_of(area.1));
        for y in lo.1..=hi.1 {
            for x in lo.0..=hi.0 {
                for &id in &grid.cells[(y * self.side.0 + x) as usize] {
                    let prim = &grid.prims[id as usize];
                    if !boxes_touch(area, (prim.copper.min, prim.copper.max)) {
                        continue;
                    }
                    // In several buckets: seen in the first one the two boxes share.
                    let first = grid.first[id as usize];
                    if (first.0.max(lo.0), first.1.max(lo.1)) == (x, y) {
                        f(prim);
                    }
                }
            }
        }
    }

    /// Whether `line` keeps its distance from the copper of all other nets.
    pub fn has_room(&self, rules: &dyn Rules, line: &Line) -> bool {
        let who = [(line.net, line.key)];
        let mover = Mover {
            kind: Kind::Track,
            layer: line.layer,
            width: line.width.0,
            who: &who,
            owner: None,
            touches: None,
        };
        let points: Vec<Point2> = line.path.iter().map(|v| v.at).collect();
        View::new(self, rules).path_clear(&mover, &points, Against::Everything)
    }

    /// Whether `via` keeps its distance on each of its layers and with its hole, and lies in no pad.
    pub fn has_room_for_via(&self, rules: &dyn Rules, via: &Via) -> bool {
        let who = [(via.net, via.key)];
        let (from, to) = (via.from, via.to);
        let movers = via_movers(from, to, via.diameter, via.drill, &who, None, self.layers);
        let view = View::new(self, rules);
        let mut movers = movers.iter();
        movers.all(|m| view.clear(m, via.at, via.at, Against::Everything))
    }
    /// Whether other copper of its net touches `line`: neither the tracks `own` nor what lies at `ends`.
    pub fn is_joined(&self, line: &Line, own: &BTreeSet<u64>, ends: [Point2; 2]) -> bool {
        let points: Vec<Point2> = line.path.iter().map(|v| v.at).collect();
        let mut found = false;
        self.near(line.layer, bounds(&points, line.width.0 / 2 + 1), |prim| {
            let of = &prim.copper;
            let is_own = of.kind == Kind::Track && own.contains(&of.key);
            if found || is_own || of.net.is_none() || of.net != line.net {
                return;
            }
            let near = |a, b, width: i64| prim.within(self, a, b, (width + prim.width + 1) / 2);
            let at_end = of.kind != Kind::Track && ends.iter().any(|p| near(*p, *p, 0));
            found = !at_end && points.windows(2).any(|w| near(w[0], w[1], line.width.0));
        });
        found
    }
    pub fn layers(&self) -> usize {
        self.layers
    }

    pub fn line_ids(&self) -> impl Iterator<Item = LineId> + '_ {
        self.runs.iter().map(|r| LineId {
            key: r.key,
            part: r.part,
        })
    }

    /// The line `id` as it lies in this world.
    pub fn line(&self, id: LineId) -> Option<Line> {
        let run = &self.runs[self.run_of(id)? as usize];
        Some(Line {
            key: run.key,
            net: run.net,
            layer: run.layer,
            width: Nm(run.width),
            path: run.path.vertices(),
            fixed: run.fixed,
        })
    }

    pub fn vias(&self) -> &[Via] {
        &self.vias
    }

    pub fn solids(&self) -> &[Solid] {
        &self.solids
    }
    pub(super) fn run_of(&self, id: LineId) -> Option<u32> {
        self.runs
            .iter()
            .position(|r| r.key == id.key && r.part == id.part)
            .map(|i| i as u32)
    }

    pub(super) fn via_of(&self, id: ViaId) -> Option<u32> {
        self.vias.iter().position(|v| v.key == id.0).map(|i| i as u32)
    }

    /// This board without the lines and vias of `nets`, to route them anew.
    pub fn without(&self, nets: &[u32]) -> World {
        let stays = |net: Net| net.is_none_or(|n| !nets.contains(&n));
        World::new(Parts {
            layers: self.layers,
            lines: self
                .line_ids()
                .filter_map(|id| self.line(id))
                .filter(|l| stays(l.net))
                .collect(),
            vias: self.vias.iter().filter(|v| stays(v.net)).copied().collect(),
            solids: self.solids.clone(),
        })
    }

    /// This board with `outcome` applied: new lines and vias added, pushed ones where they went. Pieces are
    /// numbered anew, since a new line may end on an old one.
    pub fn with(&self, outcome: &Outcome) -> World {
        let mut lines: Vec<Line> = Vec::new();
        for run in &self.runs {
            let id = LineId {
                key: run.key,
                part: run.part,
            };
            let moved = outcome.lines.iter().find(|(l, _)| *l == id);
            lines.push(Line {
                key: run.key,
                net: run.net,
                layer: run.layer,
                width: Nm(run.width),
                path: moved.map_or_else(|| run.path.vertices(), |(_, path)| path.clone()),
                fixed: run.fixed,
            });
        }
        lines.extend(outcome.heads.iter().cloned());
        let mut vias = self.vias.clone();
        for via in &mut vias {
            if let Some((_, at)) = outcome.moved_vias.iter().find(|(id, _)| id.0 == via.key) {
                via.at = *at;
            }
        }
        vias.extend(outcome.via);
        World::new(Parts {
            layers: self.layers,
            lines,
            vias,
            solids: self.solids.clone(),
        })
    }
}

/// A place where copper joins a line of its net.
struct Joint {
    at: Point2,
    layers: (usize, usize),
    /// The joint is a pad: any line through its copper joins it.
    pad: Option<(Shape, (Point2, Point2))>,
}

fn joints(parts: &Parts) -> BTreeMap<u32, Vec<Joint>> {
    let mut out: BTreeMap<u32, Vec<Joint>> = BTreeMap::new();
    for line in &parts.lines {
        let Some(net) = line.net else { continue };
        for end in [line.path.first(), line.path.last()].into_iter().flatten() {
            out.entry(net).or_default().push(Joint {
                at: end.at,
                layers: (line.layer, line.layer),
                pad: None,
            });
        }
    }
    for via in &parts.vias {
        let Some(net) = via.net else { continue };
        out.entry(net).or_default().push(Joint {
            at: via.at,
            layers: (via.from.min(via.to), via.from.max(via.to)),
            pad: None,
        });
    }
    for solid in parts.solids.iter().filter(|s| s.kind == Kind::Pad) {
        let Some(net) = solid.net else { continue };
        let (shape, area) = match &solid.shape {
            SolidShape::Segment { a, b, width } => (
                Shape::Segment {
                    a: *a,
                    b: *b,
                    half_width: Nm(width.0 / 2),
                },
                bounds(&[*a, *b], width.0 / 2),
            ),
            SolidShape::Polygon(ring) if ring.len() >= 3 => (Shape::Polygon(ring.clone()), bounds(ring, 0)),
            SolidShape::Polygon(_) => continue,
        };
        for &layer in &solid.layers {
            out.entry(net).or_default().push(Joint {
                at: area.0.midpoint(area.1),
                layers: (layer, layer),
                pad: Some((shape.clone(), area)),
            });
        }
    }
    out
}

fn cut_at_joints(parts: &Parts) -> Vec<Run> {
    let joints = joints(parts);
    let mut count: BTreeMap<u64, u32> = BTreeMap::new();
    let mut out = Vec::new();
    for line in &parts.lines {
        let mut open = vec![Path::new(&line.path)];
        let mut done = Vec::new();
        let near = line
            .net
            .and_then(|n| joints.get(&n))
            .map_or(&[][..], Vec::as_slice);
        // A line of no length joins nothing.
        if line.path.iter().all(|v| v.at == line.path[0].at) {
            continue;
        }
        while let Some(path) = open.pop() {
            match cut(&path, line, near) {
                Some((a, b)) => open.extend([b, a]),
                None => done.push(path),
            }
        }
        for path in done {
            let part = count.entry(line.key).or_default();
            out.push(Run {
                key: line.key,
                part: *part,
                net: line.net,
                layer: line.layer,
                width: line.width.0,
                path,
                fixed: line.fixed,
                ends: [None, None],
            });
            *part += 1;
        }
    }
    out
}

/// The first cut a joint makes in `path`.
fn cut(path: &Path, line: &Line, joints: &[Joint]) -> Option<(Path, Path)> {
    let points = path.points();
    let ends = [path.first()?, path.last()?];
    let area = bounds(points, line.width.0 / 2);
    let reach = i128::from(line.width.0 / 2);
    for joint in joints {
        if !(joint.layers.0..=joint.layers.1).contains(&line.layer) || ends.contains(&joint.at) {
            continue;
        }
        let hit = |i: usize| match &joint.pad {
            Some((shape, _)) => shape.segment_within(points[i], points[i + 1], Nm(1)),
            None => dist_sq_point_segment(joint.at, points[i], points[i + 1]) <= reach * reach,
        };
        match &joint.pad {
            Some((shape, pad)) => {
                if !boxes_touch(area, *pad) || ends.iter().any(|e| shape.within(*e, Nm(1))) {
                    continue;
                }
            }
            None => {
                // Next to an end the line is joined there already.
                if !boxes_touch(area, (joint.at, joint.at))
                    || ends.iter().any(|e| dist_sq(*e, joint.at) <= reach * reach)
                {
                    continue;
                }
            }
        }
        let nearest = (0..points.len() - 1)
            .filter(|i| hit(*i))
            .min_by_key(|i| (dist_sq_point_segment(joint.at, points[*i], points[i + 1]), *i));
        if let Some(i) = nearest {
            let at = along(
                points[i],
                points[i + 1],
                nearest_step(joint.at, points[i], points[i + 1]),
            );
            if let Some(parts) = path.split(i, at) {
                return Some(parts);
            }
        }
    }
    None
}
