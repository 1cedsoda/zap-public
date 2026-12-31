//! The geometry of the rules: every [`Measure`] over the [`Elements`] of a board. The rules written in Zap say what a
//! place means.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_geom::board::apart::Prepared;
use zap_geom::board::copper::{CopperGeometry, CopperSource};
use zap_geom::board::current::{NetDrop, NetFlow};
use zap_geom::board::distances::{self, Distances};
use zap_geom::board::joins::{Group, Terminal, copper_groups};
use zap_geom::board::measure::{
    AssemblyMeasure, Extent, Item, Measure, Measured, Owner, Piece, Said, Spot, StackRule, StatedKind,
};
use zap_geom::board::relation::ROUNDING;
use zap_geom::board::signal::LineModel;
use zap_geom::board::zones::TOLERANCE;
use zap_geom::board::{Board, Footprints};
use zap_geom::poly::{Rect, Shape, clearance_violation, core_of, half_of, width_issues};
use zap_geom::stack::StackFab;
use zap_model::{BoardLayout, Design, Path};

use super::apart::{self, Ground};
use super::assembly;
use super::bodies::{self, Bodies};
use super::elements::{self, Copper, Elements};
use super::facing;
use super::index::{Grid, grow, touch};
use super::slits;
use super::stack;

/// Grid cells of 2 mm: a few pads or track segments each on a typical board.
pub(super) const CELL: Nm = Nm(2_000_000);

/// A laid out board that answers the rules.
pub struct Laid<'a> {
    design: &'a Design,
    pub(super) board: &'a Board,
    pub(super) layout: &'a BoardLayout,
    footprints: &'a Footprints,
    elements: OnceCell<Elements>,
    /// The limits of the fab beyond its profile.
    process: Option<&'a StackFab>,
    stack: OnceCell<Vec<(StackRule, Spot)>>,
    /// What tells the impedance and delay of a cross-section; without it lines have none.
    pub(super) lines: Option<&'a dyn LineModel>,
    pub(super) signal: super::signal::Known,
    /// What was solved already, for whoever asks again.
    pub(super) flows: std::cell::RefCell<BTreeMap<NetFlow, std::sync::Arc<NetDrop>>>,
    bodies: OnceCell<Bodies>,
    groups: OnceCell<BTreeMap<String, Vec<Group>>>,
    /// What voltages ask for, and the ground the copper lies on.
    distances: OnceCell<Option<(Distances, Prepared, Shape)>>,
    assembled: OnceCell<Vec<assembly::Part>>,
    /// Two services that ask the same get the same answer.
    asked: std::cell::RefCell<Vec<(AssemblyMeasure, Vec<Spot>)>>,
}

impl<'a> Laid<'a> {
    pub fn new(
        design: &'a Design,
        board: &'a Board,
        layout: &'a BoardLayout,
        footprints: &'a Footprints,
    ) -> Laid<'a> {
        Laid {
            design,
            board,
            layout,
            footprints,
            elements: OnceCell::new(),
            process: None,
            stack: OnceCell::new(),
            lines: None,
            signal: super::signal::Known::default(),
            flows: std::cell::RefCell::default(),
            bodies: OnceCell::new(),
            groups: OnceCell::new(),
            distances: OnceCell::new(),
            assembled: OnceCell::new(),
            asked: std::cell::RefCell::default(),
        }
    }

    /// Judges stackup, vias and bends by the limits of a process, too.
    #[must_use]
    pub fn made_by(self, process: Option<&'a StackFab>) -> Laid<'a> {
        Laid { process, ..self }
    }

    /// Judges signals by what `lines` says of their cross-sections.
    #[must_use]
    pub fn with_lines(self, lines: &'a dyn LineModel) -> Laid<'a> {
        Laid {
            lines: Some(lines),
            ..self
        }
    }

    fn bodies(&self) -> &Bodies {
        self.bodies.get_or_init(|| {
            bodies::judge(
                self.design,
                self.board,
                self.layout,
                self.footprints,
                self.elements(),
            )
        })
    }

    pub(super) fn groups(&self) -> &BTreeMap<String, Vec<Group>> {
        self.groups
            .get_or_init(|| copper_groups(self.design, self.board, self.footprints))
    }

    fn too_close(&self) -> Vec<Spot> {
        let known = self.distances.get_or_init(|| {
            let distances = Distances::of(self.layout, self.design, self.board, self.footprints)?;
            let body = distances::body(self.design, self.board, self.footprints);
            let outline = Shape::polygon(&self.board.outline.outer).unwrap_or_else(|_| Shape::empty());
            Some((distances, Prepared::new(&body), outline))
        });
        let Some((distances, body, outline)) = known else {
            return Vec::new();
        };
        apart::too_close(self.elements(), self.board, distances, &Ground { body, outline })
    }
    /// The nets whose pads neither copper nor a part joins.
    fn open_nets(&self) -> Vec<Spot> {
        let e = self.elements();
        let pads = e.copper.iter().filter_map(|c| Some((c.terminal.as_ref()?, c)));
        let pads: BTreeMap<&Terminal, &Copper> = pads.collect();
        let netlist = self.design.netlist();
        let mut out = Vec::new();
        for (net, groups) in self.groups() {
            let groups: Vec<&Group> = groups.iter().filter(|g| !g.terminals.is_empty()).collect();
            if groups.len() < 2 || netlist.net(net).is_none() {
                continue;
            }
            let mut parent: Vec<usize> = (0..groups.len()).collect();
            let mut first: BTreeMap<&Path, usize> = BTreeMap::new();
            for (i, group) in groups.iter().enumerate() {
                for terminal in group.terminals.iter().filter(|t| e.joined.contains(&t.pin)) {
                    let with = *first.entry(&terminal.pin).or_insert(i);
                    unite(&mut parent, with, i);
                }
            }
            let mut pieces: BTreeMap<usize, Vec<&Copper>> = BTreeMap::new();
            for (i, group) in groups.iter().enumerate() {
                let piece = pieces.entry(find(&mut parent, i)).or_default();
                piece.extend(group.terminals.iter().filter_map(|t| pads.get(t).copied()));
            }
            let mut pieces: Vec<Vec<&Copper>> = pieces.into_values().collect();
            pieces.sort_by_key(Vec::len);
            let Some((_, smaller)) = pieces.split_last().filter(|(_, smaller)| !smaller.is_empty()) else {
                continue;
            };
            let at = smaller
                .iter()
                .flatten()
                .map(|c| c.bbox)
                .reduce(|a, b| union_box(&a, &b));
            let items = pieces
                .iter()
                .flatten()
                .map(|c| item(self.board, &c.owner, Some(net)));
            out.push(Spot {
                count: pieces.len(),
                ..spot(items.collect(), at, None, Nm::ZERO, Nm::ZERO)
            });
        }
        out
    }

    /// Areas, or pieces of them, that hang together with no pad and that no zone keeps on purpose.
    fn islands(&self) -> Vec<Spot> {
        let kept = |index: &usize| match self.board.copper.get(*index).and_then(|c| c.by.statement()) {
            Some(CopperSource::Zone(zone)) => self.layout.zones.get(zone).is_some_and(|z| z.keep_islands),
            _ => false,
        };
        let mut out = Vec::new();
        for (net, groups) in self.groups() {
            // A net with no pad on the board has nothing to be apart from.
            if groups.iter().all(|g| g.terminals.is_empty()) {
                continue;
            }
            for group in groups.iter().filter(|g| g.terminals.is_empty()) {
                let areas: Vec<(usize, usize)> =
                    group.areas.iter().filter(|(i, _)| !kept(i)).copied().collect();
                let Some((first, _)) = areas.first() else { continue };
                let bounds = areas.iter().filter_map(|(index, piece)| {
                    let CopperGeometry::Area(shape) = &self.board.copper.get(*index)?.geometry else {
                        return None;
                    };
                    Shape::polygon(shape.polygons().get(*piece)?.outer().points())
                        .ok()?
                        .bbox()
                });
                let at = bounds.reduce(|a, b| union_box(&a, &b));
                let owners: BTreeSet<usize> = areas.iter().map(|(index, _)| *index).collect();
                let items = owners
                    .into_iter()
                    .map(|index| item(self.board, &Owner::Copper { index, track: false }, Some(net)));
                let layer = self.board.copper.get(*first).map(|c| c.layer);
                out.push(spot(items.collect(), at, layer, Nm::ZERO, Nm::ZERO));
            }
        }
        out
    }
    pub(super) fn elements(&self) -> &Elements {
        self.elements
            .get_or_init(|| elements::collect(self.design, self.board, self.footprints))
    }
}

impl std::fmt::Debug for Laid<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Laid").finish_non_exhaustive()
    }
}

