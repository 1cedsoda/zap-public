//! Tracks on the board (`docs/07-layout.typ`, "Tracks are constrained geometry", "Track nodes"): the
//! evaluator's [`TrackSpec`]s resolved against the placed footprints and turned into copper.
//!
//! - *Nodes.* A pad node is the centre of its pad and follows the part; a fixed node is a constant in the
//!   stating instance's frame (it follows that block); a relative node is an offset in its anchor's part
//!   frame (it moves and turns with the part); a junction is a node of another track. `grid` snaps a node,
//!   `angle` moves it onto the nearest allowed ray from the node before it. A free node is put on the route
//!   of the `auto` spans around it, at equal lengths along it.
//! - *Spans.* `manual` spans are straight lines through their vertices; `auto` spans go to the [`Router`]
//!   port. Manual copper is laid first, then bundles, then the auto spans in statement order; every routed
//!   piece is an obstacle for the next. A span that finds no route is a `route.unrouted` warning and stays
//!   in the ratsnest.
//! - *Layers and vias.* A track starts on its layer (`on top` unless stated); a via node continues on its
//!   `to` layer and becomes a [`Via`].
//! - *Width and clearance.* Stated on the span, else on the last node before it that states one, else on
//!   the track; else from the net's `current` field by [`width_for_current`]; else the [`RouteRules`]
//!   width ([`DEFAULT_WIDTH`] without a fab target). The clearance is the track's, else the rules'.
//! - *Bundles.* The members are routed as one: a centre line from the middle of their start pads to the
//!   middle of their end pads, as wide as the whole group, through the first member's inner nodes and with
//!   its span modes; each member is that line offset across, in the order their start pads have across the
//!   bundle, with `width + spacing` between neighbours' centres, and joined to its own pads at both ends.
//!   When every member has inner nodes, the bundle runs between each member's second and second-to-last
//!   node, and the spans from there to the pads are laid per member (the fan-out at fine-pitch pins).
//! - *Relations.* An `auto` span is routed so that the relations of its track hold (`tracks/relate.rs`).
//! - *Pins on several pads* (`io1` on pads 1 and 6): an end attaches to the pad nearest its neighbour.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::route::{Edge, Obstacle, Problem, Request, Route, Shape, Unrouted, ViaChoice, ViaRule};
pub use crate::route::{GridRouter, Router};
use zap_base::diag::{Diagnostic, Span};
use zap_base::num::{Nm, Point2, Vec2};
use zap_geom::footprint::PadKind;
use zap_model::{
    AutoRouteSpec, BoardLayout, BundleSpec, Design, ImpedanceSpec, Netlist, NodePos, Path, PlaceAnchor,
    SpanMode, TrackLayer, TrackSpec, ViaKind,
};

use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy, Via, ViaMake};

use zap_geom::board::current::{Cooling, USUAL_RISE, width_for};
use zap_geom::board::footprint::{Footprints, resolve};
use zap_geom::board::joins::{Terminal, terminals};
use zap_geom::board::{Board, codes, zones};

use self::relate::Relations;
use super::vias::{self, ViaMenu, ViaProcess};
mod array;
mod fanout;
mod keep;
mod relate;

pub use keep::Wire;
pub(crate) use keep::{Keep, Mode};
mod profile;
#[cfg(test)]
mod tests;

/// The width of a track that states none and whose net has no current.
pub const DEFAULT_WIDTH: Nm = Nm(250_000);
/// The gap a track keeps to other nets' copper and to the board edge unless it states one.
pub const DEFAULT_CLEARANCE: Nm = Nm(200_000);
pub const VIA_DRILL: Nm = Nm(300_000);
pub const VIA_DIAMETER: Nm = Nm(600_000);

/// The defaults of routed copper where the layout states none: from the project's fab target
/// (`zap_geom::layers::fab`), else the constants above.
#[derive(Clone, PartialEq, Eq)]
pub struct RouteRules {
    pub width: Nm,
    pub clearance: Nm,
    pub via_drill: Nm,
    pub via_diameter: Nm,
    /// The least gap between routed copper and the edge of the board or a cutout.
    pub edge: Nm,
    /// The least gap between the hole of a via and one of a pad.
    pub hole_gap: Nm,
    /// The least gap between routed copper and the wall of a hole without copper.
    pub bare_hole: Nm,

    /// Which vias the fab makes; the sizes above are those of one through the board.
    pub process: ViaProcess,
}

/// What pinned wires were found with is known by this text: `bare_hole` came later and is no part of it, so that the wires of
/// boards it says nothing new about stay as they are (`RouteSolver::inputs` reads it where it does).
impl std::fmt::Debug for RouteRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let RouteRules {
            width,
            clearance,
            via_drill,
            via_diameter,
            edge,
            hole_gap,
            bare_hole: _,
            process,
        } = self;
        f.debug_struct("RouteRules")
            .field("width", width)
            .field("clearance", clearance)
            .field("via_drill", via_drill)
            .field("via_diameter", via_diameter)
            .field("edge", edge)
            .field("hole_gap", hole_gap)
            .field("process", process)
            .finish()
    }
}
impl Default for RouteRules {
    fn default() -> RouteRules {
        RouteRules {
            width: DEFAULT_WIDTH,
            clearance: DEFAULT_CLEARANCE,
            via_drill: VIA_DRILL,
            via_diameter: VIA_DIAMETER,
            edge: DEFAULT_CLEARANCE,
            hole_gap: Nm::ZERO,
            bare_hole: Nm::ZERO,
            process: ViaProcess::Unknown,
        }
    }
}

impl RouteRules {
    /// The defaults of a fab target.
    pub fn of(profile: &zap_geom::layers::FabProfile) -> RouteRules {
        RouteRules {
            width: profile.track,
            clearance: profile.clearance,
            via_drill: profile.via_drill,
            via_diameter: profile.via_diameter,
            edge: profile.min_edge_clearance,
            hole_gap: profile.min_hole_to_hole,
            bare_hole: profile.min_hole_to_copper,
            process: ViaProcess::of(profile),
        }
    }
}
/// A bundle's centre line drops a first or last link shorter than this (see [`route_tracks`]).
const BUNDLE_LINK: Nm = Nm(150_000);
/// How near the line through a bundle's ends the middle of a part counts as on it, in nanometres.
const ON_THE_LINE: f64 = 1_000.0;

/// A piece of a bundle's centre line: routed (the index of its request) or through stated vertices.
enum SpinePiece {
    Auto(usize),
    Manual(Vec<Point2>),
}

/// How a bundle leaves the ends of its members at one side.
struct BundleLeg {
    /// The straight piece of the centre line.
    from: Point2,
    to: Point2,
    /// From the center of a pad to its end: each member leaves its own pad straight before they come together, for
    /// between the pads there may be another, or no room for the bundle.
    out: Vec2,
}

/// A bundle between planning and laying (see `Ctx::bundle_plan`).
struct BundlePlan {
    /// The members' indices among the tracks, in the stated order.
    members: Vec<usize>,
    /// Each member's ends of the bundled part.
    ends: Vec<(Point2, Point2)>,
    /// 1 when the bundle fans out (runs between the second and second-to-last nodes), else 0.
    lo: usize,
    start: Point2,
    end: Point2,
    /// What each member runs straight from its own end, at the start and at the end.
    outs: (Vec2, Vec2),
    pieces: Vec<SpinePiece>,
    /// The widest member.
    width: Nm,
    /// Between neighbouring members' centres.
    pitch: i64,
}
/// The width a wide `route(..)` link narrows to near a pad it cannot leave at its own width.
pub const NECK_WIDTH: Nm = Nm(200_000);
/// What a via of an auto span or of `route(..)` costs: as much as 5 mm of track (in tenths of the
/// default router's 0.1 mm pitch), so routes change layers only to get past something. On sensor-node
/// 1.5 mm gave 39 signal vias, 3 mm 37 (and a pour neck), 5 mm 36, 8 mm 34 with long detours.
pub const VIA_COST: u32 = 500;
/// What an auto span of a track changes layers through; only a `route` states other kinds.
const JOB_VIAS: [ViaKind; 1] = [ViaKind::Through];
/// The gap between the holes of two vias (the common fab minimum).
pub const VIA_HOLE_GAP: Nm = Nm(500_000);
/// The skew a differential pair (a bundle of two members) is matched to unless it states one: the shorter member gets a
/// meander until the lengths differ by at most this (5 mil, the usual USB 2.0 high-speed budget).
pub const PAIR_SKEW_TOLERANCE: Nm = Nm(127_000);
/// The highest bump a pair's meander makes.
const MEANDER_MAX_HEIGHT: Nm = Nm(1_000_000);
/// How far a fan-out via's copper stays from any pad's copper (a web of solder mask between them).
const VIA_PAD_GAP_FANOUT: Nm = Nm(100_000);
/// With [`RouteOptions::fan_out`], the longest link of a zone net that is routed (between nearest pad centres:
/// a pin on the edge of a 7 mm QFN to its exposed pad).
const ZONE_LINK_MAX: Nm = Nm(4_000_000);

/// The copper and the temperature rise that widths and vias for a stated current count on: 35 µm outside, and
/// `Context.copper_rise` where a design states none. Inner layers, thinner copper and other rises need a stated width;
/// `pdn.current` judges what is laid with the real ones.
const USUAL_COPPER: Nm = Nm(35_000);
const USUAL_KELVIN: f64 = USUAL_RISE as f64 * 1e-3;
/// Widths for a current come in steps of this.
const WIDTH_STEP: i64 = 50_000;
/// Beyond this current a track is no longer what carries it.
const MOST_AMPERES: f64 = 10.0;

/// The width a track needs for `amperes` by the equation of IPC-2221, never below [`DEFAULT_WIDTH`]; `None` above 10 A.
pub fn width_for_current(amperes: f64) -> Option<Nm> {
    let width = width_for(amperes, USUAL_COPPER, USUAL_KELVIN, Cooling::Outside);
    let steps = (width.0 + WIDTH_STEP - 1) / WIDTH_STEP;
    (amperes <= MOST_AMPERES).then_some(DEFAULT_WIDTH.max(Nm(steps * WIDTH_STEP)))
}

/// The largest finite upper bound of the `current` fields of a net's members, in amperes.
pub fn net_current(design: &Design, members: &[Path]) -> Option<f64> {
    members
        .iter()
        .filter_map(|m| design.field(&m.child("current")))
        .filter_map(|f| f.value().hull())
        .map(|i| i.hi_f64())
        .filter(|hi| hi.is_finite() && *hi > 0.0)
        .fold(None, |acc: Option<f64>, hi| Some(acc.map_or(hi, |a| a.max(hi))))
}

/// A track as laid: where its nodes ended up and whether every span has copper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutedTrack {
    pub path: Path,
    pub net: Option<String>,
    /// Each node's name and position (`None`: not resolved), in chain order.
    pub nodes: Vec<(String, Option<Point2>)>,
    /// Every span has copper.
    pub complete: bool,
}

/// The copper of a layout's tracks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoutedCopper {
    pub copper: Vec<CopperItem>,
    pub vias: Vec<Via>,
    pub tracks: Vec<RoutedTrack>,
    pub diagnostics: Vec<Diagnostic>,
    /// The differential pairs (bundles of two members): lengths and skew.
    pub pairs: Vec<PairSkew>,
}

/// A routed differential pair (a bundle of two tracks): each member's length from end to end (its
/// fan-out spans counted as the straight lines between their nodes) after matching, and the skew.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairSkew {
    pub bundle: Path,
    pub members: [Path; 2],
    pub lengths: [Nm; 2],
    pub skew: Nm,
    /// Length the meander added to the shorter member.
    pub added: Nm,
}
/// A pad's copper on the board.
#[derive(Clone, Debug)]
struct PadCopper {
    /// The pin's first pad.
    center: Point2,
    /// Every pad of the pin (a pin may sit on several pads), the first included.
    centers: Vec<Point2>,
    /// Stackup indices of the copper layers it is on.
    layers: Vec<usize>,
}

/// One pad of a pin. Every pad is an end of its own: a part need not join two pads of one pin inside, so only copper does.
#[derive(Clone, Debug)]
struct PadEnd {
    center: Point2,
    /// Stackup indices of the copper layers it is on.
    layers: Vec<usize>,
    outline: Vec<Point2>,
    /// An exposed pad: wide enough for vias of its own (`via.in_pad`), with other pads on two opposite sides.
    exposed: bool,
}

/// The pads of a board as the router sees them.
#[derive(Default)]
struct Pads {
    by_pin: BTreeMap<Path, PadCopper>,
    ends: BTreeMap<Terminal, PadEnd>,
    obstacles: Vec<Obstacle>,
}

/// Narrower pads take no thermal vias: the rule `via.in_pad` of std reads an open via there as one that draws the solder in.
const EXPOSED_MIN: Nm = Nm(1_000_000);

/// Whether the pad `index` of a footprint is an exposed pad.
fn is_exposed(pads: &[zap_geom::footprint::Pad], index: usize) -> bool {
    let pad = &pads[index];
    let (w, h) = (pad.size.0.0, pad.size.1.0);
    if !matches!(pad.kind, PadKind::Smd) || w.min(h) <= EXPOSED_MIN.0 {
        return false;
    }
    let beside = |dx: fn(Point2) -> i64| {
        let of = |p: &zap_geom::footprint::Pad| dx(p.center) - dx(pad.center);
        let others = || {
            pads.iter()
                .enumerate()
                .filter(|(i, _)| *i != index)
                .map(|(_, p)| of(p))
        };
        let half = w.max(h) / 2;
        others().any(|d| d > half) && others().any(|d| d < -half)
    };
    beside(|p| p.x.0) || beside(|p| p.y.0)
}
/// The copper of every placed pad by pin, and with `obstacles_at` every pad and hole as a routing obstacle: from the wall of a
/// hole without copper that much is kept at least.
fn pad_copper(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    netlist: &Netlist,
    obstacles_at: Option<Nm>,
) -> Pads {
    let mut pads = BTreeMap::new();
    let mut ends = BTreeMap::new();
    let mut obstacles = Vec::new();
    for path in design.instances().keys() {
        if !design.is_on_board(path) {
            continue;
        }
        let Some(world) = board.placements.world(path) else {
            continue;
        };
        let part = resolve(design, path, footprints);
        for ((index, (pad, pin)), end) in part
            .footprint
            .pads
            .iter()
            .zip(&part.pins)
            .enumerate()
            .zip(terminals(&part))
        {
            let frame = world.frame;
            let Some(center) = frame.apply_point(pad.center) else {
                continue;
            };
            let layers = board.pad_layers(pad.kind, world.side, center);
            let outline = pad.land_within(zones::TOLERANCE);
            let Some(outline) = outline
                .iter()
                .map(|p| frame.apply_point(*p))
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let net = pin
                .as_ref()
                .filter(|_| !matches!(pad.kind, PadKind::Hole(_)))
                .and_then(|pin| netlist.net_of(pin))
                .map(|n| n.name.clone())
                // Copper like any other to what voltages ask for, though no net.
                .or_else(|| {
                    let pin = pin.as_ref().filter(|_| board.distances.is_some())?;
                    (!matches!(pad.kind, PadKind::Hole(_))).then(|| pin.to_string())
                });
            let bare = matches!(pad.kind, PadKind::Hole(_));
            for (layer, gap) in layers.iter().filter_map(|l| Some((l, obstacles_at?))) {
                obstacles.push(Obstacle {
                    layer: *layer,
                    net: net.clone(),
                    shape: Shape::Polygon(outline.clone()),
                    pad: true,
                    vias_only: false,
                    clearance: if bare { gap } else { Nm::ZERO },
                });
            }
            if let Some(end) = end {
                let pad = PadEnd {
                    center,
                    layers: layers.clone(),
                    outline: outline.clone(),
                    exposed: is_exposed(&part.footprint.pads, index),
                };
                ends.insert(end, pad);
            }
            if let (Some(pin), false) = (pin, matches!(pad.kind, PadKind::Hole(_))) {
                let entry = pads.entry(pin.clone()).or_insert(PadCopper {
                    center,
                    centers: Vec::new(),
                    layers: Vec::new(),
                });
                entry.centers.push(center);
                for layer in layers {
                    if !entry.layers.contains(&layer) {
                        entry.layers.push(layer);
                    }
                }
            }
        }
    }
    Pads {
        by_pin: pads,
        ends,
        obstacles,
    }
}

