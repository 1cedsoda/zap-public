//! Copper zones poured on the board (`docs/07-layout.typ`, "Copper is constructed"). A zone is never
//! stored as copper: [`pour`] constructs it from the statement ([`ZoneSpec`]) and the copper around it,
//! every time, deterministically.
//!
//! ```text
//! area     = zone shape ∩ (board outline shrunk by the clearance)
//! keep out = copper of other nets on the layer (pads, unplated holes, tracks, vias, zones poured
//!            before this one) grown by the clearance
//! fill     = area − keep out − (same-net pads grown by the thermal gap)
//!            ∪ (four spokes per same-net pad ∩ (area − keep out))        (`solid`: no gap, no spokes)
//! copper   = the pieces of fill that reach copper of the net (all with `keep islands`)
//! ```
//!
//! Where voltages ask for more than the clearance ([`crate::board::distances`]), that much is kept out of the zone's shape.
//!
//! Zones on one layer are poured by priority, highest first, equal priorities in statement order. A later
//! zone of another net keeps its clearance from the earlier ones; a later zone of the same net may overlap
//! them. Tracks and vias of the router come in as `obstacles` and `vias`: copper of another net is
//! kept clear, copper of the zone's net joins it.

use std::cmp::Reverse;
use std::sync::Arc;

use crate::footprint::PadKind;
use crate::poly::{Join, PolyError, Polygon, Shape, core_of};
use zap_base::diag::{Code, Diagnostic};
use zap_base::num::{Nm, Point2};
use zap_model::{Design, Path, ZoneConnect, ZoneLayer, ZoneShape, ZoneSpec};

use crate::board::content::key_of;
use crate::board::copper::{CopperGeometry, CopperItem, LaidBy, Via};
use crate::board::footprint::{Footprint, Footprints, Pad, parts_at};
use crate::board::joins::{JoinCache, Keyed, Layers, Terminal, net_joins, terminals};
use crate::board::memo::Memo;
use crate::board::near::{self, Near, Rings};
use crate::board::relation::Judge;
use crate::board::{Board, Placements, WorldPlacement};

pub mod closest;
#[cfg(test)]
mod tests;
mod window;

/// The chord error of flattened arcs (pad corners, round clearances, vias).
pub const TOLERANCE: Nm = Nm(5_000);

/// A zone that leaves no copper (everything is cleared or an island).
pub const ZONE_EMPTY: Code = Code("board.zone_empty");
/// A zone on a side the stackup has no copper for, or geometry the polygon kernel refuses.
pub const ZONE_INVALID: Code = Code("board.zone_invalid");
/// The narrowest copper a zone keeps where no target states one (thinner necks between other copper are left out).
pub const ZONE_MIN_WIDTH: Nm = Nm(200_000);

/// The copper of one pad, placed: what zones clear or connect and what the ratsnest joins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadCopper {
    /// The pin on the pad; `None` for an unconnected pad.
    pub pin: Option<Path>,

    /// The pad as an end of its own among those of the pin.
    pub terminal: Option<Terminal>,
    /// The name of the net of `pin`.
    pub net: Option<String>,
    /// Stackup indices of the copper layers the pad is on (none for an unplated hole).
    pub layers: Vec<usize>,
    /// The pad's copper; for an unplated hole the hole, which keeps copper of every net away.
    pub shape: Shape,
    pub center: Point2,
}

/// The poured zones and what pouring found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pour {
    /// One area per zone that left copper, in pour order.
    pub copper: Vec<CopperItem>,
    pub diagnostics: Vec<Diagnostic>,
}

/// The copper of a pad on the board, whatever is on it.
#[derive(Clone, Debug)]
pub struct PadShape {
    /// Its place among the pads of the footprint.
    pub index: usize,
    /// Stackup indices of the copper layers it is on; for an unplated hole those it goes through.
    pub layers: Arc<[usize]>,
    /// Its copper, for an unplated hole the hole; `None` when that has no area.
    pub shape: Option<Keyed>,
    pub drill: Option<Keyed>,
    pub center: Point2,
    /// The hole is not plated: it joins nothing.
    pub hole: bool,
}

