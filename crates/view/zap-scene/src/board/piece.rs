//! What one part, or copper of one net in a row, adds to the board scene. Most edits leave nearly all of them as they
//! are: a piece is kept under the key of everything it is drawn from ([`part_key`], [`Copper::key`]) and goes into the next
//! scene as it is, its items shared.

use std::hash::Hash as _;
use std::hash::Hasher as _;
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::{Nm, Point2};
use zap_geom::board::content::{Content as _, ContentHasher};
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_geom::board::footprint::PartAt;
use zap_geom::board::joins::{JoinCache, Keyed, Layers, Terminal, terminals};
use zap_geom::board::{Board, Legend, WorldPlacement, codes};
use zap_geom::footprint::{Line, PadKind};
use zap_geom::layers::{Rel, SideKind, Target};
use zap_geom::sketch::Frame;
use zap_model::Path;

use crate::board::scene::{BY_RULE, COURTYARD_WIDTH, Pick, layer_id};
use crate::board::solids::GroupKey;
use crate::{Cap, Fill, Item, Items, LayerId, PickId, Polygon, Polyline, Ring, Source, SourceId, Style};
use zap_base::color::Rgba;

#[derive(Clone, Debug, Default)]
pub(crate) struct Piece {
    pub layers: Vec<(LayerId, Items)>,
    /// What its items are picked as and made by, each once.
    pub picks: Vec<(PickId, Pick)>,
    pub sources: Vec<(SourceId, Source)>,
    /// The pads of a part that a ratsnest line can end at, and where they are; out of range they are nowhere.
    pub ends: Vec<(Terminal, Option<Point2>)>,
    /// For the 3D board: copper on the outer layers, and drills with what the plating of each is picked as.
    pub copper: Vec<(Arc<GroupKey>, Keyed)>,
    pub drills: Vec<(Keyed, Option<(Pick, Source)>)>,
    /// Geometry out of the coordinate range. No statement is named, so the text may change around it.
    pub faults: Vec<Diagnostic>,
    /// Nothing of the part can be shown, its body neither.
    pub is_lost: bool,
}

/// The scene layers that the roles of a footprint are bound to on one side of the board.
#[derive(Clone, Debug, Default)]
pub(crate) struct PartLayers {
    pub near: Vec<LayerId>,
    pub far: Vec<LayerId>,
    pub all_copper: Vec<LayerId>,
    pub mask_near: Vec<LayerId>,
    pub mask_far: Vec<LayerId>,
    pub paste_near: Vec<LayerId>,
    pub paste_far: Vec<LayerId>,
    pub plated: Vec<LayerId>,
    pub unplated: Vec<LayerId>,
    pub courtyard: Vec<LayerId>,
    pub silk: Vec<LayerId>,
    pub silk_far: Vec<LayerId>,
    pub fab: Vec<LayerId>,
}

/// What every part of a build is drawn with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Surface<'a> {
    pub board: &'a Board,
    pub on: Layers<'a>,
    /// The copper layers seen from outside.
    pub outer: &'a [usize],
    /// The key of the layers and regions of the board: what the roles are bound to and where copper is.
    pub key: u128,
}

impl<'a> Surface<'a> {
    pub fn new(board: &'a Board, outer: &'a [usize]) -> Surface<'a> {
        let mut key = ContentHasher::default();
        key.debug(&board.stackup);
        board.regions.content(&mut key);
        outer.hash(&mut key);
        Surface {
            board,
            on: Layers::of(board),
            outer,
            key: key.key(),
        }
    }
}

/// The key of what [`Piece::part`] reads.
pub(crate) fn part_key(surface: Surface<'_>, part: &PartAt<'_>, legends: &[&Legend]) -> u128 {
    let mut key = ContentHasher::default();
    key.write_u128(surface.key);
    key.write_u128(part.footprint_key);
    part.path.hash(&mut key);
    part.part.pins.hash(&mut key);
    part.world.hash(&mut key);
    // The edge of the board matters where it cuts the silkscreen of the part.
    let is_cut = |world: &WorldPlacement| {
        let (board, footprint) = (surface.board, &part.part.footprint);
        !board.prints_whole(&world.frame, &footprint.silk)
            || !board.fills_whole(&world.frame, &footprint.areas)
    };
    if part.world.as_ref().is_some_and(is_cut) {
        key.debug(&surface.board.outline);
    }
    surface.board.silk_gaps.get(part.path).hash(&mut key);
    key.write_usize(legends.len());
    for legend in legends {
        (legend.width, &legend.strokes).hash(&mut key);
    }
    key.key()
}