/// Around the holes of pads, plated or not, where the hole of a via would come too close. A via is known by its copper,
/// so what that has beyond its hole counts for the gap.
fn drill_areas(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    menu: &ViaMenu,
    gap: Nm,
) -> Vec<Obstacle> {
    let Some(layer) = board.stackup.copper().first().copied() else {
        return Vec::new();
    };
    let gap = Nm(gap.0 - menu.least_ring().0);
    if gap.0 <= 0 {
        return Vec::new();
    }
    let parts = zap_geom::board::footprint::parts_at(design, &board.placements, footprints);
    let mut out = Vec::new();
    for part in &parts {
        let Some(world) = &part.world else { continue };
        for pad in zones::pad_shapes(&part.part.footprint, world, board) {
            let Some(drill) = pad.drill else { continue };
            let around = drill
                .shape
                .offset(gap, zap_geom::poly::Join::Round, zones::TOLERANCE);
            let pieces = around.map(|a| simple_pieces(&a)).unwrap_or_default();
            out.extend(pieces.into_iter().map(|piece| Obstacle {
                layer,
                net: None,
                shape: Shape::Polygon(piece),
                pad: false,
                vias_only: true,
                clearance: Nm::ZERO,
            }));
        }
    }
    out
}
/// The areas of `layout` that take no copper, as copper of no net from which a route keeps its clearance, and those
/// that take no vias.
fn keepouts(layout: &BoardLayout, board: &Board) -> Vec<Obstacle> {
    let mut out = Vec::new();
    for keepout in layout.keepouts.iter().filter(|k| k.copper || k.vias) {
        let shape = zones::placed_shape(&keepout.shape, &keepout.instance, &board.placements);
        let mut layers: Vec<usize> = keepout
            .layers
            .iter()
            .flat_map(|l| board.layers_of(l, |region| region.overlaps(&shape)))
            .collect();
        layers.sort_unstable();
        layers.dedup();
        for piece in simple_pieces(&shape) {
            let area = |layer: &usize, vias_only| Obstacle {
                layer: *layer,
                net: None,
                shape: Shape::Polygon(piece.clone()),
                pad: false,
                vias_only,
                clearance: Nm::ZERO,
            };
            if keepout.copper {
                out.extend(layers.iter().map(|layer| area(layer, false)));
            }
            // A via has copper on every layer, also on those the routes of a batch do not use.
            out.extend(layers.first().map(|layer| area(layer, true)));
        }
    }
    out
}

/// The clearances that tracks and routes of the layout state. One that states none asks nothing of the others: a route
/// with a smaller clearance than the usual one may keep to that beside it.
struct Stated {
    tracks: Vec<Option<Nm>>,
    routes: Vec<Option<Nm>>,
}

impl Stated {
    fn of(layout: &BoardLayout) -> Stated {
        Stated {
            tracks: layout.tracks.iter().map(|t| t.clearance).collect(),
            routes: layout.autoroutes.iter().map(|r| r.clearance).collect(),
        }
    }

    /// What the copper of `by` asks for. A pour and drawn copper ask for nothing: a pour gives way to what is routed.
    fn clearance(&self, by: &LaidBy) -> Nm {
        let stated = match by {
            LaidBy::Track { index, .. } => self.tracks.get(*index),
            LaidBy::Router { route, .. } | LaidBy::FanOut { route, .. } => {
                route.and_then(|i| self.routes.get(i))
            }
            LaidBy::Hand | LaidBy::Zone(_) | LaidBy::Artwork(_) | LaidBy::Generated(_) => None,
        };
        stated.copied().flatten().unwrap_or(Nm::ZERO)
    }
}

fn edge_of(board: &Board, clearance: Nm) -> Edge<'_> {
    Edge {
        outline: &board.outline.outer,
        cutouts: &board.outline.holes,
        clearance,
    }
}

/// What the regions of a board forbid: copper on a layer its region does not have, and vias where no hole may be or
/// across the border of two regions with different vias.
fn region_obstacles(board: &Board, menu: &ViaMenu, process: &ViaProcess) -> Vec<Obstacle> {
    let copper = board.stackup.copper();
    let (mut out, mut borders) = (Vec::new(), Vec::new());
    let mut close = |layer: usize, area: &zap_geom::poly::Shape, vias_only: bool| {
        out.extend(simple_pieces(area).into_iter().map(|piece| Obstacle {
            layer,
            net: None,
            shape: Shape::Polygon(piece),
            pad: false,
            vias_only,
            clearance: Nm::ZERO,
        }));
    };
    for layer in &copper {
        for region in board.regions_without(*layer) {
            close(*layer, &region.area, false);
        }
    }
    if let Some(first) = copper.first() {
        let border = |(a, b)| Obstacle {
            layer: *first,
            net: None,
            shape: Shape::Segment {
                a,
                b,
                half_width: Nm::ZERO,
            },
            pad: false,
            vias_only: true,
            clearance: Nm::ZERO,
        };
        borders.extend(menu.borders().map(border));
        // A shape beyond the kernel's range is off the board; the design rules report it.
        for area in board.regions.closed_to_holes(process.fab()).unwrap_or_default() {
            close(*first, &area, true);
        }
    }
    out.append(&mut borders);
    out
}
/// Polygons without holes that cover `shape`: its own, or the triangles of those with holes.
pub(crate) fn simple_pieces(shape: &zap_geom::poly::Shape) -> Vec<Vec<Point2>> {
    let mut out = Vec::new();
    for polygon in shape.polygons() {
        if polygon.holes().is_empty() {
            out.push(polygon.outer().points().to_vec());
        } else {
            out.extend(triangles(&zap_geom::poly::Shape::from_polygon(polygon.clone())));
        }
    }
    out
}

/// The triangles of a shape by their corners.
pub(super) fn triangles(shape: &zap_geom::poly::Shape) -> Vec<Vec<Point2>> {
    let t = shape.triangulate();
    let corners = |tri: &[u32; 3]| {
        tri.iter()
            .filter_map(|i| t.points.get(*i as usize).copied())
            .collect()
    };
    t.triangles.iter().map(corners).collect()
}

/// The copper layer a track names at a point.
fn track_layer(board: &Board, layer: &TrackLayer, at: Option<Point2>) -> Option<usize> {
    board.layer_of(layer, |region| at.is_none_or(|at| region.contains(at)))
}
fn add(p: Point2, v: Vec2) -> Option<Point2> {
    Some(Point2::new(p.x.checked_add(v.x)?, p.y.checked_add(v.y)?))
}

fn snap(v: Nm, grid: Nm) -> Nm {
    let g = grid.0.max(1);
    Nm((v.0 + g / 2).div_euclid(g) * g)
}

fn round_nm(x: f64) -> Option<Nm> {
    zap_base::num::round::round_f64_to_i64(x).map(Nm)
}

/// `p` moved onto the nearest ray from `from` whose angle is a multiple of `step` (microdegrees).
fn snap_angle(from: Point2, p: Point2, step: i64) -> Option<Point2> {
    let (dx, dy) = ((p.x.0 - from.x.0) as f64, (p.y.0 - from.y.0) as f64);
    if dx.abs() < 0.5 && dy.abs() < 0.5 {
        return Some(p);
    }
    let step_rad = (step as f64) * core::f64::consts::PI / 180_000_000.0;
    let theta = zap_base::num::math::atan2(dy, dx);
    let k = zap_base::num::round::round_f64_to_i64(theta / step_rad)?;
    let (s, c) = zap_base::num::math::sin_cos((k as f64) * step_rad);
    let t = (dx * c + dy * s).max(0.0);
    Some(Point2::new(
        round_nm(from.x.0 as f64 + t * c)?,
        round_nm(from.y.0 as f64 + t * s)?,
    ))
}

fn length(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|w| zap_base::num::math::hypot((w[1].x.0 - w[0].x.0) as f64, (w[1].y.0 - w[0].y.0) as f64))
        .sum()
}

/// Splits `points` at `fractions` (ascending, in (0, 1)) of its length; returns the pieces and the split
/// points.
fn split_at(points: &[Point2], fractions: &[f64]) -> Option<(Vec<Vec<Point2>>, Vec<Point2>)> {
    let total = length(points);
    let mut pieces = Vec::new();
    let mut splits = Vec::new();
    let mut current = vec![*points.first()?];
    let mut walked = 0.0;
    let mut targets = fractions.iter().map(|f| f * total).peekable();
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let seg = zap_base::num::math::hypot((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        while let Some(&t) = targets.peek() {
            if seg <= 0.0 || t > walked + seg {
                break;
            }
            let f = (t - walked) / seg;
            let at = Point2::new(
                round_nm(a.x.0 as f64 + f * (b.x.0 - a.x.0) as f64)?,
                round_nm(a.y.0 as f64 + f * (b.y.0 - a.y.0) as f64)?,
            );
            if current.last() != Some(&at) {
                current.push(at);
            }
            pieces.push(std::mem::replace(&mut current, vec![at]));
            splits.push(at);
            targets.next();
        }
        if current.last() != Some(&b) {
            current.push(b);
        }
        walked += seg;
    }
    pieces.push(current);
    (splits.len() == fractions.len()).then_some((pieces, splits))
}

/// `points` with rectangular bumps (out, along, back) on its longest straight segment that has room, on the side away
/// from `partner`, adding `need` of length (within a nanometre per bump), every new segment accepted by
/// `clear`; `None` when the segment is too short or the bumps do not keep their clearance at any height
/// up to [`MEANDER_MAX_HEIGHT`].
fn meander(
    points: &[Point2],
    partner: &[Point2],
    need: f64,
    width: Nm,
    clearance: Nm,
    clear: impl Fn(Point2, Point2) -> bool,
) -> Option<Vec<Point2>> {
    if points.len() < 4 {
        return None;
    }
    // The segments that are not a first or last leg to a pad, longest first.
    let mut segs: Vec<(usize, f64)> = (1..points.len() - 2)
        .map(|i| (i, length(&points[i..=i + 1])))
        .collect();
    segs.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    segs.into_iter()
        .find_map(|(seg, len)| meander_on(points, seg, len, partner, need, width, clearance, &clear))
}

/// [`meander`] on segment `seg` (of length `len`) of `points`.
#[allow(clippy::too_many_arguments)]
fn meander_on(
    points: &[Point2],
    seg: usize,
    len: f64,
    partner: &[Point2],
    need: f64,
    width: Nm,
    clearance: Nm,
    clear: &impl Fn(Point2, Point2) -> bool,
) -> Option<Vec<Point2>> {
    let (a, b) = (points[seg], points[seg + 1]);
    let (ux, uy) = (((b.x.0 - a.x.0) as f64) / len, ((b.y.0 - a.y.0) as f64) / len);
    // Outward: the normal pointing away from the partner's nearest point to the segment's middle.
    let mid = (
        (a.x.0 as f64 + b.x.0 as f64) / 2.0,
        (a.y.0 as f64 + b.y.0 as f64) / 2.0,
    );
    let near = partner
        .windows(2)
        .map(|w| {
            let q = nearest_point(mid, w[0], w[1]);
            (zap_base::num::math::hypot(q.0 - mid.0, q.1 - mid.1), q)
        })
        .min_by(|x, y| x.0.total_cmp(&y.0))?
        .1;
    let (mut nx, mut ny) = (-uy, ux);
    if nx * (mid.0 - near.0) + ny * (mid.1 - near.1) < 0.0 {
        (nx, ny) = (-nx, -ny);
    }
    // Bumps as wide as their gaps, three track widths (keeps the bump's own sides apart).
    let pitch = (3 * width.0).max(2 * (width.0 + clearance.0)) as f64;
    let room = len - 2.0 * pitch;
    let slots = (room / (2.0 * pitch)).floor();
    if slots < 1.0 {
        return None;
    }
    let max_h = MEANDER_MAX_HEIGHT.0 as f64;
    let count = (need / (2.0 * max_h)).ceil().max(1.0);
    if count > slots {
        return None;
    }
    let h = need / (2.0 * count);
    let at = |s: f64, o: f64| -> Option<Point2> {
        Some(Point2::new(
            round_nm(a.x.0 as f64 + ux * s + nx * o)?,
            round_nm(a.y.0 as f64 + uy * s + ny * o)?,
        ))
    };
    // Centred on the segment.
    let start = (len - (2.0 * count - 1.0) * pitch) / 2.0;
    let mut bumps = Vec::new();
    for i in 0..usize::try_from(zap_base::num::round::round_f64_to_i64(count)?).ok()? {
        let s0 = start + (i as f64) * 2.0 * pitch;
        let (p0, p1, p2, p3) = (at(s0, 0.0)?, at(s0, h)?, at(s0 + pitch, h)?, at(s0 + pitch, 0.0)?);
        if !(clear(p0, p1) && clear(p1, p2) && clear(p2, p3)) {
            return None;
        }
        bumps.extend([p0, p1, p2, p3]);
    }
    let mut out = points[..=seg].to_vec();
    out.extend(bumps);
    out.extend_from_slice(&points[seg + 1..]);
    Some(out)
}

/// The point of the segment `a b` nearest to `p`.
fn nearest_point(p: (f64, f64), a: Point2, b: Point2) -> (f64, f64) {
    let (ax, ay) = (a.x.0 as f64, a.y.0 as f64);
    let (dx, dy) = (b.x.0 as f64 - ax, b.y.0 as f64 - ay);
    let len2 = dx * dx + dy * dy;
    if len2 <= 0.0 {
        return (ax, ay);
    }
    let t = (((p.0 - ax) * dx + (p.1 - ay) * dy) / len2).clamp(0.0, 1.0);
    (ax + t * dx, ay + t * dy)
}
/// `points` offset by `d` to the left of its direction, corners mitred.
fn offset_polyline(points: &[Point2], d: f64) -> Option<Vec<Point2>> {
    let n = points.len();
    if n < 2 {
        return Some(points.to_vec());
    }
    let normal = |a: Point2, b: Point2| -> (f64, f64) {
        let (dx, dy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        let len = zap_base::num::math::hypot(dx, dy);
        if len <= 0.0 {
            (0.0, 0.0)
        } else {
            (-dy / len, dx / len)
        }
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (nx, ny) = if i == 0 {
            let (x, y) = normal(points[0], points[1]);
            (x * d, y * d)
        } else if i == n - 1 {
            let (x, y) = normal(points[n - 2], points[n - 1]);
            (x * d, y * d)
        } else {
            let (ax, ay) = normal(points[i - 1], points[i]);
            let (bx, by) = normal(points[i], points[i + 1]);
            let denom = 1.0 + ax * bx + ay * by;
            if denom < 1e-6 {
                (ax * d, ay * d)
            } else {
                ((ax + bx) * d / denom, (ay + by) * d / denom)
            }
        };
        let p = points[i];
        out.push(Point2::new(
            round_nm(p.x.0 as f64 + nx)?,
            round_nm(p.y.0 as f64 + ny)?,
        ));
    }
    Some(out)
}

/// One auto run to route: nodes `from..=to` of a track, the free nodes inside placed along the route.
struct Job {
    track: usize,
    from: usize,
    to: usize,
}

struct Ctx<'a, 'p> {
    design: &'a Design,
    board: &'a Board,
    footprints: &'a Footprints,
    router: &'a dyn Router,
    netlist: Arc<Netlist>,
    pads: BTreeMap<Path, PadCopper>,
    ends: BTreeMap<Terminal, PadEnd>,
    /// Empty where nothing is `searched`.
    obstacles: Vec<Obstacle>,
    /// Whether a wire is looked for: only that asks what is in its way.
    searched: bool,
    stated: Stated,
    out: RoutedCopper,
    rules: RouteRules,
    /// The vias the stackup and the fab allow.
    menu: ViaMenu,
    /// Links of zone nets are left to fan-out and the pours.
    fan_out: bool,
    /// Inner copper layers a zone covers whole (planes): routes do not cut them.
    planes: Vec<usize>,
    /// What each impedance profile of a route gives.
    profiles: BTreeMap<ImpedanceSpec, profile::Widths>,
    /// What the copper laid now belongs to.
    by: LaidBy,
    /// The pinned wires, in a pass that keeps them.
    keep: Option<Keep<'p>>,
}

impl Laying<'_> {
    fn by(&self, span: Option<usize>) -> LaidBy {
        LaidBy::Track {
            path: self.spec.path.clone(),
            index: self.index,
            span,
        }
    }
}

/// One track while it is laid.
struct Laying<'a> {
    spec: &'a TrackSpec,
    net: Option<String>,
    positions: Vec<Option<Point2>>,
    /// The stackup layer of each span.
    layers: Vec<Option<usize>>,
    widths: Vec<Nm>,
    clearance: Nm,
    /// Spans with copper.
    done: Vec<bool>,
    ok: bool,
    /// By position in the tracks of the layout.
    index: usize,
}

