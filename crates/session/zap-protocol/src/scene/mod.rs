//! Scenes on the wire: a [`zap_scene::Scene`] split into groups of items with stable keys, so a change
//! travels as the groups that changed ([`diff`]) and a replica rebuilds the scene ([`SceneSnapshot::apply`],
//! [`SceneSnapshot::to_scene`]).
//!
//! A group is a maximal run of consecutive items of a layer with the same pick id. Its key is the pick id
//! (a hash of the object's path, stable across rebuilds), or for items that cannot be picked a hash of the
//! items themselves, plus the number of earlier groups of the layer with the same id. So moving one part
//! changes the groups of that part only, and the draw order of a layer is the order of its keys.

mod drag;
mod list;
mod source;
#[cfg(test)]
mod tests;

pub use drag::{DragPreview, within};
pub use list::Splice;
pub use source::{Change, ChangeKind, Provenance, Tool, place, src};

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::BuildHasherDefault;
use std::sync::Arc;

use crate::compare::{Look, Sides};
use serde::{Deserialize, Serialize};
use zap_base::color::Rgba;
use zap_base::num::hash::Fnv1a64;
use zap_base::num::{Angle, Nm, Point2};
pub use zap_scene::schematic::Cut;
use zap_scene::{Body, Grid, Item, Items, Layer, LayerId, LayerRole, Mesh, MeshId, PickId, Scene, SourceId};

/// A view of the design a client can subscribe to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "view", rename_all = "snake_case")]
pub enum ViewKey {
    /// The schematic sheet of the instance at `sheet` (`""` is the root component's sheet).
    Schematic { sheet: String },
    /// The board, 2D layers and 3D bodies.
    Board,
    /// What a fabrication file of the project draws (Gerber, Excellon), by its path; the client has opened
    /// the file ([`crate::Request::Open`]).
    File { path: String },
    /// Two states of the project in one picture ([`crate::compare`]): the sheet of the instance at `sheet`, else the
    /// board. Nothing is changed there. It is drawn once the comparison is made; until then it is empty.
    Diff {
        sides: Sides,
        sheet: Option<String>,
        look: Look,
    },
}

impl ViewKey {
    /// The root sheet.
    pub fn root_sheet() -> ViewKey {
        ViewKey::Schematic { sheet: String::new() }
    }

    /// What every workspace shows first, in this order: the root sheet and the board.
    pub fn first() -> Vec<ViewKey> {
        vec![ViewKey::root_sheet(), ViewKey::Board]
    }
    /// The view the queries about drawn things name: a sheet, or without one the board.
    pub fn of_sheet(sheet: Option<&str>) -> ViewKey {
        sheet.map_or(ViewKey::Board, |sheet| ViewKey::Schematic {
            sheet: sheet.to_owned(),
        })
    }

    /// Whether it draws the layers of the board.
    pub fn is_of_board(&self) -> bool {
        matches!(self, ViewKey::Board | ViewKey::Diff { sheet: None, .. })
    }

    /// The view whose camera this one is seen with: the pictures of a comparison lie on each other.
    pub fn camera(&self) -> Cow<'_, ViewKey> {
        match self {
            ViewKey::Diff { sides, sheet, look } if *look != Look::default() => Cow::Owned(ViewKey::Diff {
                sides: sides.clone(),
                sheet: sheet.clone(),
                look: Look::default(),
            }),
            other => Cow::Borrowed(other),
        }
    }
    /// [`ViewKey::of_sheet`]'s argument for this view; `None` for a file, which no statement drew.
    pub fn sheet(&self) -> Option<Option<String>> {
        match self {
            ViewKey::Schematic { sheet } => Some(Some(sheet.clone())),
            ViewKey::Board => Some(None),
            ViewKey::File { .. } | ViewKey::Diff { .. } => None,
        }
    }
}

/// The key of a group within its layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GroupKey {
    /// The pick id, or a content hash for items that cannot be picked.
    pub id: u64,
    /// How many earlier groups of the layer have the same `id`.
    pub n: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub key: GroupKey,
    pub items: Arc<Vec<Item>>,
}

/// A layer without its items.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerInfo {
    pub name: String,
    pub role: LayerRole,
    pub color: Rgba,
    pub visible: bool,
    pub z: i32,
    pub elevation: Nm,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerSnapshot {
    pub id: LayerId,
    pub info: LayerInfo,
    pub groups: Vec<Group>,
}

