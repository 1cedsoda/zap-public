//! What a board is made of besides solved positions and wires: parts without a placement put on a grid next to the placed
//! ones, an outline around everything when the design has none, copper and pours, and the boards to show at once while
//! [`crate::board::layout_design`] works. Nothing here depends on the evaluator: callers pass the design, the placements by
//! instance path (`zap_lang::outcome::Elaborated::placements`) and the layout statements.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::route::GridRouter;
use zap_base::diag::Diagnostic;
use zap_base::num::{Nm, Point2};
use zap_geom::sketch::{Frame, Polygon};
use zap_model::{BoardLayout, Design, Path, Placed, Segment};

use crate::board::generated;
use crate::board::layout::stated_outline;
use crate::board::tracks::{self, Apart, Keep, Mode, RouteOptions};
use zap_geom::board::distances::Distances;
use zap_geom::board::footprint::{Footprint, Footprints, resolve};

use zap_geom::board::copper::{CopperGeometry, LaidBy};
use zap_geom::board::joins::{Found, JoinCache, Terminal, copper_groups_cached};
use zap_geom::board::zones::PourCache;
use zap_geom::board::{Board, Placement, Placements, codes};
use zap_geom::poly::Shape;

#[cfg(test)]
mod tests;

/// Space between auto-placed parts, and between them and the placed parts.
pub const AUTO_GAP: Nm = Nm(2_000_000);
/// Space between the parts and a generated outline.
pub const OUTLINE_MARGIN: Nm = Nm(5_000_000);

/// A [`GridRouter`] that keeps its search results in a memo between batches.
pub(crate) struct MemoRouter {
    pub grid: GridRouter,
    pub memo: std::cell::RefCell<crate::route::Memo>,
}

impl crate::route::Router for MemoRouter {
    fn route_all(
        &self,
        problem: &crate::route::Problem<'_>,
        requests: &[crate::route::Request],
    ) -> Vec<Result<crate::route::Route, crate::route::Unrouted>> {
        self.grid
            .route_all_memo(problem, requests, &mut self.memo.borrow_mut())
    }
}

/// How often what the pours leave apart is joined and poured again. Each round joins every group it can; sensor-node takes
/// two.
const JOIN_ROUNDS: usize = 4;
/// What laying the copper of a board said.
pub(crate) struct LaidCopper<'p> {
    /// Of the zones, and of the nets they leave in pieces.
    pub poured: Vec<Diagnostic>,
    /// Of the tracks and links.
    pub routed: Vec<Diagnostic>,
    pub keep: Option<Keep<'p>>,
    /// What hangs together on the nets with a zone.
    pub joins: Found,
}