/// Items of pinned copper beside the wires between two pins: the fan-out of a pin, a link that joins two pieces of a
/// zone's net.
pub(crate) const FAN: &str = "fan ";
pub(crate) const JOIN: &str = "join ";
/// Between the two pins of a link.
pub(crate) const TO: &str = " -> ";

/// For a net no `route(..)` covers.
static ANY_NET: std::sync::LazyLock<AutoRouteSpec> =
    std::sync::LazyLock::new(|| AutoRouteSpec::of(None, Span::DETACHED));

/// The item of the wire between two pins.
fn link_name(a: &Terminal, b: &Terminal) -> String {
    format!("{a}{TO}{b}")
}

impl<'a, 'p> Ctx<'a, 'p> {
    /// The board with the copper it carries.
    fn new(
        design: &'a Design,
        board: &'a Board,
        layout: &zap_model::BoardLayout,
        footprints: &'a Footprints,
        router: &'a dyn Router,
        options: &RouteOptions,
        keep: Option<Keep<'p>>,
    ) -> Ctx<'a, 'p> {
        let mut ctx = Ctx::stated(design, board, layout, footprints, router, options, keep);
        ctx.searched = true;
        ctx.obstacles = ctx.board_obstacles(layout, options);
        for via in &board.vias {
            ctx.keep_from_hole(via.at, via.drill, via.net.as_ref());
        }
        ctx
    }

    /// For a layout that leaves no wire to be found.
    fn stated(
        design: &'a Design,
        board: &'a Board,
        layout: &zap_model::BoardLayout,
        footprints: &'a Footprints,
        router: &'a dyn Router,
        options: &RouteOptions,
        keep: Option<Keep<'p>>,
    ) -> Ctx<'a, 'p> {
        let netlist = design.netlist();
        let Pads { by_pin, ends, .. } = pad_copper(design, board, footprints, &netlist, None);
        let ctx = Ctx {
            design,
            board,
            footprints,
            router,
            netlist,
            pads: by_pin,
            ends,
            obstacles: Vec::new(),
            searched: false,
            stated: Stated::of(layout),
            out: RoutedCopper::default(),
            menu: ViaMenu::of(board, &options.rules),
            rules: options.rules.clone(),
            fan_out: options.fan_out,
            planes: plane_layers(board, layout),
            profiles: BTreeMap::new(),
            by: LaidBy::Hand,
            keep,
        };
        ctx.with_profiles(layout)
    }

    /// What is in the way of wires before anything is laid.
    fn board_obstacles(&self, layout: &BoardLayout, options: &RouteOptions) -> Vec<Obstacle> {
        let (design, board, footprints) = (self.design, self.board, self.footprints);
        let bare = Some(options.rules.bare_hole);
        let mut obstacles = pad_copper(design, board, footprints, &self.netlist, bare).obstacles;
        obstacles.extend(board_obstacles(board, &self.stated));
        obstacles.extend(keepouts(layout, board));
        obstacles.extend(region_obstacles(board, &self.menu, &options.rules.process));
        let gap = options.rules.hole_gap;
        obstacles.extend(drill_areas(design, board, footprints, &self.menu, gap));
        obstacles
    }

    fn error(&mut self, span: Span, path: &Path, message: String) {
        self.out
            .diagnostics
            .push(Diagnostic::error(codes::ROUTE_INVALID, span, message).with_path(path.to_string()));
    }

    fn frame_of(&self, instance: &Path) -> Option<zap_geom::sketch::Frame> {
        if instance.is_root() {
            return Some(zap_geom::sketch::Frame::IDENTITY);
        }
        self.board.placements.frame(instance)
    }

    fn anchor_point(&self, anchor: &PlaceAnchor) -> Option<(Point2, zap_geom::sketch::Frame)> {
        let part = anchor.instance();
        let frame = self.board.placements.world(part)?.frame;
        let at = match anchor {
            PlaceAnchor::Pin { pin, .. } => self.pads.get(pin)?.center,
            PlaceAnchor::Pad { pin, pad, .. } => {
                let end = Terminal {
                    pin: pin.clone(),
                    pad: Some(pad.as_str().into()),
                };
                self.ends.get(&end)?.center
            }
            PlaceAnchor::Origin(_) => frame.apply_point(Point2::ORIGIN)?,
            PlaceAnchor::Item { .. } => return None,
            PlaceAnchor::Offset { anchor, by } => {
                let by = frame.apply_vec(zap_base::num::Vec2::new(by.x, by.y))?;
                self.anchor_point(anchor)?.0.checked_add(by)?
            }
            PlaceAnchor::Center(p) => {
                let fp = resolve(self.design, p, self.footprints).footprint;
                frame.apply_point(fp.courtyard_bounds().center())?
            }
        };
        Some((at, frame))
    }

    fn net_of_track(&self, spec: &TrackSpec) -> Option<String> {
        spec.on_net()
            .find_map(|path| self.netlist.net_of(path))
            .map(|n| n.name.clone())
    }

    /// The copper layers routes may use: every one but the inner planes.
    fn signal_layers(&self) -> Vec<usize> {
        self.board
            .stackup
            .copper()
            .into_iter()
            .filter(|l| !self.planes.contains(l))
            .collect()
    }

    /// The pad of a hole has copper on the planes too. A route that began there on one would run on through the plane.
    fn off_planes(&self, ends: &mut Vec<usize>) {
        if ends.iter().any(|l| !self.planes.contains(l)) {
            ends.retain(|l| !self.planes.contains(l));
        }
    }

    /// The copper layers a `route(..)` may use, and whether it states them.
    fn route_layers(&self, spec: &AutoRouteSpec) -> (Vec<usize>, bool) {
        let of_profile = spec.profile.as_ref().map(|p| &p.layers).filter(|l| !l.is_empty());
        let Some(stated) = spec.layers.as_ref().or(of_profile) else {
            return (self.signal_layers(), false);
        };
        let mut layers: Vec<usize> = stated
            .iter()
            .flat_map(|l| self.board.layers_of(l, |_| true))
            .collect();
        layers.sort_unstable();
        layers.dedup();
        (layers, true)
    }

    /// Works out the widths of the impedance profiles of the routes and tracks.
    fn with_profiles(mut self, layout: &BoardLayout) -> Self {
        for spec in &layout.autoroutes {
            if let Some(profile) = spec.profile.as_ref().filter(|_| spec.width.is_none()) {
                let (layers, _) = self.route_layers(spec);
                self.add_profile(layout, profile, layers);
            }
        }
        for spec in &layout.tracks {
            if let Some(profile) = spec.profile.as_ref().filter(|_| spec.width.is_none()) {
                let vias = spec.nodes.iter().filter_map(|n| n.via.as_ref());
                let named = std::iter::once(&spec.layer).chain(vias);
                let layers = named.flat_map(|l| self.board.layers_of(l, |_| true)).collect();
                self.add_profile(layout, profile, layers);
            }
        }
        self
    }

    /// Works out the widths of a profile on those of `layers` that it has none for.
    fn add_profile(&mut self, layout: &BoardLayout, profile: &ImpedanceSpec, mut layers: Vec<usize>) {
        layers.sort_unstable();
        layers.dedup();
        if let Some(known) = self.profiles.get(profile) {
            layers.retain(|l| !known.by_layer.contains_key(l));
        }
        if layers.is_empty() {
            return;
        }
        let found = profile::widths(self.board, layout, &self.netlist, profile, &layers);
        let known = self.profiles.entry(profile.clone()).or_default();
        known.by_layer.extend(found.by_layer);
        for fault in found.faults {
            if !known.faults.contains(&fault) {
                known.faults.push(fault);
            }
        }
    }

    /// Reports layers the board does not have and profiles that give no width, once per statement.
    fn check_routes(&mut self, layout: &BoardLayout) {
        let mut seen = Vec::new();
        for spec in &layout.autoroutes {
            if seen.contains(&spec.span) {
                continue;
            }
            seen.push(spec.span);
            for layer in spec.layers.iter().flatten() {
                if self.board.layers_of(layer, |_| true).is_empty() {
                    let message = format!("the stackup has no copper layer {layer:?} for this route");
                    let found = Diagnostic::error(codes::ROUTE_INVALID, spec.span, message);
                    self.out.diagnostics.push(found);
                }
            }
            if spec.width.is_none() {
                self.check_profile(spec.profile.as_ref(), spec.span, "route");
            }
        }
        for spec in layout.tracks.iter().filter(|t| t.width.is_none()) {
            self.check_profile(spec.profile.as_ref(), spec.span, "track");
        }
    }

    fn check_profile(&mut self, profile: Option<&ImpedanceSpec>, span: Span, what: &str) {
        let widths = profile.and_then(|p| self.profiles.get(p));
        for fault in widths.map_or(&[][..], |w| &w.faults) {
            let message = format!("the impedance profile of this {what} gives no width: {fault}");
            let found = Diagnostic::warning(codes::ROUTE_INVALID, span, message).with_hint(format!(
                "the {what} has the width for its current there; state a `width`, or a zone of the reference net on a layer beside it"
            ));
            self.out.diagnostics.push(found);
        }
    }

    fn default_width(&self, net: Option<&str>) -> Nm {
        self.amperes(net).map_or(self.rules.width, |a| {
            width_for_current(a.min(MOST_AMPERES)).unwrap_or(self.rules.width)
        })
    }

    /// What a net is stated to carry.
    fn amperes(&self, net: Option<&str>) -> Option<f64> {
        let net = self.netlist.net(net?)?;
        net_current(self.design, &net.members)
    }

    /// Copper of `net` along `points` on `layer`, an obstacle for what is routed after it.
    fn lay(&mut self, net: Option<&String>, layer: usize, points: Vec<Point2>, width: Nm) {
        let mut points = points;
        points.dedup();
        if points.len() < 2 {
            return;
        }
        let clearance = self.stated.clearance(&self.by);
        for w in points.windows(2).filter(|_| self.searched) {
            self.obstacles.push(Obstacle {
                layer,
                net: net.cloned(),
                shape: Shape::Segment {
                    a: w[0],
                    b: w[1],
                    half_width: Nm(width.0 / 2),
                },
                pad: false,
                vias_only: false,
                clearance,
            });
        }
        self.out.copper.push(CopperItem {
            layer,
            net: net.cloned(),
            geometry: CopperGeometry::Track { points, width },
            by: self.by.clone(),
        });
    }

    /// What copper of `net` with the clearance `own` keeps from an obstacle. A distance along the surface is kept
    /// straight, whatever is cut out.
    fn gap(&self, net: Option<&str>, own: Nm, obstacle: &Obstacle) -> Nm {
        let distances = self.board.distances.as_deref();
        let group = distances.map_or(0, |d| d.group(net));
        let asked = crate::route::geom::asked_of(distances, group, obstacle);
        own.max(obstacle.clearance).max(asked.widest())
    }