/// What a scene has besides its layers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneHeader {
    pub background: Rgba,
    pub fonts: Vec<String>,
    pub font_weight: Option<u16>,
    pub grid: Option<Grid>,
    /// On a block's sheet: the component it shows, whose body the sheet's edits go into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<SheetBlock>,
    /// Where a sheet is pulled apart to make room for its open blocks, in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Cut>,
    /// The sheets drawn inside this one, each before those inside it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open: Vec<OpenSheet>,
    /// The symbols with a stated position that the view draws elsewhere, to make room for open blocks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<String>,
    /// On a board with a fab target: the least distance between copper of two nets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<Nm>,
}

/// The component a block's sheet shows (`LedBar`) and the project file that declares it (`src/main.zap`):
/// an instance inserted, a wire drawn or a net named there is written into that component's body (its
/// `use`s into that file) and its schematic, for every instance of the block alike.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SheetBlock {
    pub component: String,
    pub file: String,
}

/// The sheet of a block that is drawn open on another sheet (`expand`). An edit inside it goes where it goes on the
/// block's own sheet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenSheet {
    /// The instance path of the block.
    pub sheet: String,
    /// Where the origin of its own sheet lies.
    pub at: Point2,
    /// The block around it.
    pub min: Point2,
    pub max: Point2,
    /// Where it is pulled apart for open blocks of its own, in its own coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<Cut>,
    /// See [`SceneHeader::block`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<SheetBlock>,
}

impl OpenSheet {
    /// Whether `path` names something on this sheet or further inside.
    pub fn holds(&self, path: &str) -> bool {
        path != self.sheet && within(path, &self.sheet)
    }

    /// The point of its own sheet that the view draws at `at`.
    pub fn home(&self, at: Point2) -> Point2 {
        let own = Point2::new(
            Nm(at.x.0.saturating_sub(self.at.x.0)),
            Nm(at.y.0.saturating_sub(self.at.y.0)),
        );
        self.cuts.iter().rev().fold(own, |at, cut| cut.undo(at))
    }
}

/// What a pick id stands for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Pick {
    pub kind: PickKind,
    /// The design path (`psu.r_hi`, `u1.vdd`) or net name; empty for the board.
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PickKind {
    Instance,
    Pin,
    Pad,
    Port,
    Net,
    /// A bus of a sheet, by the interface port it is called by (`mcu.i2c`).
    Bus,
    Board,
    /// An affinity line; its name is the hover text (`c3: decoupling of u1.vdd, 1.2 mm (good)`).
    Affinity,
}

/// A placed object of a view (a part on the board), where it is now: what a client needs to write a move.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedObject {
    /// The instance's design path.
    pub path: String,
    /// On the board, also for a part inside a placed block; on a sheet in the drawing.
    pub at: Point2,
    /// How far the view draws a symbol from where its own sheet has it, to make room for blocks drawn open: a move
    /// writes `at` less this.
    #[serde(default = "origin", skip_serializing_if = "is_origin")]
    pub aside: Point2,
    /// A block drawn open, with its sheet inside.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    pub rotation: Angle,

    /// A symbol that stands so by itself: a move states no turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    pub bottom: bool,
    pub locked: bool,
    /// A schematic symbol mirrored left to right before it is turned (`mirror`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror: bool,
    /// The part's reference designator (`R3`), when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designator: Option<String>,
    /// The one the assembly files of the context have, where it is another one (`A1-R3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly_designator: Option<String>,
    /// The one printed on the board, where the view shows another one ([`crate::ContextList::designators`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_designator: Option<String>,
    /// The operation path a move writes its placement under, when it is not the root component's
    /// (`Main.<path>`): a symbol on a block's sheet is placed in the block's schematic (`LedBar.led[2]`),
    /// which holds for every instance of the block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place_as: Option<String>,
}

const fn origin() -> Point2 {
    Point2::ORIGIN
}

fn is_origin(at: &Point2) -> bool {
    *at == Point2::ORIGIN
}