/// Lays tracks, links and pours on `board`, which has its parts and its outline. With pins, `keep` says which wires
/// stay; only a pass that solves looks for new ones. `pour_width` is the narrowest copper of a pour.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lay_copper<'p>(
    design: &Design,
    board: &mut Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    options: &RouteOptions,
    router: &dyn crate::route::Router,
    pour_width: Nm,
    pours: &mut PourCache,
    keep: Option<Keep<'p>>,
) -> LaidCopper<'p> {
    board.distances = Distances::of(layout, design, board, footprints).map(std::sync::Arc::new);
    let solves = keep.as_ref().is_none_or(|k| matches!(k.mode, Mode::Solve { .. }));
    let checks = keep.as_ref().is_some_and(|k| matches!(k.mode, Mode::Check));
    let (routed, mut keep) =
        tracks::route_board_keeping(design, board, layout, footprints, router, options, keep);
    board.copper.extend(routed.copper);
    board.vias.extend(routed.vias);
    if checks {
        return LaidCopper {
            poured: Vec::new(),
            routed: routed.diagnostics,
            keep,
            joins: Found::default(),
        };
    }
    let mut said = routed.diagnostics;
    crate::board::bend::lay(design, board, layout, footprints, &options.rules);
    said.extend(crate::board::tune::lay(
        design,
        board,
        layout,
        footprints,
        &options.rules,
    ));
    let pour = |board: &Board, zones: &[zap_model::ZoneSpec], pours: &mut PourCache| {
        zap_geom::board::zones::pour_cached(
            zones,
            design,
            board,
            footprints,
            &board.copper,
            &board.vias,
            pour_width,
            pours,
        )
    };
    // Copper by rule comes after everything else, and the zones are poured around it: a pour without it is needed by the
    // router alone, and between two edits it would take the place of the one that hardly changes.
    let by_rule = !layout.generated.is_empty();
    let mut poured = if by_rule {
        zap_geom::board::Pour::default()
    } else {
        pour(board, &layout.zones, pours)
    };
    let mut late = Vec::new();
    if !layout.autoroutes.is_empty() {
        if solves {
            // `route(..)` leaves the nets of zones to their pours; what a pour leaves apart (a pad walled in by tracks,
            // a piece cut off by them) is joined by a via to another piece, else by a link of its own. Both cut the
            // pours again, so this goes on until nothing is apart or nothing more is found.
            let zoned = zone_nets(design, layout);
            // With every piece, also those nothing reaches yet: the plane on the far side of the parts is one.
            let mut whole = layout.zones.clone();
            for zone in &mut whole {
                zone.keep_islands = true;
            }
            poured = pour(board, &whole, pours);
            for _ in 0..JOIN_ROUNDS {
                let mut found = false;
                // Where a smaller group has no room for a via (a pad between others), a larger one may come to it.
                for towards in [Towards::Larger, Towards::Any] {
                    let joins = &mut pours.joins;
                    let fan = apart(design, board, &poured.copper, footprints, &zoned, towards, joins);
                    if found || fan.is_empty() {
                        break;
                    }
                    let (extra, kept) =
                        tracks::fan_out_keeping(design, board, layout, footprints, &fan, options, keep);
                    keep = kept;
                    if !extra.copper.is_empty() {
                        found = true;
                        board.copper.extend(extra.copper);
                        board.vias.extend(extra.vias);
                        poured = pour(board, &whole, pours);
                    }
                }
                let open = open_with(design, board, &poured.copper, footprints, &mut pours.joins);
                let stitch: Vec<(String, Terminal, Terminal)> =
                    open.into_iter().filter(|(net, ..)| zoned.contains(net)).collect();
                if !stitch.is_empty() {
                    let (extra, kept) = tracks::route_connections_keeping(
                        design, board, layout, footprints, router, &stitch, options, keep,
                    );
                    keep = kept;
                    late = extra.diagnostics;
                    if !extra.copper.is_empty() {
                        found = true;
                        board.copper.extend(extra.copper);
                        board.vias.extend(extra.vias);
                        poured = pour(board, &whole, pours);
                    }
                }
                if !found {
                    break;
                }
            }
        }
        if solves && !by_rule {
            poured = pour(board, &layout.zones, pours);
        }
    }
    if generated::lay(design, board, layout, footprints, &options.rules) {
        let laid = board.copper.len();
        loop {
            poured = pour(board, &layout.zones, pours);
            // What a via joins is known once the pieces of the pours are gone that hang on nothing. Without the via the
            // other pours close its hole, so they are made again.
            board.copper.extend(poured.copper.iter().cloned());
            drop_islands(design, board, layout, footprints, &mut pours.joins);
            let changed = generated::drop_idle(board);
            board.copper.truncate(laid);
            if !changed {
                break;
            }
        }
    } else if by_rule {
        poured = pour(board, &layout.zones, pours);
    }
    said.extend(generated::unmet(board, layout));
    if !layout.autoroutes.is_empty() {
        // Whatever stays open in the scope of `route(..)` is reported.
        let netlist = design.netlist();
        let all = layout.autoroutes.iter().find(|s| s.net.is_none());
        for (net, a, b) in open_with(design, board, &poured.copper, footprints, &mut pours.joins) {
            let spec = layout
                .autoroutes
                .iter()
                .find(|s| {
                    s.net
                        .as_ref()
                        .and_then(|p| netlist.net_of(p))
                        .is_some_and(|n| n.name == net)
                })
                .or(all);
            let Some(spec) = spec else { continue };
            // The router may have said so already, from either end.
            let ends = [format!("`{a}` to `{b}`"), format!("`{b}` to `{a}`")];
            let names_it = |d: &Diagnostic| ends.iter().any(|e| d.message.contains(e));
            if said.iter().chain(&late).any(names_it) {
                continue;
            }
            late.push(
                Diagnostic::warning(
                    zap_geom::board::codes::ROUTE_UNROUTED,
                    spec.span,
                    format!(
                        "net `{net}`: `{a}` and `{b}` are not joined by copper; they stay in the ratsnest"
                    ),
                )
                .with_path(a.pin.to_string()),
            );
        }
    }
    board.copper.extend(poured.copper);

    let joins = drop_islands(design, board, layout, footprints, &mut pours.joins);
    // Finished boards are kept for undo, and the room it grew by is as large as the copper itself.
    board.copper.shrink_to_fit();
    let mut of_pours = poured.diagnostics;
    of_pours.extend(late);
    LaidCopper {
        poured: of_pours,
        routed: said,
        keep,
        joins,
    }
}
/// Routes nothing: a board to show at once has the wires its layout states, no found ones.
struct NoRouter;