/// The copper of the pads of `footprint` at `world`, in pad order. Of `board` only the layers are read.
pub fn pad_shapes(footprint: &Footprint, world: &WorldPlacement, board: &Board) -> Vec<PadShape> {
    let frame = world.frame;
    let placed = |outline: Vec<Point2>| {
        let points: Option<Vec<Point2>> = outline.iter().map(|p| frame.apply_point(*p)).collect();
        Shape::polygon(&points?).ok().map(Keyed::new)
    };
    let shapes = |(index, pad): (usize, &Pad)| {
        let center = frame.apply_point(pad.center)?;
        let hole = matches!(pad.kind, PadKind::Hole(_));
        let drill = match pad.kind {
            PadKind::Smd | PadKind::SmdFar => None,
            PadKind::Plated(_) | PadKind::Hole(_) => placed(pad.drill_within(TOLERANCE)),
        };
        Some(PadShape {
            index,
            layers: board.pad_layers(pad.kind, world.side, center).into(),
            shape: placed(pad.land_within(TOLERANCE)),
            drill,
            center,
            hole,
        })
    };
    footprint.pads.iter().enumerate().filter_map(shapes).collect()
}

/// The copper of every pad of every placed part, in path order then pad order.
pub fn pad_copper(design: &Design, board: &Board, footprints: &Footprints) -> Vec<PadCopper> {
    let netlist = design.netlist();
    let mut out = Vec::new();
    for part in parts_at(design, &board.placements, footprints) {
        let Some(world) = &part.world else { continue };

        let ends = terminals(&part.part);
        for pad in pad_shapes(&part.part.footprint, world, board) {
            let (Some(shape), Some(pin)) = (pad.shape, part.part.pins.get(pad.index)) else {
                continue;
            };
            let pin = pin.as_ref().filter(|_| !pad.hole);
            out.push(PadCopper {
                pin: pin.cloned(),

                terminal: ends.get(pad.index).cloned().flatten(),
                net: pin.and_then(|p| netlist.net_of(p)).map(|n| n.name.clone()),
                layers: pad.layers.to_vec(),
                shape: Arc::unwrap_or_clone(shape.shape),
                center: pad.center,
            });
        }
    }
    out
}
/// The copper of a track or area item.
pub fn item_shape(item: &CopperItem) -> Option<Shape> {
    match &item.geometry {
        CopperGeometry::Track { points, width } => crate::poly::stroke_track(points, *width, TOLERANCE).ok(),
        CopperGeometry::Area(shape) => Some(shape.clone()),
    }
}

/// The stackup indices of the copper layers a via joins: those of its span that no backdrill takes away.
pub fn via_layers(via: &Via, copper: &[usize]) -> Vec<usize> {
    let (a, b) = (via.from.min(via.to), via.from.max(via.to));
    let left = |position: usize| {
        via.make.backdrill.iter().all(|b| match b.from {
            crate::layers::Side::Top => b.to <= position,
            crate::layers::Side::Bottom => position <= b.to,
        })
    };
    let layers = copper.iter().enumerate();
    let layers = layers.filter(|(position, layer)| (a..=b).contains(*layer) && left(*position));
    layers.map(|(_, layer)| *layer).collect()
}

/// The pad of a via (a disk of its diameter).
pub fn via_shape(via: &Via) -> Option<Shape> {
    Shape::circle(via.at, Nm(via.diameter.0 / 2), TOLERANCE).ok()
}

/// One piece of copper of a net on some layers, for clearing and joining.
#[derive(Clone, Debug)]
struct Element {
    net: Option<String>,
    layers: Arc<[usize]>,
    shape: Arc<Shape>,
    /// Points that lie on the copper: a zone piece containing one reaches it.
    anchors: Vec<Point2>,
    /// A same-net pad gets a thermal relief.
    pad: bool,
    /// Its net, else its pin, for what voltages ask for.
    name: Option<String>,
    /// The box around `shape`.
    area: near::Area,
}

/// The stackup index of the copper layer a zone is on.
pub fn zone_layer(stackup: &crate::layers::Stackup, layer: &ZoneLayer) -> Option<usize> {
    let copper = stackup.copper();
    match layer {
        ZoneLayer::Top => copper.first().copied(),
        ZoneLayer::Bottom => copper.last().copied(),
        ZoneLayer::Inner(n) => copper
            .get(*n)
            .copied()
            .filter(|l| *n > 0 && copper.last() != Some(l)),
        ZoneLayer::Named(name) => stackup.index_of(name).filter(|i| copper.contains(i)),
    }
}

