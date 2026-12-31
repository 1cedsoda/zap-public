//! The board as one scene for 2D and 3D (`docs/11-architecture.typ`, "Canvas"): a scene layer per physical
//! layer and per drawing and board layer, the outline, the footprints (pads with mask, paste and drill,
//! silkscreen, fab and courtyard), the ratsnest, a board slab and the generated part bodies. Everything is
//! emitted in path order, so the same design gives an equal scene.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;

use crate::{
    Body, Cap, Item, Layer, LayerId, LayerRole, MeshId, NetColors, PickId, Polygon, Polyline, Scene, Source,
    SourceId, Style, Transform3,
};
use zap_base::color::Rgba;
use zap_base::diag::{Diagnostic, Span};
use zap_base::num::hash::Fnv1a64;
use zap_base::num::{Nm, Point2};
use zap_geom::layers::{
    Binding, BoardRole, LayerKind, Rel, Role, RoleRequest, Side, SideKind, Stackup, Target,
};
use zap_geom::schematic::DesignNets;
use zap_model::fast::FastMap;
use zap_model::schematic::Options;
use zap_model::{Design, Netlist, Path};

use zap_geom::footprint::{Body3d, Footprint, Material};

use crate::board::mesh;
use crate::board::piece::{Copper, Laid, PartLayers, Piece, Surface, part_key};
use crate::board::regions;
use crate::board::solids::{SceneCache, Solid, Solids};
use crate::source::Hashed;
use zap_geom::board::content::{ContentHasher, key_of};
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_geom::board::footprint::{Footprints, PartAt, parts_at};
use zap_geom::board::joins::{OnNet, Terminal, joins_of};
use zap_geom::board::{Board, Legend, MODEL_COLOR, WorldPlacement, codes, material_color};
use zap_geom::cad::{PlacedModel, Pose};
use zap_geom::stack::{FoldState, Folded};

mod moved;
#[cfg(test)]
mod tests;

pub use moved::{Moved, build_moved};

/// What a picked item stands for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pick {
    /// The board itself: outline and slab.
    Board,
    /// A placed part (courtyard, body).
    Instance(Path),
    /// A pad, by the path of its pin.
    Pad(Path),
    /// A ratsnest line, by net name.
    Net(String),
    /// An affinity line, by its index in the elaborated affinities.
    Affinity(usize),
}

impl Pick {
    /// The place of its kind in their order.
    pub(crate) fn kind(&self) -> u8 {
        match self {
            Pick::Board => 0,
            Pick::Instance(_) => 1,
            Pick::Pad(_) => 2,
            Pick::Net(_) => 3,
            Pick::Affinity(_) => 4,
        }
    }

    /// A stable id from the kind and the path or name: the same object keeps its id across rebuilds and
    /// edits elsewhere (64-bit FNV-1a of the tag byte and the text, `zap_base::num::hash`).
    pub fn id(&self) -> PickId {
        let mut hash = Hashed(Fnv1a64::new());
        let _ = match self {
            Pick::Board => hash.write_char('b'),
            Pick::Instance(path) => write!(hash, "i{path}"),
            Pick::Pad(path) => write!(hash, "p{path}"),
            Pick::Net(name) => write!(hash, "n{name}"),
            Pick::Affinity(index) => write!(hash, "a{index}"),
        };
        PickId(hash.0.finish())
    }
}

impl From<&Pick> for Source {
    fn from(pick: &Pick) -> Source {
        match pick {
            Pick::Board => Source::Board,
            Pick::Instance(path) => Source::Instance(path.clone()),
            Pick::Pad(path) => Source::Pin(path.clone()),
            Pick::Net(name) => Source::Net(name.clone()),
            Pick::Affinity(index) => Source::Affinity(*index),
        }
    }
}

/// The board scene and what its picking ids stand for.
#[derive(Clone, Debug, Default)]
pub struct BoardView {
    pub scene: Scene,
    pub picks: BTreeMap<PickId, Pick>,
    /// What the source ids of its items and bodies stand for.
    pub sources: BTreeMap<SourceId, Source>,
    pub diagnostics: Vec<Diagnostic>,
}

impl BoardView {
    pub fn pick(&self, id: PickId) -> Option<&Pick> {
        self.picks.get(&id)
    }
    /// The board slab: the mesh of the body picked as [`Pick::Board`].
    pub fn slab_mesh(&self) -> Option<&crate::Mesh> {
        let board = Pick::Board.id();
        let body = self.scene.bodies.iter().find(|b| b.pick == Some(board))?;
        self.scene.meshes.get(&body.mesh).map(|mesh| &**mesh)
    }
}

pub const BACKGROUND: Rgba = Rgba::opaque(0, 16, 35);

pub const RATSNEST: LayerId = LayerId(1);
/// The alpha of zone fills in 2D: dimmed, so tracks of their layer drawn over them stand out.
pub const ZONE_ALPHA: u8 = 150;
/// The stripes over copper that a rule made (teardrops, the vias of a fence or a stitching): nobody drew it, and nobody drags
/// it.
pub(crate) const BY_RULE: (Rgba, Nm) = (
    Rgba {
        r: 0,
        g: 0,
        b: 0,
        a: 140,
    },
    Nm(100_000),
);
pub const OUTLINE_WIDTH: Nm = Nm(100_000);
pub const COURTYARD_WIDTH: Nm = Nm(50_000);
pub const RATSNEST_WIDTH: Nm = Nm(50_000);

fn side_index(side: Side) -> usize {
    match side {
        Side::Top => 0,
        Side::Bottom => 1,
    }
}

/// The position of `kind` in `SideKind::ALL`; exhaustive so a new kind cannot share a layer id.
fn kind_index(kind: SideKind) -> u32 {
    match kind {
        SideKind::Copper => 0,
        SideKind::Mask => 1,
        SideKind::Paste => 2,
        SideKind::Silk => 3,
        SideKind::Courtyard => 4,
        SideKind::Fab => 5,
        SideKind::Assembly => 6,
        SideKind::Glue => 7,
    }
}

/// The position of `role` in `BoardRole::ALL`; exhaustive so a new role cannot share a layer id.
fn board_index(role: BoardRole) -> u32 {
    match role {
        BoardRole::Outline => 0,
        BoardRole::DrillPlated => 1,
        BoardRole::DrillUnplated => 2,
        BoardRole::Route => 3,
        BoardRole::VScore => 4,
        BoardRole::Dimension => 5,
        BoardRole::Notes => 6,
    }
}

