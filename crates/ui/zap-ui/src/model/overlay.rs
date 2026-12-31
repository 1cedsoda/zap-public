//! Highlights drawn over a view's scene: what the pointer hovers, what is selected, and what the other
//! participants have selected (in their colours). The renderer knows nothing of selections; the
//! highlighted items are copied onto one extra layer on top, recoloured, and 3D bodies are recoloured in
//! place. Only that layer changes when the hover moves, so the renderer re-tessellates just it.

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_protocol::SceneSnapshot;
use zap_protocol::scene::PickKind;
use zap_scene::{
    Cap, Circle, Fill, Item, Layer, LayerId, LayerRole, PickId, Polyline, Scene, Shape, SourceId, Style,
};

use super::within;

/// Draws a frame around the box from `min` to `max`, with some room, above everything else.
pub fn frame(scene: &mut Scene, min: Point2, max: Point2, color: Rgba) {
    let long = (max.x.0.saturating_sub(min.x.0)).max(max.y.0.saturating_sub(min.y.0));
    let room = (long / 12).max(300_000);
    let low = Point2::new(Nm(min.x.0.saturating_sub(room)), Nm(min.y.0.saturating_sub(room)));
    let high = Point2::new(Nm(max.x.0.saturating_add(room)), Nm(max.y.0.saturating_add(room)));
    let top = |of: fn(&Layer) -> i64| scene.layers.values().map(of).max().unwrap_or(0).saturating_add(1);
    let z = i32::try_from(top(|l| i64::from(l.z))).unwrap_or(i32::MAX);
    let id = scene
        .layers
        .keys()
        .map(|id| id.0)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    // Untranslated: the layer panel lists no overlay.
    let mut layer = Layer::new("frame", LayerRole::Drawing, color, z);
    layer.elevation = Nm(top(|l| l.elevation.0));
    layer.items.push(Item::new(Polyline {
        points: vec![low, Point2::new(high.x, low.y), high, Point2::new(low.x, high.y)],
        width: Nm((room / 6).max(60_000)),
        cap: Cap::Round,
        closed: true,
    }));
    scene.layers.insert(LayerId(id), layer);
}
/// The radius of the tip of a probe on a sheet.
const TIP: i64 = 1_600_000;

/// Puts the tip of a probe on the longest line of each net, given by its names, ringed in `ring`. A net that the sheet does not draw has
/// none.
pub fn probe_tips(
    scene: &mut Scene,
    snapshot: &SceneSnapshot,
    nets: impl Iterator<Item = (Vec<String>, Rgba)>,
    ring: Rgba,
) {
    let mut items = Vec::new();
    for (names, color) in nets {
        let picks = picks_of(snapshot, &names);
        let own = scene
            .layers
            .values()
            .filter(|l| l.visible && l.name != LAYER_NAME);
        let own = own
            .flat_map(|l| &l.items)
            .filter(|i| i.pick.is_some_and(|p| picks.contains(&p)));
        let lines = own.filter_map(|item| match &item.shape {
            Shape::Polyline(line) => Some(line.points.windows(2)),
            _ => None,
        });
        let length = |ends: &&[Point2]| {
            let [a, b] = ends else { return 0 };
            a.x.0.abs_diff(b.x.0).max(a.y.0.abs_diff(b.y.0))
        };
        let Some([a, b]) = lines.flatten().max_by_key(length) else {
            continue;
        };
        let middle = |a: Nm, b: Nm| Nm(a.0.midpoint(b.0));
        let center = Point2::new(middle(a.x, b.x), middle(a.y, b.y));
        for (radius, color) in [(TIP * 4 / 3, ring), (TIP, color)] {
            let circle = Circle {
                center,
                radius: Nm(radius),
            };
            items.push(Item::new(circle).with_style(Style {
                color: Some(color),
                fill: Fill::Solid,
                ..Style::default()
            }));
        }
    }
    if items.is_empty() {
        return;
    }
    let id = scene.layers.keys().map(|id| id.0).max().unwrap_or(0);
    let z = scene.layers.values().map(|l| l.z).max().unwrap_or(0);
    // Untranslated: the layer panel lists no overlay.
    let mut layer = Layer::new("probes", LayerRole::Drawing, ring, z.saturating_add(1));
    layer.items = items.into();
    scene.layers.insert(LayerId(id.saturating_add(1)), layer);
}
/// Objects to highlight in one colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    /// Design paths (an instance highlights its pins and pads too) and net names.
    pub names: Vec<String>,
    pub color: Rgba,
    /// Whether copper is recoloured too; not when it already shows the mark in its net's colour.
    pub on_copper: bool,
    /// Picks that keep their own look: what is in focus, which the colour of a selection would cover.
    pub except: BTreeSet<PickId>,
    /// What a statement made, whatever it is called.
    pub sources: BTreeSet<SourceId>,
}

/// The name of the highlight layer.
pub const LAYER_NAME: &str = "highlight";

/// The outline of a marked copper area.
const AREA_EDGE: Nm = Nm(150_000);

/// The pick ids of `snapshot` that `names` cover.
pub fn picks_of(snapshot: &SceneSnapshot, names: &[String]) -> BTreeSet<PickId> {
    snapshot
        .picks
        .iter()
        .filter(|(_, pick)| {
            names.iter().any(|name| match pick.kind {
                PickKind::Instance | PickKind::Pin | PickKind::Pad | PickKind::Port => {
                    within(&pick.name, name)
                }
                PickKind::Net => pick.name == *name,
                PickKind::Bus | PickKind::Board | PickKind::Affinity => false,
            })
        })
        .map(|(id, _)| *id)
        .collect()
}