impl PlacedObject {
    /// Where its own sheet has what the view draws at `at`.
    pub fn home(&self, at: Point2) -> Point2 {
        Point2::new(
            Nm(at.x.0.saturating_sub(self.aside.x.0)),
            Nm(at.y.0.saturating_sub(self.aside.y.0)),
        )
    }
}
/// A net of the design, as every view knows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneNet {
    pub name: String,
    /// Written for a light sheet; `zap_scene::NetColors::on_board` and the sheet's theme show it on their
    /// background.
    pub color: Rgba,
    /// The paths of the pins it joins.
    pub pins: Vec<String>,
    /// The paths of the declared nets, ports and interface members it joins: what a sheet may call it
    /// (`bar.rail.gnd` for `gnd` on the sheet of `bar`).
    pub names: Vec<String>,
}

/// The nets of the whole design, whatever the view shows, so a focus set in one view finds its nets in
/// another.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetTable {
    /// By name.
    pub nets: Vec<SceneNet>,
    /// The instances that hold a sheet of their own rather than being a part, by path.
    pub blocks: Vec<String>,
}

/// A whole scene of one view.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneSnapshot {
    pub view: ViewKey,
    pub header: SceneHeader,
    /// By id.
    pub layers: Vec<LayerSnapshot>,
    /// By id. These and the bodies are empty in what a client gets: they come as [`Solids`] to who asks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<(MeshId, Arc<Mesh>)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bodies: Vec<Body>,
    /// By id.
    pub picks: Vec<(PickId, Pick)>,
    /// By path.
    pub objects: Vec<PlacedObject>,
    /// Shared: the same in every view, and after most edits the same as before.
    #[serde(default)]
    pub nets: Arc<NetTable>,
}

/// What only a 3D view of the scene shows. On a board of 5,000 parts it is more than all else, and most who open one never
/// look at it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Solids {
    pub view: ViewKey,
    /// By id.
    pub meshes: Vec<(MeshId, Arc<Mesh>)>,
    pub bodies: Vec<Body>,
}
// Meshes compare by the bits of their positions (`Mesh: Eq`): the equality a replica and a cache need.
fn same_meshes(a: &[(MeshId, Arc<Mesh>)], b: &[(MeshId, Arc<Mesh>)]) -> bool {
    a == b
}

impl PartialEq for SceneSnapshot {
    fn eq(&self, other: &SceneSnapshot) -> bool {
        self.view == other.view
            && self.header == other.header
            && self.layers == other.layers
            && same_meshes(&self.meshes, &other.meshes)
            && self.bodies == other.bodies
            && self.picks == other.picks
            && self.objects == other.objects
            && self.nets == other.nets
    }
}

impl Eq for SceneSnapshot {}

/// The change of one view's scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneDelta {
    pub view: ViewKey,
    pub header: Option<SceneHeader>,
    /// Changed or new layers.
    pub layers: Vec<LayerDelta>,
    pub removed_layers: Vec<LayerId>,
    /// New meshes, by id: one part of a board has a few of the thousands.
    pub meshes: Vec<(MeshId, Arc<Mesh>)>,
    /// By id.
    pub removed_meshes: Vec<MeshId>,
    pub bodies: Vec<Splice<Body>>,
    pub picks: Vec<Splice<(PickId, Pick)>>,
    pub objects: Vec<Splice<PlacedObject>>,
    #[serde(default)]
    pub nets: Option<Arc<NetTable>>,
}
impl SceneDelta {
    /// The change without its solids; `None` when nothing else changed.
    pub fn flat(&self) -> Option<SceneDelta> {
        let flat = SceneDelta {
            view: self.view.clone(),
            header: self.header.clone(),
            layers: self.layers.clone(),
            removed_layers: self.removed_layers.clone(),
            meshes: Vec::new(),
            removed_meshes: Vec::new(),
            bodies: Vec::new(),
            picks: self.picks.clone(),
            objects: self.objects.clone(),
            nets: self.nets.clone(),
        };
        (!flat.is_empty()).then_some(flat)
    }

    fn is_empty(&self) -> bool {
        self.header.is_none()
            && self.layers.is_empty()
            && self.removed_layers.is_empty()
            && self.meshes.is_empty()
            && self.removed_meshes.is_empty()
            && self.bodies.is_empty()
            && self.picks.is_empty()
            && self.objects.is_empty()
            && self.nets.is_none()
    }
}
/// The change of one layer: new or changed groups, removed groups, and the new order when it changed (a new
/// layer always has `info` and `order`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerDelta {
    pub id: LayerId,
    pub info: Option<LayerInfo>,
    pub order: Option<Vec<GroupKey>>,
    pub upsert: Vec<Group>,
    pub removed: Vec<GroupKey>,
}