impl Measured for Laid<'_> {
    fn spots(&self, measure: Measure) -> Vec<Spot> {
        let (e, board) = (self.elements(), self.board);
        match measure {
            Measure::CopperGaps { .. }
            | Measure::NarrowCopper { .. }
            | Measure::SmallHoles { .. }
            | Measure::ThinRings { .. }
            | Measure::RinglessVias
            | Measure::OneLayerVias
            | Measure::HoleGaps { .. }
            | Measure::HoleCopper { .. }
            | Measure::EdgeGaps { .. }
            | Measure::OutsideBoard => answer(e, board, measure),
            Measure::MaskGaps { below } => mask_gaps(e, board, below),
            Measure::ThinSilk { below } => thin_silk(e, below),
            Measure::Slits { of, below } => slits::find(e, board, of, below),
            Measure::SilkOnMask { below } => silk_on_mask(e, below),
            Measure::CourtyardOverlaps => courtyard_overlaps(e, board),
            Measure::OpenNets => self.open_nets(),
            Measure::Islands => self.islands(),
            Measure::LooseEnds => loose_ends(e, board),
            Measure::EmptyZones => empty_zones(self.layout, board),
            Measure::PourGaps { beyond } => pour_gaps(e, self.layout, board, beyond),
            Measure::TooClose => self.too_close(),
            Measure::BodyCollisions => self.bodies().collisions.clone(),
            Measure::BodyGaps => self.bodies().gaps.clone(),
            Measure::TallParts => self.bodies().tall.clone(),
            Measure::Stack(rule) => {
                let all = self.stack.get_or_init(|| stack::faults(e, board, self.process));
                all.iter()
                    .filter(|(r, _)| *r == rule)
                    .map(|(_, s)| s.clone())
                    .collect()
            }
            Measure::Stated {
                width,
                clearance,
                drill,
            } => stated(self.layout, width, clearance, Some(drill)),
            Measure::Assembly(asked) => {
                let parts = self
                    .assembled
                    .get_or_init(|| assembly::parts(self.design, board, self.footprints));
                if let Some((_, known)) = self.asked.borrow().iter().find(|(a, _)| *a == asked) {
                    return known.clone();
                }
                let found = assembly::spots(asked, parts, e, board, &self.layout.break_lines);
                self.asked.borrow_mut().push((asked, found.clone()));
                found
            }
        }
    }

    fn extent(&self) -> Extent {
        Extent {
            break_lines: self.layout.break_lines.len(),
            scores: self.board.scores.len(),
            ..extent(self.board)
        }
    }

    fn close_pieces(&self, within: Nm) -> Vec<(Piece, Piece)> {
        close_pieces_of(self.elements(), self.board, within)
    }
}

