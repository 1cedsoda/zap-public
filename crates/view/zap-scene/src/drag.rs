//! Dragging parts of a prepared scene: once at the start what moves is taken out into small layers of its own
//! ([`Lifted::new`]), then a move makes only those anew ([`Lifted::move_to`]). Everything else stays shared with the
//! frame before, so a renderer keeps its buffers and a move costs what the moved parts have, not what the board has.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2, Vec2};
use zap_geom::board::near::{Area, Near, area_of, area_of_shape, grown};
use zap_geom::poly;

use crate::board::ZONE_ALPHA;
use crate::{Item, Items, Layer, LayerId, LayerRole, PickId, Scene, Shape, Transform3};

#[cfg(test)]
mod tests;

/// How far a curve may be from its polygon when copper is measured.
const TOLERANCE: Nm = Nm(1_000);
const TOO_CLOSE: Rgba = Rgba::opaque(255, 48, 48);
/// The name of the layer that shows where moved copper is too close to other copper.
pub const CLEARANCE_LAYER: &str = "drag clearance";

/// What a drag takes along.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moving {
    /// Items and bodies that move as they are: the parts, their pads and pins.
    pub rigid: BTreeSet<PickId>,
    /// The moved pads by the pick of their net. A line of the net keeps its other points and follows with those that
    /// lie on such a pad.
    pub ends: BTreeMap<PickId, BTreeSet<PickId>>,
}

/// What of a run of items moves.
#[derive(Clone, Debug)]
enum Motion {
    Whole,
    /// By item of the run, the points that move.
    Points(Vec<Vec<bool>>),
}

#[derive(Clone, Debug)]
struct Piece {
    run: Arc<Vec<Item>>,
    motion: Motion,
}

#[derive(Clone, Debug)]
struct Part {
    from: LayerId,
    own: LayerId,
    pieces: Vec<Piece>,
}

/// What was taken out of a scene to be moved.
#[derive(Clone, Debug, Default)]
pub struct Lifted {
    parts: Vec<Part>,
    bodies: Vec<(usize, Transform3)>,
}

impl Lifted {
    /// Takes what `moving` names out of the layers of `scene` into layers of the same height, where it
    /// was.
    pub fn new(scene: &mut Scene, moving: &Moving) -> Lifted {
        let pads = Pads::of(scene, moving);
        let mut parts = Vec::new();
        for (id, layer) in &mut scene.layers {
            let on = (layer.role == LayerRole::Copper).then_some(*id);
            let mut pieces = Vec::new();
            let moves = |pick: &PickId| moving.rigid.contains(pick) || moving.ends.contains_key(pick);
            if !layer
                .items
                .runs()
                .iter()
                .any(|r| pick_of(r).is_some_and(|p| moves(&p)))
            {
                continue;
            }
            let mut rest = Items::default();
            for run in std::mem::take(&mut layer.items).into_runs() {
                match pick_of(&run) {
                    Some(pick) if moving.rigid.contains(&pick) => pieces.push(Piece {
                        run,
                        motion: Motion::Whole,
                    }),
                    Some(pick) if moving.ends.contains_key(&pick) => {
                        let (stays, piece) = pads.split(run, pick, on);
                        rest.push_run(stays);
                        pieces.extend(piece);
                    }
                    _ => rest.push_run(run),
                }
            }
            layer.items = rest;
            if !pieces.is_empty() {
                parts.push(Part {
                    from: *id,
                    own: *id,
                    pieces,
                });
            }
        }
        for part in &mut parts {
            part.own = free_id(scene, part.from);
            if let Some(from) = scene.layers.get(&part.from) {
                let layer = Layer {
                    items: Items::default(),
                    ..from.clone()
                };
                scene.layers.insert(part.own, layer);
            }
        }
        let bodies = scene.bodies.iter().enumerate();
        let bodies = bodies
            .filter(|(_, body)| body.pick.is_some_and(|p| moving.rigid.contains(&p)))
            .map(|(i, body)| (i, body.transform))
            .collect();
        let lifted = Lifted { parts, bodies };
        lifted.move_to(scene, (Nm::ZERO, Nm::ZERO));
        lifted
    }