/// The scene layer of a bound target: stackup layer `i` is `1000 + i`, drawing layers `100..116`, board
/// layers `10..17`, the ratsnest [`RATSNEST`]. Custom roles have no scene layer yet.
pub fn layer_id(target: &Target) -> Option<LayerId> {
    match target {
        Target::Physical(i) => u32::try_from(*i).ok()?.checked_add(1000).map(LayerId),
        Target::Drawing(kind, side) => {
            Some(LayerId(100 + kind_index(*kind) * 2 + u32::from(side.is_bottom())))
        }
        Target::Board(role) => Some(LayerId(10 + board_index(*role))),
        Target::Custom(_) => None,
    }
}

fn copper_color(position: usize, count: usize) -> Rgba {
    const INNER: [Rgba; 4] = [
        Rgba::opaque(194, 194, 0),
        Rgba::opaque(194, 0, 194),
        Rgba::opaque(0, 194, 194),
        Rgba::opaque(132, 0, 0),
    ];
    if position == 0 {
        Rgba::opaque(200, 52, 52)
    } else if position + 1 == count {
        Rgba::opaque(77, 127, 196)
    } else {
        INNER[(position - 1) % INNER.len()]
    }
}

fn side_color(kind: SideKind, side: Side) -> Rgba {
    let top = side == Side::Top;
    match kind {
        SideKind::Copper => Rgba::opaque(200, 52, 52),
        SideKind::Mask => Rgba::new(20, 121, 60, 90),
        SideKind::Paste => Rgba::new(150, 150, 150, 160),
        SideKind::Silk if top => Rgba::opaque(242, 237, 161),
        SideKind::Silk => Rgba::opaque(232, 178, 167),
        SideKind::Courtyard if top => Rgba::opaque(255, 38, 226),
        SideKind::Courtyard => Rgba::opaque(38, 233, 255),
        SideKind::Fab if top => Rgba::opaque(175, 175, 175),
        SideKind::Fab => Rgba::opaque(88, 93, 132),
        SideKind::Assembly => Rgba::opaque(200, 200, 200),
        SideKind::Glue => Rgba::opaque(132, 0, 132),
    }
}

fn board_color(role: BoardRole) -> Rgba {
    match role {
        BoardRole::Outline => Rgba::opaque(230, 230, 0),
        BoardRole::DrillPlated | BoardRole::DrillUnplated => Rgba::opaque(227, 183, 46),
        BoardRole::Route | BoardRole::VScore => Rgba::opaque(230, 150, 0),
        BoardRole::Dimension | BoardRole::Notes => Rgba::opaque(194, 194, 194),
    }
}

/// The role and color of a fabrication file by its Gerber `.FileFunction` (`Copper,L1,Top`,
/// `Plated,1,2,PTH`): the colors the board view gives the same layer.
pub fn fab_layer(function: &str) -> (LayerRole, Rgba) {
    let fields: Vec<&str> = function.split(',').collect();
    let side = if fields.contains(&"Bot") {
        Side::Bottom
    } else {
        Side::Top
    };
    let of_side = |kind: SideKind| {
        let c = side_color(kind, side);
        // Alone on the canvas nothing has to show through.
        (scene_role(kind), Rgba::opaque(c.r, c.g, c.b))
    };
    match fields.first().copied().unwrap_or("") {
        "Copper" => {
            // `L1,Top`, `L2,Inr`, `L4,Bot`; which inner layer it is picks among the inner colors.
            let inner = fields
                .get(1)
                .and_then(|l| l.strip_prefix('L')?.parse::<usize>().ok())
                .map_or(1, |n| n.saturating_sub(1).clamp(1, 1_000));
            let color = match fields.get(2) {
                Some(&"Inr") => copper_color(inner, inner + 2),
                _ if side == Side::Bottom => copper_color(1, 2),
                _ => copper_color(0, 2),
            };
            (LayerRole::Copper, color)
        }
        "Soldermask" => of_side(SideKind::Mask),
        "Paste" => of_side(SideKind::Paste),
        "Legend" => of_side(SideKind::Silk),
        "Glue" => of_side(SideKind::Glue),
        "AssemblyDrawing" => of_side(SideKind::Assembly),
        "Profile" => (LayerRole::Outline, board_color(BoardRole::Outline)),
        "Plated" => (LayerRole::DrillPlated, board_color(BoardRole::DrillPlated)),
        "NonPlated" => (LayerRole::DrillUnplated, board_color(BoardRole::DrillUnplated)),
        _ => (LayerRole::Fab, side_color(SideKind::Fab, Side::Top)),
    }
}

fn scene_role(kind: SideKind) -> LayerRole {
    match kind {
        SideKind::Copper => LayerRole::Copper,
        SideKind::Mask => LayerRole::Mask,
        SideKind::Paste => LayerRole::Paste,
        SideKind::Silk => LayerRole::Silk,
        SideKind::Courtyard => LayerRole::Courtyard,
        SideKind::Fab => LayerRole::Fab,
        SideKind::Assembly => LayerRole::Assembly,
        SideKind::Glue => LayerRole::Glue,
    }
}

fn board_scene_role(role: BoardRole) -> LayerRole {
    match role {
        BoardRole::Outline => LayerRole::Outline,
        BoardRole::DrillPlated => LayerRole::DrillPlated,
        BoardRole::DrillUnplated => LayerRole::DrillUnplated,
        BoardRole::Route => LayerRole::Route,
        BoardRole::VScore => LayerRole::VScore,
        BoardRole::Dimension => LayerRole::Dimension,
        BoardRole::Notes => LayerRole::Notes,
    }
}

fn z(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX / 2).saturating_mul(10)
}