impl crate::route::Router for NoRouter {
    fn route_all(
        &self,
        _: &crate::route::Problem<'_>,
        requests: &[crate::route::Request],
    ) -> Vec<Result<crate::route::Route, crate::route::Unrouted>> {
        requests
            .iter()
            .map(|_| Err(crate::route::Unrouted::Waiting))
            .collect()
    }
}

/// A board to show at once where there is none before, while [`crate::board::layout_design`] works on it: the
/// evaluator's placements, the unplaced parts auto-placed, and the copper the layout states. The constraints are not
/// solved, nothing is routed and no zone is poured.
pub fn first_board(
    design: &Design,
    placed: &BTreeMap<Path, Placed>,
    layout: &BoardLayout,
    setup: &crate::board::BoardSetup,
) -> Board {
    let footprints = &setup.footprints;
    let mut placements = Placements::from_placed(placed);
    let _ = auto_place(design, &mut placements, footprints);
    let mut board = Board {
        outline: outline_of(design, layout, &placements, footprints),
        stackup: setup.stackup.clone(),
        regions: setup.regions.clone(),
        placements,
        copper: Vec::new(),
        vias: Vec::new(),
        markings: Vec::new(),
        legends: Vec::new(),
        distances: None,
        silk_gaps: BTreeMap::new(),
        // The tracks run their course without lobes until the board is laid out.
        untuned: BTreeMap::new(),
        scores: scores_of(layout),
    };
    let drawn = zap_geom::board::artwork(&layout.artwork, design, &board);
    board.markings = drawn.markings;
    board.copper = drawn.copper;
    let options = RouteOptions {
        rules: setup.rules.clone(),
        fan_out: false,
        ..RouteOptions::default()
    };
    let routed = tracks::route_board(design, &board, layout, footprints, &NoRouter, &options);
    board.copper.extend(routed.copper);
    board.vias.extend(routed.vias);
    board
}