pub(super) fn extent(board: &Board) -> Extent {
    let of = |value: fn(&Point2) -> i64| {
        let values = board.outline.outer.iter().map(value);
        let (low, high) = (values.clone().min(), values.max());
        Nm(high.zip(low).map_or(0, |(high, low)| high - low))
    };
    Extent {
        width: of(|p| p.x.0),
        height: of(|p| p.y.0),
        thickness: board.stackup.thickness(),
        copper_layers: board.stackup.copper().len(),
        break_lines: 0,
        scores: 0,
    }
}

/// The measures of copper and holes, which need no more than the elements; none for the others.
pub(super) fn answer(e: &Elements, board: &Board, measure: Measure) -> Vec<Spot> {
    match measure {
        Measure::CopperGaps { below } => copper_gaps(e, board, below),
        Measure::NarrowCopper { below } => narrow_copper(e, board, below, |_| true),
        Measure::SmallHoles { pad, via } => small_holes(e, board, pad, via),
        Measure::ThinRings { pad, via } => {
            let mut out = thin_pad_rings(e, board, pad);
            out.extend(thin_via_rings(board, via));
            out
        }
        Measure::RinglessVias => faulty_vias(board, true),
        Measure::OneLayerVias => faulty_vias(board, false),
        Measure::HoleGaps { below, vias } => hole_gaps(e, board, below, vias),
        Measure::HoleCopper { below } => hole_copper(e, board, below),
        Measure::EdgeGaps { below } => edge_gaps(e, board, below),
        Measure::OutsideBoard => e.edge(board).map_or_else(Vec::new, |edge| edge.outside(board)),
        _ => Vec::new(),
    }
}

pub(super) fn close_pieces_of(e: &Elements, board: &Board, within: Nm) -> Vec<(Piece, Piece)> {
    let mut out = Vec::new();
    for (i, j) in close(e, within, |_, _| true) {
        let (a, b) = (&e.copper[i], &e.copper[j]);
        let Some(layer) = shares_layer(&a.layers, &b.layers) else {
            continue;
        };
        let piece = |c: &Copper| Piece {
            item: item(board, &c.owner, c.net.as_ref()),
            layer,
            shape: c.shape.clone(),
        };
        out.push((piece(a), piece(b)));
    }
    out
}

/// What a piece belongs to, with the statement that made it.
pub(super) fn item(board: &Board, owner: &Owner, net: Option<&String>) -> Item {
    let source = match owner {
        Owner::Copper { index, .. } => board.copper.get(*index).and_then(|c| c.by.statement()),
        Owner::Via { index } => board.vias.get(*index).and_then(|v| v.by.statement()),
        Owner::Statement(source) => Some(*source),
        _ => None,
    };
    Item {
        owner: owner.clone(),
        net: net.cloned(),
        source,
    }
}

pub(super) fn spot(items: Vec<Item>, at: Option<Rect>, layer: Option<usize>, size: Nm, limit: Nm) -> Spot {
    Spot {
        items,
        at,
        layer,
        size,
        limit,
        measured: limit > Nm::ZERO,
        overlap: false,
        count: 1,
        stated: None,
        said: None,
        states: Vec::new(),
        apart: None,
    }
}

pub(super) fn dot(at: Point2) -> Rect {
    Rect { min: at, max: at }
}

/// The gap between two shapes that are closer than `limit`, to the nanometre: the largest one they still keep.
pub(super) fn gap(a: &Prepared, b: &Prepared, limit: Nm) -> Nm {
    let (mut kept, mut missed) = (0, limit.0.max(1));
    while missed - kept > 1 {
        let middle = kept + (missed - kept) / 2;
        if a.apart(b, Nm(middle)) {
            kept = middle;
        } else {
            missed = middle;
        }
    }
    Nm(kept)
}

fn shape_gap(a: &Shape, b: &Shape, limit: Nm) -> Nm {
    gap(&Prepared::new(a), &Prepared::new(b), limit)
}

/// Where a piece of an area is narrower than `min`: for a neck, the box between the two closest parts the
/// shrink by half splits the piece into (the narrow place itself), grown by half the width; for a piece
/// too thin everywhere, `None` (its box is the place).
fn neck_at(shape: &Shape, issue: &zap_geom::poly::WidthIssue, min: Nm) -> Option<Rect> {
    if !matches!(issue.kind, zap_geom::poly::WidthIssueKind::Neck { .. }) {
        return None;
    }
    let half = half_of(min);
    let piece = Shape::from_polygon(shape.polygons().get(issue.piece)?.clone());
    let parts = core_of(&piece, half, TOLERANCE).ok()?;
    let rings: Vec<&[Point2]> = parts.polygons().iter().map(|p| p.outer().points()).collect();
    // The closest pair of points of two different parts (a vertex of one to an edge of the other).
    let mut best: Option<(i128, Point2, Point2)> = None;
    for (i, a) in rings.iter().enumerate() {
        for (j, b) in rings.iter().enumerate() {
            if i == j {
                continue;
            }
            for &p in *a {
                for k in 0..b.len() {
                    let q = nearest_on(p, b[k], b[(k + 1) % b.len()]);
                    let (dx, dy) = (i128::from(p.x.0 - q.x.0), i128::from(p.y.0 - q.y.0));
                    let d = dx * dx + dy * dy;
                    if best.is_none_or(|(bd, ..)| d < bd) {
                        best = Some((d, p, q));
                    }
                }
            }
        }
    }
    let (_, p, q) = best?;
    let grow = half.0 + 1;
    Some(Rect {
        min: Point2::new(Nm(p.x.0.min(q.x.0) - grow), Nm(p.y.0.min(q.y.0) - grow)),
        max: Point2::new(Nm(p.x.0.max(q.x.0) + grow), Nm(p.y.0.max(q.y.0) + grow)),
    })
}