/// Copper of one net on one layer, one after the other.
#[derive(Debug)]
pub(crate) struct Copper<'a> {
    /// Empty for copper of no net.
    pub net: String,
    /// The stackup index of the layer.
    pub layer: usize,
    pub laid: Vec<(Source, Laid<'a>)>,
}

#[derive(Debug)]
pub(crate) enum Laid<'a> {
    Track(&'a CopperItem),
    /// With its shape, whose key saves reading a zone once more.
    Area(&'a CopperItem, Keyed),
    /// The pad of a via.
    Pad(Keyed),
}

impl Copper<'_> {
    /// The key of what [`Piece::copper`] reads.
    pub fn key(&self, zone: Option<Rgba>, is_outer: bool) -> u128 {
        let mut key = ContentHasher::default();
        (&self.net, self.layer, zone, is_outer).hash(&mut key);
        for (source, laid) in &self.laid {
            source.hash(&mut key);
            match laid {
                Laid::Track(item) => {
                    0_u8.hash(&mut key);
                    if let CopperGeometry::Track { points, width } = &item.geometry {
                        (points, width).hash(&mut key);
                    }
                }
                Laid::Area(_, shape) => (1_u8, shape.key).hash(&mut key),
                Laid::Pad(disk) => (2_u8, disk.key).hash(&mut key),
            }
        }
        key.key()
    }
}

impl Piece {
    fn register(&mut self, pick: &Pick) -> PickId {
        let id = pick.id();
        if self.picks.iter().all(|(known, _)| *known != id) {
            self.picks.push((id, pick.clone()));
        }
        id
    }

    fn made(&mut self, source: &Source) -> SourceId {
        let id = source.id();
        if self.sources.iter().all(|(known, _)| *known != id) {
            self.sources.push((id, source.clone()));
        }
        id
    }

    fn push(&mut self, layer: LayerId, item: Item, (pick, source): (PickId, SourceId)) {
        let item = item.with_pick(pick).with_source(source);
        match self.layers.iter_mut().find(|(id, _)| *id == layer) {
            Some((_, items)) => items.push(item),
            None => self.layers.push((layer, Items::from(vec![item]))),
        }
    }

    fn fault(&mut self, path: &Path) {
        self.faults.push(
            Diagnostic::error(
                codes::OVERFLOW,
                Span::DETACHED,
                format!("the placement of `{path}` moves its geometry out of the coordinate range"),
            )
            .with_path(path.to_string()),
        );
    }

    /// The areas, tracks and via pads of `copper`; an area is drawn in `zone`.
    pub fn copper(copper: &Copper<'_>, zone: Option<Rgba>, is_outer: bool, joins: &mut JoinCache) -> Piece {
        let mut piece = Piece::default();
        let pick = Pick::Net(copper.net.clone());
        let Some(layer) = layer_id(&Target::Physical(copper.layer)) else {
            return piece;
        };
        for (source, laid) in &copper.laid {
            let (drawn, shape) = match laid {
                Laid::Track(item) => {
                    let shape = is_outer.then(|| joins.item(item)).flatten();
                    (item_of(item, zone), shape)
                }
                Laid::Area(item, shape) => (item_of(item, zone), is_outer.then(|| shape.clone())),
                Laid::Pad(disk) => {
                    let pads = disk.shape.polygons().iter().map(|polygon| {
                        Item::new(Polygon {
                            outer: polygon.outer().shared(),
                            holes: Vec::new(),
                        })
                    });
                    (pads.collect(), is_outer.then(|| disk.clone()))
                }
            };
            if !drawn.is_empty() {
                let made = (piece.register(&pick), piece.made(source));
                for mut item in drawn {
                    if matches!(source, Source::Generated(_)) {
                        // A teardrop is no zone: it is as solid as its track.
                        item.style.color = None;
                        item.style.hatch = Some(BY_RULE);
                    }
                    piece.push(layer, item, made);
                }
            }
            if let Some(shape) = shape {
                let key = GroupKey {
                    layer: copper.layer,
                    pick: pick.clone(),
                    pad: false,
                    source: source.clone(),
                    ids: (pick.id(), source.id()),
                };
                piece.copper.push((Arc::new(key), shape));
            }
        }
        piece
    }