/// The V-scores a layout states.
pub(crate) fn scores_of(layout: &BoardLayout) -> Vec<[Point2; 2]> {
    let lines = layout
        .break_lines
        .iter()
        .filter(|l| l.by == zap_model::BreakUse::Score);
    lines.map(|l| [l.from, l.to]).collect()
}
/// The outline a layout states, or one around the parts.
pub(crate) fn outline_of(
    design: &Design,
    layout: &BoardLayout,
    placements: &Placements,
    footprints: &Footprints,
) -> Polygon {
    let stated = layout.outline.as_ref();
    stated
        .and_then(|(spec, _)| stated_outline(spec, design, placements, footprints))
        .unwrap_or_else(|| fit_outline(design, placements, footprints))
}
/// A board to show at once after an edit, while [`crate::board::layout_design`] solves, routes and pours the new
/// one: the evaluator's placements, the parts `previous_moved` names (the ones the previous solution moved)
/// where `previous` has them as long as the layout still moves them, the other unplaced parts auto-placed
/// and the outline as the layout makes them, and `previous`'s copper without the tracks and vias
/// of the nets on parts that moved (they show in the ratsnest until the board is routed again).
pub fn preview_board(
    design: &Design,
    placed: &BTreeMap<Path, Placed>,
    layout: &BoardLayout,
    setup: &crate::board::BoardSetup,
    previous: &Board,
    previous_moved: &[Path],
) -> Board {
    let footprints = &setup.footprints;
    let mut placements = Placements::from_placed(placed);
    let movable: std::collections::BTreeSet<&Path> =
        layout.constraints.iter().flat_map(|c| c.rule.movable()).collect();
    for path in previous_moved {
        if movable.contains(path)
            && let Some(placement) = previous.placements.get(path)
        {
            placements.place(path.clone(), *placement);
        }
    }
    // What nobody places stays where it is seen until the new board says otherwise.
    for path in on_board(design) {
        if placements.world(path).is_none()
            && let Some(placement) = previous.placements.get(path)
        {
            placements.place(path.clone(), *placement);
        }
    }
    let _ = auto_place(design, &mut placements, footprints);
    let outline = outline_of(design, layout, &placements, footprints);
    let netlist = design.netlist();
    // Where a part is follows from its own placement and those around it: only below one that changed it can have moved.
    let changed = changed_placements(&placements, &previous.placements);
    let has_moved = |path: &Path| {
        let segments = path.segments();
        (1..=segments.len()).any(|end| changed.contains(&segments[..end]))
            && placements.world(path) != previous.placements.world(path)
    };
    let stale: std::collections::BTreeSet<&str> = on_board(design)
        .filter(|path| has_moved(path))
        .flat_map(|path| zap_geom::board::footprint::pins_of(design, path))
        .filter_map(|pin| netlist.net_of(&pin).map(|n| n.name.as_str()))
        .collect();
    let keep = |net: &Option<String>| net.as_deref().is_none_or(|n| !stale.contains(n));
    // A moved part's designator is placed again with the new board, and its lines are cut again.
    let gaps = previous.silk_gaps.iter().filter(|(path, _)| !has_moved(path));
    let silk_gaps = gaps.map(|(path, gaps)| (path.clone(), gaps.clone())).collect();
    let legends = previous
        .legends
        .iter()
        .filter(|l| !has_moved(&l.part))
        .cloned()
        .collect();
    let mut copper = Vec::new();
    let mut untuned = BTreeMap::new();
    for (i, item) in previous.copper.iter().enumerate() {
        if matches!(item.geometry, zap_geom::board::copper::CopperGeometry::Area(_)) || keep(&item.net) {
            if let Some(course) = previous.untuned.get(&i) {
                untuned.insert(copper.len(), course.clone());
            }
            copper.push(item.clone());
        }
    }
    let mut board = Board {
        outline,
        stackup: setup.stackup.clone(),
        regions: setup.regions.clone(),
        placements,
        copper,
        untuned,
        vias: previous.vias.iter().filter(|v| keep(&v.net)).cloned().collect(),
        markings: Vec::new(),
        legends,
        scores: scores_of(layout),
        distances: previous.distances.clone(),
        silk_gaps,
    };
    board.markings = zap_geom::board::artwork(&layout.artwork, design, &board).markings;
    board
}

/// The instances that one of two placements places in another way than the other, or not at all.
fn changed_placements<'a>(a: &'a Placements, b: &'a Placements) -> std::collections::BTreeSet<&'a [Segment]> {
    let missing = |of: &'a Placements, other: &'a Placements| {
        let differs = move |(path, placement): &(&Path, &Placement)| other.get(path) != Some(*placement);
        of.iter().filter(differs).map(|(path, _)| path.segments())
    };
    missing(a, b).chain(missing(b, a)).collect()
}
/// The names of the nets that have a zone.
fn zone_nets(design: &Design, layout: &BoardLayout) -> std::collections::BTreeSet<String> {
    let netlist = design.netlist();
    layout
        .zones
        .iter()
        .filter_map(|z| netlist.net_of(&z.net))
        .map(|n| n.name.clone())
        .collect()
}