/// Pours `zones` on `board` around its parts' pads, `obstacles` (tracks and areas) and `vias`. The
/// result does not depend on the order of `obstacles` or `vias`.
pub fn pour(
    zones: &[ZoneSpec],
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    obstacles: &[CopperItem],
    vias: &[Via],
) -> Pour {
    pour_cached(
        zones,
        design,
        board,
        footprints,
        obstacles,
        vias,
        ZONE_MIN_WIDTH,
        &mut PourCache::default(),
    )
}

/// The copper of zones kept between builds by the exact content of everything a [`Zone`] reads, so
/// [`pour_cached`] gives the same pours as [`pour`] whatever the cache holds.
#[derive(Clone, Debug, Default)]
pub struct PourCache {
    entries: std::collections::BTreeMap<u128, (Shape, u64)>,
    /// The zones as they were poured last, by all they read but the copper around them: what a zone with other copper
    /// near it starts from.
    last: std::collections::BTreeMap<u128, (window::Last, u64)>,
    generation: u64,
    work: PourWork,
    /// The shapes and joins of the copper, for the pours and for who asks what hangs together on the board.
    pub joins: JoinCache,
    elements: Memo<Arc<Element>>,
}

/// What pouring had to do so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PourWork {
    /// Zones poured as a whole.
    pub whole: usize,
    /// Zones poured again only around what changed, and in how many places.
    pub around: usize,
    pub windows: usize,
}

impl PourCache {
    /// Ends a build: forgets the zones neither this build nor the one before poured.
    pub fn sweep(&mut self) {
        let keep = self.generation.saturating_sub(1);
        self.entries.retain(|_, (_, used)| *used >= keep);
        self.last.retain(|_, (_, used)| *used >= keep);
        self.generation += 1;
        self.joins.sweep();
        self.elements.sweep();
    }

    pub fn work(&self) -> PourWork {
        self.work
    }

    /// The copper of `zone` without the pieces that reach nothing, from the one before if there is one.
    fn raw(&mut self, zone: &Zone<'_>, elements: Vec<(u128, Arc<Element>)>) -> Result<Shape, PolyError> {
        let key = zone.key();
        let again = self.last.get(&key);
        let raw = match again.and_then(|(last, _)| window::refill(zone, last, &elements)) {
            Some((raw, windows)) => {
                self.work.around += 1;
                self.work.windows += windows;
                raw
            }
            None => {
                self.work.whole += 1;
                let elements: Vec<Arc<Element>> = elements.iter().map(|(_, e)| Arc::clone(e)).collect();
                zone.raw(&elements, false)?.shape
            }
        };
        let last = window::Last {
            elements,
            raw: raw.clone(),
        };
        self.last.insert(key, (last, self.generation));
        Ok(raw)
    }
}

