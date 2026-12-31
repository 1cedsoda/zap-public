//! How a canvas shows its scene: the board's copper by layer or by net, the copper layer that is worked on
//! in front, and the focus lit while the rest is dimmed.
//!
//! The renderer keeps the geometry of unchanged layers. So a focus changes only how far each layer is
//! faded ([`zap_scene::Layer::dim`]) and one layer on top with copies of what is lit; a hover costs those
//! copies, whatever the size of the board.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::color::Rgba;
use zap_base::num::Nm;
use zap_protocol::ViewKey;
use zap_protocol::scene::{PickKind, SceneSnapshot};
use zap_scene::{Fill, Item, Layer, LayerId, LayerRole, NetColors, PickId, Scene, Shape, Style, faded};

use crate::focus::{FocusTarget, Lit, NetIndex, lit};
use crate::layout::{CONSTRAINTS_LAYER, CopperSide};

/// What the board's copper is colored by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoardMode {
    /// By layer.
    Layers,
    /// By net, in the color the net has in the schematic; layers behind the front one are hollow.
    Nets,
    /// By layer, and the nets in focus or selected by net.
    #[default]
    Mixed,
}

/// What a canvas shows besides the scene itself.
#[derive(Clone, Copy, Debug)]
pub struct Look<'a> {
    pub mode: BoardMode,
    /// The copper layer worked on, drawn in front of the others.
    pub side: CopperSide,
    /// Single-layer mode: the copper of `side` is bright, the other layers are dimmed.
    pub single: bool,
    pub focus: Option<&'a FocusTarget>,
    /// Selected design paths and net names.
    pub selection: &'a BTreeSet<String>,
    /// The scene is drawn in 3D: what is lit there are its bodies, not copies of the flat copper.
    pub solid: bool,
}

/// The name of the layer with what is in focus.
pub const FOCUS_LAYER: &str = "focus";

/// How far what is not in focus fades into the background.
const DIM: u8 = 200;
/// How far the inside of copper behind the front layer fades when copper is colored by net.
const BEHIND: u8 = 150;
/// The alpha of copper areas behind the front layer when copper is colored by net. Planes of several
/// layers lie over each other and blend in linear light, so little is needed.
const BEHIND_AREA_ALPHA: u8 = 10;
/// The most alpha of copper areas on the front layer when copper is colored by net.
const FRONT_AREA_ALPHA: u8 = 35;
/// The alpha of the topmost layer's areas in focus; those below show their edge only. A ground plane in
/// focus must not hide the board.
const LIT_AREA_ALPHA: u8 = 25;
/// The outline of copper behind the front layer; at most a quarter of a track's width.
const OUTLINE: i64 = 50_000;
/// Copper of no net when copper is colored by net.
const NO_NET: Rgba = Rgba::opaque(125, 130, 138);

/// The layer of `snapshot` with the copper on `side`.
pub fn copper_layer(snapshot: &SceneSnapshot, side: CopperSide) -> Option<LayerId> {
    let copper = snapshot
        .layers
        .iter()
        .filter(|l| l.info.role == LayerRole::Copper)
        .map(|l| (l.info.z, l.id));
    let found = match side {
        CopperSide::Top => copper.max(),
        CopperSide::Bottom => copper.min(),
        CopperSide::Inner(n) => {
            let mut copper: Vec<_> = copper.collect();
            copper.sort_unstable_by(|a, b| b.cmp(a));
            copper.get(usize::from(n)).copied()
        }
    };
    found.map(|(_, id)| id)
}

/// Shows `scene`, made from `snapshot`, as `look` says. Layers the snapshot does not have (drafts of the
/// tools) stay as they are. Returns what the focus lights.
pub fn apply(scene: &mut Scene, snapshot: &SceneSnapshot, look: &Look<'_>) -> Lit {
    let index = NetIndex::new(&snapshot.nets);
    let lit = look.focus.map(|target| lit(snapshot, &index, target));
    let board = snapshot.view == ViewKey::Board;
    let mut colors: BTreeMap<PickId, Rgba> = BTreeMap::new();
    if board {
        let selected: BTreeSet<usize> = look.selection.iter().filter_map(|name| index.at(name)).collect();
        for (id, pick) in &snapshot.picks {
            let net = index.of_pick(pick);
            let by_net = match (look.mode, net) {
                (BoardMode::Layers, _) => false,
                (BoardMode::Nets, _) => matches!(pick.kind, PickKind::Net | PickKind::Pad),
                (BoardMode::Mixed, Some(i)) => {
                    selected.contains(&i) || lit.as_ref().is_some_and(|l| l.nets.contains(&i))
                }
                (BoardMode::Mixed, None) => false,
            };
            if by_net {
                let color = net
                    .and_then(|i| snapshot.nets.nets.get(i))
                    .map_or(NO_NET, |n| NetColors::on_board(n.color));
                colors.insert(*id, color);
            }
        }
        color_copper(scene, snapshot, look, &colors);
        if look.single && !look.solid {
            single_layer(scene, snapshot, look.side);
        }
    }
    // A view that shows nothing of the focus (another sheet) stays as it is.
    let Some(lit) = lit.filter(|l| !l.picks.is_empty()) else {
        return Lit::default();
    };
    light(scene, snapshot, look, &lit, !colors.is_empty());
    lit
}