impl SceneSnapshot {
    /// `scene` split into groups; `picks` and `objects` are sorted.
    pub fn new(
        view: ViewKey,
        scene: &Scene,
        mut picks: Vec<(PickId, Pick)>,
        mut objects: Vec<PlacedObject>,
    ) -> SceneSnapshot {
        picks.sort();
        picks.dedup_by(|a, b| a.0 == b.0);
        objects.sort_by(|a, b| a.path.cmp(&b.path));
        SceneSnapshot {
            view,
            header: SceneHeader {
                background: scene.background,
                fonts: scene.fonts.clone(),
                font_weight: scene.font_weight,
                grid: scene.grid,
                block: None,
                cuts: Vec::new(),
                open: Vec::new(),
                moved: Vec::new(),
                clearance: None,
            },
            layers: scene
                .layers
                .iter()
                .map(|(id, layer)| LayerSnapshot {
                    id: *id,
                    info: info(layer),
                    groups: groups(&layer.items),
                })
                .collect(),
            meshes: scene
                .meshes
                .iter()
                .map(|(id, mesh)| (*id, mesh.clone()))
                .collect(),
            bodies: scene.bodies.clone(),
            picks,
            objects,
            nets: Arc::default(),
        }
    }

    /// The scene without its solids.
    pub fn flat(&self) -> SceneSnapshot {
        SceneSnapshot {
            view: self.view.clone(),
            header: self.header.clone(),
            layers: self.layers.clone(),
            meshes: Vec::new(),
            bodies: Vec::new(),
            picks: self.picks.clone(),
            objects: self.objects.clone(),
            nets: Arc::clone(&self.nets),
        }
    }

    pub fn solids(&self) -> Solids {
        Solids {
            view: self.view.clone(),
            meshes: self.meshes.clone(),
            bodies: self.bodies.clone(),
        }
    }
    /// Puts the solids of the same view in.
    pub fn put_solids(&mut self, solids: Solids) {
        (self.meshes, self.bodies) = (solids.meshes, solids.bodies);
    }
    /// The source ids its items and bodies carry.
    pub fn used_sources(&self) -> BTreeSet<SourceId> {
        let items = self
            .layers
            .iter()
            .flat_map(|l| &l.groups)
            .flat_map(|g| g.items.iter());
        items
            .filter_map(|item| item.source)
            .chain(self.bodies.iter().filter_map(|body| body.source))
            .collect()
    }

    /// The snapshot with the design's nets.
    pub fn with_nets(mut self, nets: impl Into<Arc<NetTable>>) -> SceneSnapshot {
        self.nets = nets.into();
        self
    }

    /// The snapshot as the sheet of the block `block` (see [`SheetBlock`]).
    pub fn with_block(mut self, block: Option<SheetBlock>) -> SceneSnapshot {
        self.header.block = block;
        self
    }

    /// The snapshot of a sheet with open blocks: how it is pulled apart, the sheets inside, and what makes room.
    pub fn with_open(mut self, cuts: Vec<Cut>, open: Vec<OpenSheet>, moved: Vec<String>) -> SceneSnapshot {
        (self.header.cuts, self.header.open, self.header.moved) = (cuts, open, moved);
        self
    }
    /// The snapshot with the least distance between copper of two nets.
    pub fn with_clearance(mut self, clearance: Option<Nm>) -> SceneSnapshot {
        self.header.clearance = clearance;
        self
    }

    /// The scene again: equal to the scene the snapshot was made from.
    pub fn to_scene(&self) -> Scene {
        Scene {
            background: self.header.background,
            layers: self
                .layers
                .iter()
                .map(|l| {
                    let mut layer =
                        Layer::new(l.info.name.clone(), l.info.role.clone(), l.info.color, l.info.z);
                    layer.visible = l.info.visible;
                    layer.elevation = l.info.elevation;
                    for group in &l.groups {
                        layer.items.push_run(Arc::clone(&group.items));
                    }
                    (l.id, layer)
                })
                .collect(),
            meshes: self.meshes.iter().map(|(id, m)| (*id, m.clone())).collect(),
            bodies: self.bodies.clone(),
            fonts: self.header.fonts.clone(),
            font_weight: self.header.font_weight,
            grid: self.header.grid,
        }
    }