    /// The pads, lines and designators of a placed part; a part without a place adds nothing.
    pub fn part(
        surface: Surface<'_>,
        at: &PartAt<'_>,
        on: &PartLayers,
        legends: &[&Legend],
        joins: &mut JoinCache,
    ) -> Piece {
        let mut piece = Piece::default();
        let (Some(world), board) = (at.world, surface.board) else {
            return piece;
        };
        let (path, frame, fp) = (at.path, world.frame, &*at.part.footprint);
        let Some(courtyard) = transform(&frame, &fp.courtyard).map(Ring::from) else {
            piece.fault(path);
            piece.is_lost = true;
            return piece;
        };
        let instance = Pick::Instance(path.clone());
        let itself = (instance.id(), Source::from(&instance).id());
        for layer in &on.courtyard {
            let area = Polygon {
                outer: courtyard.clone(),
                holes: Vec::new(),
            };
            let style = Style {
                fill: Fill::Outline {
                    width: COURTYARD_WIDTH,
                },
                ..Style::default()
            };
            piece.push(*layer, Item::new(area).with_style(style), itself);
        }
        let mask_both: Vec<LayerId> = on.mask_near.iter().chain(&on.mask_far).copied().collect();
        let ends = terminals(&at.part);
        for (index, (pad, pin)) in fp.pads.iter().zip(&at.part.pins).enumerate() {
            let center = frame.apply_point(pad.center);
            if let Some(Some(terminal)) = ends.get(index) {
                piece.ends.push((terminal.clone(), center));
            }
            let Some(center) = center else {
                piece.fault(path);
                continue;
            };
            let pick = pin.clone().map_or_else(|| instance.clone(), Pick::Pad);
            let pick = (pick.id(), Source::from(&pick).id());
            // A region may have other outer layers than the board.
            let own: Option<Vec<LayerId>> = board.is_divided().then(|| {
                let on = board.pad_layers(pad.kind, world.side, center);
                let on = on.into_iter().filter_map(|l| layer_id(&Target::Physical(l)));
                on.filter(|_| !matches!(pad.kind, PadKind::Hole(_))).collect()
            });
            let (copper, mask, paste): (&[LayerId], &[LayerId], &[LayerId]) = match pad.kind {
                PadKind::Smd => (&on.near, &on.mask_near, &on.paste_near),
                PadKind::SmdFar => (&on.far, &on.mask_far, &on.paste_far),
                PadKind::Plated(_) => (&on.all_copper, &mask_both, &[]),
                PadKind::Hole(_) => (&[], &[], &[]),
            };
            let copper = own.as_deref().unwrap_or(copper);
            piece.fill(path, &frame, copper, &pad.copper(), pick);
            piece.fill(path, &frame, mask, &pad.outline(pad.mask), pick);
            if let Some(expansion) = pad.paste {
                piece.fill(path, &frame, paste, &pad.outline(expansion), pick);
            }
            match pad.kind {
                PadKind::Plated(_) => piece.fill(path, &frame, &on.plated, &pad.drill_outline(), pick),
                PadKind::Hole(_) => piece.fill(path, &frame, &on.unplated, &pad.drill_outline(), pick),
                PadKind::Smd | PadKind::SmdFar => {}
            }
        }
        match board.printed(path, &frame, &fp.silk) {
            Some(lines) => {
                for stroke in lines {
                    for layer in &on.silk {
                        let item = line(stroke.points.clone(), stroke.width, stroke.closed);
                        piece.push(*layer, item, itself);
                    }
                }
            }
            None => piece.fault(path),
        }
        for area in &fp.areas {
            let layers = match (area.kind, area.rel) {
                (SideKind::Mask, Rel::Near) => &on.mask_near,
                (SideKind::Mask, Rel::Far) => &on.mask_far,
                (SideKind::Paste, Rel::Near) => &on.paste_near,
                (SideKind::Paste, Rel::Far) => &on.paste_far,
                (SideKind::Silk, Rel::Near) => &on.silk,
                (SideKind::Silk, Rel::Far) => &on.silk_far,
                _ => continue,
            };
            let Some(pieces) = board.filled(path, &frame, area) else {
                piece.fault(path);
                continue;
            };
            for of in pieces {
                let shape = Polygon {
                    outer: Ring::from(of.outer),
                    holes: of.holes.into_iter().map(Ring::from).collect(),
                };
                for layer in layers {
                    piece.push(*layer, Item::new(shape.clone()), itself);
                }
            }
        }
        // Designators are placed in board coordinates already.
        for legend in legends {
            for layer in &on.silk {
                for stroke in &legend.strokes {
                    piece.push(*layer, line(stroke.clone(), legend.width, false), itself);
                }
            }
        }
        piece.lines(path, &frame, &on.fab, &fp.fab, itself);
        piece.name(at, &instance);
        piece.solid_pads(surface, at, joins);
        piece
    }