/// Adds the highlight layer for `marks` (later marks on top) to `scene` and recolours marked bodies.
/// Does nothing when no mark covers anything.
pub fn apply(scene: &mut Scene, snapshot: &SceneSnapshot, marks: &[Mark]) {
    let sets: Vec<(BTreeSet<PickId>, &Mark)> = marks
        .iter()
        .map(|m| (&picks_of(snapshot, &m.names) - &m.except, m))
        .filter(|(set, mark)| !set.is_empty() || !mark.sources.is_empty())
        .collect();
    if sets.is_empty() {
        return;
    }
    let mark_of = |pick: Option<PickId>, source: Option<SourceId>, copper: bool| {
        sets.iter()
            .rev()
            .find(|(set, mark)| {
                (mark.on_copper || !copper)
                    && (pick.is_some_and(|p| set.contains(&p))
                        || source.is_some_and(|s| mark.sources.contains(&s)))
            })
            .map(|(_, mark)| *mark)
    };
    let mut items = Vec::new();
    for (_, layer) in scene.draw_order() {
        // The focus layer holds copies of items the other layers have.
        if !layer.visible || layer.name == zap_client::look::FOCUS_LAYER {
            continue;
        }
        let copper = matches!(layer.role, LayerRole::Copper | LayerRole::Mask);
        let is_frame = layer.name == zap_scene::schematic::FRAMES;
        for item in &layer.items {
            // The area of an open block would cover the sheet inside: its edge says that it is marked.
            if is_frame && matches!(item.shape, Shape::Polygon(_)) {
                continue;
            }
            if let Some(mark) = mark_of(item.pick, item.source, copper) {
                let mut copy = item.clone();
                let area =
                    matches!(item.shape, Shape::Polygon(_)) && item.style.color.is_some_and(|c| c.a < 255);
                copy.style = Style {
                    color: Some(mark.color),
                    // Filled, the pour of a statement would hide the board it lies on.
                    fill: if area && !mark.sources.is_empty() {
                        Fill::Outline { width: AREA_EDGE }
                    } else {
                        item.style.fill
                    },
                    ..Style::default()
                };
                items.push(copy);
            }
        }
    }
    for body in &mut scene.bodies {
        let copper = body
            .pick
            .and_then(|p| snapshot.pick(p))
            .is_some_and(|p| matches!(p.kind, PickKind::Net | PickKind::Pad));
        if let Some(mark) = mark_of(body.pick, body.source, copper) {
            body.color = Rgba { a: 255, ..mark.color };
        }
    }
    if items.is_empty() {
        return;
    }
    let id = LayerId(
        scene
            .layers
            .keys()
            .map(|id| id.0)
            .max()
            .unwrap_or(0)
            .saturating_add(1),
    );
    let z = scene
        .layers
        .values()
        .map(|l| l.z)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let elevation = scene
        .layers
        .values()
        .map(|l| l.elevation)
        .max()
        .unwrap_or(Nm::ZERO);
    // What a tool draws is no layer of the snapshot, and stays above the marks.
    let is_draft = |id: &LayerId, layer: &Layer| {
        layer.name != zap_client::look::FOCUS_LAYER && snapshot.layers.iter().all(|l| l.id != *id)
    };
    let drafts = scene.layers.iter().filter(|(id, layer)| is_draft(id, layer));
    let lowest = drafts.map(|(_, layer)| layer.z).min().unwrap_or(z);
    for (id, layer) in &mut scene.layers {
        if is_draft(id, layer) {
            layer.z = z.saturating_add(1).saturating_add(layer.z.saturating_sub(lowest));
        }
    }
    let mut layer = Layer::new(
        LAYER_NAME,
        LayerRole::Drawing,
        Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        },
        z,
    );
    layer.elevation = Nm(elevation.0.saturating_add(20_000));
    layer.items = items.into();
    scene.layers.insert(id, layer);
}

/// The box around what `names` cover in `scene`.
pub fn extent(scene: &Scene, snapshot: &SceneSnapshot, names: &[String]) -> Option<(Point2, Point2)> {
    extent_of(scene.layers.values(), &picks_of(snapshot, names))
}

/// The box around what is picked as one of `picks` on the visible ones of `layers`.
pub fn extent_of<'a>(
    layers: impl IntoIterator<Item = &'a Layer>,
    picks: &BTreeSet<PickId>,
) -> Option<(Point2, Point2)> {
    if picks.is_empty() {
        return None;
    }
    let mut out = None;
    for layer in layers {
        if !layer.visible || matches!(layer.name.as_str(), LAYER_NAME | zap_client::look::FOCUS_LAYER) {
            continue;
        }
        let mut marked = Scene::new(Rgba::WHITE);
        let mut copy = Layer::new(&layer.name, layer.role.clone(), layer.color, layer.z);
        let runs = layer.items.runs().iter();
        runs.filter(|run| {
            run.first()
                .and_then(|item| item.pick)
                .is_some_and(|p| picks.contains(&p))
        })
        .for_each(|run| copy.items.push_run(Arc::clone(run)));
        marked.layers.insert(LayerId(0), copy);
        out = around(out, marked.bounds_2d());
    }
    out
}

/// The box around both boxes.
pub fn around(a: Option<(Point2, Point2)>, b: Option<(Point2, Point2)>) -> Option<(Point2, Point2)> {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b);
    };
    Some((
        Point2::new(a.0.x.min(b.0.x), a.0.y.min(b.0.y)),
        Point2::new(a.1.x.max(b.1.x), a.1.y.max(b.1.y)),
    ))
}

/// `color` with alpha `a`.
pub fn with_alpha(color: Rgba, a: u8) -> Rgba {
    Rgba { a, ..color }
}