    fn edge(&self) -> Edge<'a> {
        edge_of(self.board, self.rules.edge)
    }

    /// The vias of `kinds` as a route may use them; `None` where there are none.
    fn via_rule(&self, kinds: &[ViaKind]) -> Option<ViaRule> {
        let mut rule = ViaRule {
            choices: self.menu.choices(kinds),
            elsewhere: self.menu.elsewhere(kinds),
            cost: VIA_COST,
            spacing: Nm::ZERO,
        };
        let widest = rule.all().map(|c| c.drill).max()?;
        rule.spacing = Nm(widest.0.saturating_add(VIA_HOLE_GAP.0));
        Some(rule)
    }

    /// As [`Self::via_rule`], each via as wide as the array that carries the current of `net`.
    fn array_rule(&self, kinds: &[ViaKind], net: Option<&str>) -> Option<ViaRule> {
        let mut rule = self.via_rule(kinds)?;
        if let Some(amperes) = self.amperes(net) {
            array::widen(&mut rule, amperes);
        }
        Some(rule)
    }
    /// Puts down a via of `net`, an obstacle for what is routed after it.
    fn lay_via(&mut self, net: Option<&String>, at: Point2, via: &ViaChoice) {
        let clearance = self.stated.clearance(&self.by);
        for layer in self.board.stackup.copper().into_iter().filter(|_| self.searched) {
            if !(via.from..=via.to).contains(&layer) {
                continue;
            }
            self.obstacles.push(Obstacle {
                layer,
                net: net.cloned(),
                shape: Shape::Segment {
                    a: at,
                    b: at,
                    half_width: Nm(via.diameter.0 / 2),
                },
                pad: false,
                vias_only: false,
                clearance,
            });
        }
        self.out.vias.push(Via {
            at,
            drill: via.drill,
            diameter: via.diameter,
            by: self.by.clone(),
            from: via.from,
            to: via.to,
            net: net.cloned(),
            make: ViaMake {
                micro: via.micro,
                ..ViaMake::default()
            },
        });
    }

    /// The vias that a track states, where they lie and between which layers.
    fn stated_vias(&self, l: &Laying<'_>) -> Vec<Via> {
        let mut out = Vec::new();
        for (k, node) in l.spec.nodes.iter().enumerate() {
            let (Some(via), Some(at)) = (&node.via, l.positions[k]) else {
                continue;
            };
            let before = match k.checked_sub(1) {
                None => {
                    let start = l.positions.iter().flatten().next().copied();
                    track_layer(self.board, &l.spec.layer, start)
                }
                Some(before) => l.layers.get(before).copied().flatten(),
            };
            if let (Some(a), Some(b)) = (before, track_layer(self.board, via, Some(at))) {
                let style = node.via_style.as_deref();
                let made = vias::stated(
                    self.board,
                    &self.menu,
                    &self.rules,
                    at,
                    (a, b),
                    style,
                    node.via_size,
                );
                out.push(Via {
                    net: l.net.clone(),
                    by: l.by(None),
                    ..made
                });
            }
        }
        out
    }

    /// Makes a stated via an obstacle: its copper for other nets, and its hole for every via.
    fn keep_clear_of(&mut self, via: &Via) {
        if !self.searched {
            return;
        }
        let disc = |radius: i64| Shape::Segment {
            a: via.at,
            b: via.at,
            half_width: Nm(radius),
        };
        let clearance = self.stated.clearance(&via.by);
        let copper = self.board.stackup.copper();
        for layer in copper.iter().copied().filter(|l| (via.from..=via.to).contains(l)) {
            self.obstacles.push(Obstacle {
                layer,
                net: via.net.clone(),
                shape: disc(via.diameter.0 / 2),
                pad: false,
                vias_only: false,
                clearance,
            });
        }
        self.keep_from_hole(via.at, via.drill, None);
    }

    /// Keeps the holes of the vias routed after it away from the hole of one at `at`. A via of the same `net` counts as
    /// well for the search; who checks a route lets those pass, since routes of one net may share a via.
    fn keep_from_hole(&mut self, at: Point2, drill: Nm, net: Option<&String>) {
        let gap = self.rules.hole_gap.0 - self.menu.least_ring().0;
        if let (Some(layer), true) = (self.board.stackup.copper().first(), self.searched && gap > 0) {
            self.obstacles.push(Obstacle {
                layer: *layer,
                net: net.cloned(),
                shape: Shape::Segment {
                    a: at,
                    b: at,
                    half_width: Nm(drill.0 / 2 + gap),
                },
                pad: false,
                vias_only: true,
                clearance: Nm::ZERO,
            });
        }
    }

    /// The vias of a route of `net`: for each change of the layer the one of `rule`, or as many as `amperes` need.
    fn lay_vias(
        &mut self,
        net: Option<&String>,
        route: &Route,
        rule: Option<&ViaRule>,
        amperes: Option<f64>,
    ) {
        for v in &route.vias {
            let Some(via) = rule.and_then(|r| r.between(v.at, v.from, v.to)) else {
                continue;
            };
            let (from, to) = (via.from, via.to);
            for off in array::of(via, amperes) {
                let at = Point2::new(Nm(v.at.x.0 + off.x.0), Nm(v.at.y.0 + off.y.0));
                // Routes of one net may share a via.
                let is_there = |o: &Via| o.at == at && o.net.as_ref() == net && o.from == from && o.to == to;
                if self.out.vias.iter().any(is_there) {
                    continue;
                }
                self.lay_via(net, at, via);
                self.keep_from_hole(at, via.drill, net);
                for layer in [v.from, v.to] {
                    self.lay(net, layer, vec![v.at, at], via.diameter);
                }
            }
        }
    }

    fn emit(&mut self, l: &mut Laying<'_>, span: usize, points: Vec<Point2>, width: Nm) {
        let Some(layer) = l.layers.get(span).copied().flatten() else {
            return;
        };
        self.emit_on(l, span, layer, points, width);
    }

    fn emit_on(&mut self, l: &mut Laying<'_>, span: usize, layer: usize, points: Vec<Point2>, width: Nm) {
        let first = self.out.copper.len();
        self.by = l.by(Some(span));
        self.lay(l.net.as_ref(), layer, points, width);
        if let Some(cut) = &l.spec.cut {
            let cut = zones::placed_shape(cut, &l.spec.instance, &self.board.placements);
            self.cut(first, &cut);
        }
        if let Some(d) = l.done.get_mut(span) {
            *d = true;
        }
    }

    /// Takes `area` out of the copper laid since `first`. What is routed later still keeps away from all of it.
    fn cut(&mut self, first: usize, area: &zap_geom::poly::Shape) {
        let laid = self.out.copper.split_off(first.min(self.out.copper.len()));
        for mut item in laid {
            if let Some(shape) = zones::item_shape(&item).filter(|s| s.overlaps(area)) {
                item.geometry = CopperGeometry::Area(shape.difference(area));
            }
            self.out.copper.push(item);
        }
    }
    /// Asks the router for the `requests` called `names`, all beside the copper laid so far. With pins, those that still
    /// fit are the answer.
    fn route_batch(&mut self, names: &[String], requests: &[Request]) -> Vec<Result<Route, Unrouted>> {
        if requests.is_empty() {
            return Vec::new();
        }
        let kept = self.keeping(|keep, place| keep.batch(place, names, requests));
        kept.unwrap_or_else(|| {
            let problem = Problem {
                edge: self.edge(),
                obstacles: &self.obstacles,
                distances: self.board.distances.as_deref(),
            };
            let field = relate::Field {
                router: self.router,
                problem,
                copper: &self.board.stackup.copper(),
            };
            field.route_all(requests)
        })
    }

    /// `work` with the pins and the board as it is now; `None` in a pass without pins.
    fn keeping<T>(&mut self, work: impl FnOnce(&mut Keep<'_>, &keep::Place<'_>) -> T) -> Option<T> {
        let mut keep = self.keep.take()?;
        let place = keep::Place {
            edge: self.edge(),
            obstacles: &self.obstacles,
            distances: self.board.distances.as_deref(),
            stackup: &self.board.stackup,
            router: self.router,
        };
        let done = work(&mut keep, &place);
        self.keep = Some(keep);
        Some(done)
    }

    /// Lays the pinned copper that no batch asks for: the fan-outs and joins of nets with a zone, which are there because
    /// of how the pours turned out.
    fn lay_extras(&mut self, layout: &zap_model::BoardLayout) {
        let names = |ctx: &Self, kind: &str| ctx.keep.as_ref().map_or_else(Vec::new, |k| k.names(kind));
        if layout.autoroutes.is_empty() {
            return;
        }
        let zoned = self.zone_nets(layout);
        let zone_net = |ctx: &Self, end: &Terminal| -> Option<String> {
            let net = ctx.netlist.net_of(&end.pin)?.name.clone();
            zoned.contains(&net).then_some(net)
        };
        for name in names(self, FAN) {
            let pin = name.strip_prefix(FAN).and_then(Terminal::parse);
            let Some((pin, net)) = pin.and_then(|pin| Some((pin.clone(), zone_net(self, &pin)?))) else {
                continue;
            };
            let Some(pad) = self.ends.get(&pin).cloned() else {
                continue;
            };
            let Some(layer) = pad.layers.first().copied() else {
                continue;
            };
            let fan = self.fan_net(layout, &net);
            let asked = fan.asked(pad.center, &self.board.stackup);
            let nets = vec![net.clone()];
            let mut request =
                Request::on_layer(pad.center, pad.center, layer, fan.width, fan.clearance, nets);
            request.via = self.via_rule(&fan.vias);
            if let Some(Some(Ok(route))) =
                self.keeping(|keep, place| keep.lay(place, &name, &asked, &request))
            {
                self.by = self.fan_by(layout, &net, &pin);
                self.lay_route(&net, &BTreeMap::new(), &route, request.via.as_ref(), None);
            }
        }
        for name in names(self, JOIN) {
            let ends = name.strip_prefix(JOIN).and_then(|n| n.split_once(TO));
            let Some((a, b)) = ends.and_then(|(a, b)| Some((Terminal::parse(a)?, Terminal::parse(b)?)))
            else {
                continue;
            };
            let Some(net) = zone_net(self, &a).filter(|n| zone_net(self, &b).as_ref() == Some(n)) else {
                continue;
            };
            let spec = self.spec_or_any(layout, &net);
            let Some(c) = self.connection(spec, &net, (&a, &b), &[], false) else {
                continue;
            };
            let asked = keep::asked(&c.request, &self.board.stackup);
            if let Some(Some(outcome)) =
                self.keeping(|keep, place| keep.lay(place, &name, &asked, &c.request))
            {
                self.apply_connection(&c, &outcome);
            }
        }
    }

    /// The names of the nets that have a zone.
    fn zone_nets(&self, layout: &zap_model::BoardLayout) -> BTreeSet<String> {
        let zones = layout.zones.iter().filter_map(|z| self.netlist.net_of(&z.net));
        zones.map(|n| n.name.clone()).collect()
    }

    /// Lays the copper of a route of `net`.
    fn lay_route(
        &mut self,
        net: &String,
        widths: &BTreeMap<usize, Nm>,
        route: &Route,
        rule: Option<&ViaRule>,
        amperes: Option<f64>,
    ) {
        for piece in &route.pieces {
            for (w, points) in piece.runs(route.width) {
                let own = widths.get(&piece.layer).filter(|_| w == route.width);
                let w = own.copied().unwrap_or(w);
                self.lay(Some(net), piece.layer, points, w);
            }
        }
        self.lay_vias(Some(net), route, rule, amperes);
    }
    /// Positions of the nodes that wait for nothing, the layer and the width of every span.
    fn prepare<'s>(&mut self, index: usize, spec: &'s TrackSpec) -> Laying<'s> {
        let net = self.net_of_track(spec);
        let mut ok = true;
        let frame = self.frame_of(&spec.instance);
        let mut positions = Vec::with_capacity(spec.nodes.len());
        for node in &spec.nodes {
            let pos = match &node.pos {
                NodePos::Pad { pin, .. } => match self.pads.get(pin) {
                    Some(p) => Some(p.center),
                    None => {
                        self.error(
                            node.span,
                            &spec.path,
                            format!("track `{}`: the pad of `{pin}` is not on the board", spec.path),
                        );
                        ok = false;
                        None
                    }
                },
                NodePos::Fixed(p) => frame.and_then(|f| f.apply_point(*p)),
                NodePos::Relative { anchor, offset } => self.anchor_point(anchor).and_then(|(at, f)| {
                    // In a mirrored module the offset is mirrored with it, and the part is not.
                    let mirrored = self.board.placements.is_mirrored(&spec.instance);
                    let y = if mirrored {
                        offset.y.checked_neg()?
                    } else {
                        offset.y
                    };
                    add(at, f.apply_vec(Vec2::new(offset.x, y))?)
                }),
                NodePos::Junction { .. } | NodePos::Free => None,
            };
            if pos.is_none() && matches!(node.pos, NodePos::Fixed(_) | NodePos::Relative { .. }) {
                self.error(
                    node.span,
                    &spec.path,
                    format!(
                        "track `{}`: node `{}` is not on the board (its anchor or block has no placement)",
                        spec.path, node.name
                    ),
                );
                ok = false;
            }
            positions.push(pos);
        }
        let start = positions.iter().flatten().next().copied();
        let mut current = track_layer(self.board, &spec.layer, start);
        let mut unknown = BTreeSet::new();
        if current.is_none() {
            unknown.insert(format!("{:?}", spec.layer));
        }
        let mut layers = Vec::with_capacity(spec.spans.len());
        for i in 0..spec.spans.len() {
            if let Some(via) = spec.nodes.get(i).and_then(|n| n.via.as_ref()) {
                current = track_layer(self.board, via, positions.get(i).copied().flatten());
                if current.is_none() {
                    unknown.insert(format!("{via:?}"));
                }
            }
            layers.push(current);
        }
        for layer in unknown {
            self.error(
                spec.span,
                &spec.path,
                format!("track `{}`: the stackup has no copper layer {layer}", spec.path),
            );
            ok = false;
        }
        let default = spec.width.unwrap_or_else(|| self.default_width(net.as_deref()));
        let of_profile = spec.profile.as_ref().filter(|_| spec.width.is_none());
        let of_profile = of_profile.and_then(|p| self.profiles.get(p)).map(|w| &w.by_layer);
        let mut node_width = None;
        let widths = spec
            .spans
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if let Some(w) = spec.nodes.get(i).and_then(|n| n.width) {
                    node_width = Some(w);
                }
                let on_layer = layers.get(i).copied().flatten();
                let on_layer = on_layer.and_then(|l| of_profile?.get(&l).copied());
                s.width.or(node_width).or(on_layer).unwrap_or(default)
            })
            .collect();
        Laying {
            index,
            spec,
            net,
            positions,
            layers,
            widths,
            clearance: spec.clearance.unwrap_or(self.rules.clearance),
            done: vec![false; spec.spans.len()],
            ok,
        }
    }

    /// Junction nodes take the position (and, for a track without pads, the net) of the node they name.
    fn junctions(&mut self, laying: &mut [Laying<'_>]) {
        let index: BTreeMap<Path, usize> = laying
            .iter()
            .enumerate()
            .map(|(i, l)| (l.spec.path.clone(), i))
            .collect();
        // A junction may name another junction: resolve in rounds until nothing changes.
        for _ in 0..laying.len() {
            let mut changed = false;
            for ti in 0..laying.len() {
                for k in 0..laying[ti].spec.nodes.len() {
                    let NodePos::Junction { track, node } = &laying[ti].spec.nodes[k].pos else {
                        continue;
                    };
                    let Some(&other) = index.get(track) else { continue };
                    let o = &laying[other];
                    let Some(j) = o.spec.nodes.iter().position(|n| n.name == *node) else {
                        continue;
                    };
                    let (position, net) = (o.positions[j], o.net.clone());
                    // The other track can have its place first and get its net rounds later.
                    if laying[ti].net.is_none() && net.is_some() {
                        laying[ti].net = net;
                        changed = true;
                    }
                    if laying[ti].positions[k].is_none() && position.is_some() {
                        laying[ti].positions[k] = position;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        for l in laying.iter_mut() {
            for (k, node) in l.spec.nodes.iter().enumerate() {
                if let (NodePos::Junction { track, node: name }, None) = (&node.pos, l.positions[k]) {
                    self.out.diagnostics.push(
                        Diagnostic::error(
                            codes::ROUTE_INVALID,
                            node.span,
                            format!(
                                "track `{}`: the junction `{track}.{name}` names no placed node of a track",
                                l.spec.path
                            ),
                        )
                        .with_path(l.spec.path.to_string()),
                    );
                    l.ok = false;
                }
            }
        }
    }

    /// A pad node of a pin with several pads attaches to the pad nearest its neighbour in the chain (the
    /// next node for the first, else the one before).
    fn choose_pads(&self, l: &mut Laying<'_>) {
        let n = l.spec.nodes.len();
        for k in 0..n {
            let NodePos::Pad { pin, .. } = &l.spec.nodes[k].pos else {
                continue;
            };
            let Some(pad) = self.pads.get(pin) else { continue };
            if pad.centers.len() < 2 {
                continue;
            }
            let neighbour = if k == 0 {
                l.positions.get(1)
            } else {
                l.positions.get(k - 1)
            };
            let Some(Some(to)) = neighbour.copied() else {
                continue;
            };
            let dist = |p: &Point2| {
                let (dx, dy) = (i128::from(p.x.0 - to.x.0), i128::from(p.y.0 - to.y.0));
                dx * dx + dy * dy
            };
            l.positions[k] = pad.centers.iter().min_by_key(|p| dist(p)).copied();
        }
    }
    /// `angle` then `grid` on every positioned node.
    fn snap(l: &mut Laying<'_>) {
        for k in 0..l.spec.nodes.len() {
            let node = &l.spec.nodes[k];
            let Some(mut p) = l.positions[k] else { continue };
            if let (Some(step), Some(Some(prev))) = (node.angle, k.checked_sub(1).map(|j| l.positions[j])) {
                p = snap_angle(prev, p, step.0).unwrap_or(p);
            }
            if let Some(g) = node.grid {
                p = Point2::new(snap(p.x, g), snap(p.y, g));
            }
            l.positions[k] = Some(p);
        }
    }

    /// Lays the manual spans and collects the auto runs.
    fn plan(&mut self, ti: usize, l: &mut Laying<'_>, jobs: &mut Vec<Job>, nodes: (usize, usize)) {
        let spec = l.spec;
        let n = nodes.1 + 1;
        let frame = self.frame_of(&spec.instance);
        let mut i = nodes.0;
        while i + 1 < n {
            let mut j = i + 1;
            while j < n - 1 && l.positions[j].is_none() && matches!(spec.nodes[j].pos, NodePos::Free) {
                j += 1;
            }
            let (Some(a), Some(b)) = (l.positions[i], l.positions[j]) else {
                let free_end = [i, j]
                    .into_iter()
                    .find(|k| matches!(spec.nodes[*k].pos, NodePos::Free));
                if let Some(k) = free_end {
                    let (span, path) = (spec.nodes[k].span, spec.path.clone());
                    self.error(
                        span,
                        &path,
                        format!(
                            "track `{path}`: free node `{}` needs positioned nodes around it, joined by auto spans",
                            spec.nodes[k].name
                        ),
                    );
                }
                i = j;
                continue;
            };
            let auto = (i..j).all(|s| spec.spans[s].mode == SpanMode::Auto);
            if j > i + 1 && (!auto || (i + 1..j).any(|k| spec.nodes[k].via.is_some())) {
                let (span, path) = (spec.nodes[i + 1].span, spec.path.clone());
                self.error(
                    span,
                    &path,
                    format!(
                        "track `{path}`: a free node lies between `auto` spans and is no via; state its position"
                    ),
                );
            } else if auto {
                jobs.push(Job {
                    track: ti,
                    from: i,
                    to: j,
                });
            } else if let SpanMode::Manual(vertices) = &spec.spans[i].mode {
                let inner: Option<Vec<Point2>> = vertices
                    .iter()
                    .map(|v| frame.and_then(|f| f.apply_point(*v)))
                    .collect();
                match inner {
                    Some(inner) => {
                        let mut points = vec![a];
                        points.extend(inner);
                        points.push(b);
                        let width = l.widths[i];
                        self.emit(l, i, points, width);
                    }
                    None => l.ok = false,
                }
            }
            i = j;
        }
    }

    /// The layers an end of a span may be on: every layer of its pad, else the span's.
    fn end_layers(&self, l: &Laying<'_>, node: usize, layer: usize) -> Vec<usize> {
        match &l.spec.nodes[node].pos {
            NodePos::Pad { pin, .. } => self
                .pads
                .get(pin)
                .map(|p| p.layers.clone())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| vec![layer]),
            _ => vec![layer],
        }
    }

    /// The request of an auto run. A run of one span may change layers through vias; a run through free
    /// nodes stays on its layer (the free nodes are placed along it).
    fn job_request(&self, job: &Job, l: &Laying<'_>) -> Option<Request> {
        let (a, b) = (l.positions[job.from]?, l.positions[job.to]?);
        let width = (job.from..job.to)
            .map(|s| l.widths[s])
            .max()
            .unwrap_or(self.rules.width);
        let layer = l.layers.get(job.from).copied().flatten()?;
        let mut request = Request::on_layer(a, b, layer, width, l.clearance, l.net.iter().cloned().collect());
        if job.to == job.from + 1 {
            request.from_layers = self.end_layers(l, job.from, layer);
            request.to_layers = self.end_layers(l, job.to, layer);
            if !self.planes.contains(&layer) {
                self.off_planes(&mut request.from_layers);
                self.off_planes(&mut request.to_layers);
            }
            request.layers = self.signal_layers();
            request.via = self.array_rule(&JOB_VIAS, l.net.as_deref());
        }
        request.priority = 1;
        Some(request)
    }

    fn unrouted(&mut self, path: &Path, span: Span, what: String, why: &Unrouted) {
        // Whoever shows a stale result says so once for all of it.
        if *why == Unrouted::Waiting {
            return;
        }
        self.out.diagnostics.push(
            Diagnostic::warning(
                codes::ROUTE_UNROUTED,
                span,
                format!(
                    "track `{path}`: no route {what}: {}; it stays in the ratsnest",
                    why_text(why)
                ),
            )
            .with_path(path.to_string())
            .with_hint(
                "lead it by hand: `path: [node(id: \"n1\", at: (x, y)), ..]` on its `track`, or make room",
            ),
        );
    }

    /// Lays the route of an auto run (or reports why there is none).
    fn apply_job(&mut self, job: &Job, l: &mut Laying<'_>, route: &Result<Route, Unrouted>) {
        let route = match route {
            Ok(route) => route,
            Err(why) => {
                let what = format!(
                    "from `{}` to `{}`",
                    l.spec.nodes[job.from].name, l.spec.nodes[job.to].name
                );
                let (path, span) = (l.spec.path.clone(), l.spec.spans[job.from].span);
                self.unrouted(&path, span, what, why);
                return;
            }
        };
        if job.to == job.from + 1 {
            let width = l.widths[job.from];
            for piece in &route.pieces {
                for (w, points) in piece.runs(route.width) {
                    let w = if w == route.width { width } else { w };
                    self.emit_on(l, job.from, piece.layer, points, w);
                }
            }
            if let Some(d) = l.done.get_mut(job.from) {
                *d = true;
            }
            let net = l.net.clone();
            self.by = l.by(Some(job.from));
            let rule = self.via_rule(&JOB_VIAS);
            let amperes = self.amperes(net.as_deref());
            self.lay_vias(net.as_ref(), route, rule.as_ref(), amperes);
            return;
        }
        let points = route.points();
        let free = job.to - job.from - 1;
        let fractions: Vec<f64> = (1..=free).map(|k| k as f64 / (free + 1) as f64).collect();
        let Some((pieces, splits)) = split_at(&points, &fractions) else {
            return;
        };
        for (k, at) in splits.into_iter().enumerate() {
            l.positions[job.from + 1 + k] = Some(at);
        }
        for (k, piece) in pieces.into_iter().enumerate() {
            let span = job.from + k;
            let width = l.widths[span];
            self.emit(l, span, piece, width);
        }
    }

    /// Plans a bundle as one centre line: its manual pieces, and a request per auto piece (pushed onto
    /// `requests`; all bundles are routed together). `None` when it cannot be laid.
    fn bundle_plan(
        &mut self,
        bundle: &BundleSpec,
        laying: &[Laying<'_>],
        requests: &mut Vec<Request>,
    ) -> Option<BundlePlan> {
        let members: Vec<usize> = bundle
            .members
            .iter()
            .filter_map(|m| laying.iter().position(|l| l.spec.path == *m))
            .collect();
        if members.len() != bundle.members.len() || members.iter().any(|m| !laying[*m].ok) {
            return None;
        }
        // With inner nodes on every member, the bundle runs from each member's second node to its
        // second-to-last; the spans to the pads are routed per member (the fan-out).
        let fan = members.iter().all(|m| laying[*m].spec.nodes.len() >= 3);
        let lo = usize::from(fan);
        let ends: Option<Vec<(Point2, Point2)>> = members
            .iter()
            .map(|m| {
                let l = &laying[*m];
                Some((
                    (*l.positions.get(lo)?)?,
                    (*l.positions.get(l.positions.len().checked_sub(1 + lo)?)?)?,
                ))
            })
            .collect();
        let ends = ends?;
        let mid = |pts: &mut dyn Iterator<Item = Point2>| -> Point2 {
            let v: Vec<Point2> = pts.collect();
            let n = i64::try_from(v.len()).unwrap_or(1).max(1);
            Point2::new(
                Nm(v.iter().map(|p| p.x.0).sum::<i64>() / n),
                Nm(v.iter().map(|p| p.y.0).sum::<i64>() / n),
            )
        };
        let start = mid(&mut ends.iter().map(|e| e.0));
        let end = mid(&mut ends.iter().map(|e| e.1));
        let leader = members[0];
        let lead = &laying[leader];
        let inner: Option<Vec<Point2>> = lead.positions[lo + 1..lead.positions.len() - 1 - lo]
            .iter()
            .copied()
            .collect();
        let Some(inner) = inner else {
            let path = lead.spec.path.clone();
            self.error(
                bundle.span,
                &path,
                format!(
                    "bundle `{}`: the inner nodes of `{path}` need positions",
                    bundle.path
                ),
            );
            return None;
        };
        let n = members.len();
        let width = members
            .iter()
            .map(|m| laying[*m].widths.first().copied().unwrap_or(self.rules.width))
            .max()
            .unwrap_or(self.rules.width);
        let pitch = width.0.saturating_add(bundle.spacing.0);
        let n_i = i64::try_from(n).unwrap_or(1);
        let total = Nm(width
            .0
            .saturating_mul(n_i)
            .saturating_add(bundle.spacing.0.saturating_mul(n_i - 1)));
        // The centre line belongs to no net of its own: the members' pads and fan-outs are obstacles for
        // it too, so no member is laid across the other's copper.
        let nets = vec![format!("bundle {}", bundle.path)];
        // Each end leaves its members' ends square: a straight leg across the line through them, away
        // from their part, so the offsets meet the ends in order.
        let leg = Nm(total.0.saturating_add(400_000));
        // Past the ends of the pads: the bundle is wider than what is free between them.
        let past = Nm(total
            .0
            .saturating_add(lead.clearance.0)
            .saturating_add(BUNDLE_LINK.0));
        // Straight long enough for the inner member of a turn at its end, and longer than a link that is dropped.
        let stub = Nm((total.0 / 2)
            .saturating_add(BUNDLE_LINK.0 / 3)
            .max(BUNDLE_LINK.0 * 2));
        let pins_at = |first: bool| -> Vec<&Path> {
            members
                .iter()
                .filter_map(|m| {
                    let nodes = &laying[*m].spec.nodes;
                    let node = if first { nodes.first() } else { nodes.last() };
                    match node.map(|n| &n.pos) {
                        Some(NodePos::Pad { pin, .. }) => Some(pin),
                        _ => None,
                    }
                })
                .collect()
        };
        let start_ends: Vec<Point2> = ends.iter().map(|e| e.0).collect();
        let end_ends: Vec<Point2> = ends.iter().map(|e| e.1).collect();
        // A bundle keeps its order only if it leaves one end on the left of the line through its members and the other
        // on the right. A part that lies between its pads leaves the side open, so it takes the one that fits.
        let fixed = (
            self.leg_side(start, &start_ends, &pins_at(true)),
            self.leg_side(end, &end_ends, &pins_at(false)),
        );
        // How far the left side of an end looks at `to`, from -1 to 1.
        let faces = |ends: &[Point2], from: Point2, to: Point2| {
            let (a, b) = (ends[0], ends[n - 1]);
            let (ux, uy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
            let (dx, dy) = ((to.x.0 - from.x.0) as f64, (to.y.0 - from.y.0) as f64);
            let hypot = zap_base::num::math::hypot;
            (ux * dy - uy * dx) / (hypot(ux, uy) * hypot(dx, dy)).max(1.0)
        };
        let towards = faces(&start_ends, start, end) >= faces(&end_ends, end, start);
        let left = match fixed {
            (Some(a), Some(b)) => (a, b),
            (Some(a), None) => (a, !a),
            (None, Some(b)) => (!b, b),
            (None, None) => (towards, !towards),
        };
        let start_leg = self.leg(start, &start_ends, &pins_at(true), left.0, (leg, past, stub));
        let end_leg = self.leg(end, &end_ends, &pins_at(false), left.1, (leg, past, stub));
        let mut spine_nodes = vec![start_leg.as_ref().map_or(start, |l| l.to)];
        spine_nodes.extend(inner);
        spine_nodes.push(end_leg.as_ref().map_or(end, |l| l.to));
        let frame = self.frame_of(&lead.spec.instance);
        let mut pieces = Vec::new();
        if let Some(leg) = &start_leg {
            pieces.push(SpinePiece::Manual(vec![leg.from, leg.to]));
        }
        for s in 0..spine_nodes.len() - 1 {
            let (a, b) = (spine_nodes[s], spine_nodes[s + 1]);
            pieces.push(match &lead.spec.spans[lo + s].mode {
                SpanMode::Auto => {
                    let layer = lead.layers.get(lo + s).copied().flatten()?;
                    requests.push(Request::on_layer(
                        a,
                        b,
                        layer,
                        total,
                        lead.clearance,
                        nets.clone(),
                    ));
                    SpinePiece::Auto(requests.len() - 1)
                }
                SpanMode::Manual(vertices) => {
                    let v = vertices
                        .iter()
                        .map(|p| frame.and_then(|f| f.apply_point(*p)))
                        .collect::<Option<Vec<_>>>()?;
                    let mut piece = vec![a];
                    piece.extend(v);
                    piece.push(b);
                    SpinePiece::Manual(piece)
                }
            });
        }
        if let Some(leg) = &end_leg {
            pieces.push(SpinePiece::Manual(vec![leg.to, leg.from]));
        }
        let out = |leg: &Option<BundleLeg>| leg.as_ref().map_or(Vec2::new(Nm::ZERO, Nm::ZERO), |l| l.out);
        Some(BundlePlan {
            members,
            ends,
            lo,
            start: start_leg.as_ref().map_or(start, |l| l.from),
            end: end_leg.as_ref().map_or(end, |l| l.from),
            outs: (out(&start_leg), out(&end_leg)),
            pieces,
            width,
            pitch,
        })
    }

    /// Where the part of `pins` lies from `mid`, the middle of the members' `ends`.
    fn away_from_part(&self, mid: Point2, pins: &[&Path]) -> Option<(f64, f64)> {
        let center = pins.iter().find_map(|pin| {
            let mut p = (*pin).clone();
            loop {
                if let Some(w) = self.board.placements.world(&p) {
                    return w.frame.apply_point(Point2::ORIGIN);
                }
                p = p.parent()?;
            }
        })?;
        Some(((mid.x.0 - center.x.0) as f64, (mid.y.0 - center.y.0) as f64))
    }

    /// Whether the way out from the part of `pins` is to the left of the line through the members' `ends`; `None` where
    /// the part lies on that line.
    fn leg_side(&self, mid: Point2, ends: &[Point2], pins: &[&Path]) -> Option<bool> {
        let (a, b) = (ends.first()?, ends.last()?);
        let (ux, uy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        let (px, py) = self.away_from_part(mid, pins)?;
        let across = (ux * py - uy * px) / zap_base::num::math::hypot(ux, uy).max(1.0);
        (across.abs() > ON_THE_LINE).then_some(across > 0.0)
    }

    /// The leg from `mid` (the middle of the members' `ends`), across the line through the ends to its `left` or its
    /// right: of length `len`, or where the members end on pads, the last `stub` before `past` their copper. `None` for a
    /// single point or no part.
    fn leg(
        &self,
        mid: Point2,
        ends: &[Point2],
        pins: &[&Path],
        left: bool,
        (len, past, stub): (Nm, Nm, Nm),
    ) -> Option<BundleLeg> {
        let (a, b) = (ends.first()?, ends.last()?);
        let (ux, uy) = ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
        let norm = zap_base::num::math::hypot(ux, uy);
        if norm < 1.0 {
            return None;
        }
        self.away_from_part(mid, pins)?;
        let side = if left { norm } else { -norm };
        let (nx, ny) = (-uy / side, ux / side);
        let own = self.ends.values().filter(|pad| ends.contains(&pad.center));
        let copper = own.flat_map(|pad| &pad.outline);
        let along = copper.map(|p| nx * ((p.x.0 - mid.x.0) as f64) + ny * ((p.y.0 - mid.y.0) as f64));
        let reach = along.fold(0.0, f64::max);
        let by = |l: f64| Some(Vec2::new(round_nm(nx * l)?, round_nm(ny * l)?));
        let (from, to) = if reach > 0.0 {
            let to = (reach + past.0 as f64).max(len.0 as f64);
            (to - stub.0 as f64, to)
        } else {
            (0.0, len.0 as f64)
        };
        Some(BundleLeg {
            from: mid.checked_add(by(from)?)?,
            to: mid.checked_add(by(to)?)?,
            out: by(reach)?,
        })
    }
    /// Lays a planned bundle from the routes of its auto pieces: each member offset across the centre line.
    fn bundle_finish(
        &mut self,
        bundle: &BundleSpec,
        plan: BundlePlan,
        routes: &[Result<Route, Unrouted>],
        laying: &mut [Laying<'_>],
        is_followed: bool,
    ) {
        let BundlePlan {
            members,
            ends,
            lo,
            start,
            end,
            outs,
            pieces,
            width,
            pitch,
        } = plan;
        let n = members.len();
        let n_i = i64::try_from(n).unwrap_or(1);
        let mut spine: Vec<Point2> = vec![start];
        for piece in pieces {
            let points = match piece {
                SpinePiece::Manual(points) => points,
                SpinePiece::Auto(k) => match routes.get(k) {
                    Some(Ok(route)) => route.points(),
                    Some(Err(why)) => {
                        let path = bundle.path.clone();
                        self.unrouted(&path, bundle.span, "for the bundle".to_owned(), why);
                        return;
                    }
                    None => return,
                },
            };
            spine.extend(points.into_iter().skip(1));
        }
        spine.dedup();
        // Short links inside (a router's step from an end off its grid onto the grid) would turn the
        // offsets back on themselves, so a vertex closer than that to the one kept before it is dropped.
        let mut clean: Vec<Point2> = Vec::with_capacity(spine.len());
        for (k, p) in spine.iter().enumerate() {
            let last = k + 1 == spine.len();
            match clean.last() {
                Some(q) if !last && (q.x.0 - p.x.0).abs().max((q.y.0 - p.y.0).abs()) < BUNDLE_LINK.0 => {}
                _ => clean.push(*p),
            }
        }
        let mut spine = clean;
        // A router steps from an end that is off its grid to the grid; such a short first or last link
        // would turn the offsets of the whole end, so it is dropped (each member joins its own end anyway).
        let short = |a: Point2, b: Point2| (a.x.0 - b.x.0).abs().max((a.y.0 - b.y.0).abs()) < BUNDLE_LINK.0;
        if spine.len() >= 3 && short(spine[0], spine[1]) {
            spine.remove(0);
        }
        if spine.len() >= 3 && short(spine[spine.len() - 1], spine[spine.len() - 2]) {
            spine.pop();
        }
        // Order across the bundle by where the members start, so they do not cross at the start.
        let (first, next) = (spine[0], spine.get(1).copied().unwrap_or(end));
        let (dx, dy) = ((next.x.0 - first.x.0) as f64, (next.y.0 - first.y.0) as f64);
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|a, b| {
            let side = |k: usize| {
                let p = ends[k].0;
                -dy * (p.x.0 - first.x.0) as f64 + dx * (p.y.0 - first.y.0) as f64
            };
            side(*a).total_cmp(&side(*b)).then(a.cmp(b))
        });
        // Offsets of one line never change sides, so members that arrive in another order than they left would be laid
        // across each other.
        let (prev, last) = (
            spine.len().checked_sub(2).map_or(start, |i| spine[i]),
            spine[spine.len() - 1],
        );
        let (dx, dy) = ((last.x.0 - prev.x.0) as f64, (last.y.0 - prev.y.0) as f64);
        let arrives = |k: usize| {
            let p = ends[k].1;
            (-dy * (p.x.0 - last.x.0) as f64 + dx * (p.y.0 - last.y.0) as f64)
                / zap_base::num::math::hypot(dx, dy).max(1.0)
        };
        // A line that turns back on itself to reach the other side of the end crosses the members all the same.
        let back = spine.windows(3).any(|w| {
            let step = |a: Point2, b: Point2| ((b.x.0 - a.x.0) as f64, (b.y.0 - a.y.0) as f64);
            let ((ax, ay), (bx, by)) = (step(w[0], w[1]), step(w[1], w[2]));
            let (along, across) = (ax * bx + ay * by, ax * by - ay * bx);
            along < 0.0 && across.abs() < along.abs() / 100.0
        });
        let crossed = order
            .windows(2)
            .find(|w| back || arrives(w[0]) > arrives(w[1]) + pitch as f64 / 2.0);
        if let Some(&[a, b]) = crossed.map(|w| <&[usize; 2]>::try_from(w).unwrap_or(&[0, 0])) {
            let name = |k: usize| laying[members[k]].spec.path.clone();
            self.out.diagnostics.push(
                Diagnostic::warning(
                    codes::ROUTE_UNROUTED,
                    bundle.span,
                    format!(
                        "bundle `{}`: the ends of `{}` and `{}` lie crosswise, so they cannot run side by side; it stays in the ratsnest",
                        bundle.path,
                        name(a),
                        name(b)
                    ),
                )
                .with_path(bundle.path.to_string())
                .with_hint("turn the part at one end by 180 degrees, or swap the two pins there if the part allows it"),
            );
            return;
        }
        let mut laid: Vec<(usize, Vec<Point2>)> = Vec::new();
        for (slot, k) in order.into_iter().enumerate() {
            let slot = i64::try_from(slot).unwrap_or(0);
            let d = ((2 * slot - (n_i - 1)) as f64) * (pitch as f64) / 2.0;
            let Some(offset) = offset_polyline(&spine, d) else {
                continue;
            };
            let (a, b) = ends[k];
            let mut points = vec![a];
            points.extend(a.checked_add(outs.0));
            points.extend(offset);
            points.extend(b.checked_add(outs.1));
            points.push(b);
            points.dedup();
            laid.push((k, points));
        }
        if n == 2 && laid.len() == 2 && !is_followed {
            self.match_pair(bundle, &members, lo, &mut laid, laying);
        }
        for (k, points) in laid {
            let l = &mut laying[members[k]];
            let w = l.widths.first().copied().unwrap_or(width);
            let spans = l.spec.spans.len();
            self.emit(l, lo, points, w);
            for d in l.done.iter_mut().take(spans - lo).skip(lo) {
                *d = true;
            }
        }
    }

    /// Matches the lengths of a differential pair: the shorter member gets rectangular bumps away from its
    /// partner on its longest straight run (where they keep their clearance), and the skew is reported.
    fn match_pair(
        &mut self,
        bundle: &BundleSpec,
        members: &[usize],
        lo: usize,
        laid: &mut [(usize, Vec<Point2>)],
        laying: &[Laying<'_>],
    ) {
        // A member's length: the bundled part plus the straight fan-out spans to its pads.
        let total = |k: usize, points: &[Point2]| -> f64 {
            let l = &laying[members[k]];
            let mut len = length(points);
            if lo > 0 {
                let last = l.positions.len().saturating_sub(1);
                for (i, j) in [(0, 1), (last.saturating_sub(1), last)] {
                    if let (Some(Some(p)), Some(Some(q))) = (l.positions.get(i), l.positions.get(j)) {
                        len += length(&[*p, *q]);
                    }
                }
            }
            len
        };
        let lens = [total(laid[0].0, &laid[0].1), total(laid[1].0, &laid[1].1)];
        let short = usize::from(lens[1] < lens[0]);
        let long = 1 - short;
        let need = lens[long] - lens[short];
        let tolerance = bundle.skew.unwrap_or(PAIR_SKEW_TOLERANCE).0 as f64;
        let mut added = 0.0;
        if need > tolerance / 2.0 {
            let k = laid[short].0;
            let l = &laying[members[k]];
            let w = l.widths.first().copied().unwrap_or(self.rules.width);
            let layer = l.layers.get(lo).copied().flatten();
            let partner = laid[long].1.clone();
            let partner_w = laying[members[laid[long].0]].widths.first().copied().unwrap_or(w);
            // The bumps keep the pair's gap to the partner and their clearance to everything else.
            // The members run exactly at it, and on a slant each corner of theirs is rounded.
            let gap = Nm(w.0 / 2 + partner_w.0 / 2 + bundle.spacing.0 - 5);
            let clear = |a: Point2, b: Point2| {
                let to_edge = Nm(w.0 / 2 + self.edge().clearance.0);
                self.edge().allows(a, b, to_edge)
                    && partner.windows(2).all(|s| {
                        !Shape::Segment {
                            a: s[0],
                            b: s[1],
                            half_width: Nm::ZERO,
                        }
                        .segment_within(a, b, gap)
                    })
                    && self.obstacles.iter().filter(|o| o.stops_tracks()).all(|o| {
                        Some(o.layer) != layer
                            || o.net.as_ref() == l.net.as_ref()
                            || !o.shape.segment_within(
                                a,
                                b,
                                Nm(w.0 / 2 + self.gap(l.net.as_deref(), l.clearance, o).0),
                            )
                    })
            };
            if let Some(points) = meander(&laid[short].1, &partner, need, w, l.clearance, clear) {
                added = length(&points) - length(&laid[short].1);
                laid[short].1 = points;
            }
        }
        let lens = [total(laid[0].0, &laid[0].1), total(laid[1].0, &laid[1].1)];
        let skew = (lens[0] - lens[1]).abs();
        let nm = |v: f64| Nm(round_nm(v).map_or(0, |n| n.0));
        let paths = [
            laying[members[laid[0].0]].spec.path.clone(),
            laying[members[laid[1].0]].spec.path.clone(),
        ];
        let mm = |v: f64| format!("{:.3} mm", v / 1e6);
        let text = format!(
            "pair `{}`: `{}` {} and `{}` {}, skew {}",
            bundle.path,
            paths[0],
            mm(lens[0]),
            paths[1],
            mm(lens[1]),
            mm(skew)
        );
        let diagnostic = if skew <= tolerance {
            Diagnostic::info(codes::ROUTE_PAIR_SKEW, bundle.span, text)
        } else {
            Diagnostic::warning(
                codes::ROUTE_PAIR_SKEW,
                bundle.span,
                format!("{text}, above the {} the pair is matched to", mm(tolerance)),
            )
            .with_hint("give the shorter member room for a meander beside its longest straight run")
        };
        self.out
            .diagnostics
            .push(diagnostic.with_path(bundle.path.to_string()));
        self.out.pairs.push(PairSkew {
            bundle: bundle.path.clone(),
            members: paths,
            lengths: [nm(lens[0]), nm(lens[1])],
            skew: nm(skew),
            added: nm(added),
        });
    }
}

/// Lays the tracks and bundles of `layout` on `board` (placed, with its outline): see the module
/// documentation. Copper already on the board (`board.copper`) is an obstacle for routed spans.
pub fn route_tracks(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    router: &dyn Router,
) -> RoutedCopper {
    route_board(
        design,
        board,
        layout,
        footprints,
        router,
        &RouteOptions::default(),
    )
}

/// [`route_tracks`] with the defaults of `rules` (a fab target's) where the layout states none.
pub fn route_tracks_with(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    router: &dyn Router,
    rules: &RouteRules,
) -> RoutedCopper {
    let options = RouteOptions {
        rules: rules.clone(),
        ..RouteOptions::default()
    };
    route_board(design, board, layout, footprints, router, &options)
}
/// [`route_tracks`] with options, and the connections of `route(..)`: per net in its scope that has no
/// zone, a spanning tree over the net's pins (shortest links first) without the links its tracks make.
/// Bundles are routed first, all together; then every auto run and every such connection in one batch,
/// so the result does not depend on the order of the statements.
pub fn route_board(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    router: &dyn Router,
    options: &RouteOptions,
) -> RoutedCopper {
    route_board_keeping(design, board, layout, footprints, router, options, None).0
}

/// [`route_board`] with the pinned wires `keep` has, which it hands back with those of this pass.
pub(crate) fn route_board_keeping<'p>(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    router: &dyn Router,
    options: &RouteOptions,
    keep: Option<Keep<'p>>,
) -> (RoutedCopper, Option<Keep<'p>>) {
    if layout.tracks.is_empty() && layout.autoroutes.is_empty() {
        return (RoutedCopper::default(), keep);
    }
    let new = if asks_for_wires(layout) {
        Ctx::new
    } else {
        Ctx::stated
    };
    let mut ctx = new(design, board, layout, footprints, router, options, keep);
    ctx.check_routes(layout);
    let tracks = layout.tracks.iter().enumerate();
    let mut laying: Vec<Laying<'_>> = tracks.map(|(i, t)| ctx.prepare(i, t)).collect();
    ctx.junctions(&mut laying);
    for l in &mut laying {
        ctx.choose_pads(l);
        Ctx::snap(l);
    }
    // Bundle members by path, and whether their bundle fans out (every member has inner nodes).
    let mut bundled: BTreeMap<&Path, bool> = BTreeMap::new();
    let of = |m: &Path| layout.tracks.iter().find(|t| t.path == *m);
    // A bundle whose members are all drawn by hand is laid as they are drawn: a centre line would move them.
    let is_drawn = |b: &BundleSpec| {
        let lo = usize::from(
            b.members
                .iter()
                .all(|m| of(m).is_some_and(|t| t.nodes.len() >= 3)),
        );
        let drawn = |t: &Arc<TrackSpec>| {
            let spans = t.spans.get(lo..t.spans.len() - lo).unwrap_or(&[]);
            t.nodes.len() > 2 && spans.iter().all(|s| s.mode != SpanMode::Auto)
        };
        b.members.iter().all(|m| of(m).is_some_and(drawn))
    };
    let bundles: Vec<&BundleSpec> = layout.bundles.iter().filter(|b| !is_drawn(b)).collect();
    for b in &bundles {
        let fan = b
            .members
            .iter()
            .all(|m| of(m).is_some_and(|t| t.nodes.len() >= 3));
        for m in &b.members {
            bundled.insert(m, fan);
        }
    }
    let mut jobs = Vec::new();
    for (ti, l) in laying.iter_mut().enumerate() {
        if !l.ok {
            continue;
        }
        let last = l.spec.nodes.len() - 1;
        match bundled.get(&l.spec.path) {
            None => ctx.plan(ti, l, &mut jobs, (0, last)),
            // A single via is only itself.
            Some(true) if last == 0 => {}
            Some(true) => {
                ctx.plan(ti, l, &mut jobs, (0, 1));
                ctx.plan(ti, l, &mut jobs, (last - 1, last));
            }
            Some(false) => {}
        }
    }
    let stated: Vec<Point2> = laying
        .iter()
        .flat_map(|l| l.spec.nodes.iter().zip(&l.positions))
        .filter(|(node, _)| node.via.is_some())
        .filter_map(|(_, at)| *at)
        .collect();
    ctx.thermal_vias(layout, &stated);
    for l in &laying {
        for via in ctx.stated_vias(l) {
            ctx.keep_clear_of(&via);
        }
    }
    ctx.lay_extras(layout);
    let mut spine_requests = Vec::new();
    let mut spine_names = Vec::new();
    let mut spine_owners = Vec::new();
    let relations = Relations::of(&ctx, layout, &laying);
    let plans: Vec<Option<BundlePlan>> = bundles
        .iter()
        .enumerate()
        .map(|(owner, b)| {
            let first = spine_requests.len();
            let plan = ctx.bundle_plan(b, &laying, &mut spine_requests);
            let own = first..spine_requests.len();
            spine_owners.extend(own.clone().map(|_| owner));
            spine_names.extend(own.map(|i| format!("{}: {}", b.path, i - first)));
            plan
        })
        .collect();
    // Bundles that relations tie to each other are laid one after the other, each beside those before it.
    let tied = bundles.iter().enumerate().any(|(i, a)| {
        let mut others = bundles.iter().skip(i + 1);
        others.any(|b| relations.is_between(&a.members, &b.members))
    });
    let mut spines: Vec<Result<Route, Unrouted>> = Vec::new();
    let mut plans: Vec<_> = bundles.iter().zip(plans).collect();
    let steps = if tied { plans.len().max(1) } else { 1 };
    for i in 0..steps {
        let to = if tied {
            spine_owners.partition_point(|owner| *owner <= i)
        } else {
            spine_requests.len()
        };
        let own = spines.len()..to;
        for k in own.clone() {
            let Some(b) = bundles.get(spine_owners[k]) else {
                continue;
            };
            // The spine is as wide as the bundle, so its half is where the outer members end.
            spine_requests[k].related.limits = relations.of_bundle(&ctx, &b.members, spine_requests[k].width);
        }
        let found = ctx.route_batch(&spine_names[own.clone()], &spine_requests[own]);
        spines.extend(found);
        let now = if tied { 1 } else { plans.len() };
        for (b, plan) in plans.drain(..now.min(plans.len())) {
            if let Some(plan) = plan {
                let is_followed = match &b.members[..] {
                    [a, b] => relations.is_followed(a, b),
                    _ => false,
                };
                ctx.bundle_finish(b, plan, &spines, &mut laying, is_followed);
            }
        }
    }
    let name = |job: &Job, l: &Laying<'_>| {
        let node = |i: usize| l.spec.nodes.get(i).map_or("", |n| n.name.as_str());
        format!("{}: {} -> {}", l.spec.path, node(job.from), node(job.to))
    };
    let tied = relations.route_tied(&mut ctx, &mut laying, &jobs, &name);
    let mut related = relations.of_jobs(&ctx, &laying, &jobs);
    let connections = ctx.autoroute_plan(layout, &laying, &options.attract);
    let mut requests = Vec::new();
    let mut names = Vec::new();
    let mut owners = Vec::new();
    for (k, job) in jobs.iter().enumerate() {
        let Some(l) = laying.get(job.track).filter(|_| !tied.contains(&k)) else {
            continue;
        };
        if let Some(mut r) = ctx.job_request(job, l) {
            r.related = related.remove(&k).unwrap_or_default();
            requests.push(r);
            names.push(name(job, l));
            owners.push((true, k));
        }
    }
    for (k, c) in connections.iter().enumerate() {
        requests.push(c.request.clone());
        names.push(link_name(&c.a, &c.b));
        owners.push((false, k));
    }
    let routes = ctx.route_batch(&names, &requests);
    for (&(is_job, k), route) in owners.iter().zip(&routes) {
        if is_job {
            let job = &jobs[k];
            if let Some(l) = laying.get_mut(job.track) {
                ctx.apply_job(job, l, route);
            }
        } else {
            ctx.apply_connection(&connections[k], route);
        }
    }
    for l in &laying {
        let vias = ctx.stated_vias(l);
        ctx.out.vias.extend(vias);
        for (k, node) in l.spec.nodes.iter().enumerate() {
            let NodePos::Pad { pin, .. } = &node.pos else {
                continue;
            };
            let Some(pad) = ctx.pads.get(pin) else { continue };
            let adjacent = [k.checked_sub(1), (k < l.layers.len()).then_some(k)];
            for layer in adjacent
                .into_iter()
                .flatten()
                // An auto span that got its copper reached the pad on one of its layers (through vias).
                .filter(|s| !(l.spec.spans[*s].mode == SpanMode::Auto && l.done.get(*s) == Some(&true)))
                .filter_map(|s| l.layers.get(s).copied().flatten())
            {
                if !pad.layers.contains(&layer) {
                    ctx.out.diagnostics.push(
                        Diagnostic::warning(
                            codes::ROUTE_LAYER,
                            node.span,
                            format!(
                                "track `{}`: the pad of `{pin}` is not on the track's layer; add a via",
                                l.spec.path
                            ),
                        )
                        .with_path(l.spec.path.to_string()),
                    );
                    break;
                }
            }
        }
        ctx.out.tracks.push(RoutedTrack {
            path: l.spec.path.clone(),
            net: l.net.clone(),
            nodes: l
                .spec
                .nodes
                .iter()
                .zip(&l.positions)
                .map(|(n, p)| (n.name.clone(), *p))
                .collect(),
            complete: l.ok && l.done.iter().all(|d| *d),
        });
    }
    (ctx.out, ctx.keep)
}

/// Whether a router has anything to find for `layout`. Pours leave pieces to be joined only where there is a `route(..)`.
pub(crate) fn asks_for_wires(layout: &BoardLayout) -> bool {
    let is_auto = |t: &Arc<TrackSpec>| t.spans.iter().any(|s| s.mode == SpanMode::Auto);
    !layout.autoroutes.is_empty() || !layout.bundles.is_empty() || layout.tracks.iter().any(is_auto)
}
/// The names the wires of `nets` have in the pins, those that are not there included: what a request to route these
/// nets alone may change.
pub(crate) fn wires_of(
    design: &Design,
    layout: &zap_model::BoardLayout,

    footprints: &Footprints,
    nets: &BTreeSet<String>,
) -> BTreeSet<String> {
    let netlist = design.netlist();
    let mut out = BTreeSet::new();

    let mut of_pin: BTreeMap<Path, Vec<Terminal>> = BTreeMap::new();
    for path in design.instances().keys().filter(|p| design.is_on_board(p)) {
        for end in terminals(&resolve(design, path, footprints))
            .into_iter()
            .flatten()
        {
            of_pin.entry(end.pin.clone()).or_default().push(end);
        }
    }
    for net in netlist.nets().iter().filter(|n| nets.contains(&n.name)) {
        let pins: Vec<&Terminal> = net.pins.iter().filter_map(|p| of_pin.get(p)).flatten().collect();
        for (i, a) in pins.iter().enumerate() {
            out.insert(format!("{FAN}{a}"));
            for b in pins.iter().skip(i + 1) {
                for (a, b) in [(a, b), (b, a)] {
                    let link = link_name(a, b);
                    out.insert(format!("{JOIN}{link}"));
                    out.insert(link);
                }
            }
        }
    }
    let of_nets = |t: &TrackSpec| {
        let net = t.on_net().find_map(|path| netlist.net_of(path));
        net.is_some_and(|n| nets.contains(&n.name))
    };
    let tracks: Vec<&Arc<TrackSpec>> = layout.tracks.iter().filter(|t| of_nets(t)).collect();
    for t in &tracks {
        for (i, from) in t.nodes.iter().enumerate() {
            for to in t.nodes.iter().skip(i + 1) {
                out.insert(format!("{}: {} -> {}", t.path, from.name, to.name));
            }
        }
    }
    for b in &layout.bundles {
        // The members are one wire: it changes only if all of them may.
        if b.members.iter().all(|m| tracks.iter().any(|t| t.path == *m)) {
            let pieces = tracks.iter().map(|t| t.spans.len()).max().unwrap_or(0);
            out.extend((0..pieces).map(|i| format!("{}: {i}", b.path)));
        }
    }
    out
}

/// The inner copper layers a zone covers whole (the board outline): planes, which routes leave alone.
pub fn plane_layers(board: &Board, layout: &zap_model::BoardLayout) -> Vec<usize> {
    let copper = board.stackup.copper();
    let inner = |l: &usize| copper.first() != Some(l) && copper.last() != Some(l);
    let mut out: Vec<usize> = layout
        .zones
        .iter()
        .filter(|z| matches!(z.shape, zap_model::ZoneShape::Outline))
        .filter_map(|z| board.layer_of(&z.layer, |_| true))
        .filter(inner)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The copper already on a board (tracks and areas) as obstacles. A route may run in the hole of a shape
/// that the source draws; pours count with their outer contours.
fn board_obstacles(board: &Board, stated: &Stated) -> Vec<Obstacle> {
    let mut out = Vec::new();
    for item in &board.copper {
        match &item.geometry {
            CopperGeometry::Track { points, width } => {
                for w in points.windows(2) {
                    out.push(Obstacle {
                        layer: item.layer,
                        net: item.net.clone(),
                        shape: Shape::Segment {
                            a: w[0],
                            b: w[1],
                            half_width: Nm(width.0 / 2),
                        },
                        pad: false,
                        vias_only: false,
                        clearance: stated.clearance(&item.by),
                    });
                }
            }
            CopperGeometry::Area(shape) => {
                let rings = match item.by {
                    LaidBy::Artwork(_) => simple_pieces(shape),
                    _ => {
                        let outer = shape.polygons().iter().map(|p| p.outer());
                        outer.map(|c| c.points().to_vec()).collect()
                    }
                };
                out.extend(rings.into_iter().map(|ring| Obstacle {
                    layer: item.layer,
                    net: item.net.clone(),
                    shape: Shape::Polygon(ring),
                    pad: false,
                    vias_only: false,
                    clearance: stated.clearance(&item.by),
                }));
            }
        }
    }
    for via in &board.vias {
        for layer in via.from..=via.to {
            out.push(Obstacle {
                layer,
                net: via.net.clone(),
                shape: Shape::Segment {
                    a: via.at,
                    b: via.at,
                    half_width: Nm(via.diameter.0 / 2),
                },
                pad: false,
                vias_only: false,
                clearance: stated.clearance(&via.by),
            });
        }
    }
    out
}

/// A route from the pad of the pin `from` to the pad of `to` on `layer` around everything on `board` (pads,
/// `board.copper`, vias): what an editing tool proposes before it writes the inner vertices as nodes.
#[allow(clippy::too_many_arguments)]
pub fn route_between(
    design: &Design,
    board: &Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    (from, to): (&Path, &Path),
    layer: &TrackLayer,
    width: Option<Nm>,
    router: &dyn Router,
) -> Result<Vec<Point2>, Unrouted> {
    let ends = (&RouteEnd::Pin(from.clone()), &RouteEnd::Pin(to.clone()));
    let rules = PreviewRules {
        width,
        ..PreviewRules::default()
    };
    route_preview(design, board, layout, footprints, ends, layer, &rules, router).map(|p| p.points)
}

/// One end of an interactive route: the pad of a pin, or a point on the board (where the pointer is, or
/// a node already put down).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RouteEnd {
    Pin(Path),
    Point(Point2),
}

/// What [`route_preview`] routes with where the ends do not say it: the net (taken from a pin end when
/// absent), the width (from the net's `current`, else [`DEFAULT_WIDTH`]) and the clearance
/// ([`DEFAULT_CLEARANCE`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRules {
    pub net: Option<String>,
    pub width: Option<Nm>,
    pub clearance: Option<Nm>,
    /// The least gap to the edge of the board.
    pub edge: Nm,
    /// The least gap to the wall of a hole without copper.
    pub bare_hole: Nm,
}

impl Default for PreviewRules {
    fn default() -> PreviewRules {
        PreviewRules {
            net: None,
            width: None,
            clearance: None,
            edge: DEFAULT_CLEARANCE,
            bare_hole: Nm::ZERO,
        }
    }
}
/// A route an editing tool proposes: its points from end to end, and the net, width and clearance it was
/// routed with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub points: Vec<Point2>,
    pub net: Option<String>,
    pub width: Nm,
    pub clearance: Nm,
}

/// A route between two ends on one layer around everything on `board` (pads, `board.copper`, vias), the
/// copper of its own net excepted: what the interactive track tool shows while the pointer moves, before
/// the inner points are written as nodes.
#[allow(clippy::too_many_arguments)]
pub fn route_preview(
    design: &Design,
    board: &Board,
    layout: &BoardLayout,
    footprints: &Footprints,
    (from, to): (&RouteEnd, &RouteEnd),
    layer: &TrackLayer,
    rules: &PreviewRules,
    router: &dyn Router,
) -> Result<Preview, Unrouted> {
    let netlist = design.netlist();
    let Pads {
        by_pin: pads,
        ends: _,
        mut obstacles,
    } = pad_copper(design, board, footprints, &netlist, Some(rules.bare_hole));
    obstacles.extend(board_obstacles(board, &Stated::of(layout)));
    obstacles.extend(keepouts(layout, board));
    let point = |end: &RouteEnd| match end {
        RouteEnd::Pin(pin) => pads.get(pin).map(|p| p.center),
        RouteEnd::Point(p) => Some(*p),
    };
    let (Some(a), Some(b)) = (point(from), point(to)) else {
        return Err(Unrouted::OutsideOutline);
    };
    let pin_net = [from, to].into_iter().find_map(|end| match end {
        RouteEnd::Pin(pin) => netlist.net_of(pin).map(|n| n.name.clone()),
        RouteEnd::Point(_) => None,
    });
    let net = rules.net.clone().or(pin_net);
    let width = rules.width.unwrap_or_else(|| {
        net.as_deref()
            .and_then(|n| netlist.net(n))
            .and_then(|n| net_current(design, &n.members))
            .and_then(width_for_current)
            .unwrap_or(DEFAULT_WIDTH)
    });
    let clearance = rules.clearance.unwrap_or(DEFAULT_CLEARANCE);
    let request = Request::on_layer(
        a,
        b,
        track_layer(board, layer, Some(a)).ok_or(Unrouted::OutsideOutline)?,
        width,
        clearance,
        net.clone().into_iter().collect(),
    );
    let problem = Problem {
        distances: board.distances.as_deref(),
        edge: edge_of(board, rules.edge),
        obstacles: &obstacles,
    };
    router.route(&problem, &request).map(|r| Preview {
        points: r.points(),
        net,
        width,
        clearance,
    })
}

/// What layout gives the router beyond the layout statements.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteOptions {
    /// Part instances that belong together (a purpose's affinity, such as a decoupling capacitor and its
    /// IC): links between their pins are routed first and yield least to congestion, so they stay short.
    pub attract: Vec<(Path, Path)>,
    /// Defaults where the layout states none.
    pub rules: RouteRules,
    /// Nets with a zone get no routed links: their pads reach the pours, through a fan-out via
    /// ([`fan_out`]) where the pour on the pad's own layer does not reach them.
    pub fan_out: bool,
}

impl RouteOptions {
    /// The pairs of parts the placement's soft objectives pull together.
    pub fn from_place(options: &crate::board::PlaceOptions) -> RouteOptions {
        RouteOptions {
            rules: RouteRules::default(),
            fan_out: false,
            attract: options
                .soft
                .iter()
                .map(|t| match t {
                    crate::board::SoftTerm::Attract { a, b, .. } => {
                        (a.instance().clone(), b.instance().clone())
                    }
                })
                .collect(),
        }
    }
}

/// One link `route(..)` asks for: two pads of a net, and the request that joins them.
struct Connection {
    net: String,
    a: Terminal,
    b: Terminal,
    request: Request,
    /// The vias that a change of the layer is laid with; to the router an array of them is one.
    via: Option<ViaRule>,
    /// The width on each layer, where an impedance profile gives it.
    widths: BTreeMap<usize, Nm>,
    span: Span,
    /// A link of a zone's net: its pour may make it, so no route is no warning here.
    optional: bool,
    /// The statement that asks for it, by its index in the layout.
    route: Option<usize>,
}

impl Ctx<'_, '_> {
    /// The `route(..)` that covers `net`: the last one naming it, else the last `route(all)`.
    fn autoroute_spec<'l>(
        &self,
        layout: &'l zap_model::BoardLayout,
        net: &str,
    ) -> Option<(usize, &'l AutoRouteSpec)> {
        let last = || layout.autoroutes.iter().enumerate().rev();
        let named = last().find(|(_, s)| {
            s.net
                .as_ref()
                .and_then(|p| self.netlist.net_of(p))
                .is_some_and(|n| n.name == net)
        });
        named.or_else(|| last().find(|(_, s)| s.net.is_none()))
    }

    fn fan_by(&self, layout: &zap_model::BoardLayout, net: &str, pin: &Terminal) -> LaidBy {
        LaidBy::FanOut {
            net: net.to_owned(),
            pin: pin.clone(),
            route: self.autoroute_spec(layout, net).map(|(i, _)| i),
        }
    }

    fn spec_or_any<'l>(
        &self,
        layout: &'l zap_model::BoardLayout,
        net: &str,
    ) -> (Option<usize>, &'l AutoRouteSpec) {
        self.autoroute_spec(layout, net)
            .map_or_else(|| (None, &*ANY_NET), |(i, spec)| (Some(i), spec))
    }

    /// The link from pad `a` to pad `b` of `net`, on any layer.
    fn connection(
        &self,
        (index, spec): (Option<usize>, &AutoRouteSpec),
        net: &str,
        (a, b): (&Terminal, &Terminal),
        attract: &[(Path, Path)],
        zoned: bool,
    ) -> Option<Connection> {
        let (pa, pb) = (self.ends.get(a)?, self.ends.get(b)?);
        if pa.layers.is_empty() || pb.layers.is_empty() {
            return None;
        }
        let (from, to) = (pa.center, pb.center);
        let profile = spec.profile.as_ref().filter(|_| spec.width.is_none());
        let widths = profile
            .and_then(|p| self.profiles.get(p))
            .map(|w| w.by_layer.clone())
            .unwrap_or_default();
        let (layers, stated) = self.route_layers(spec);
        let on_route = |l: &usize| layers.contains(l);
        let widest = widths.iter().filter(|(l, _)| on_route(l)).map(|(_, w)| *w).max();
        let width = spec
            .width
            .or(widest)
            .unwrap_or_else(|| self.default_width(Some(net)));
        let clearance = spec.clearance.unwrap_or(self.rules.clearance);
        let mut request = Request::on_layer(from, to, pa.layers[0], width, clearance, vec![net.to_owned()]);
        request.from_layers = pa.layers.clone();
        request.to_layers = pb.layers.clone();
        if stated {
            // A pad with copper on a layer of the route starts there; any other is left on its own.
            for ends in [&mut request.from_layers, &mut request.to_layers] {
                if ends.iter().any(on_route) {
                    ends.retain(on_route);
                }
                let foreign = ends.iter().filter(|l| !on_route(l)).copied();
                request.confined.extend(foreign);
            }
        } else {
            self.off_planes(&mut request.from_layers);
            self.off_planes(&mut request.to_layers);
        }
        request.layers = layers;
        request.via = self.array_rule(&spec.vias, Some(net));
        request.neck = (width > NECK_WIDTH).then_some(NECK_WIDTH);
        let together = |x: &Path, y: &Path| a.pin.starts_with(x) && b.pin.starts_with(y);
        // Links of parts that belong together first; links of a zone's net last (its pour may make them),
        // unless only its short links are routed (fan-out): those tie a pin to the pad beside it and go
        // first.
        request.priority = if zoned && self.fan_out {
            3
        } else if zoned {
            0
        } else if attract.iter().any(|(x, y)| together(x, y) || together(y, x)) {
            2
        } else {
            1
        };
        Some(Connection {
            net: net.to_owned(),
            a: a.clone(),
            b: b.clone(),
            request,
            via: self.via_rule(&spec.vias),
            widths,
            span: spec.span,
            optional: zoned,
            route: index,
        })
    }

    /// The links `route(..)` asks for (see [`route_board`]).
    fn autoroute_plan(
        &self,
        layout: &zap_model::BoardLayout,
        laying: &[Laying<'_>],
        attract: &[(Path, Path)],
    ) -> Vec<Connection> {
        let mut out = Vec::new();
        if layout.autoroutes.is_empty() {
            return out;
        }
        let zoned = self.zone_nets(layout);
        // The links there are stay links: which pins of a net are joined does not turn on a part that came or moved.
        let before = |a: &Terminal, b: &Terminal| {
            let previous = self.keep.as_ref().and_then(|k| k.previous);
            previous.is_some_and(|p| {
                p.items.contains_key(&link_name(a, b)) || p.items.contains_key(&link_name(b, a))
            })
        };
        let mut of_pin: BTreeMap<&Path, Vec<&Terminal>> = BTreeMap::new();
        for end in self.ends.keys() {
            of_pin.entry(&end.pin).or_default().push(end);
        }
        for net in self.netlist.nets() {
            let is_zoned = zoned.contains(&net.name);
            let Some((index_of, spec)) = self.autoroute_spec(layout, &net.name) else {
                continue;
            };
            let pins: Vec<&Terminal> = net
                .pins
                .iter()
                .filter_map(|p| of_pin.get(p))
                .flatten()
                .copied()
                .collect();
            if pins.len() < 2 {
                continue;
            }
            let index: BTreeMap<&Terminal, usize> = pins.iter().enumerate().map(|(i, p)| (*p, i)).collect();
            let mut parent: Vec<usize> = (0..pins.len()).collect();
            let join = |parent: &mut Vec<usize>, i: usize, j: usize| {
                let (ri, rj) = (
                    zap_geom::board::zones::find(parent, i),
                    zap_geom::board::zones::find(parent, j),
                );
                parent[ri.max(rj)] = ri.min(rj);
            };
            // Pins on one track are joined by it; a junction joins its track to the other one, also where a track only
            // leads from one track to another. The tracks stand behind the pins, so a set is called after a pin.
            let own = || {
                laying
                    .iter()
                    .filter(|l| l.net.as_deref() == Some(net.name.as_str()))
            };
            let tracks: BTreeMap<&Path, usize> = own().map(|l| &l.spec.path).zip(pins.len()..).collect();
            parent.extend(pins.len()..pins.len() + own().count());
            for l in own() {
                let Some(&track) = tracks.get(&l.spec.path) else {
                    continue;
                };
                for (node, at) in l.spec.nodes.iter().zip(&l.positions) {
                    let NodePos::Pad { pin, .. } = &node.pos else {
                        continue;
                    };
                    // The pad it was led to, not the others of the pin.
                    let reached = of_pin.get(pin).into_iter().flatten().min_by_key(|end| {
                        let center = self.ends.get(**end).map(|e| e.center);
                        center.zip(*at).map_or(u128::MAX, |(c, at)| dist_sq(c, at))
                    });
                    if let Some(pin) = reached.and_then(|end| index.get(*end)) {
                        join(&mut parent, *pin, track);
                    }
                }
                for node in &l.spec.nodes {
                    if let NodePos::Junction { track: other, .. } = &node.pos
                        && let Some(&other) = tracks.get(other)
                    {
                        join(&mut parent, track, other);
                    }
                }
            }
            let mut edges: Vec<(bool, u128, usize, usize)> = Vec::new();
            for i in 0..pins.len() {
                for j in i + 1..pins.len() {
                    let (Some(pa), Some(pb)) = (self.ends.get(pins[i]), self.ends.get(pins[j])) else {
                        continue;
                    };
                    if pins[i].pin == pins[j].pin && pa.touches(pb) {
                        join(&mut parent, i, j);
                    }
                    edges.push((!before(pins[i], pins[j]), dist_sq(pa.center, pb.center), i, j));
                }
            }
            edges.sort_unstable();
            for (_, d2, i, j) in edges {
                if zap_geom::board::zones::find(&mut parent, i)
                    == zap_geom::board::zones::find(&mut parent, j)
                {
                    continue;
                }
                join(&mut parent, i, j);
                // With fan-out, a zone net's long links are left to its pours and fan-out vias; short ones (a
                // pin tied to the exposed pad beside it) are routed with the rest, before other nets take the
                // room between them. A long one among the pins is there because the pours did not make it.
                let is_long = d2 > u128::from(ZONE_LINK_MAX.0.unsigned_abs()).pow(2);
                if is_zoned && self.fan_out && is_long && !before(pins[i], pins[j]) {
                    continue;
                }
                if let Some(c) = self.connection(
                    (Some(index_of), spec),
                    &net.name,
                    (pins[i], pins[j]),
                    attract,
                    is_zoned,
                ) {
                    out.push(c);
                }
            }
        }
        out
    }

    /// Lays the route of a link (or reports why there is none).
    fn apply_connection(&mut self, c: &Connection, route: &Result<Route, Unrouted>) {
        self.by = LaidBy::Router {
            net: c.net.clone(),
            route: c.route,
            ends: (c.a.clone(), c.b.clone()),
        };
        match route {
            Ok(route) => {
                let amperes = self.amperes(Some(&c.net));
                self.lay_route(&c.net, &c.widths, route, c.via.as_ref(), amperes);
            }
            Err(_) if c.optional => {}
            Err(Unrouted::Waiting) => {}
            Err(why) => self.out.diagnostics.push(
                Diagnostic::warning(
                    codes::ROUTE_UNROUTED,
                    c.span,
                    format!(
                        "net `{}`: no route from `{}` to `{}`: {}; it stays in the ratsnest",
                        c.net,
                        c.a,
                        c.b,
                        why_text(why)
                    ),
                )
                .with_path(c.a.pin.to_string())
                .with_hint("state a track for it, move the parts apart, or give it a narrower width"),
            ),
        }
    }
}

impl PadEnd {
    /// Pads that are one piece of copper (a tab drawn in parts).
    fn touches(&self, other: &PadEnd) -> bool {
        let reaches = |a: &PadEnd, b: &PadEnd| {
            let shape = Shape::Polygon(b.outline.clone());
            let ring = &a.outline;
            (0..ring.len()).any(|i| shape.segment_within(ring[i], ring[(i + 1) % ring.len()], Nm::ZERO))
        };
        self.layers.iter().any(|l| other.layers.contains(l)) && (reaches(self, other) || reaches(other, self))
    }
}
fn dist_sq(a: Point2, b: Point2) -> u128 {
    let dx = (i128::from(a.x.0) - i128::from(b.x.0)).unsigned_abs();
    let dy = (i128::from(a.y.0) - i128::from(b.y.0)).unsigned_abs();
    (dx * dx).saturating_add(dy * dy)
}

fn why_text(why: &Unrouted) -> String {
    match why {
        Unrouted::NoPath => "every way is blocked by other copper or the board edge".to_owned(),
        Unrouted::TooLarge { cells } => format!("the routing grid would have {cells} cells"),
        Unrouted::OutsideOutline => "an end lies outside the board outline".to_owned(),
        Unrouted::Waiting => "nobody has asked for it yet".to_owned(),
        Unrouted::Relations(said) => said.clone(),
    }
}

/// Pads of a net that the copper joins, with the poured copper of the net they are apart from.
#[derive(Clone, Debug)]
pub struct Apart {
    pub net: String,
    pub pads: Vec<Terminal>,
    /// The pieces of the other groups' pours by their layer.
    pub pours: Vec<(usize, zap_geom::poly::Shape)>,
}

/// Joins groups of pads of a net to the rest of it: by a stub to a pad beside one, else by a via next to a surface pad
/// of the group (the first one with room, in the given order) that lands on a poured piece of another group, and a stub
/// from the pad to it; one per group (see [`RouteOptions::fan_out`]). Width and clearance come from the `route(..)`
/// statement that covers the net, else the rules.
pub fn fan_out(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    groups: &[Apart],
    options: &RouteOptions,
) -> RoutedCopper {
    fan_out_keeping(design, board, layout, footprints, groups, options, None).0
}

/// [`fan_out`], adding what it lays to `keep`.
pub(crate) fn fan_out_keeping<'p>(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    groups: &[Apart],
    options: &RouteOptions,
    keep: Option<Keep<'p>>,
) -> (RoutedCopper, Option<Keep<'p>>) {
    let router = GridRouter::default();
    let mut ctx = Ctx::new(design, board, layout, footprints, &router, options, keep);
    ctx.fan_out = true;
    for Apart { net, pads, pours } in groups {
        let fan = ctx.fan_net(layout, net);
        let centers: Vec<Point2> = pads
            .iter()
            .filter_map(|p| ctx.ends.get(p))
            .map(|p| p.center)
            .collect();
        let pins: Vec<&Terminal> = pads.iter().filter(|pin| ctx.may_fan_out(pin)).collect();
        let laid = pins
            .iter()
            .find(|pin| {
                ctx.by = ctx.fan_by(layout, net, pin);
                ctx.join_pin(&fan, pin, &centers)
            })
            .or_else(|| {
                pins.iter().find(|pin| {
                    ctx.by = ctx.fan_by(layout, net, pin);
                    ctx.fan_out_pin(&fan, pin, pours)
                })
            });
        if let Some(pin) = laid {
            ctx.keep_fan(&fan, pin);
        }
    }
    (ctx.out, ctx.keep)
}