/// [`pour`] reusing the zones `cache` holds, with nothing narrower than `min_width`.
#[allow(clippy::too_many_arguments)]
pub fn pour_cached(
    zones: &[ZoneSpec],
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    obstacles: &[CopperItem],
    vias: &[Via],
    min_width: Nm,
    cache: &mut PourCache,
) -> Pour {
    let mut result = Pour::default();
    if zones.is_empty() {
        return result;
    }
    let netlist = design.netlist();
    let elements = elements(design, board, footprints, obstacles, vias, cache);
    let outline = {
        let mut rings = vec![board.outline.outer.clone()];
        rings.extend(board.outline.holes.iter().cloned());
        Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty())
    };
    let mut order: Vec<usize> = (0..zones.len()).collect();
    order.sort_by_key(|&i| (Reverse(zones[i].priority), i));
    let judge = Judge::new(design, footprints, &board.placements);
    // Zones poured so far: (layer, net, copper).
    let mut poured: Vec<(usize, String, Shape)> = Vec::new();
    for i in order {
        let zone = &zones[i];
        let Some(net) = netlist.net_of(&zone.net).map(|n| n.name.clone()) else {
            result.diagnostics.push(empty(zone, &zone.net.to_string()));
            continue;
        };
        let shape = match zone_contours(zone, &judge) {
            Some(contours) => match contours.as_slice() {
                [one] => Shape::polygon(one),
                several => Shape::from_contours(several),
            },
            None => Ok(outline.clone()),
        };
        let shape = match shape {
            Ok(shape) => shape,
            Err(e) => {
                result.diagnostics.push(invalid(zone, &net, &e));
                continue;
            }
        };
        let Some(layer) = board.layer_of(&zone.layer, |region| region.overlaps(&shape)) else {
            result.diagnostics.push(Diagnostic::error(
                ZONE_INVALID,
                zone.span,
                "the stackup has no copper layer for this zone",
            ));
            continue;
        };
        // Copper ends where its layer does, as at the edge of the board.
        let outline = match board.copper_area(layer) {
            Some(area) => outline.intersection(&area),
            None => outline.clone(),
        };
        let forbidden: Vec<Shape> = zone
            .keepouts
            .iter()
            .filter(|k| k.copper)
            .map(|k| (k, placed_shape(&k.shape, &k.instance, &board.placements)))
            .filter(|(k, area)| {
                let mut layers = k.layers.iter();
                layers.any(|l| {
                    board
                        .layers_of(l, |region| region.overlaps(area))
                        .contains(&layer)
                })
            })
            .map(|(_, area)| area)
            .collect();
        let mut forbidden = forbidden;
        if let Some(distances) = &board.distances {
            let (own, inside) = (distances.group(Some(&net)), distances.is_inside(layer));
            let beside = elements
                .iter()
                .filter(|(_, e)| e.layers.contains(&layer) && e.net.as_deref() != Some(&*net))
                .filter_map(|(_, e)| Some((e.name.as_deref()?, e.pad || e.net.is_none(), &*e.shape)));
            let before = poured
                .iter()
                .filter(|(l, n, _)| *l == layer && *n != net)
                .map(|(_, n, s)| (n.as_str(), false, s));
            for (name, is_pad, shape) in beside.chain(before) {
                let group = distances.group(Some(name));
                // Along the surface, too, it is kept straight: more room than a slot between them would need.
                let apart = distances.from_track(own, group, inside, is_pad).widest();
                if apart > zone.clearance {
                    forbidden.extend(shape.grow(Nm(apart.0 + CHORDS), TOLERANCE));
                }
            }
        }
        let shape = match forbidden.as_slice() {
            [] => shape,
            some => shape.difference(&Shape::union_all(some)),
        };
        let on_layer: Vec<(u128, Arc<Element>)> = elements
            .iter()
            .filter(|(_, e)| e.layers.contains(&layer))
            .cloned()
            .collect();
        let zone_there = Zone {
            net: &net,
            clearance: zone.clearance,
            min_width,
            connect: &zone.connect,
            shape: &shape,
            outline: &outline,
            poured: poured
                .iter()
                .filter(|(l, n, _)| *l == layer && *n != net)
                .map(|(_, _, s)| s)
                .collect(),
        };
        let keys: Vec<u128> = on_layer.iter().map(|(key, _)| *key).collect();
        let key = key_of(&(zone_there.key(), zone.keep_islands, keys));
        let filled = match cache.entries.get_mut(&key) {
            Some((shape, used)) => {
                *used = cache.generation;
                if let Some((_, used)) = cache.last.get_mut(&zone_there.key()) {
                    *used = cache.generation;
                }
                Ok(shape.clone())
            }
            None => cache.raw(&zone_there, on_layer.clone()).map(|raw| {
                let filled = if zone.keep_islands {
                    raw
                } else {
                    connected(
                        raw,
                        on_layer
                            .iter()
                            .map(|(_, e)| &**e)
                            .filter(|e| e.net.as_deref() == Some(&*net)),
                    )
                };
                cache.entries.insert(key, (filled.clone(), cache.generation));
                filled
            }),
        };
        match filled {
            Ok(shape) if shape.is_empty() => result.diagnostics.push(empty(zone, &net)),
            Ok(shape) => {
                poured.push((layer, net.clone(), shape.clone()));
                result.copper.push(CopperItem {
                    layer,
                    net: Some(net),
                    geometry: CopperGeometry::Area(shape),
                    by: LaidBy::Zone(i),
                });
            }
            Err(e) => result.diagnostics.push(invalid(zone, &net, &e)),
        }
    }
    result
}