/// The point of the segment `a b` nearest to `p` (rounded to the nanometre).
pub(super) fn nearest_on(p: Point2, a: Point2, b: Point2) -> Point2 {
    let (abx, aby) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
    let len = abx * abx + aby * aby;
    if len == 0 {
        return a;
    }
    let t = (i128::from(p.x.0 - a.x.0) * abx + i128::from(p.y.0 - a.y.0) * aby).clamp(0, len);
    let at = |v: i64, d: i128| Nm(v + i64::try_from(d * t / len).unwrap_or(0));
    Point2::new(at(a.x.0, abx), at(a.y.0, aby))
}

pub(super) fn shares_layer(a: &[usize], b: &[usize]) -> Option<usize> {
    a.iter().copied().find(|l| b.contains(l))
}

pub(super) fn same_net(a: Option<&String>, b: Option<&String>) -> bool {
    matches!((a, b), (Some(x), Some(y)) if x == y)
}

pub(super) fn union_box(a: &Rect, b: &Rect) -> Rect {
    Rect {
        min: Point2::new(a.min.x.min(b.min.x), a.min.y.min(b.min.y)),
        max: Point2::new(a.max.x.max(b.max.x), a.max.y.max(b.max.y)),
    }
}

/// The pairs of copper on one layer that are closer than `within`, of those `wanted`.
pub(super) fn close(e: &Elements, within: Nm, wanted: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize)> {
    let boxes: Vec<Rect> = e.copper.iter().map(|c| c.bbox).collect();
    let grid = Grid::new(&boxes, within, CELL);
    let mut out = Vec::new();
    for (i, j) in grid.pairs(&boxes, within) {
        let (a, b) = (&e.copper[i], &e.copper[j]);
        if !wanted(i, j) || shares_layer(&a.layers, &b.layers).is_none() {
            continue;
        }
        // Most pairs are far enough apart; the exact edge test settles them without polygon booleans.
        if !a.edges().apart(b.edges(), within) {
            out.push((i, j));
        }
    }
    out
}

pub(super) fn copper_gaps(e: &Elements, board: &Board, below: Nm) -> Vec<Spot> {
    let mut out = Vec::new();
    let two_nets = |i: usize, j: usize| !same_net(e.copper[i].net.as_ref(), e.copper[j].net.as_ref());
    for (i, j) in close(e, below, two_nets) {
        let (a, b) = (&e.copper[i], &e.copper[j]);
        let layer = shares_layer(&a.layers, &b.layers);
        let items = || {
            vec![
                item(board, &a.owner, a.net.as_ref()),
                item(board, &b.owner, b.net.as_ref()),
            ]
        };
        let overlap = a.shape.intersection(&b.shape);
        if let Some(at) = overlap.bbox() {
            let short = spot(items(), Some(at), layer, Nm::ZERO, below);
            out.push(Spot {
                overlap: true,
                ..short
            });
            continue;
        }
        let (small, big) =
            if a.shape.polygons().len() <= b.shape.polygons().len() && a.bbox_area() <= b.bbox_area() {
                (&a.shape, &b.shape)
            } else {
                (&b.shape, &a.shape)
            };
        let Ok(violation) = clearance_violation(small, big, below, TOLERANCE) else {
            continue;
        };
        if let Some(at) = violation.bbox() {
            let size = shape_gap(small, big, below);
            out.push(spot(items(), Some(at), layer, size, below));
        }
    }
    out
}

/// Of the copper that is `wanted`.
pub(super) fn narrow_copper(
    e: &Elements,
    board: &Board,
    below: Nm,
    wanted: impl Fn(&Copper) -> bool,
) -> Vec<Spot> {
    let mut out = Vec::new();
    for c in e.copper.iter().filter(|c| wanted(c)) {
        let layer = c.layers.first().copied();
        let items = || vec![item(board, &c.owner, c.net.as_ref())];
        if let Some((width, _)) = &c.track {
            if *width < below {
                out.push(spot(items(), Some(c.bbox), layer, *width, below));
            }
            continue;
        }
        if !matches!(c.owner, Owner::Copper { track: false, .. }) {
            continue;
        }
        let pieces = c.shape.polygons().iter().enumerate();
        let doubtful = pieces.filter(|(_, piece)| facing::may_be_narrow(piece, below));
        let issues = doubtful.flat_map(|(index, piece)| {
            let found = width_issues(&Shape::from_polygon(piece.clone()), below, TOLERANCE);
            let mut found = found.unwrap_or_default();
            found.iter_mut().for_each(|issue| issue.piece = index);
            found
        });
        for issue in issues {
            let at = neck_at(&c.shape, &issue, below).unwrap_or(issue.bbox);
            out.push(Spot {
                measured: false,
                ..spot(items(), Some(at), layer, Nm::ZERO, below)
            });
        }
    }
    out
}

pub(super) fn small_holes(e: &Elements, board: &Board, pad: Nm, via: Nm) -> Vec<Spot> {
    let limit = |owner: &Owner| {
        if matches!(owner, Owner::Via { .. }) {
            via
        } else {
            pad
        }
    };
    let small = e.holes.iter().filter(|h| h.size < limit(&h.owner));
    small
        .map(|h| {
            let items = vec![item(board, &h.owner, h.net.as_ref())];
            spot(items, Some(h.bbox), None, h.size, limit(&h.owner))
        })
        .collect()
}

pub(super) fn thin_pad_rings(e: &Elements, board: &Board, below: Nm) -> Vec<Spot> {
    let thin = e.rings.iter().filter(|r| r.ring < below);
    thin.map(|r| {
        let items = vec![item(board, &r.owner, None)];
        spot(items, Some(dot(r.center)), None, r.ring, below)
    })
    .collect()
}

/// Whether a via is none: it has no ring, or joins fewer than two copper layers.
fn fault(board: &Board, copper: &[usize], index: usize) -> Option<bool> {
    let via = board.vias.get(index)?;
    let ringless = via.drill >= via.diameter;
    (ringless || zap_geom::board::zones::via_layers(via, copper).len() < 2).then_some(ringless)
}