/// Every scene layer of the board, empty. Bottom drawing layers are drawn first, then the stackup from the
/// bottom up, then the top drawing layers, board layers and the ratsnest.
fn add_layers(scene: &mut Scene, stackup: &Stackup) {
    let n = stackup.layers().len();
    let thickness = stackup.thickness();
    let copper_count = stackup.copper_count();
    let (core_lo, core_hi) = crate::board::solids::core_range(stackup);
    let inside = Nm(core_lo.0 + (core_hi.0 - core_lo.0) / 2);
    // Copper planes keep their order but stay this far inside the slab.
    let margin = Nm((Nm(100_000).0).min((core_hi.0 - core_lo.0) / 4));
    for (i, physical) in stackup.layers().iter().enumerate() {
        let Some(id) = layer_id(&Target::Physical(i)) else {
            continue;
        };
        let side = stackup.side_of(i).unwrap_or(Side::Top);
        let (role, color, visible) = match physical.kind {
            LayerKind::Copper => {
                let position = stackup.copper_position(i).unwrap_or(0);
                (LayerRole::Copper, copper_color(position, copper_count), true)
            }
            LayerKind::Dielectric => (
                LayerRole::Custom("Dielectric".into()),
                Rgba::new(60, 60, 40, 60),
                false,
            ),
            LayerKind::Mask => (LayerRole::Mask, side_color(SideKind::Mask, side), true),
            LayerKind::Silk => (LayerRole::Silk, side_color(SideKind::Silk, side), true),
            // Hidden by default: drawn over the copper it would hide the pads' shapes and colors.
            LayerKind::Paste => (LayerRole::Paste, side_color(SideKind::Paste, side), false),
        };
        let mut layer = Layer::new(physical.name.clone(), role, color, z(n - i));
        layer.visible = visible;
        // Copper is drawn in 3D by its solids (`crate::board::solids`); its plane goes into the slab, where it cannot
        // show through at the solids' edges (flat and solid tessellations differ by a few micrometers).
        layer.elevation = if physical.kind == LayerKind::Copper {
            let at = stackup.elevation(i).unwrap_or(inside);
            at.clamp(Nm(core_lo.0 + margin.0), Nm(core_hi.0 - margin.0))
        } else {
            stackup.elevation(i).unwrap_or(Nm::ZERO)
        };
        scene.layers.insert(id, layer);
    }
    for kind in SideKind::ALL.into_iter().filter(|k| k.physical().is_none()) {
        for side in [Side::Top, Side::Bottom] {
            let Some(id) = layer_id(&Target::Drawing(kind, side)) else {
                continue;
            };
            let k = i32::try_from(kind_index(kind)).unwrap_or(0);
            let (z_order, elevation) = match side {
                Side::Top => (z(n + 1).saturating_add(k), thickness),
                Side::Bottom => (-1 - k, Nm::ZERO),
            };
            let mut layer = Layer::new(
                format!("{}.{}", kind.name(), side.name()),
                scene_role(kind),
                side_color(kind, side),
                z_order,
            );
            layer.elevation = elevation;
            scene.layers.insert(id, layer);
        }
    }
    for role in BoardRole::ALL {
        let Some(id) = layer_id(&Target::Board(role)) else {
            continue;
        };
        let mut layer = Layer::new(
            role.name(),
            board_scene_role(role),
            board_color(role),
            z(n + 3).saturating_add(i32::try_from(board_index(role)).unwrap_or(0)),
        );
        // The drills are holes in the 3D slab, so the renderer leaves their marks out beside bodies.
        layer.elevation = match role {
            BoardRole::DrillPlated | BoardRole::DrillUnplated => inside,
            _ => thickness,
        };
        scene.layers.insert(id, layer);
    }
    let mut ratsnest = Layer::new(
        "Ratsnest",
        LayerRole::Custom("Ratsnest".into()),
        Rgba::new(245, 245, 245, 160),
        z(n + 5),
    );
    ratsnest.elevation = thickness;
    scene.layers.insert(RATSNEST, ratsnest);
}

/// Gathers a key of the pads and the copper on a net.
#[derive(Clone, Debug, Default)]
struct OnNetSoFar {
    key: ContentHasher,
    /// There is something that may join pads: copper beside them, or a pin with several.
    may_join: bool,
}
struct Builder<'a> {
    design: &'a Design,
    board: &'a Board,
    footprints: &'a Footprints,
    view: BoardView,
    netlist: Arc<Netlist>,
    /// What is on each net, by its index.
    on_nets: Vec<OnNetSoFar>,
    /// The pads on nets: the index of the net, of the part in `drawn` and of the pad in [`Piece::ends`].
    ends: Vec<(usize, usize, usize)>,
    /// The parts, as [`Builder::parts`] gets them; one without a place has an empty piece.
    drawn: Vec<Arc<Piece>>,
    /// Body meshes by footprint name (unique per geometry); ids are a hash of name and material, probed
    /// upward on a collision.
    meshes_by_footprint: BTreeMap<String, Vec<(Material, MeshId)>>,
    meshes_by_model: BTreeMap<PlacedModel, Vec<(Rgba, MeshId)>>,
    /// Bound roles per side (top, bottom), so a role a stackup lacks is reported once, not per part.
    bound: [BTreeMap<RoleRequest, Option<Vec<Target>>>; 2],
    colors: &'a NetColors,
    cache: &'a mut SceneCache,
    /// What the 3D board is built from (outer copper, drills), collected while drawing the layers.
    solids: Solids,
    /// The outline is a polygon a slab can be built from.
    slab_ok: bool,
    /// The copper layers seen from outside, somewhere on the board.
    outer: Vec<usize>,
    folded: Option<&'a Folded>,
}