    /// Records what the items of a part are picked as, once they are drawn: only what is there can be picked.
    fn name(&mut self, at: &PartAt<'_>, instance: &Pick) {
        let used: std::collections::BTreeSet<Option<PickId>> = self
            .layers
            .iter()
            .flat_map(|(_, items)| items.runs())
            .filter_map(|run| run.first().map(|item| item.pick))
            .collect();
        let pins = at.part.pins.iter().flatten().cloned().map(Pick::Pad);
        for pick in std::iter::once(instance.clone()).chain(pins) {
            if used.contains(&Some(pick.id())) {
                self.register(&pick);
                self.made(&Source::from(&pick));
            }
        }
    }

    /// The copper of a part's pads on the outer layers and their drills, for the 3D board.
    fn solid_pads(&mut self, surface: Surface<'_>, part: &PartAt<'_>, joins: &mut JoinCache) {
        for pad in joins.pads(part, surface.on).iter() {
            let Some(pin) = part.part.pins.get(pad.index) else {
                continue;
            };
            let pick = match pin {
                Some(pin) => Pick::Pad(pin.clone()),
                None => Pick::Instance(part.path.clone()),
            };
            let source = Source::from(&pick);
            if let Some(shape) = pad.shape.as_ref().filter(|_| !pad.hole) {
                for layer in pad.layers.iter().filter(|l| surface.outer.contains(l)) {
                    let key = GroupKey {
                        layer: *layer,
                        pick: pick.clone(),
                        pad: true,
                        source: source.clone(),
                        ids: (pick.id(), source.id()),
                    };
                    self.copper.push((Arc::new(key), shape.clone()));
                }
            }
            if let Some(drill) = &pad.drill {
                let made = (!pad.hole).then_some((pick, source));
                self.drills.push((drill.clone(), made));
            }
        }
        // Of all parts together only few are out of order then ([`Solids::sort`]).
        self.copper.sort_by(|a, b| a.0.cmp(&b.0));
    }

    /// A filled outline in footprint coordinates on each of `layers`.
    fn fill(
        &mut self,
        path: &Path,
        frame: &Frame,
        layers: &[LayerId],
        outline: &[Point2],
        pick: (PickId, SourceId),
    ) {
        if layers.is_empty() || outline.is_empty() {
            return;
        }
        let Some(outer) = transform(frame, outline).map(Ring::from) else {
            self.fault(path);
            return;
        };
        for layer in layers {
            let area = Polygon {
                outer: outer.clone(),
                holes: Vec::new(),
            };
            self.push(*layer, Item::new(area), pick);
        }
    }

    /// Stroked lines in footprint coordinates on each of `layers`.
    fn lines(
        &mut self,
        path: &Path,
        frame: &Frame,
        layers: &[LayerId],
        lines: &[Line],
        pick: (PickId, SourceId),
    ) {
        for stroke in lines {
            let Some(points) = transform(frame, &stroke.points) else {
                self.fault(path);
                return;
            };
            for layer in layers {
                self.push(*layer, line(points.clone(), stroke.width, stroke.closed), pick);
            }
        }
    }
}

fn line(points: Vec<Point2>, width: Nm, closed: bool) -> Item {
    Item::new(Polyline {
        points,
        width,
        cap: Cap::Round,
        closed,
    })
}

/// A track, or the polygons of an area drawn in `zone`.
fn item_of(item: &CopperItem, zone: Option<Rgba>) -> Vec<Item> {
    match &item.geometry {
        CopperGeometry::Track { points, width } => vec![line(points.clone(), *width, false)],
        CopperGeometry::Area(shape) => {
            let polygons = shape.polygons().iter().map(|polygon| {
                Item::new(Polygon {
                    outer: polygon.outer().shared(),
                    holes: polygon
                        .holes()
                        .iter()
                        .map(zap_geom::poly::Contour::shared)
                        .collect(),
                })
                .with_style(Style {
                    color: zone,
                    ..Style::default()
                })
            });
            polygons.collect()
        }
    }
}

fn transform(frame: &Frame, points: &[Point2]) -> Option<Vec<Point2>> {
    points.iter().map(|p| frame.apply_point(*p)).collect()
}