pub(super) fn thin_via_rings(board: &Board, below: Nm) -> Vec<Spot> {
    let copper = board.stackup.copper();
    let mut out = Vec::new();
    for (index, via) in board.vias.iter().enumerate() {
        let ring = Nm((via.diameter.0 - via.drill.0) / 2);
        if ring < below && fault(board, &copper, index).is_none() {
            let items = vec![item(board, &Owner::Via { index }, via.net.as_ref())];
            out.push(spot(items, Some(dot(via.at)), None, ring, below));
        }
    }
    out
}

pub(super) fn faulty_vias(board: &Board, ringless: bool) -> Vec<Spot> {
    let copper = board.stackup.copper();
    let mut out = Vec::new();
    for (index, via) in board.vias.iter().enumerate() {
        if fault(board, &copper, index) == Some(ringless) {
            let items = vec![item(board, &Owner::Via { index }, via.net.as_ref())];
            out.push(Spot {
                measured: false,
                ..spot(items, Some(dot(via.at)), None, via.drill, via.diameter)
            });
        }
    }
    out
}

pub(super) fn hole_gaps(e: &Elements, board: &Board, below: Nm, vias: Nm) -> Vec<Spot> {
    // Two vias of one net may come closer.
    let via_limit = vias.min(below);
    let boxes: Vec<Rect> = e.holes.iter().map(|h| h.bbox).collect();
    let grid = Grid::new(&boxes, below, CELL);
    let mut out = Vec::new();
    // Three bare holes and more in one part, and nothing plated: a row that is meant to break.
    let mut rows: BTreeMap<&Path, (usize, bool)> = BTreeMap::new();
    for hole in &e.holes {
        if let Owner::Pad { part, .. } = &hole.owner {
            let (count, bare) = rows.entry(part).or_insert((0, true));
            (*count, *bare) = (*count + 1, *bare && !hole.plated);
        }
    }
    let is_row = |a: &Owner, b: &Owner| match (a, b) {
        (Owner::Pad { part: a, .. }, Owner::Pad { part: b, .. }) => {
            a == b && rows.get(a).is_some_and(|(count, bare)| *count >= 3 && *bare)
        }
        _ => false,
    };
    for (i, j) in grid.pairs(&boxes, below) {
        let (a, b) = (&e.holes[i], &e.holes[j]);
        // Holes of one pad are one hole.
        if a.owner == b.owner || is_row(&a.owner, &b.owner) {
            continue;
        }
        let vias = matches!(a.owner, Owner::Via { .. }) && matches!(b.owner, Owner::Via { .. });
        let limit = if vias && a.net.is_some() && a.net == b.net {
            via_limit
        } else {
            below
        };
        let Ok(violation) = clearance_violation(&a.shape, &b.shape, limit, TOLERANCE) else {
            continue;
        };
        if let Some(at) = violation.bbox() {
            let items = vec![
                item(board, &a.owner, a.net.as_ref()),
                item(board, &b.owner, b.net.as_ref()),
            ];
            let size = shape_gap(&a.shape, &b.shape, limit);
            out.push(spot(items, Some(at), None, size, limit));
        }
    }
    out
}

pub(super) fn edge_gaps(e: &Elements, board: &Board, below: Nm) -> Vec<Spot> {
    let Some(edge) = e.edge(board) else {
        return Vec::new();
    };
    let Ok(inner) = edge.area.shrink(below, TOLERANCE) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // `inner` is flattened; what keeps more than its tolerance to spare lies in it.
    let clear = Nm(below.0 + 2 * TOLERANCE.0);
    for c in &e.copper {
        if edge.beyond.as_ref().is_some_and(|b| c.edges().apart(b, clear)) {
            continue;
        }
        // Whatever lies outside is not close to the edge as well.
        if edge.is_outside(board, &c.owner) {
            continue;
        }
        if let Some(at) = c.shape.difference(&inner).bbox() {
            let items = vec![item(board, &c.owner, c.net.as_ref())];
            let layer = c.layers.first().copied();
            let beyond = edge.beyond.as_ref();
            let size = beyond.map_or(Nm::ZERO, |b| gap(c.edges(), b, below));
            out.push(spot(items, Some(at), layer, size, below));
        }
    }
    out
}

pub(super) fn mask_gaps(e: &Elements, board: &Board, below: Nm) -> Vec<Spot> {
    let boxes: Vec<Rect> = e.openings.iter().map(|o| o.bbox).collect();
    let grid = Grid::new(&boxes, below, CELL);
    let mut out = Vec::new();
    for (i, j) in grid.pairs(&boxes, below) {
        let (a, b) = (&e.openings[i], &e.openings[j]);
        if a.bottom != b.bottom || same_net(a.net.as_ref(), b.net.as_ref()) {
            continue;
        }
        let Ok(violation) = clearance_violation(&a.shape, &b.shape, below, TOLERANCE) else {
            continue;
        };
        if let Some(at) = violation.bbox() {
            let items = vec![
                item(board, &a.owner, a.net.as_ref()),
                item(board, &b.owner, b.net.as_ref()),
            ];
            let size = shape_gap(&a.shape, &b.shape, below);
            out.push(spot(items, Some(at), None, size, below));
        }
    }
    out
}