    /// Puts what was taken out of `scene` at `by` from where it was. Touches nothing else.
    pub fn move_to(&self, scene: &mut Scene, by: (Nm, Nm)) {
        for part in &self.parts {
            if let Some(layer) = scene.layers.get_mut(&part.own) {
                layer.items = Items::default();
                for piece in &part.pieces {
                    layer.items.push_run(piece.at(by));
                }
            }
        }
        for (index, start) in &self.bodies {
            if let Some(body) = scene.bodies.get_mut(*index) {
                let [x, y, z] = start.translation;
                body.transform.translation = [plus(x, by.0), plus(y, by.1), z];
            }
        }
    }

    /// Puts what was taken out back into the layers it came from, after what stayed there.
    pub fn settle(self, scene: &mut Scene) {
        for part in self.parts {
            let own = scene.layers.remove(&part.own);
            if let (Some(own), Some(layer)) = (own, scene.layers.get_mut(&part.from)) {
                own.items
                    .into_runs()
                    .into_iter()
                    .for_each(|run| layer.items.push_run(run));
            }
        }
    }

    /// The layers with what moves.
    pub fn layers(&self) -> impl Iterator<Item = LayerId> {
        self.parts.iter().map(|part| part.own)
    }

    /// How many items a move makes anew.
    pub fn len(&self) -> usize {
        let pieces = self.parts.iter().flat_map(|part| &part.pieces);
        pieces.map(|piece| piece.run.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.bodies.is_empty()
    }
}

fn pick_of(run: &[Item]) -> Option<PickId> {
    run.first().and_then(|item| item.pick)
}

fn plus(a: Nm, b: Nm) -> Nm {
    Nm(a.0.saturating_add(b.0))
}

fn free_id(scene: &Scene, near: LayerId) -> LayerId {
    let mut id = LayerId(near.0 ^ (1 << 31));
    while scene.layers.contains_key(&id) {
        id = LayerId(id.0.wrapping_add(1));
    }
    id
}

impl Piece {
    fn at(&self, by: (Nm, Nm)) -> Arc<Vec<Item>> {
        if by == (Nm::ZERO, Nm::ZERO) {
            return Arc::clone(&self.run);
        }
        let mut run = Vec::clone(&self.run);
        match &self.motion {
            Motion::Whole => run.iter_mut().for_each(|item| item.shape.translate(by.0, by.1)),
            Motion::Points(moved) => {
                for (item, moved) in run.iter_mut().zip(moved) {
                    if let Shape::Polyline(line) = &mut item.shape {
                        let points = line.points.iter_mut().zip(moved).filter(|(_, moves)| **moves);
                        points.for_each(|(p, _)| *p = Point2::new(plus(p.x, by.0), plus(p.y, by.1)));
                    }
                }
            }
        }
        Arc::new(run)
    }
}

/// The outlines of the moved pads by net, with the copper layer each is on.
#[derive(Default)]
struct Pads(BTreeMap<PickId, Vec<(LayerId, Area, poly::Shape)>>);

impl Pads {
    fn of(scene: &Scene, moving: &Moving) -> Pads {
        let mut nets: BTreeMap<PickId, Vec<PickId>> = BTreeMap::new();
        for (net, pads) in &moving.ends {
            for pad in pads {
                nets.entry(*pad).or_default().push(*net);
            }
        }
        let mut out = Pads::default();
        for (id, layer) in scene.layers.iter().filter(|(_, l)| l.role == LayerRole::Copper) {
            for run in layer.items.runs() {
                for net in pick_of(run).and_then(|p| nets.get(&p)).into_iter().flatten() {
                    let shapes = run.iter().filter_map(|item| outline(&item.shape));
                    let shapes = shapes.map(|shape| (*id, area_of_shape(&shape), shape));
                    out.0.entry(*net).or_default().extend(shapes);
                }
            }
        }
        out
    }