/// Which of the other groups of its net a group is led to.
#[derive(Clone, Copy)]
enum Towards {
    /// So no two are led to each other and stay apart from the rest.
    Larger,
    Any,
}
/// The groups of pads of zone nets (`zoned`) that `board` with `poured` added leaves apart, for the nets in two or more
/// groups, in net order, the smallest group first: the largest one is what the others are joined to.
fn apart(
    design: &Design,
    board: &Board,
    poured: &[zap_geom::board::copper::CopperItem],
    footprints: &Footprints,
    zoned: &std::collections::BTreeSet<String>,

    towards: Towards,
    joins: &mut JoinCache,
) -> Vec<Apart> {
    let mut probe = board.clone();
    probe.copper.extend(poured.iter().cloned());
    let piece = |&(item, polygon): &(usize, usize)| {
        let item = probe.copper.get(item)?;
        let (CopperGeometry::Area(shape), LaidBy::Zone(_)) = (&item.geometry, &item.by) else {
            return None;
        };
        let polygon = shape.polygons().get(polygon)?.clone();
        Some((item.layer, Shape::from_polygon(polygon)))
    };
    let mut out = Vec::new();
    for (net, groups) in copper_groups_cached(design, &probe, footprints, joins, |net| zoned.contains(net)) {
        let (mut groups, loose): (Vec<_>, Vec<_>) = groups.into_iter().partition(|g| !g.terminals.is_empty());
        groups.sort_by_key(|g| g.terminals.len());
        let pieces = groups.iter().map(|g| g.areas.iter().filter_map(piece).collect());
        let pieces: Vec<Vec<(usize, Shape)>> = pieces.collect();
        // Of the pieces without a pad the largest of a layer is its plane, unless one with pads is larger.
        let mut largest: BTreeMap<usize, i128> = BTreeMap::new();
        for (layer, shape) in pieces.iter().flatten() {
            let area = largest.entry(*layer).or_default();
            *area = shape.area().max(*area);
        }
        let mut planes: BTreeMap<usize, Shape> = BTreeMap::new();
        for (layer, shape) in loose.iter().flat_map(|g| &g.areas).filter_map(piece) {
            let area = largest.entry(layer).or_default();
            if shape.area() > *area {
                *area = shape.area();
                planes.insert(layer, shape);
            }
        }
        let planes: Vec<(usize, Shape)> = planes.into_iter().collect();
        // Of the larger ones alone the largest has a plane left to reach at most.
        for (i, group) in groups.iter().enumerate() {
            let others = pieces.iter().enumerate().filter(|(k, _)| match towards {
                Towards::Larger => *k > i,
                Towards::Any => *k != i,
            });
            let pours = others.flat_map(|(_, pieces)| pieces).chain(&planes);
            let pours: Vec<(usize, Shape)> = pours.cloned().collect();
            if pours.is_empty() && i + 1 == groups.len() {
                continue;
            }
            out.push(Apart {
                net: net.clone(),
                pads: group.terminals.clone(),
                pours,
            });
        }
    }
    out
}

/// Takes the pieces of pours away that no pad of their net reaches: copper that floats, or hangs on nothing but a via or
/// a link. A zone that keeps its islands keeps them, copper of a net without any pad is there for its own sake, and what
/// hangs on copper that a person drew is for `drc.island` to tell.
fn drop_islands(
    design: &Design,
    board: &mut Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    joins: &mut JoinCache,
) -> Found {
    let of_zones = board.copper.iter().filter(|c| matches!(c.by, LaidBy::Zone(_)));
    let zoned: std::collections::BTreeSet<String> = of_zones.filter_map(|c| c.net.clone()).collect();
    let groups = copper_groups_cached(design, board, footprints, joins, |net| zoned.contains(net));
    let mut loose: std::collections::BTreeSet<(usize, usize)> = Default::default();
    for groups in groups.into_values() {
        if groups.iter().all(|g| g.terminals.is_empty()) {
            continue;
        }
        for group in groups.into_iter().filter(|g| g.terminals.is_empty()) {
            let items = group.areas.iter().map(|(i, _)| i).chain(&group.tracks);
            let mut by = items.filter_map(|i| board.copper.get(*i)).map(|c| &c.by);
            if !by.any(|by| matches!(by, LaidBy::Artwork(_) | LaidBy::Track { .. })) {
                loose.extend(group.areas);
            }
        }
    }
    loose.retain(|(i, _)| {
        let zone = board.copper.get(*i).map(|c| &c.by);
        matches!(zone, Some(LaidBy::Zone(z)) if !layout.zones.get(*z).is_none_or(|z| z.keep_islands))
    });
    let found = joins.found_without(|item, piece| loose.contains(&(item, piece)));
    for (i, item) in board.copper.iter_mut().enumerate() {
        if let CopperGeometry::Area(shape) = &mut item.geometry
            && loose.range((i, 0)..=(i, usize::MAX)).next().is_some()
        {
            *shape = std::mem::replace(shape, Shape::empty()).retained(|k| !loose.contains(&(i, k)));
        }
    }
    let is_empty = |c: &zap_geom::board::copper::CopperItem| matches!((&c.geometry, &c.by), (CopperGeometry::Area(s), LaidBy::Zone(_)) if s.is_empty());
    board.copper.retain(|c| !is_empty(c));
    found
}
/// [`zap_geom::board::zones::open_connections`] on `board` with `poured` added.
fn open_with(
    design: &Design,
    board: &Board,
    poured: &[zap_geom::board::copper::CopperItem],
    footprints: &Footprints,
    joins: &mut JoinCache,
) -> Vec<(String, Terminal, Terminal)> {
    let mut probe = board.clone();
    probe.copper.extend(poured.iter().cloned());
    zap_geom::board::zones::open_connections_cached(design, &probe, footprints, joins)
}
/// The part instances of `design` (instances of components marked `part`), in path order, with the
/// footprint the scene draws for them.
fn parts<'a>(design: &'a Design, footprints: &Footprints) -> Vec<(&'a Path, Arc<Footprint>)> {
    on_board(design)
        .map(|path| (path, resolve(design, path, footprints).footprint))
        .collect()
}