impl<'a> Builder<'a> {
    fn new(
        design: &'a Design,
        board: &'a Board,
        footprints: &'a Footprints,
        colors: &'a NetColors,
        folded: Option<&'a Folded>,
        cache: &'a mut SceneCache,
    ) -> Builder<'a> {
        let netlist = design.netlist();
        let mut scene = Scene::new(BACKGROUND);
        add_layers(&mut scene, &board.stackup);
        Builder {
            design,
            board,
            footprints,
            view: BoardView {
                scene,
                picks: BTreeMap::new(),
                sources: BTreeMap::new(),
                diagnostics: board.stackup.check(),
            },
            on_nets: vec![OnNetSoFar::default(); netlist.nets().len()],
            netlist,
            ends: Vec::new(),
            drawn: Vec::new(),
            meshes_by_footprint: BTreeMap::new(),
            meshes_by_model: BTreeMap::new(),
            bound: [BTreeMap::new(), BTreeMap::new()],
            colors,
            cache,
            solids: Solids::default(),
            slab_ok: false,
            outer: match crate::board::solids::outer_copper(&board.stackup) {
                _ if board.is_divided() => regions::outer_layers(board),
                Some((top, bottom)) if top != bottom => vec![top, bottom],
                Some((top, _)) => vec![top],
                None => Vec::new(),
            },
            folded,
        }
    }
    /// The id of `pick`, recorded in the view. Two different objects with one id (a 64-bit hash collision)
    /// keep the first mapping and report `board.pick_collision`.
    fn register(&mut self, pick: Pick) -> PickId {
        let id = pick.id();
        self.registered(id, &pick);
        id
    }

    fn registered(&mut self, id: PickId, pick: &Pick) {
        match self.view.picks.get(&id) {
            Some(existing) if existing != pick => {
                self.view.diagnostics.push(Diagnostic::warning(
                    codes::PICK_COLLISION,
                    Span::DETACHED,
                    format!("{existing:?} and {pick:?} share the picking id {:016x}", id.0),
                ));
            }
            Some(_) => {}
            None => {
                self.view.picks.insert(id, pick.clone());
            }
        }
    }

    fn push(&mut self, layer: LayerId, item: Item, pick: Pick) {
        let source = Source::from(&pick);
        self.push_made(layer, item, pick, source);
    }

    /// [`Builder::push`] for an item that something else than what it is picked as made.
    fn push_made(&mut self, layer: LayerId, item: Item, pick: Pick, source: Source) {
        let id = self.register(pick);
        let source = self.made(source);
        if let Some(layer) = self.view.scene.layers.get_mut(&layer) {
            layer.items.push(item.with_pick(id).with_source(source));
        }
    }

    fn made(&mut self, source: Source) -> SourceId {
        let id = source.id();
        self.view.sources.entry(id).or_insert(source);
        id
    }

    fn outline(&mut self) {
        let Some(layer) = layer_id(&Target::Board(BoardRole::Outline)) else {
            return;
        };
        let board = self.board;
        let outline = &board.outline;
        let rings = std::iter::once(&outline.outer).chain(outline.holes.iter());
        let items: Vec<Item> = rings
            .filter(|ring| ring.len() >= 2)
            .map(|ring| {
                Item::new(Polyline {
                    points: ring.clone(),
                    width: OUTLINE_WIDTH,
                    cap: Cap::Round,
                    closed: true,
                })
            })
            .collect();
        for item in items {
            self.push(layer, item, Pick::Board);
        }
        for points in board
            .scores
            .iter()
            .flat_map(|line| super::affinity::dashes(line, false))
        {
            let dash = Polyline {
                points,
                width: OUTLINE_WIDTH,
                cap: Cap::Round,
                closed: false,
            };
            self.push(layer, Item::new(dash), Pick::Board);
        }
        let thickness = board.stackup.thickness();
        if mesh::slab(&outline.outer, thickness).is_some() {
            self.slab_ok = true;
        } else {
            self.view.diagnostics.push(Diagnostic::warning(
                codes::INVALID_OUTLINE,
                Span::DETACHED,
                format!(
                    "the board outline ({} points) is not a simple polygon with an area; no board body is shown",
                outline.outer.len()
            ),
        ));
        }
    }

    fn unknown_placements(&mut self) {
        let (design, board) = (self.design, self.board);
        for (path, _) in board.placements.iter() {
            if design.instance(path).is_none() {
                self.view.diagnostics.push(
                    Diagnostic::warning(
                        codes::UNKNOWN_INSTANCE,
                        Span::DETACHED,
                        format!("`{path}` is placed but is not an instance of the design"),
                    )
                    .with_path(path.to_string()),
                );
            }
        }
    }

    /// Puts into the scene what `piece` adds.
    fn add(&mut self, piece: &Piece) {
        for (layer, items) in &piece.layers {
            if let Some(layer) = self.view.scene.layers.get_mut(layer) {
                for run in items.runs() {
                    layer.items.push_run(Arc::clone(run));
                }
            }
        }
        for (id, pick) in &piece.picks {
            self.registered(*id, pick);
        }
        for (id, source) in &piece.sources {
            self.view.sources.entry(*id).or_insert_with(|| source.clone());
        }
        self.solids.laid.extend(piece.copper.iter().cloned());
        self.solids.drills.extend(piece.drills.iter().cloned());
        self.view.diagnostics.extend(piece.faults.iter().cloned());
    }

    fn parts(&mut self, parts: &[PartAt<'_>]) {
        let (design, board) = (self.design, self.board);
        let outer = self.outer.clone();
        let surface = Surface::new(board, &outer);
        let mut layers: FastMap<(u128, usize, bool), Arc<PartLayers>> = FastMap::default();
        let stackup = &board.stackup;
        let mut legends: BTreeMap<&Path, Vec<&Legend>> = BTreeMap::new();
        for legend in &board.legends {
            legends.entry(&legend.part).or_default().push(legend);
        }
        let bindings = [
            Binding::standard(stackup, Side::Top),
            Binding::standard(stackup, Side::Bottom),
        ];
        for part in parts {
            let path = part.path;
            let Some(world) = part.world else {
                self.view.diagnostics.push(
                    Diagnostic::warning(
                        codes::UNPLACED,
                        design.instance(path).map_or(Span::DETACHED, |i| i.span),
                        format!("part `{path}` has no placement and is not shown on the board"),
                    )
                    .with_path(path.to_string())
                    .with_hint(format!("place it: `place({path}, at: (10mm, 5mm))`")),
                );
                self.drawn.push(Arc::default());
                continue;
            };
            self.view
                .diagnostics
                .extend(part.part.diagnostics.iter().cloned());
            let side = side_index(world.side);
            let legends = legends.get(path).map_or(&[][..], Vec::as_slice);
            let bound = (part.footprint_key, side, legends.is_empty());
            let on = match layers.get(&bound) {
                Some(on) => Arc::clone(on),
                None => {
                    let on = Arc::new(self.layers_of(side, &bindings[side], part, !legends.is_empty()));
                    layers.insert(bound, Arc::clone(&on));
                    on
                }
            };
            let key = part_key(surface, part, legends);
            let (pieces, joins) = (&mut self.cache.pieces, &mut self.cache.joins);
            let piece = pieces.get(key, || Arc::new(Piece::part(surface, part, &on, legends, joins)));
            self.add(&piece);
            if !piece.is_lost {
                self.bodies(path, &world, &part.part.footprint);
            }
            for (index, (terminal, _)) in piece.ends.iter().enumerate() {
                if let Some(net) = self.netlist.index_of(&terminal.pin)
                    && let Some(on) = self.on_nets.get_mut(net)
                {
                    (key, index).hash(&mut on.key);
                    on.may_join |= terminal.pad.is_some();
                    self.ends.push((net, self.drawn.len(), index));
                }
            }
            self.drawn.push(piece);
        }
    }

    /// The scene layers of the roles of `part`. What a role lacks is reported for the first part that asks.
    fn layers_of(&mut self, side: usize, binding: &Binding, part: &PartAt<'_>, is_named: bool) -> PartLayers {
        let mut roles = part.part.footprint.roles();
        // A designator needs the silkscreen also where the footprint draws none (0402, a hole).
        if is_named {
            roles.push(RoleRequest::optional(SideKind::Silk.near()));
            roles.sort();
            roles.dedup();
        }
        let targets = self.bind(side, binding, &roles, part.path);
        let layers = |role: &Role| -> Vec<LayerId> {
            let targets = targets.get(role).into_iter().flatten();
            targets.filter_map(layer_id).collect()
        };
        PartLayers {
            near: layers(&Role::Near),
            far: layers(&Role::Far),
            all_copper: layers(&Role::AllCopper),
            mask_near: layers(&SideKind::Mask.near()),
            mask_far: layers(&Role::side(SideKind::Mask, Rel::Far)),
            paste_near: layers(&SideKind::Paste.near()),
            paste_far: layers(&Role::side(SideKind::Paste, Rel::Far)),
            plated: layers(&Role::Board(BoardRole::DrillPlated)),
            unplated: layers(&Role::Board(BoardRole::DrillUnplated)),
            courtyard: layers(&SideKind::Courtyard.near()),
            silk: layers(&SideKind::Silk.near()),
            silk_far: layers(&Role::side(SideKind::Silk, Rel::Far)),
            fab: layers(&SideKind::Fab.near()),
        }
    }

    /// The targets of `requests` for a part on `side` (0 top, 1 bottom). Each role is bound once per side;
    /// its diagnostics (a missing role) are reported then, naming the first part that asked.
    fn bind(
        &mut self,
        side: usize,
        binding: &Binding,
        requests: &[RoleRequest],
        path: &Path,
    ) -> BTreeMap<Role, Vec<Target>> {
        let mut out = BTreeMap::new();
        for request in requests {
            let targets = match self.bound[side].get(request) {
                Some(targets) => targets.clone(),
                None => {
                    let bound = binding.require(&self.board.stackup, std::slice::from_ref(request), path);
                    self.view.diagnostics.extend(bound.diagnostics);
                    let targets = bound.targets.get(&request.role).cloned();
                    self.bound[side].insert(request.clone(), targets.clone());
                    targets
                }
            };
            if let Some(targets) = targets {
                out.insert(request.role.clone(), targets);
            }
        }
        out
    }

    /// The body meshes of `fp`, placed: the generated ones (one per material, shared by every part with the same
    /// footprint) and the imported models.
    fn bodies(&mut self, path: &Path, world: &WorldPlacement, fp: &Footprint) {
        let meshes = match self.meshes_by_footprint.get(&fp.name) {
            // A stated body leaves the name of the footprint, whose generated body other parts show.
            _ if self.footprints.bodies.contains_key(path) => self.material_meshes(&fp.body),
            Some(meshes) => meshes.clone(),
            None => {
                let mut ids = Vec::new();
                for (material, m) in mesh::body(&fp.body) {
                    let mut id = Fnv1a64::new()
                        .byte(b'm')
                        .write(fp.name.as_bytes())
                        .byte(material_tag(material))
                        .finish();
                    while self.view.scene.meshes.contains_key(&MeshId(id)) {
                        id = id.wrapping_add(1);
                    }
                    self.view.scene.meshes.insert(MeshId(id), Arc::new(m));
                    ids.push((material, MeshId(id)));
                }
                self.meshes_by_footprint.insert(fp.name.clone(), ids.clone());
                ids
            }
        };
        let transform = transform3(regions::pose(self.board, self.folded, world));
        self.show(path, meshes, &fp.body.models, transform);
    }

    /// The meshes of a stated body, one per material, by their content.
    fn material_meshes(&mut self, body: &Body3d) -> Vec<(Material, MeshId)> {
        let mut ids = Vec::new();
        for (material, m) in mesh::body(body) {
            let mut id = mesh::content_id(b'b', &m);
            while self.view.scene.meshes.get(&id).is_some_and(|other| **other != m) {
                id = MeshId(id.0.wrapping_add(1));
            }
            self.view.scene.meshes.insert(id, Arc::new(m));
            ids.push((material, id));
        }
        ids
    }

    /// Enclosures and other bodies beside the parts.
    fn fixtures(&mut self) {
        for fixture in &self.footprints.fixtures {
            let meshes = self.material_meshes(&fixture.body);
            let transform = transform3(fixture.pose(self.board, self.folded));
            self.show(&fixture.path, meshes, &fixture.body.models, transform);
        }
    }

    fn show(
        &mut self,
        path: &Path,
        meshes: Vec<(Material, MeshId)>,
        models: &[PlacedModel],
        transform: Transform3,
    ) {
        let pick = self.register(Pick::Instance(path.clone()));
        let source = self.made(Source::Instance(path.clone()));
        for (material, mesh) in meshes {
            self.view.scene.bodies.push(Body {
                mesh,
                transform,
                color: material_color(material),
                visible: true,
                pick: Some(pick),
                source: Some(source),
            });
        }
        for placed in models {
            self.model(placed, transform, (pick, source));
        }
    }

    /// The meshes of an imported model, shared by every part that shows it in the same pose.
    fn model(&mut self, placed: &PlacedModel, transform: Transform3, (pick, source): (PickId, SourceId)) {
        let ids = match self.meshes_by_model.get(placed) {
            Some(ids) => ids.clone(),
            None => {
                let ids = add_model(&mut self.view.scene, placed);
                self.meshes_by_model.insert(placed.clone(), ids.clone());
                ids
            }
        };
        self.view
            .scene
            .bodies
            .extend(ids.into_iter().map(|(color, mesh)| Body {
                mesh,
                transform,
                color,
                visible: true,
                pick: Some(pick),
                source: Some(source),
            }));
    }

    /// Stated shapes on silkscreen, mask and drawings, picked as the module that states them.
    fn markings(&mut self) {
        for marking in &self.board.markings {
            let Some(layer) = layer_id(&marking.target) else {
                continue;
            };
            let pick = if marking.instance.is_root() {
                Pick::Board
            } else {
                Pick::Instance(marking.instance.clone())
            };
            for polygon in marking.shape.polygons() {
                let item = Item::new(Polygon {
                    outer: polygon.outer().shared(),
                    holes: polygon
                        .holes()
                        .iter()
                        .map(zap_geom::poly::Contour::shared)
                        .collect(),
                });
                self.push_made(layer, item, pick.clone(), Source::Artwork(marking.index));
            }
        }
    }

    /// Zones and other areas, then tracks, then via pads on their copper layers, picked as their net. Areas
    /// are drawn first and dimmed, so a track over a zone of its layer stays visible in 2D.
    fn copper(&mut self) {
        let board = self.board;
        let (areas, tracks): (Vec<&CopperItem>, Vec<&CopperItem>) = board
            .copper
            .iter()
            .partition(|item| matches!(item.geometry, CopperGeometry::Area(_)));
        let mut rows = BTreeMap::new();
        for item in areas.into_iter().chain(tracks) {
            let source = Source::copper(&item.by, item.net.as_deref());
            let laid = match &item.geometry {
                CopperGeometry::Track { .. } => Laid::Track(item),
                CopperGeometry::Area(_) => match self.cache.joins.item(item) {
                    Some(shape) => Laid::Area(item, shape),
                    None => continue,
                },
            };
            self.lay(&mut rows, item.layer, item.net.as_deref(), (source, laid));
        }
        let copper = board.stackup.copper();
        for via in &board.vias {
            let Some(disk) = self.cache.joins.via(via) else {
                continue;
            };
            let source = Source::copper(&via.by, via.net.as_deref());
            // A hole that ends inside the board is closed by its pads.
            let here = board.copper_at(via.at);
            let ends = (via.from.min(via.to), via.from.max(via.to));
            let through =
                here.first().is_some_and(|l| ends.0 <= *l) && here.last().is_some_and(|l| *l <= ends.1);
            if through && let Some(drill) = self.cache.joins.drill(via) {
                let pick = Pick::Net(via.net.clone().unwrap_or_default());
                self.solids.drills.push((drill, Some((pick, source.clone()))));
            }
            let layers = zap_geom::board::zones::via_layers(via, &copper);
            let net = via.net.as_deref().and_then(|net| self.netlist.index_named(net));
            if let Some(on) = net.and_then(|net| self.on_nets.get_mut(net)) {
                (disk.key, &layers).hash(&mut on.key);
                on.may_join = true;
            }
            for layer in layers {
                let pad = (source.clone(), Laid::Pad(disk.clone()));
                self.lay(&mut rows, layer, via.net.as_deref(), pad);
            }
        }
        for row in rows.into_values() {
            self.finish(&row);
        }
    }

    /// Adds `laid` to the copper being laid on `layer`, or draws that and begins anew where another net follows.
    fn lay<'c>(
        &mut self,
        rows: &mut BTreeMap<usize, Copper<'c>>,
        layer: usize,
        net: Option<&str>,
        laid: (Source, Laid<'c>),
    ) {
        let net = net.unwrap_or_default();
        if let Some(row) = rows.get_mut(&layer)
            && row.net == net
        {
            row.laid.push(laid);
            return;
        }
        let row = Copper {
            net: net.to_owned(),
            layer,
            laid: vec![laid],
        };
        if let Some(before) = rows.insert(layer, row) {
            self.finish(&before);
        }
    }

    fn finish(&mut self, copper: &Copper<'_>) {
        let layer = layer_id(&Target::Physical(copper.layer));
        let layer = layer.and_then(|id| self.view.scene.layers.get(&id));
        let zone = layer.map(|l| Rgba {
            a: ZONE_ALPHA,
            ..l.color
        });
        let is_outer = self.outer.contains(&copper.layer);
        let (pieces, joins) = (&mut self.cache.pieces, &mut self.cache.joins);
        let key = copper.key(zone, is_outer);
        let piece = pieces.get(key, || Arc::new(Piece::copper(copper, zone, is_outer, joins)));
        if let Some(net) = self.netlist.index_named(&copper.net)
            && let Some(on) = self.on_nets.get_mut(net)
        {
            on.key.write_u128(key);
            on.may_join = true;
        }
        self.add(&piece);
    }

    /// The slab with its holes, the outer copper and the barrels, as bodies.
    fn solid_bodies(&mut self) {
        if !self.slab_ok {
            return;
        }
        let board = self.board;
        let mut solids = std::mem::take(&mut self.solids);
        solids.sort();
        let made = if regions::by_region(board, self.folded) {
            regions::build(&solids, board, self.folded, &self.view.scene, self.cache)
        } else {
            solids.build(
                &board.stackup,
                &board.outline.outer,
                &board.outline.holes,
                self.cache,
            )
        };
        for solid in made {
            let Solid {
                mesh, mut id, color, ..
            } = solid;
            while self.view.scene.meshes.get(&id).is_some_and(|m| *m != mesh) {
                id = MeshId(id.0.wrapping_add(1));
            }
            self.view.scene.meshes.insert(id, mesh);
            let (pick, source) = solid.ids;
            self.registered(pick, &solid.pick);
            self.view.sources.entry(source).or_insert(solid.source);
            self.view.scene.bodies.push(Body {
                mesh: id,
                transform: Transform3::IDENTITY,
                color,
                visible: true,
                pick: Some(pick),
                source: Some(source),
            });
        }
    }

    /// One minimum spanning tree per net over the pads that are shown, without the lines between pads
    /// that copper already joins ([`zap_geom::board::joins::copper_joins`]): of the tree's edges, shortest first, the
    /// ones that connect what is still apart.
    fn ratsnest(&mut self, parts: &[PartAt<'_>]) {
        let netlist = Arc::clone(&self.netlist);
        let mut ends = std::mem::take(&mut self.ends);
        // Those of a net stay in the order of the parts.
        ends.sort_by_key(|(net, ..)| *net);
        let mut of_net = vec![0..0; netlist.nets().len()];
        for (at, (net, ..)) in ends.iter().enumerate() {
            if let Some(range) = of_net.get_mut(*net) {
                let start = if range.start == range.end { at } else { range.start };
                *range = start..at + 1;
            }
        }
        let nets = || netlist.nets().iter().zip(&self.on_nets).zip(&of_net);
        let asked = nets().filter(|((_, on), range)| on.may_join && !range.is_empty());
        let asked: Vec<OnNet<'_>> = asked
            .map(|((net, on), range)| OnNet {
                net: &net.name,
                key: on.key.key(),
                parts: ends[range.clone()].iter().map(|(_, part, _)| *part).collect(),
            })
            .collect();
        let joins = joins_of(self.design, self.board, parts, &asked, &mut self.cache.joins);
        // The order of the lines of every net depends on whether copper joins any pads at all.
        let sorted = joins.iter().any(|net| !net.pairs.is_empty());
        let mut joins = joins.into_iter();
        let mut shown = Vec::new();
        for ((net, on), range) in nets() {
            let joined = (on.may_join && !range.is_empty()).then(|| joins.next()).flatten();
            let end = |(_, part, end): &(usize, usize, usize)| {
                let (terminal, at) = self.drawn.get(*part)?.ends.get(*end)?;
                Some((terminal, (*at)?))
            };
            let pads = || ends[range.clone()].iter().filter_map(end);
            if pads().nth(1).is_none() {
                continue;
            }
            let color = NetColors::on_board(self.colors.get(&net.name));
            let pick = Pick::Net(net.name.clone());
            let key = key_of(&(on.key.key(), color, &net.name, sorted));
            let lines = self.cache.ratsnest.get(key, || {
                let mut pads: Vec<(&Terminal, Point2)> = pads().collect();
                pads.sort_by(|a, b| a.0.pin.cmp(&b.0.pin));
                let pairs = joined.as_ref().map_or(&[][..], |j| &j.pairs);
                let (id, source) = (pick.id(), Source::from(&pick).id());
                let line = |(a, b): (Point2, Point2)| {
                    let line = Polyline {
                        points: vec![a, b],
                        width: RATSNEST_WIDTH,
                        cap: Cap::Round,
                        closed: false,
                    };
                    let style = Style {
                        color: Some(color),
                        ..Style::default()
                    };
                    Item::new(line)
                        .with_style(style)
                        .with_pick(id)
                        .with_source(source)
                };
                Arc::new(open_lines(&pads, pairs, sorted).into_iter().map(line).collect())
            });
            if !lines.is_empty() {
                shown.push((pick, lines));
            }
        }
        for (pick, lines) in shown {
            self.made(Source::from(&pick));
            self.register(pick);
            if let Some(layer) = self.view.scene.layers.get_mut(&RATSNEST) {
                layer.items.push_run(lines);
            }
        }
    }
}

/// Of a spanning tree over the pads of a net those edges that connect what `joined` leaves apart, shortest first if
/// `sorted`.
fn open_lines(
    pads: &[(&Terminal, Point2)],
    joined: &[(Terminal, Terminal)],
    sorted: bool,
) -> Vec<(Point2, Point2)> {
    let points: Vec<Point2> = pads.iter().map(|(_, at)| *at).collect();
    let mut parent: Vec<usize> = (0..points.len()).collect();
    let index: FastMap<&Terminal, usize> = pads.iter().enumerate().map(|(i, (p, _))| (*p, i)).collect();
    for (a, b) in joined {
        if let (Some(&i), Some(&j)) = (index.get(a), index.get(b)) {
            let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
            parent[ri.max(rj)] = ri.min(rj);
        }
    }
    let mut edges = spanning_tree(&points);
    if sorted {
        edges.sort_by_key(|&(a, b)| (dist_sq(points[a], points[b]), a, b));
    }
    edges.retain(|&(a, b)| {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        parent[ra.max(rb)] = ra.min(rb);
        ra != rb
    });
    edges.into_iter().map(|(a, b)| (points[a], points[b])).collect()
}

/// The squared distance; each squared difference is exact in `u128`, only a sum beyond `u128` (points
/// near opposite ends of the `i64` range on both axes) saturates.
fn dist_sq(a: Point2, b: Point2) -> u128 {
    let dx = (i128::from(a.x.0) - i128::from(b.x.0)).unsigned_abs();
    let dy = (i128::from(a.y.0) - i128::from(b.y.0)).unsigned_abs();
    (dx * dx).saturating_add(dy * dy)
}

/// Nets up to this many pads get the exact minimum spanning tree (Prim, quadratic); larger ones the
/// near-linear approximation of [`spanning_tree`].
pub const EXACT_TREE_LIMIT: usize = 128;

/// Neighbours per point and sort order that are candidate edges for large nets.
const CANDIDATES: usize = 8;

/// A spanning tree of `points` for the ratsnest, deterministic. Up to [`EXACT_TREE_LIMIT`] points it is
/// the minimum spanning tree (Prim from point 0, ties to the lower index; edges as `(in tree, added)`).
/// Above, it is the minimum spanning tree of a sparse candidate graph (each point with its next
/// [`CANDIDATES`] neighbours in x order and in y order, Kruskal with ties by index pair; edges as
/// `(lower, higher)` in the order they were taken): connected because consecutive points in x order are
/// candidates, `O(n log n)`, and close to minimal for the clustered pads of real boards.
pub fn spanning_tree(points: &[Point2]) -> Vec<(usize, usize)> {
    if points.len() <= EXACT_TREE_LIMIT {
        prim(points)
    } else {
        sparse_kruskal(points)
    }
}

fn prim(points: &[Point2]) -> Vec<(usize, usize)> {
    let n = points.len();
    if n < 2 {
        return Vec::new();
    }
    let mut in_tree = vec![false; n];
    let mut best: Vec<(u128, usize)> = (0..n).map(|i| (dist_sq(points[0], points[i]), 0)).collect();
    in_tree[0] = true;
    let mut edges = Vec::with_capacity(n - 1);
    for _ in 1..n {
        let Some(next) = (0..n).filter(|i| !in_tree[*i]).min_by_key(|i| (best[*i].0, *i)) else {
            break;
        };
        in_tree[next] = true;
        edges.push((best[next].1, next));
        for i in 0..n {
            if !in_tree[i] {
                let d = dist_sq(points[next], points[i]);
                if d < best[i].0 {
                    best[i] = (d, next);
                }
            }
        }
    }
    edges
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn sparse_kruskal(points: &[Point2]) -> Vec<(usize, usize)> {
    let n = points.len();
    let mut by_x: Vec<usize> = (0..n).collect();
    by_x.sort_by_key(|i| (points[*i].x, points[*i].y, *i));
    let mut by_y: Vec<usize> = (0..n).collect();
    by_y.sort_by_key(|i| (points[*i].y, points[*i].x, *i));
    let mut candidates: Vec<(u128, usize, usize)> = Vec::with_capacity(2 * n * CANDIDATES);
    for order in [&by_x, &by_y] {
        for (k, a) in order.iter().enumerate() {
            for b in order.iter().skip(k + 1).take(CANDIDATES) {
                let (lo, hi) = if a < b { (*a, *b) } else { (*b, *a) };
                candidates.push((dist_sq(points[lo], points[hi]), lo, hi));
            }
        }
    }
    candidates.sort_unstable();
    candidates.dedup();
    let mut parent: Vec<usize> = (0..n).collect();
    let mut edges = Vec::with_capacity(n - 1);
    for (_, a, b) in candidates {
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            // The lower root wins, so the forest does not depend on the order of equal-distance edges
            // beyond the sort above.
            let (keep, join) = if ra < rb { (ra, rb) } else { (rb, ra) };
            parent[join] = keep;
            edges.push((a, b));
            if edges.len() + 1 == n {
                break;
            }
        }
    }
    edges
}

/// The meshes of an imported model in `scene`, with their colors. The ids are a hash of the model's source and
/// pose, which stand for its content.
fn add_model(scene: &mut Scene, placed: &PlacedModel) -> Vec<(Rgba, MeshId)> {
    let mut ids = Vec::new();
    for (index, (color, m)) in (0_i64..).zip(mesh::model(placed)) {
        let mut hash = Fnv1a64::new();
        hash.byte(b'c').write(placed.source.as_bytes());
        for v in placed.pose.at {
            hash.i64(v.0);
        }
        for a in placed.pose.rot {
            hash.i64(a.0);
        }
        let mut id = hash.i64(index).finish();
        while scene.meshes.contains_key(&MeshId(id)) {
            id = id.wrapping_add(1);
        }
        scene.meshes.insert(MeshId(id), Arc::new(m));
        ids.push((color.unwrap_or(MODEL_COLOR), MeshId(id)));
    }
    ids
}

/// An imported model alone, in the footprint frame, as a part's body looks on a board.
pub fn model_scene(placed: &PlacedModel) -> Scene {
    let mut scene = Scene::new(BACKGROUND);
    let ids = add_model(&mut scene, placed);
    scene.bodies = ids
        .into_iter()
        .map(|(color, mesh)| Body {
            mesh,
            transform: Transform3::IDENTITY,
            color,
            visible: true,
            pick: None,
            source: None,
        })
        .collect();
    scene
}

/// Builds the board scene of `design` on `board`. Parts are the instances of part components; each needs a
/// placement (a `board.unplaced` warning otherwise) and is drawn with the placeholder ([`resolve`]).
/// Layer roles are bound per side and role, so a part on the bottom lands on the bottom copper, mask,
/// paste, silk and courtyard, mirrored.
pub fn build_scene(design: &Design, board: &Board) -> BoardView {
    build_scene_with(design, board, &Footprints::default())
}

/// [`build_scene`] with the footprints of a project.
pub fn build_scene_with(design: &Design, board: &Board, footprints: &Footprints) -> BoardView {
    let colors = NetColors::of(&DesignNets::new(design), &Options::default());
    build_scene_cached(design, board, footprints, &colors, &mut SceneCache::default())
}

/// [`build_scene_with`] with the net colors of the design's sheets, reusing the work of earlier builds on
/// unchanged copper from `cache`.
pub fn build_scene_cached(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    colors: &NetColors,
    cache: &mut SceneCache,
) -> BoardView {
    build(design, board, footprints, (colors, None), cache)
}

/// The bodies of the board folded into `state`, for a view in 3D: its flat layers are hidden.
pub fn build_folded_scene(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    colors: &NetColors,
    state: &FoldState,
) -> BoardView {
    let folded = board.stack().fold(state);
    let mut cache = SceneCache::default();
    let mut view = build(
        design,
        board,
        footprints,
        (colors, folded.as_ref().ok()),
        &mut cache,
    );
    match &folded {
        Ok(folded) => {
            regions::hide_flat_layers(&mut view.scene);
            view.diagnostics.extend(folded.faults.iter().cloned());
        }
        Err(error) => view.diagnostics.push(Diagnostic::warning(
            codes::INVALID_OUTLINE,
            Span::DETACHED,
            format!("the board is shown flat, it cannot be folded: {error}"),
        )),
    }
    view
}

fn build(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    (colors, folded): (&NetColors, Option<&Folded>),
    cache: &mut SceneCache,
) -> BoardView {
    let mut builder = Builder::new(design, board, footprints, colors, folded, cache);
    builder.unknown_placements();
    builder.outline();
    builder.markings();
    builder.copper();
    let parts = parts_at(design, &board.placements, footprints);
    builder.parts(&parts);
    builder.fixtures();
    builder.solid_bodies();
    builder.ratsnest(&parts);
    builder.cache.sweep();
    builder.view
}

pub(crate) fn transform3(pose: Pose) -> Transform3 {
    Transform3 {
        translation: pose.at,
        rotation: pose.rot,
    }
}
fn material_tag(material: Material) -> u8 {
    match material {
        Material::Epoxy => 0,
        Material::Ceramic => 1,
        Material::Metal => 2,
        Material::Gold => 3,
        Material::Plastic => 4,
        Material::Glass => 5,
    }
}