    fn holds(&self, net: PickId, on: Option<LayerId>, p: Point2) -> bool {
        self.0
            .get(&net)
            .into_iter()
            .flatten()
            .any(|(layer, area, shape)| {
                on.is_none_or(|on| on == *layer)
                    && (area.0..=area.2).contains(&p.x.0)
                    && (area.1..=area.3).contains(&p.y.0)
                    && shape.contains(p)
            })
    }

    /// The items of `run` that stay, and those of which points move.
    fn split(
        &self,
        run: Arc<Vec<Item>>,
        net: PickId,
        on: Option<LayerId>,
    ) -> (Arc<Vec<Item>>, Option<Piece>) {
        let moved = |item: &Item| match &item.shape {
            Shape::Polyline(line) => line.points.iter().map(|p| self.holds(net, on, *p)).collect(),
            _ => Vec::new(),
        };
        let masks: Vec<Vec<bool>> = run.iter().map(moved).collect();
        let is_moved = |mask: &Vec<bool>| mask.contains(&true);
        if !masks.iter().any(is_moved) {
            return (run, None);
        }
        let (mut stays, mut moves, mut points) = (Vec::new(), Vec::new(), Vec::new());
        for (item, mask) in run.iter().zip(masks) {
            if is_moved(&mask) {
                moves.push(item.clone());
                points.push(mask);
            } else {
                stays.push(item.clone());
            }
        }
        let piece = Piece {
            run: Arc::new(moves),
            motion: Motion::Points(points),
        };
        (Arc::new(stays), Some(piece))
    }
}

/// The area of a pad without its hole: the center of a drilled pad lies on it too.
fn outline(shape: &Shape) -> Option<poly::Shape> {
    match shape {
        Shape::Polygon(polygon) => poly::Shape::polygon(&polygon.outer).ok(),
        _ => copper(shape),
    }
}

fn copper(shape: &Shape) -> Option<poly::Shape> {
    match shape {
        Shape::Polygon(polygon) => {
            let rings: Vec<Vec<Point2>> = std::iter::once(&polygon.outer)
                .chain(&polygon.holes)
                .map(|ring| ring.to_vec())
                .collect();
            poly::Shape::from_contours(&rings).ok()
        }
        Shape::Circle(c) => poly::Shape::circle(c.center, c.radius, TOLERANCE).ok(),
        Shape::Polyline(line) => poly::stroke_track(&line.points, line.width, TOLERANCE).ok(),
        Shape::Arc(_) | Shape::Text(_) => None,
    }
}

fn area(shape: &Shape) -> Option<Area> {
    match shape {
        Shape::Polygon(polygon) => Some(area_of(polygon.outer.iter())),
        Shape::Circle(c) => Some(grown(area_of([&c.center]), c.radius.0)),
        Shape::Polyline(line) => Some(grown(area_of(&line.points), line.width.0 / 2 + 1)),
        Shape::Arc(_) | Shape::Text(_) => None,
    }
}

#[derive(Clone, Debug)]
struct Obstacle {
    layer: LayerId,
    net: Option<PickId>,
    run: Arc<Vec<Item>>,
    index: usize,
    /// Made when a moved pad first comes near.
    shape: Option<poly::Shape>,
}

/// Where moved copper comes too close to the copper of other nets. Only pads, tracks and vias count: a pour gives way
/// once the move is laid out.
#[derive(Clone, Debug)]
pub struct Clearances {
    /// The moved copper, grown by the clearance.
    moved: Vec<(LayerId, Option<PickId>, poly::Shape)>,
    near: Near,
    others: Vec<Obstacle>,
    layer: LayerId,
    compared: usize,
}

impl Clearances {
    /// For the drag of `moving` over `scene`, which is as the board scene was built: colored for a view, a pour looks
    /// like any other copper. `nets` has the net of each pad.
    pub fn new(scene: &Scene, moving: &Moving, nets: &BTreeMap<PickId, PickId>, clearance: Nm) -> Clearances {
        let layers = || scene.layers.iter().filter(|(_, l)| l.role == LayerRole::Copper);
        let mut moved = Vec::new();
        for (id, layer) in layers() {
            for run in layer.items.runs() {
                let Some(pick) = pick_of(run).filter(|p| moving.rigid.contains(p)) else {
                    continue;
                };
                for shape in run.iter().filter_map(|item| copper(&item.shape)) {
                    if let Ok(shape) = shape.grow(clearance, TOLERANCE) {
                        moved.push((*id, nets.get(&pick).copied(), shape));
                    }
                }
            }
        }
        let on: BTreeSet<LayerId> = moved.iter().map(|(id, ..)| *id).collect();
        let (mut near, mut others) = (Near::default(), Vec::new());
        for (id, layer) in layers().filter(|(id, _)| on.contains(id)) {
            for run in layer.items.runs() {
                let pick = pick_of(run);
                if pick.is_some_and(|p| moving.rigid.contains(&p)) {
                    continue;
                }
                let net = pick.and_then(|p| nets.get(&p).copied().or(Some(p)));
                for (index, item) in run.iter().enumerate() {
                    let is_pour = item.style.color.is_some_and(|c| c.a == ZONE_ALPHA);
                    if let (false, Some(area)) = (is_pour, area(&item.shape)) {
                        near.push(area);
                        others.push(Obstacle {
                            layer: *id,
                            net,
                            run: Arc::clone(run),
                            index,
                            shape: None,
                        });
                    }
                }
            }
        }
        Clearances {
            moved,
            near,
            others,
            layer: free_id(scene, LayerId(0)),
            compared: 0,
        }
    }