/// The parts that go on the board, in path order.
fn on_board(design: &Design) -> impl Iterator<Item = &Path> {
    design.instances().keys().filter(|path| design.is_on_board(path))
}

/// An axis-aligned box `(min, max)` in board coordinates.
type Bounds = (Point2, Point2);

fn grow(bounds: Option<Bounds>, p: Point2) -> Option<Bounds> {
    Some(match bounds {
        None => (p, p),
        Some((lo, hi)) => (
            Point2::new(Nm(lo.x.0.min(p.x.0)), Nm(lo.y.0.min(p.y.0))),
            Point2::new(Nm(hi.x.0.max(p.x.0)), Nm(hi.y.0.max(p.y.0))),
        ),
    })
}

/// The box around the courtyards of the placed parts below `block`, in the frame that `inverse` leads to from the board;
/// `None` when none is placed.
fn placed_bounds(
    design: &Design,
    placements: &Placements,
    footprints: &Footprints,
    block: &Path,
    inverse: &Frame,
) -> Option<Bounds> {
    let mut bounds = None;
    for (path, fp) in parts(design, footprints) {
        if !path.starts_with(block) {
            continue;
        }
        let Some(world) = placements.world(path) else {
            continue;
        };
        for corner in &fp.courtyard {
            if let Some(p) = world
                .frame
                .apply_point(*corner)
                .and_then(|p| inverse.apply_point(p))
            {
                bounds = grow(bounds, p);
            }
        }
    }
    bounds
}

/// The smallest `c` with `c * c >= n`.
fn columns(n: usize) -> usize {
    let mut c = 1;
    while c * c < n {
        c += 1;
    }
    c
}

fn nm(v: usize) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

/// Places every part of `design` that has no placement on square grids, in path order, unrotated, on the top. Those inside
/// a placed block lie in its frame, right of what is placed in it and around its origin when nothing is, so that copies of
/// a module look the same; the others lie right of all placed parts (their courtyard box plus [`AUTO_GAP`], top rows
/// aligned with its lower edge), at the origin when nothing is placed. Returns one `board.auto_placed` warning per part,
/// with the chosen position.
pub fn auto_place(design: &Design, placements: &mut Placements, footprints: &Footprints) -> Vec<Diagnostic> {
    let mut groups: BTreeMap<Option<Path>, Vec<(&Path, Arc<Footprint>)>> = BTreeMap::new();
    for path in on_board(design).filter(|path| placements.world(path).is_none()) {
        let block = placed_block(placements, path);
        let footprint = resolve(design, path, footprints).footprint;
        groups.entry(block).or_default().push((path, footprint));
    }
    let loose = groups.remove(&None);
    let mut put = Vec::new();
    for (block, parts) in &groups {
        let Some((block, frame)) = block.as_ref().and_then(|b| Some((b, placements.frame(b)?))) else {
            continue;
        };
        let bounds = frame
            .inverse()
            .and_then(|inverse| placed_bounds(design, placements, footprints, block, &inverse));
        on_grid(parts, bounds, true, placements);
        put.extend(parts.iter().map(|(path, _)| *path));
    }
    if let Some(parts) = loose {
        let bounds = placed_bounds(design, placements, footprints, &Path::root(), &Frame::IDENTITY);
        on_grid(&parts, bounds, false, placements);
        put.extend(parts.iter().map(|(path, _)| *path));
    }
    put.sort();
    put.into_iter()
        .filter_map(|path| auto_placed(design, placements, path))
        .collect()
}