/// The copper around the zones with its keys: the pads, `obstacles` and `vias`.
fn elements(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    obstacles: &[CopperItem],
    vias: &[Via],
    cache: &mut PourCache,
) -> Vec<(u128, Arc<Element>)> {
    let (netlist, copper) = (design.netlist(), board.stackup.copper());
    let PourCache { joins, elements, .. } = cache;
    let mut out = Vec::new();
    let mut push =
        |net: Option<&str>, pin: Option<&Path>, layers: &Arc<[usize]>, shape: &Keyed, at: &[Point2]| {
            let pad = net.is_some() && pin.is_some();
            let key = key_of(&(net, shape.key, at, pad));
            let element = elements.get(key_of(&(key, pin.filter(|_| net.is_none()), layers)), || {
                Arc::new(Element {
                    net: net.map(str::to_owned),
                    layers: Arc::clone(layers),
                    area: near::area_of_shape(&shape.shape),
                    shape: Arc::clone(&shape.shape),
                    anchors: at.to_vec(),
                    pad,
                    name: net.map(str::to_owned).or_else(|| pin.map(ToString::to_string)),
                })
            });
            out.push((key, element));
        };
    let on = Layers::of(board);
    for part in &parts_at(design, &board.placements, footprints) {
        for pad in joins.pads(part, on).iter() {
            let (Some(shape), Some(pin)) = (&pad.shape, part.part.pins.get(pad.index)) else {
                continue;
            };
            let pin = pin.as_ref().filter(|_| !pad.hole);
            let net = pin.and_then(|p| netlist.net_of(p)).map(|n| n.name.as_str());
            push(net, pin, &pad.layers, shape, &[pad.center]);
        }
    }
    let alone: Vec<Arc<[usize]>> = (0..board.stackup.layers().len()).map(|l| [l].into()).collect();
    for item in obstacles {
        let (Some(shape), Some(layer)) = (joins.item(item), alone.get(item.layer)) else {
            continue;
        };
        let net = item.net.as_deref();
        match &item.geometry {
            CopperGeometry::Track { points, .. } => push(net, None, layer, &shape, points),
            CopperGeometry::Area(area) => {
                let first = |p: &Polygon| p.outer().points().first().copied();
                let anchors: Vec<Point2> = area.polygons().iter().filter_map(first).collect();
                push(net, None, layer, &shape, &anchors);
            }
        }
    }
    for via in vias {
        if let Some(shape) = joins.via(via) {
            let layers = via_layers(via, &copper).into();
            push(via.net.as_deref(), None, &layers, &shape, &[via.at]);
        }
    }
    out
}

fn empty(zone: &ZoneSpec, net: &str) -> Diagnostic {
    let message = format!("the zone of `{net}` leaves no copper connected to its net");
    Diagnostic::warning(ZONE_EMPTY, zone.span, message)
}
fn invalid(zone: &ZoneSpec, net: &str, error: &crate::poly::PolyError) -> Diagnostic {
    let message = format!("the zone of `{net}` cannot be constructed: {error}");
    Diagnostic::error(ZONE_INVALID, zone.span, message)
}

fn placed_contours(contours: &[Vec<Point2>], instance: &Path, placements: &Placements) -> Vec<Vec<Point2>> {
    let frame = placements.frame(instance).unwrap_or_default();
    let place = |c: &Vec<Point2>| {
        c.iter()
            .map(|p| frame.apply_point(*p))
            .collect::<Option<Vec<_>>>()
    };
    contours.iter().filter_map(place).collect()
}

/// The area of a zone on the board, before anything is cut away; `None` for the whole board. The zone of a module
/// without a placement of its own lies as if the module stood at the board's origin. One around parts has no contours
/// while nothing places them.
pub fn zone_contours(zone: &ZoneSpec, judge: &Judge<'_>) -> Option<Vec<Vec<Point2>>> {
    match &zone.shape {
        ZoneShape::Around { .. } => Some(judge.area(&zone.shape, &zone.instance)),
        stated => contours_on(stated, &zone.instance, judge.placements()),
    }
}

/// A shape in the frame of `instance` on the board; empty where it states no contours of its own.
pub fn placed_shape(shape: &ZoneShape, instance: &Path, placements: &Placements) -> Shape {
    contours_on(shape, instance, placements)
        .and_then(|c| Shape::from_contours(&c).ok())
        .unwrap_or_else(Shape::empty)
}