    /// Shows in `scene` where the copper moved by `by` is too close, on a layer above all others.
    pub fn show(&mut self, scene: &mut Scene, by: (Nm, Nm)) {
        scene.layers.remove(&self.layer);
        let items = self.at(by);
        if items.is_empty() {
            return;
        }
        while scene.layers.contains_key(&self.layer) {
            self.layer = free_id(scene, self.layer);
        }
        let z = scene.layers.values().map(|l| l.z).max().unwrap_or(0);
        let elevation = scene.layers.values().map(|l| l.elevation).max();
        let mut layer = Layer::new(
            CLEARANCE_LAYER,
            LayerRole::Drawing,
            TOO_CLOSE,
            z.saturating_add(1),
        );
        layer.elevation = elevation.unwrap_or(Nm::ZERO);
        layer.items = items.into();
        scene.layers.insert(self.layer, layer);
    }

    /// The areas of other copper that are closer to the moved copper than allowed.
    pub fn at(&mut self, by: (Nm, Nm)) -> Vec<Item> {
        let (there, back) = (
            Vec2::new(by.0, by.1),
            Vec2::new(Nm(by.0.0.saturating_neg()), Nm(by.1.0.saturating_neg())),
        );
        let mut out = Vec::new();
        for (layer, net, shape) in &self.moved {
            let area = area_of_shape(shape);
            let area = (
                area.0.saturating_add(by.0.0),
                area.1.saturating_add(by.1.0),
                area.2.saturating_add(by.0.0),
                area.3.saturating_add(by.1.0),
            );
            for index in self.near.all(area) {
                let Some(other) = self.others.get_mut(index) else {
                    continue;
                };
                if other.layer != *layer || (net.is_some() && *net == other.net) {
                    continue;
                }
                self.compared += 1;
                if other.shape.is_none() {
                    other.shape = other.run.get(other.index).and_then(|item| copper(&item.shape));
                }
                // The moved copper stays where it was grown and the other comes to it: one intersection for each pair.
                let too_close = other
                    .shape
                    .as_ref()
                    .and_then(|other| other.translate(back).ok())
                    .and_then(|other| shape.intersection(&other).translate(there).ok());
                for polygon in too_close.iter().flat_map(|s| s.polygons()) {
                    out.push(Item::new(crate::Polygon {
                        outer: polygon.outer().shared(),
                        holes: polygon.holes().iter().map(poly::Contour::shared).collect(),
                    }));
                }
            }
        }
        out
    }

    /// How many pairs of shapes were compared so far.
    pub fn compared(&self) -> usize {
        self.compared
    }
}