pub(super) fn thin_silk(e: &Elements, below: Nm) -> Vec<Spot> {
    let mut thin: BTreeMap<&Owner, (usize, Rect, Nm)> = BTreeMap::new();
    for s in &e.silk {
        let (at, width) = match s.width {
            Some(width) if width < below => (s.bbox, width),
            Some(_) => continue,
            // A filled marking has no line width of its own.
            None => {
                let issues = width_issues(&s.shape, below, TOLERANCE).unwrap_or_default();
                let boxes = issues
                    .into_iter()
                    .map(|i| neck_at(&s.shape, &i, below).unwrap_or(i.bbox));
                match boxes.reduce(|a, b| union_box(&a, &b)) {
                    Some(at) => (at, Nm::ZERO),
                    None => continue,
                }
            }
        };
        let entry = thin.entry(&s.owner).or_insert((0, at, width));
        entry.0 += 1;
        entry.1 = union_box(&entry.1, &at);
        entry.2 = entry.2.min(width);
    }
    let of = |owner: &Owner| Item {
        owner: owner.clone(),
        net: None,
        source: None,
    };
    thin.into_iter()
        .map(|(owner, (count, at, width))| Spot {
            count,
            ..spot(vec![of(owner)], Some(at), None, width, below)
        })
        .collect()
}

pub(super) fn silk_on_mask(e: &Elements, below: Nm) -> Vec<Spot> {
    let boxes: Vec<Rect> = e.openings.iter().map(|o| o.bbox).collect();
    let grid = Grid::new(&boxes, below, CELL);
    let mut over: BTreeMap<&Owner, (BTreeSet<&Owner>, Rect, Nm)> = BTreeMap::new();
    for s in &e.silk {
        for k in grid.near(&grow(&s.bbox, below)) {
            let o = &e.openings[k];
            if o.bottom != s.bottom || !touch(&grow(&o.bbox, below), &s.bbox) {
                continue;
            }
            let Ok(violation) = clearance_violation(&o.shape, &s.shape, below, TOLERANCE) else {
                continue;
            };
            if let Some(at) = violation.bbox() {
                let size = shape_gap(&o.shape, &s.shape, below);
                let entry = over
                    .entry(&s.owner)
                    .or_insert_with(|| (BTreeSet::new(), at, size));
                entry.0.insert(&o.owner);
                entry.1 = union_box(&entry.1, &at);
                entry.2 = entry.2.min(size);
            }
        }
    }
    let of = |owner: &Owner| Item {
        owner: owner.clone(),
        net: None,
        source: None,
    };
    over.into_iter()
        .map(|(owner, (pads, at, size))| {
            let items = std::iter::once(owner).chain(pads).map(of).collect();
            spot(items, Some(at), None, size, below)
        })
        .collect()
}

/// With more parts than this on top of each other the board is not placed yet, and a place for each helps nobody.
const ROOMS: usize = 8;

/// The step of the places that [`room`] tries, and how many of them it goes in every direction.
const ROOM_STEP: i64 = 500_000;
const ROOM_REACH: i64 = 100;

/// A place near its own where the courtyard `of` of a part lies on the board and on no other courtyard or hole, and
/// not where `taken` is: the position to state for the part, and the box it would take. `None` for a part inside a
/// module, whose position counts from the module, and for a locked one.
fn room(e: &Elements, board: &Board, of: usize, taken: &[Rect]) -> Option<(Point2, Rect)> {
    let yard = &e.courtyards[of];
    let part = yard.owner.part()?;
    let own = board.placements.get(part)?;
    let origin = board.placements.world(part)?.frame.apply_point(Point2::ORIGIN)?;
    if own.locked || origin != own.position {
        return None;
    }
    let area = &e.edge(board)?.area;
    let yards = e.courtyards.iter().filter(|c| c.bottom == yard.bottom);
    let yards = yards.filter(|c| c.owner != yard.owner).map(|c| c.bbox);
    let holes = e.holes.iter().filter(|h| h.owner.part() != Some(part));
    let others: Vec<Rect> = yards
        .chain(holes.map(|h| h.bbox))
        .chain(taken.iter().copied())
        .collect();
    let start = [own.position.x.0, own.position.y.0].map(|v| (v + ROOM_STEP / 2).div_euclid(ROOM_STEP));
    let free = |&(x, y): &(i64, i64)| {
        let at = Point2::new(Nm((start[0] + x) * ROOM_STEP), Nm((start[1] + y) * ROOM_STEP));
        let moved = |p: Point2| {
            let x = p.x.0 + at.x.0 - own.position.x.0;
            Point2::new(Nm(x), Nm(p.y.0 + at.y.0 - own.position.y.0))
        };
        let lies = Rect {
            min: moved(yard.bbox.min),
            max: moved(yard.bbox.max),
        };
        let on_board = || Shape::rect(lies.min, lies.max).is_ok_and(|r| r.difference(area).is_empty());
        (!others.iter().any(|o| touch(o, &lies)) && on_board()).then_some((at, lies))
    };
    (1..=ROOM_REACH).find_map(|r| {
        let side = (-r..=r).flat_map(|k| [(k, -r), (k, r), (-r, k), (r, k)]);
        let mut ring: Vec<(i64, i64)> = side.collect();
        ring.sort_by_key(|&(x, y)| (x * x + y * y, x, y));
        ring.iter().find_map(free)
    })
}

/// What [`Spot::said`] of an overlap tells: a place that is free for one of the two parts, and which one.
fn rooms(e: &Elements, board: &Board, pairs: &[(usize, usize)], out: &mut [Spot]) {
    if pairs.len() > ROOMS {
        return;
    }
    let mut found: BTreeMap<usize, Option<(Point2, Rect)>> = BTreeMap::new();
    for (&(i, j), spot) in pairs.iter().zip(out) {
        // The smaller part is the easier one to move.
        let mut two = [j, i];
        two.sort_by_key(|k| e.courtyards[*k].shape.area());
        let free = two.into_iter().find_map(|k| {
            if !found.contains_key(&k) {
                let taken: Vec<Rect> = found.values().flatten().map(|(_, lies)| *lies).collect();
                found.insert(k, room(e, board, k, &taken));
            }
            found.get(&k)?.map(|(at, _)| (k, at))
        });
        spot.said = free.and_then(|(k, at)| {
            let mm = |v: Nm| v.0 as f64 / 1e6;
            Some(Said {
                detail: format!("({}mm, {}mm)", mm(at.x), mm(at.y)),
                limit: Some(e.courtyards[k].owner.part()?.to_string()),
            })
        });
    }
}