fn contours_on(shape: &ZoneShape, instance: &Path, placements: &Placements) -> Option<Vec<Vec<Point2>>> {
    Some(placed_contours(&contours_of(shape)?, instance, placements))
}

/// The contours a shape states, in its own frame; `None` for the whole board.
pub(super) fn contours_of(shape: &ZoneShape) -> Option<Vec<Vec<Point2>>> {
    Some(match shape {
        ZoneShape::Outline => return None,
        ZoneShape::Rect {
            center,
            width,
            height,
        } => {
            let (hw, hh) = (width.0 / 2, height.0 / 2);
            let corner = |x: i64, y: i64| Point2::new(Nm(center.x.0 + x), Nm(center.y.0 + y));
            vec![vec![
                corner(-hw, -hh),
                corner(hw, -hh),
                corner(hw, hh),
                corner(-hw, hh),
            ]]
        }
        ZoneShape::Polygon(points) => vec![points.clone()],
        ZoneShape::Contours(contours) => contours.clone(),
        // Whoever knows the parts knows the area: `relation::Judge::region`.
        ZoneShape::Around { .. } => Vec::new(),
    })
}

/// What the copper of a zone is made from besides the copper around it.
struct Zone<'a> {
    net: &'a str,
    clearance: Nm,
    min_width: Nm,
    connect: &'a ZoneConnect,
    shape: &'a Shape,
    outline: &'a Shape,
    /// The zones of other nets poured before it on its layer.
    poured: Vec<&'a Shape>,
}

/// The copper of a zone before the pieces that reach nothing are taken away.
struct Raw {
    shape: Shape,
    /// Where one side of a neck gave way to the other, if asked for.
    necks: Vec<near::Area>,
}

impl Zone<'_> {
    fn key(&self) -> u128 {
        key_of(&(
            self.net,
            (self.clearance, self.min_width, self.connect),
            (self.shape, self.outline, &self.poured),
        ))
    }

    /// How far beside copper the zone may look different for it.
    fn reach(&self) -> i64 {
        let relief = match self.connect {
            ZoneConnect::Solid => 0,
            ZoneConnect::Thermal { spoke, gap } => gap.0.saturating_add(spoke.0),
        };
        let beside = self.clearance.0.saturating_add(relief);
        2_i64.saturating_mul(beside.saturating_add(4 * self.half().0 + TOLERANCE.0))
    }

    /// Half of what the fill is opened by: growing back flattens arcs inside the true circle on either side.
    fn half(&self) -> Nm {
        Nm(self.min_width.0 / 2 + TOLERANCE.0 + 1)
    }

    fn raw(&self, elements: &[Arc<Element>], tell_necks: bool) -> Result<Raw, PolyError> {
        let margin = Nm(self.clearance.0 + CHORDS);
        let edge = if self.clearance.0 > 0 {
            self.outline.offset(Nm(-margin.0), Join::Round, TOLERANCE)?
        } else {
            self.outline.clone()
        };
        let area = self.shape.intersection(&edge);
        let is_own = |e: &&Element| e.net.as_deref() == Some(self.net);
        let elements = || elements.iter().map(|e| &**e);
        let others: Vec<&Shape> = elements()
            .filter(|e| !is_own(e))
            .map(|e| &*e.shape)
            .chain(self.poured.iter().copied())
            .collect();
        let keep_out = if others.is_empty() {
            Shape::empty()
        } else {
            Shape::union_all(others).offset(margin, Join::Round, TOLERANCE)?
        };
        let allowed = area.difference(&keep_out);
        let filled = match *self.connect {
            ZoneConnect::Solid => allowed,
            ZoneConnect::Thermal { spoke, gap } => {
                let pads: Vec<&Element> = elements().filter(is_own).filter(|e| e.pad).collect();
                let mut reliefs = Vec::with_capacity(pads.len());
                for pad in &pads {
                    reliefs.push(pad.shape.offset(gap, Join::Round, TOLERANCE)?);
                }
                let relieved = allowed.difference(&Shape::union_all(&reliefs));
                let (allowed_near, relieved_near) = (Rings::of(&allowed), Rings::of(&relieved));
                let mut arms = Vec::with_capacity(pads.len() * 4);
                for pad in &pads {
                    let (Some(bbox), Some(&center)) = (pad.shape.bbox(), pad.anchors.first()) else {
                        continue;
                    };
                    let reach = Nm(gap.0 + spoke.0);
                    let ends = [
                        Point2::new(Nm(bbox.max.x.0 + reach.0), center.y),
                        Point2::new(Nm(bbox.min.x.0 - reach.0), center.y),
                        Point2::new(center.x, Nm(bbox.max.y.0 + reach.0)),
                        Point2::new(center.x, Nm(bbox.min.y.0 - reach.0)),
                    ];
                    for end in ends {
                        let arm = allowed_near.intersection(&crate::poly::stroke_track(
                            &[center, end],
                            spoke,
                            TOLERANCE,
                        )?);
                        // An arm is copper only where it reaches the fill beyond the gap; otherwise it would be
                        // a stub hanging off the pad.
                        let outside = arm.difference(&pad.shape).offset(Nm(1), Join::Bevel, TOLERANCE)?;
                        if relieved_near.overlaps(&outside) {
                            arms.push(arm);
                        }
                    }
                }
                relieved.union(&Shape::union_all(&arms))
            }
        };
        // No sliver narrower than the least fill width: shrink by half of it and grow back (an opening).
        let mut necks = Vec::new();
        let shape = without_necks(&filled, self.half(), tell_necks.then_some(&mut necks), CUTS)?;
        Ok(Raw { shape, necks })
    }
}