/// Puts `unplaced` right of `placed`, all in one frame. Without that they start at the origin, or lie `around` it.
fn on_grid(
    unplaced: &[(&Path, Arc<Footprint>)],
    placed: Option<Bounds>,
    around: bool,
    placements: &mut Placements,
) {
    let cell_x = unplaced
        .iter()
        .map(|(_, fp)| fp.courtyard_bounds().width().0)
        .max()
        .unwrap_or(0)
        .saturating_add(AUTO_GAP.0);
    let cell_y = unplaced
        .iter()
        .map(|(_, fp)| fp.courtyard_bounds().height().0)
        .max()
        .unwrap_or(0)
        .saturating_add(AUTO_GAP.0);
    let per_row = columns(unplaced.len());
    let half = |cells: usize, cell: i64| nm(cells).saturating_mul(cell) / 2;
    let (x0, y0) = match placed {
        Some((lo, hi)) => (hi.x.0.saturating_add(AUTO_GAP.0), lo.y.0),
        None if around => (
            -half(per_row.min(unplaced.len()), cell_x),
            -half(unplaced.len().div_ceil(per_row), cell_y),
        ),
        None => (0, 0),
    };
    for (i, (path, _)) in unplaced.iter().enumerate() {
        let (col, row) = (nm(i % per_row), nm(i / per_row));
        let center = Point2::new(
            Nm(x0
                .saturating_add(col.saturating_mul(cell_x))
                .saturating_add(cell_x / 2)),
            Nm(y0
                .saturating_add(row.saturating_mul(cell_y))
                .saturating_add(cell_y / 2)),
        );
        placements.place((*path).clone(), Placement::at(center));
    }
}

/// The `board.auto_placed` warning of a part that was put where `placements` has it: the message says where that is on the
/// board, the statement in the hint where it is in its block.
pub(crate) fn auto_placed(design: &Design, placements: &Placements, path: &Path) -> Option<Diagnostic> {
    let at = placements.world(path)?.frame.apply_point(Point2::ORIGIN)?;
    let stated = placements.get(path)?.position;
    let span = design
        .instance(path)
        .map_or(zap_base::diag::Span::DETACHED, |i| i.span);
    let message = format!(
        "part `{path}` has no placement; placed automatically at ({}, {})",
        mm_text(at.x),
        mm_text(at.y)
    );
    let finding = Diagnostic::warning(codes::AUTO_PLACED, span, message)
        .with_path(path.to_string())
        .with_hint(format!(
            "place it: `place({path}, at: ({}, {}))`",
            mm_text(stated.x),
            mm_text(stated.y)
        ));
    Some(finding)
}

/// The board frame of the nearest placed ancestor instance of `path` (a block), if any.
pub(crate) fn placed_ancestor(placements: &Placements, path: &Path) -> Option<Frame> {
    placements.frame(&placed_block(placements, path)?)
}

/// The nearest placed instance around `path`.
fn placed_block(placements: &Placements, path: &Path) -> Option<Path> {
    let segments = path.segments();
    (1..segments.len())
        .rev()
        .filter(|end| {
            !matches!(
                segments.get(*end),
                Some(Segment::Index(_) | Segment::Key(_) | Segment::Made(_))
            )
        })
        .map(|end| Path::from_segments(segments[..end].to_vec()))
        .find(|prefix| placements.frame(prefix).is_some())
}

/// A rectangle around the courtyards of all placed parts plus [`OUTLINE_MARGIN`]; a square of twice the
/// margin around the origin when nothing is placed.
pub fn fit_outline(design: &Design, placements: &Placements, footprints: &Footprints) -> Polygon {
    let m = OUTLINE_MARGIN.0;
    let (lo, hi) = placed_bounds(design, placements, footprints, &Path::root(), &Frame::IDENTITY)
        .unwrap_or((Point2::ORIGIN, Point2::ORIGIN));
    let (x0, y0) = (lo.x.0.saturating_sub(m), lo.y.0.saturating_sub(m));
    let (x1, y1) = (hi.x.0.saturating_add(m), hi.y.0.saturating_add(m));
    Polygon::new(vec![
        Point2::new(Nm(x0), Nm(y0)),
        Point2::new(Nm(x1), Nm(y0)),
        Point2::new(Nm(x1), Nm(y1)),
        Point2::new(Nm(x0), Nm(y1)),
    ])
}

/// `v` in millimeters, trailing zeros dropped (`12.5mm`).
fn mm_text(v: Nm) -> String {
    let a = v.0.unsigned_abs();
    let sign = if v.0 < 0 { "-" } else { "" };
    let (int, frac) = (a / 1_000_000, a % 1_000_000);
    if frac == 0 {
        format!("{sign}{int}mm")
    } else {
        format!("{sign}{int}.{}mm", format!("{frac:06}").trim_end_matches('0'))
    }
}