pub(super) fn courtyard_overlaps(e: &Elements, board: &Board) -> Vec<Spot> {
    let boxes: Vec<Rect> = e.courtyards.iter().map(|c| c.bbox).collect();
    let grid = Grid::new(&boxes, Nm::ZERO, CELL);
    let (mut out, mut pairs) = (Vec::new(), Vec::new());
    for (i, j) in grid.pairs(&boxes, Nm::ZERO) {
        let (a, b) = (&e.courtyards[i], &e.courtyards[j]);
        if a.bottom != b.bottom || a.owner == b.owner {
            continue;
        }
        let overlap = a.shape.intersection(&b.shape);
        if overlap.area() == 0 {
            continue;
        }
        // Placement puts courtyard to courtyard and leaves as much to rounding.
        let thin = |r: &Rect| (r.max.x.0 - r.min.x.0).min(r.max.y.0 - r.min.y.0) <= ROUNDING;
        if let Some(at) = overlap.bbox().filter(|r| !thin(r)) {
            let of = |owner: &Owner| Item {
                owner: owner.clone(),
                net: None,
                source: None,
            };
            let two = spot(
                vec![of(&a.owner), of(&b.owner)],
                Some(at),
                None,
                Nm::ZERO,
                Nm::ZERO,
            );
            out.push(Spot { overlap: true, ..two });
            pairs.push((i, j));
        }
    }
    rooms(e, board, &pairs, &mut out);
    out
}

fn copper_grid(e: &Elements) -> (Vec<Rect>, Grid) {
    let boxes: Vec<Rect> = e.copper.iter().map(|c| c.bbox).collect();
    let grid = Grid::new(&boxes, Nm(1), CELL);
    (boxes, grid)
}

pub(super) fn loose_ends(e: &Elements, board: &Board) -> Vec<Spot> {
    let (_, grid) = copper_grid(e);
    let mut out = Vec::new();
    for (i, c) in e.copper.iter().enumerate() {
        let Some(net) = &c.net else { continue };
        let others = |shape: &Shape, bbox: &Rect, layers: &[usize]| -> BTreeSet<usize> {
            let mut hit = BTreeSet::new();
            let edges = Prepared::new(shape);
            for j in grid.near(bbox) {
                let o = &e.copper[j];
                if j == i || o.net.as_ref() != Some(net) || !touch(&grow(&o.bbox, Nm(1)), bbox) {
                    continue;
                }
                let shared = layers
                    .iter()
                    .filter(|l| o.layers.contains(l) && !hit.contains(*l));
                let shared: Vec<usize> = shared.copied().collect();
                if !shared.is_empty() && touches((&o.shape, o.edges()), (shape, &edges)) {
                    hit.extend(shared);
                }
            }
            hit
        };
        let items = || vec![item(board, &c.owner, c.net.as_ref())];
        match (&c.owner, &c.track) {
            (_, Some((width, points))) => {
                for end in [points.first(), points.last()].into_iter().flatten() {
                    let Ok(disk) = Shape::circle(*end, Nm((width.0 / 2).max(1)), TOLERANCE) else {
                        continue;
                    };
                    let Some(bbox) = disk.bbox() else { continue };
                    if others(&disk, &bbox, &c.layers).is_empty() {
                        let layer = c.layers.first().copied();
                        out.push(spot(items(), Some(bbox), layer, Nm::ZERO, Nm::ZERO));
                    }
                }
            }
            // One that spans a single layer is a fault of its own (`drc.via`).
            (Owner::Via { .. }, None)
                if c.layers.len() > 1 && others(&c.shape, &c.bbox, &c.layers).len() < 2 =>
            {
                out.push(spot(items(), Some(c.bbox), None, Nm::ZERO, Nm::ZERO));
            }
            _ => {}
        }
    }
    out
}

fn empty_zones(layout: &BoardLayout, board: &Board) -> Vec<Spot> {
    let poured: BTreeSet<CopperSource> = board.copper.iter().filter_map(|c| c.by.statement()).collect();
    // A layer that the board does not have is a fault of its own (`layer.region`).
    let zones = layout.zones.iter().enumerate();
    zones
        .filter(|(_, z)| board.layer_of(&z.layer, |_| true).is_some())
        .map(|(i, _)| CopperSource::Zone(i))
        .filter(|z| !poured.contains(z))
        .map(|z| {
            let items = vec![item(board, &Owner::Statement(z), None)];
            spot(items, None, None, Nm::ZERO, Nm::ZERO)
        })
        .collect()
}

/// The holes without copper of a part.
struct BareHoles<'e> {
    part: &'e Path,
    /// The box around all of them.
    around: Rect,
    holes: Vec<(Rect, Prepared)>,
}

fn bare_holes(e: &Elements) -> Vec<BareHoles<'_>> {
    let mut by_part: BTreeMap<&Path, BareHoles<'_>> = BTreeMap::new();
    for hole in e.holes.iter().filter(|h| !h.plated) {
        let Some(part) = hole.owner.part() else { continue };
        let of = by_part.entry(part).or_insert_with(|| BareHoles {
            part,
            around: hole.bbox,
            holes: Vec::new(),
        });
        of.around = union_box(&of.around, &hole.bbox);
        of.holes.push((hole.bbox, Prepared::new(&hole.shape)));
    }
    by_part.into_values().collect()
}