/// Routes links between pads of nets on a board that already carries copper (tracks, vias, poured zones):
/// what layout uses to join the pieces of a zone's net that its pour leaves apart. Width and clearance come
/// from the `route(..)` statement that covers the net, else the net's defaults.
pub fn route_connections(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    router: &dyn Router,
    links: &[(String, Terminal, Terminal)],
    options: &RouteOptions,
) -> RoutedCopper {
    route_connections_keeping(design, board, layout, footprints, router, links, options, None).0
}

/// [`route_connections`], adding what it lays to `keep`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn route_connections_keeping<'p>(
    design: &Design,
    board: &Board,
    layout: &zap_model::BoardLayout,
    footprints: &Footprints,
    router: &dyn Router,
    links: &[(String, Terminal, Terminal)],
    options: &RouteOptions,
    keep: Option<Keep<'p>>,
) -> (RoutedCopper, Option<Keep<'p>>) {
    let mut ctx = Ctx::new(design, board, layout, footprints, router, options, keep);
    let connections: Vec<Connection> = links
        .iter()
        .filter_map(|(net, a, b)| {
            let spec = ctx.spec_or_any(layout, net);

            ctx.connection(spec, net, (a, b), &[], false)
        })
        .collect();
    let requests: Vec<Request> = connections.iter().map(|c| c.request.clone()).collect();
    let names: Vec<String> = connections
        .iter()
        .map(|c| format!("{JOIN}{}", link_name(&c.a, &c.b)))
        .collect();
    let routes = ctx.route_batch(&names, &requests);
    for (c, route) in connections.iter().zip(&routes) {
        ctx.apply_connection(c, route);
    }
    (ctx.out, ctx.keep)
}