/// Colors the copper of `colors` by net and brings the front layer forward.
fn color_copper(
    scene: &mut Scene,
    snapshot: &SceneSnapshot,
    look: &Look<'_>,
    colors: &BTreeMap<PickId, Rgba>,
) {
    let front = copper_layer(snapshot, look.side);
    let top = snapshot
        .layers
        .iter()
        .filter(|l| l.info.role == LayerRole::Copper)
        .map(|l| l.info.z)
        .max()
        .unwrap_or(0);
    let background = scene.background;
    let nets = look.mode == BoardMode::Nets;
    for (id, layer) in &mut scene.layers {
        if layer.role == LayerRole::Mask && nets {
            // The mask over the pads would tint their colors.
            layer.visible = false;
        }
        if layer.role != LayerRole::Copper {
            continue;
        }
        let in_front = Some(*id) == front;
        if in_front {
            // Layers lie ten apart, so nothing but the other copper is passed.
            layer.z = top.saturating_add(1);
        }
        if colors.is_empty() {
            continue;
        }
        let mut items = Vec::with_capacity(layer.items.len());
        for mut item in std::mem::take(&mut layer.items) {
            match item.pick.and_then(|p| colors.get(&p)) {
                None => items.push(item),
                Some(color) if in_front || !nets => {
                    let alpha = match item.style.color {
                        Some(c) if nets && is_area(&item) => c.a.min(FRONT_AREA_ALPHA),
                        Some(c) => c.a,
                        None => color.a,
                    };
                    item.style.color = Some(color.with_alpha(alpha));
                    items.push(item);
                }
                Some(color) => hollow(item, *color, background, &mut items),
            }
        }
        layer.items = items.into();
    }
    for body in &mut scene.bodies {
        let copper = body
            .pick
            .and_then(|p| snapshot.pick(p))
            .is_some_and(|p| matches!(p.kind, PickKind::Net | PickKind::Pad));
        if let (true, Some(color)) = (copper, body.pick.and_then(|p| colors.get(&p))) {
            body.color = *color;
        }
    }
}

/// Whether a layer is of no copper layer in particular and so stays bright beside the one shown alone: where the board ends
/// and is drilled or cut, the connections still to be made, and what the rules found.
fn is_of_all(role: &LayerRole) -> bool {
    match role {
        LayerRole::Outline
        | LayerRole::DrillPlated
        | LayerRole::DrillUnplated
        | LayerRole::Route
        | LayerRole::VScore => true,
        LayerRole::Custom(name) => name == "Ratsnest" || name == "Drc",
        _ => false,
    }
}

/// Dims the layers of the snapshot but the copper on `side`, which lies above them, below what is of all layers.
fn single_layer(scene: &mut Scene, snapshot: &SceneSnapshot, side: CopperSide) {
    let Some(alone) = copper_layer(snapshot, side) else {
        return;
    };
    let known: BTreeSet<LayerId> = snapshot.layers.iter().map(|l| l.id).collect();
    let of_snapshot = scene.layers.iter().filter(|(id, _)| known.contains(id));
    let top = of_snapshot.map(|(_, l)| l.z).max().unwrap_or(0);
    let lowest = scene.layers.values().map(|l| l.z).min().unwrap_or(0);
    // Everything that stays bright moves up by the height of the stack, so its order stays.
    let lift = top.saturating_sub(lowest).saturating_add(2);
    for (id, layer) in &mut scene.layers {
        if *id == alone {
            layer.z = top.saturating_add(1);
        } else if !known.contains(id) || is_of_all(&layer.role) {
            layer.z = layer.z.saturating_add(lift);
        } else {
            layer.dim = DIM;
        }
    }
}

/// Whether `item` is a copper area (a zone's fill), which the board scene draws translucent.
fn is_area(item: &Item) -> bool {
    matches!(item.shape, Shape::Polygon(_)) && item.style.color.is_some_and(|c| c.a < 255)
}