/// The spot of a piece of copper and those of a part's holes that it is closer to than `kept`.
fn beside_holes(
    (c, item): (&Copper, &Item),
    BareHoles { part, around, holes }: &BareHoles<'_>,
    kept: Nm,
    limit: Nm,
) -> Option<Spot> {
    let reach = grow(&c.bbox, limit);
    if !touch(&reach, around) {
        return None;
    }
    let near = holes.iter().filter(|(bbox, _)| touch(&reach, bbox));
    let near = near.filter(|(_, edges)| !c.edges().apart(edges, kept));
    let mut found: Option<Spot> = None;
    for (bbox, edges) in near {
        let size = gap(c.edges(), edges, limit);
        let spot = found.get_or_insert_with(|| {
            let owner = Owner::Part {
                part: (*part).clone(),
            };
            let with = Item {
                owner,
                net: None,
                source: None,
            };
            let layer = c.layers.first().copied();
            Spot {
                count: 0,
                ..spot(vec![item.clone(), with], Some(*bbox), layer, size, limit)
            }
        });
        spot.count += 1;
        spot.size = spot.size.min(size);
        spot.at = spot.at.map(|at| union_box(&at, bbox));
    }
    found
}

fn hole_copper(e: &Elements, board: &Board, below: Nm) -> Vec<Spot> {
    let parts = bare_holes(e);
    let mut out = Vec::new();
    if parts.is_empty() {
        return out;
    }
    for c in &e.copper {
        let item = item(board, &c.owner, c.net.as_ref());
        let near = parts.iter();
        out.extend(near.filter_map(|p| beside_holes((c, &item), p, Nm(below.0 - ROUNDING), below)));
    }
    out
}

/// By zone and part, the spot of the hole nearest to the zone.
fn pour_gaps(e: &Elements, layout: &BoardLayout, board: &Board, beyond: Nm) -> Vec<Spot> {
    let parts = bare_holes(e);
    let mut out = Vec::new();
    for c in e.copper.iter().filter(|_| !parts.is_empty()) {
        let item = item(board, &c.owner, c.net.as_ref());
        let Some(CopperSource::Zone(zone)) = item.source else {
            continue;
        };
        let Some(limit) = layout.zones.get(zone).map(|z| z.clearance) else {
            continue;
        };
        // Of the arcs of both there are only chords.
        let kept = Nm(limit.0 - TOLERANCE.0);
        let near = parts
            .iter()
            .filter_map(|p| beside_holes((c, &item), p, kept, limit));
        out.extend(near.filter(|s| s.size.0 >= beyond.0 - ROUNDING));
    }
    out
}
/// Widths, clearances, spacings and, where a limit is given, drills that statements state below the limits.
pub(super) fn stated(layout: &BoardLayout, width: Nm, clearance: Nm, drill: Option<Nm>) -> Vec<Spot> {
    let mut all = Vec::new();
    let mut state = |owner: Owner, kind, path: &Path, span, value: Option<Nm>, limit: Nm| {
        let Some(value) = value.filter(|v| *v < limit) else {
            return;
        };
        let source = match &owner {
            Owner::Statement(source) => Some(*source),
            _ => None,
        };
        let item = Item {
            owner,
            net: None,
            source,
        };
        all.push(Spot {
            stated: Some((kind, path.clone(), span)),
            ..spot(vec![item], None, None, value, limit)
        });
    };
    for (i, t) in layout.tracks.iter().enumerate() {
        let of = || Owner::Statement(CopperSource::Track(i));
        state(of(), StatedKind::TrackWidth, &t.path, t.span, t.width, width);
        state(
            of(),
            StatedKind::Clearance,
            &t.path,
            t.span,
            t.clearance,
            clearance,
        );
        for n in &t.nodes {
            state(of(), StatedKind::TrackWidth, &t.path, n.span, n.width, width);
            if let Some(limit) = drill {
                let size = n.via_size.map(|(_, drill)| drill);
                state(of(), StatedKind::Drill, &t.path, n.span, size, limit);
            }
        }
        for s in &t.spans {
            state(of(), StatedKind::TrackWidth, &t.path, s.span, s.width, width);
        }
    }
    for (index, b) in layout.bundles.iter().enumerate() {
        let (of, spacing) = (Owner::Bundle { index }, Some(b.spacing));
        state(of, StatedKind::BundleSpacing, &b.path, b.span, spacing, clearance);
    }
    for (i, z) in layout.zones.iter().enumerate() {
        let of = Owner::Statement(CopperSource::Zone(i));
        state(
            of,
            StatedKind::ZoneClearance,
            &z.net,
            z.span,
            Some(z.clearance),
            clearance,
        );
    }
    if drill.is_some() {
        let everywhere = Path::root();
        for (i, r) in layout.autoroutes.iter().enumerate() {
            let of = || Owner::Statement(CopperSource::Route(i));
            let net = r.net.as_ref().unwrap_or(&everywhere);
            state(of(), StatedKind::TrackWidth, net, r.span, r.width, width);
            state(of(), StatedKind::Clearance, net, r.span, r.clearance, clearance);
        }
    }
    all
}

impl Copper {
    fn bbox_area(&self) -> i128 {
        i128::from(self.bbox.max.x.0 - self.bbox.min.x.0) * i128::from(self.bbox.max.y.0 - self.bbox.min.y.0)
    }
}

/// Whether two shapes overlap or touch.
pub(super) fn touches((a, a_edges): (&Shape, &Prepared), (b, b_edges): (&Shape, &Prepared)) -> bool {
    a_edges.touching(b_edges).unwrap_or_else(|| {
        a.overlaps(b)
            || clearance_violation(a, b, Nm(1), TOLERANCE)
                .map(|v| !v.is_empty())
                .unwrap_or(false)
    })
}

pub(super) fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

pub(super) fn unite(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra != rb {
        parent[ra.max(rb)] = ra.min(rb);
    }
}