/// The pieces of `filled` that reach copper of `own`.
fn connected<'e>(filled: Shape, own: impl Iterator<Item = &'e Element>) -> Shape {
    let own: Vec<&Element> = own.collect();
    let near = Near::of(own.iter().map(|e| {
        let anchors = near::area_of(&e.anchors);
        let shape = e.area;
        (
            anchors.0.min(shape.0),
            anchors.1.min(shape.1),
            anchors.2.max(shape.2),
            anchors.3.max(shape.3),
        )
    }));
    let reached = |piece: &Polygon| {
        let rings = Rings::of_polygons(std::slice::from_ref(piece));
        let area = near::area_of(piece.outer().points());
        near.any(area, |i| own[i].anchors.iter().any(|&a| rings.contains(a)))
            || near.any(area, |i| rings.overlaps(&own[i].shape))
    };
    // Pieces of one result of the engine do not touch: together they are what they were.
    Shape::from_pieces(filled.into_polygons().into_iter().filter(reached).collect())
}

/// How often a part that gave way is opened again: every time it is smaller, and rarely anything is left to cut twice.
const CUTS: usize = 3;

/// What is kept clear beyond a clearance. Chords lie up to [`TOLERANCE`] within their arcs, and three of them can add up
/// where a pour ends: those of the copper it keeps clear of, those around that copper, and those of the shrink before a pour
/// grows back ([`without_necks`]), which then reaches farther out. A nanometer more is for rounding.
const CHORDS: i64 = 3 * TOLERANCE.0 + 1;
/// `shape` opened by `2 * half` (shrunk by `half`, grown back) and without necks narrower than that: where
/// two parts of the shrunk shape grow back into one piece, the later part keeps `2 * half` away from the
/// earlier ones (an opening alone leaves a waist where two grown-back parts barely touch). `necks` gets the boxes of what
/// later parts lose. What a part keeps of itself beside an earlier one can be a horn, so it is opened again, `cuts` times at
/// most; a part that is still cut after that is left out.
fn without_necks(
    shape: &Shape,
    half: Nm,
    mut necks: Option<&mut Vec<near::Area>>,
    cuts: usize,
) -> Result<Shape, PolyError> {
    let core = core_of(shape, half, TOLERANCE)?;
    let opened = core.grow(half, TOLERANCE)?;
    let parts: Vec<Shape> = core
        .polygons()
        .iter()
        .map(|p| Shape::from_polygon(p.clone()))
        .collect();
    // A point of every part.
    let starts: Vec<Option<Point2>> = parts
        .iter()
        .map(|part| part.polygons().first()?.outer().points().first().copied())
        .collect();
    let near = Near::of(starts.iter().map(near::area_of));
    let mut out = Vec::new();
    for polygon in opened.polygons() {
        let piece = Shape::from_polygon(polygon.clone());
        let rings = Rings::of(&piece);
        let mut inside = near.all(near::area_of_shape(&piece));
        inside.retain(|&i| starts[i].is_some_and(|q| rings.contains(q)));
        if inside.len() <= 1 {
            out.push(piece);
            continue;
        }
        // The earlier parts of the piece. One only gives way to those near it.
        let mut taken: Vec<Shape> = Vec::new();
        let mut taken_near = Near::default();
        for i in inside {
            let mut grown = rings.intersection(&parts[i].grow(half, TOLERANCE)?);
            let around = near::grown(near::area_of_shape(&grown), 3 * half.0);
            let before = taken_near.all(around);
            if !before.is_empty() {
                let before = Shape::union_all(before.into_iter().map(|k| &taken[k]));
                let before = before.grow(Nm(2 * half.0), TOLERANCE)?;
                if let Some(necks) = &mut necks {
                    let lost = grown.intersection(&before);
                    necks.extend((!lost.is_empty()).then(|| near::area_of_shape(&lost)));
                }
                grown = match cuts.checked_sub(1) {
                    _ if !grown.overlaps(&before) => grown,
                    Some(cuts) => without_necks(&grown.difference(&before), half, None, cuts)?,
                    None => continue,
                };
            }
            taken_near.push(near::area_of_shape(&grown));
            taken.push(grown);
        }
        out.append(&mut taken);
    }
    Ok(Shape::union_all(&out))
}