/// Copper behind the front layer: its outline in `color` around a faded inside.
fn hollow(item: Item, color: Rgba, background: Rgba, out: &mut Vec<Item>) {
    let inside = faded(color, background, BEHIND);
    let painted = |mut item: Item, color: Rgba| {
        item.style = Style {
            color: Some(color),
            ..Style::default()
        };
        item
    };
    match &item.shape {
        Shape::Polyline(line) => {
            let edge = OUTLINE.min(line.width.0 / 4);
            let mut inner = line.clone();
            inner.width = Nm(line.width.0.saturating_sub(2 * edge));
            let inner = Item {
                shape: inner.into(),
                ..item.clone()
            };
            out.push(painted(item, color));
            out.push(painted(inner, inside));
        }
        Shape::Polygon(_) | Shape::Circle(_) => {
            // An area lets what lies below through; a pad does not.
            let area = is_area(&item);
            let mut edge = painted(item.clone(), color);
            edge.style.fill = Fill::Outline { width: Nm(OUTLINE) };
            let fill = if area {
                color.with_alpha(BEHIND_AREA_ALPHA)
            } else {
                inside
            };
            out.push(painted(item, fill));
            out.push(edge);
        }
        Shape::Arc(_) | Shape::Text(_) => out.push(painted(item, color)),
    }
}

/// Dims everything of the snapshot but what is lit, which goes on a layer of its own on top.
fn light(scene: &mut Scene, snapshot: &SceneSnapshot, look: &Look<'_>, lit: &Lit, by_net: bool) {
    let is_lit = |pick: Option<PickId>| pick.is_some_and(|p| lit.picks.contains(&p));
    let known: BTreeSet<LayerId> = snapshot.layers.iter().map(|l| l.id).collect();
    // The marks of layout statements belong to the picture, not to a tool in use.
    let fading: BTreeSet<LayerId> = scene
        .layers
        .iter()
        .filter(|(id, l)| known.contains(id) || l.name == CONSTRAINTS_LAYER)
        .map(|(id, _)| *id)
        .collect();
    // The layer whose areas are filled, the topmost with any, and the fills.
    let mut filled: (Option<LayerId>, Vec<Item>) = (None, Vec::new());
    let mut edges = Vec::new();
    let mut items = Vec::new();
    for (id, layer) in scene.draw_order() {
        // What is in focus on a layer that the single-layer mode dimmed is not shown either.
        if !layer.visible || !known.contains(&id) || layer.dim > 0 {
            continue;
        }
        let cover = matches!(layer.role, LayerRole::Mask | LayerRole::Paste);
        // A copy of the mask would tint a pad shown in its net's color, and in 3D the bodies are the copper.
        if (cover && (by_net || look.solid)) || (look.solid && layer.role == LayerRole::Copper) {
            continue;
        }
        for item in &layer.items {
            if !is_lit(item.pick) || item.style.cutout.is_some() {
                continue;
            }
            let color = item.style.color.unwrap_or(layer.color);
            let mut copy = item.clone();
            if layer.role == LayerRole::Copper && is_area(item) {
                if filled.0 != Some(id) {
                    filled = (Some(id), Vec::new());
                }
                copy.style.color = Some(color.with_alpha(LIT_AREA_ALPHA));
                filled.1.push(copy.clone());
                copy.style.fill = Fill::Outline { width: Nm(OUTLINE) };
                copy.style.color = Some(color.with_alpha(255));
                edges.push(copy);
            } else {
                copy.style.color = Some(color);
                items.push(copy);
            }
        }
    }
    let mut drawn = filled.1;
    drawn.append(&mut edges);
    drawn.append(&mut items);
    let background = scene.background;
    for body in &mut scene.bodies {
        if !is_lit(body.pick) {
            body.color = faded(body.color, background, DIM);
        }
    }
    let free = |ids: &mut dyn Iterator<Item = u32>| ids.max().unwrap_or(0).saturating_add(1);
    let id = LayerId(free(&mut scene.layers.keys().map(|id| id.0)));
    // Above the scene, below the drafts of the tools.
    let z = scene
        .layers
        .iter()
        .filter(|(id, _)| fading.contains(id))
        .map(|(_, l)| l.z)
        .max()
        .unwrap_or(0);
    let elevation = scene
        .layers
        .values()
        .map(|l| l.elevation)
        .max()
        .unwrap_or(Nm::ZERO);
    for (id, layer) in &mut scene.layers {
        if fading.contains(id) {
            layer.dim = DIM;
        } else {
            layer.z = layer.z.max(z.saturating_add(2));
        }
    }
    let mut layer = Layer::new(FOCUS_LAYER, LayerRole::Drawing, Rgba::WHITE, z.saturating_add(1));
    layer.elevation = Nm(elevation.0.saturating_add(20_000));
    layer.items = drawn.into();
    scene.layers.insert(id, layer);
}

#[cfg(test)]
mod tests;