    /// The innermost open sheet at `at`; `None` where the view shows its own.
    pub fn sheet_at(&self, at: Point2) -> Option<&OpenSheet> {
        let holds = |s: &&OpenSheet| {
            let across = s.min.x <= at.x && at.x <= s.max.x;
            across && s.min.y <= at.y && at.y <= s.max.y
        };
        self.header.open.iter().rev().find(holds)
    }

    /// The open sheet that has the instance `path` on it; `None` for one on the view's own.
    pub fn sheet_of(&self, path: &str) -> Option<&OpenSheet> {
        let open = self.header.open.iter().filter(|s| s.holds(path));
        open.max_by_key(|s| s.sheet.len())
    }

    /// The point that `sheet` ([`SceneSnapshot::sheet_at`]) itself has where the view draws `at`.
    pub fn home(&self, sheet: Option<&OpenSheet>, at: Point2) -> Point2 {
        let own = || self.header.cuts.iter().rev().fold(at, |at, cut| cut.undo(at));
        sheet.map_or_else(own, |sheet| sheet.home(at))
    }
    /// What a pick id stands for.
    pub fn pick(&self, id: PickId) -> Option<&Pick> {
        self.picks
            .binary_search_by(|(p, _)| p.cmp(&id))
            .ok()
            .and_then(|i| self.picks.get(i))
            .map(|(_, pick)| pick)
    }

    /// Applies a delta made by [`diff`] against this snapshot. Groups the delta names but the snapshot
    /// lacks are skipped; a replica that missed a delta must resubscribe.
    pub fn apply(&mut self, delta: &SceneDelta) {
        if let Some(header) = &delta.header {
            self.header = header.clone();
        }
        self.layers.retain(|l| !delta.removed_layers.contains(&l.id));
        for change in &delta.layers {
            let index = match self.layers.binary_search_by(|l| l.id.cmp(&change.id)) {
                Ok(i) => i,
                Err(i) => {
                    let Some(info) = change.info.clone() else { continue };
                    self.layers.insert(
                        i,
                        LayerSnapshot {
                            id: change.id,
                            info,
                            groups: Vec::new(),
                        },
                    );
                    i
                }
            };
            let Some(layer) = self.layers.get_mut(index) else {
                continue;
            };
            if let Some(info) = &change.info {
                layer.info = info.clone();
            }
            let old_order: Vec<GroupKey> = layer.groups.iter().map(|g| g.key).collect();
            let mut by_key: BTreeMap<GroupKey, Group> = std::mem::take(&mut layer.groups)
                .into_iter()
                .map(|g| (g.key, g))
                .collect();
            let removed: BTreeSet<GroupKey> = change.removed.iter().copied().collect();
            for key in &removed {
                by_key.remove(key);
            }
            for group in &change.upsert {
                by_key.insert(group.key, group.clone());
            }
            let order = match &change.order {
                Some(order) => order.clone(),
                None => old_order.into_iter().filter(|k| by_key.contains_key(k)).collect(),
            };
            layer.groups = order.into_iter().filter_map(|k| by_key.remove(&k)).collect();
        }
        if !(delta.meshes.is_empty() && delta.removed_meshes.is_empty()) {
            let gone: BTreeSet<MeshId> = delta.meshes.iter().map(|m| m.0).collect();
            let gone = |id: &MeshId| gone.contains(id) || delta.removed_meshes.binary_search(id).is_ok();
            self.meshes.retain(|(id, _)| !gone(id));
            self.meshes.extend(delta.meshes.iter().cloned());
            self.meshes.sort_by_key(|m| m.0);
        }
        list::apply(&mut self.bodies, &delta.bodies);
        list::apply(&mut self.picks, &delta.picks);
        list::apply(&mut self.objects, &delta.objects);
        if let Some(nets) = &delta.nets {
            self.nets = nets.clone();
        }
    }
}