/// The links between pads of a net that the copper does not make (what the ratsnest draws): per net, of a
/// spanning tree over its pads (shortest links first), the links that join what copper ([`net_joins`]) leaves apart.
/// Two pads of one pin are two ends: nothing says that the part joins them. `(net, pad, pad)`, in net order.
pub fn open_connections(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
) -> Vec<(String, Terminal, Terminal)> {
    open_connections_cached(design, board, footprints, &mut JoinCache::default())
}

/// [`open_connections`], whatever `cache` holds.
pub fn open_connections_cached(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    cache: &mut JoinCache,
) -> Vec<(String, Terminal, Terminal)> {
    let parts = parts_at(design, &board.placements, footprints);
    let joins = net_joins(design, board, &parts, cache);
    let mut of_pin: std::collections::BTreeMap<Path, Vec<(Terminal, Point2)>> = Default::default();
    let on = Layers::of(board);
    for part in &parts {
        let mut ends = terminals(&part.part);
        for pad in cache.pads(part, on).iter().filter(|pad| pad.shape.is_some()) {
            if let Some(end) = ends.get_mut(pad.index).and_then(Option::take) {
                of_pin.entry(end.pin.clone()).or_default().push((end, pad.center));
            }
        }
    }
    let d2 = |a: Point2, b: Point2| {
        let dx = (i128::from(a.x.0) - i128::from(b.x.0)).unsigned_abs();
        let dy = (i128::from(a.y.0) - i128::from(b.y.0)).unsigned_abs();
        (dx * dx).saturating_add(dy * dy)
    };
    let mut out = Vec::new();
    for net in design.netlist().nets() {
        let pins: Vec<&(Terminal, Point2)> =
            net.pins.iter().filter_map(|p| of_pin.get(p)).flatten().collect();
        if pins.len() < 2 {
            continue;
        }
        let index: std::collections::BTreeMap<&Terminal, usize> =
            pins.iter().enumerate().map(|(i, p)| (&p.0, i)).collect();
        let mut parent: Vec<usize> = (0..pins.len()).collect();
        for (a, b) in joins.get(&net.name).iter().flat_map(|net| net.pairs.iter()) {
            if let (Some(&i), Some(&j)) = (index.get(a), index.get(b)) {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                parent[ri.max(rj)] = ri.min(rj);
            }
        }
        let mut edges = Vec::new();
        for i in 0..pins.len() {
            for j in i + 1..pins.len() {
                edges.push((d2(pins[i].1, pins[j].1), i, j));
            }
        }
        edges.sort_unstable();
        for (_, i, j) in edges {
            let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
            if ri != rj {
                parent[ri.max(rj)] = ri.min(rj);
                out.push((net.name.clone(), pins[i].0.clone(), pins[j].0.clone()));
            }
        }
    }
    out
}
/// The root of `i` in a union-find forest, halving the path.
pub fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}