/// The change from `old` to `new` (two snapshots of the same view); `None` when they are equal.
pub fn diff(old: &SceneSnapshot, new: &SceneSnapshot) -> Option<SceneDelta> {
    let of = |meshes: &[(MeshId, Arc<Mesh>)], id: MeshId| meshes.binary_search_by_key(&id, |m| m.0).ok();
    // Most are shared, which compares without looking at a corner of them.
    let new_meshes = new.meshes.iter().filter(|m| {
        let before = of(&old.meshes, m.0).and_then(|i| old.meshes.get(i));
        before.is_none_or(|before| before.1 != m.1)
    });
    let gone = old.meshes.iter().filter(|m| of(&new.meshes, m.0).is_none());
    let mut delta = SceneDelta {
        view: new.view.clone(),
        header: (old.header != new.header).then(|| new.header.clone()),
        layers: Vec::new(),
        removed_layers: Vec::new(),
        meshes: new_meshes.cloned().collect(),
        removed_meshes: gone.map(|m| m.0).collect(),
        bodies: list::splices(&old.bodies, &new.bodies),
        picks: list::splices(&old.picks, &new.picks),
        objects: list::splices(&old.objects, &new.objects),
        nets: (old.nets != new.nets).then(|| new.nets.clone()),
    };
    let old_layers: BTreeMap<LayerId, &LayerSnapshot> = old.layers.iter().map(|l| (l.id, l)).collect();
    let new_ids: BTreeSet<LayerId> = new.layers.iter().map(|l| l.id).collect();
    delta.removed_layers = old_layers
        .keys()
        .filter(|id| !new_ids.contains(id))
        .copied()
        .collect();
    for layer in &new.layers {
        let change = match old_layers.get(&layer.id) {
            None => Some(LayerDelta {
                id: layer.id,
                info: Some(layer.info.clone()),
                order: Some(layer.groups.iter().map(|g| g.key).collect()),
                upsert: layer.groups.clone(),
                removed: Vec::new(),
            }),
            Some(before) => layer_diff(before, layer),
        };
        delta.layers.extend(change);
    }
    (!delta.is_empty()).then_some(delta)
}

fn layer_diff(old: &LayerSnapshot, new: &LayerSnapshot) -> Option<LayerDelta> {
    let info = (old.info != new.info).then(|| new.info.clone());
    let changed = |before: Option<&Group>, group: &Group| before.is_none_or(|b| b.items != group.items);
    // Most edits leave the groups in their places: nothing to look up then.
    let same_keys = old.groups.len() == new.groups.len()
        && old.groups.iter().zip(&new.groups).all(|(a, b)| a.key == b.key);
    let (order, upsert, removed): (_, Vec<Group>, Vec<GroupKey>) = if same_keys {
        let pairs = old.groups.iter().zip(&new.groups);
        let upsert = pairs.filter(|(a, b)| changed(Some(a), b)).map(|(_, b)| b.clone());
        (None, upsert.collect(), Vec::new())
    } else {
        let before: BTreeMap<GroupKey, &Group> = old.groups.iter().map(|g| (g.key, g)).collect();
        let after: BTreeSet<GroupKey> = new.groups.iter().map(|g| g.key).collect();
        let upsert = new
            .groups
            .iter()
            .filter(|g| changed(before.get(&g.key).copied(), g));
        let removed = before.keys().filter(|k| !after.contains(k)).copied();
        let order = new.groups.iter().map(|g| g.key).collect();
        (Some(order), upsert.cloned().collect(), removed.collect())
    };
    if info.is_none() && order.is_none() && upsert.is_empty() && removed.is_empty() {
        return None;
    }
    Some(LayerDelta {
        id: new.id,
        info,
        order,
        upsert,
        removed,
    })
}

fn info(layer: &Layer) -> LayerInfo {
    LayerInfo {
        name: layer.name.clone(),
        role: layer.role.clone(),
        color: layer.color,
        visible: layer.visible,
        z: layer.z,
        elevation: layer.elevation,
    }
}

/// The groups of a layer's items (see the module docs).
pub fn groups(items: &Items) -> Vec<Group> {
    // The ids are hashes already.
    let mut seen: HashMap<u64, u32, BuildHasherDefault<Fnv1a64>> = HashMap::default();
    seen.reserve(items.runs().len());
    let group = |run: &Arc<Vec<Item>>| {
        let id = match run.first().and_then(|item| item.pick) {
            Some(PickId(id)) => id,
            None => zap_base::num::hash::fnv1a64(format!("{run:?}").as_bytes()),
        };
        let n = seen.entry(id).or_insert(0);
        let key = GroupKey { id, n: *n };
        *n = n.saturating_add(1);
        Group {
            key,
            items: Arc::clone(run),
        }
    };
    items.runs().iter().map(group).collect()
}
