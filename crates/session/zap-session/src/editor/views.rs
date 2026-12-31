//! The views a client can subscribe to, built from an elaborated design: the schematic sheet of an
//! instance ([`crate::schematic::realize`] with what the schematic files state) and the board ([`zap_geom::board`] with the
//! evaluator's placements, parts without one placed automatically, an outline around the parts, a two-layer
//! FR4 stackup until the language declares one). `zap view` draws the same scenes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

use zap_base::num::Point2;
use zap_build::Build;
use zap_build::labels::{self, Labels};
use zap_build::schematic::net_options;
pub use zap_build::schematic::schematic_options;
use zap_geom::schematic::DesignNets;
use zap_geom::stack::FoldState;
use zap_lang::outcome::Elaborated;
use zap_model::{Design, Path};
use zap_protocol::ViewKey;
use zap_protocol::scene::{
    NetTable, OpenSheet, Pick, PickKind, PlacedObject, Provenance, SceneDelta, SceneNet, SceneSnapshot,
    Solids, diff,
};
use zap_scene::board::SceneCache;
use zap_scene::{NetColors, PickId, Scene, Source, SourceId};

pub use super::kept::Shared;
use super::kept::{Designated, Kept, Shown};
use super::provenance::{Traced, trace, trace_in};

use crate::editor::query::within;

/// A view as drawn, and what made its items. Shared, so a view that an edit left alone is the same one.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub scene: Arc<SceneSnapshot>,
    /// Names rather than places in the text: they stay the same through edits that only move statements.
    pub sources: Arc<BTreeMap<SourceId, Source>>,
    sent: Arc<OnceLock<Sent>>,
}

/// A scene as the clients get it: in two parts, each the same one for whoever asks, so that they are packed once.
#[derive(Clone, Debug)]
pub struct Sent {
    pub flat: Arc<SceneSnapshot>,
    pub solids: Arc<Solids>,
}
impl Drawn {
    fn new(scene: SceneSnapshot, sources: Arc<BTreeMap<SourceId, Source>>) -> Drawn {
        Drawn {
            scene: Arc::new(scene),
            sources,
            sent: Arc::default(),
        }
    }

    pub fn sent(&self) -> &Sent {
        self.sent.get_or_init(|| {
            let scene = &self.scene;
            let is_flat = scene.meshes.is_empty() && scene.bodies.is_empty();
            Sent {
                flat: if is_flat {
                    Arc::clone(scene)
                } else {
                    Arc::new(scene.flat())
                },
                solids: Arc::new(scene.solids()),
            }
        })
    }

    /// The scene, to change it.
    pub(crate) fn scene_mut(&mut self) -> &mut SceneSnapshot {
        self.sent = Arc::default();
        Arc::make_mut(&mut self.scene)
    }
    pub(crate) fn unsourced(scene: SceneSnapshot) -> Drawn {
        Drawn::new(scene, Arc::default())
    }

    /// The statements of `build` behind the items.
    pub fn trace(&self, build: &Build) -> Traced {
        trace(build, &self.sources, &self.scene.used_sources(), &self.sheet())
    }

    /// The instance whose sheet it is; the root for the board.
    fn sheet(&self) -> Path {
        match &self.scene.view {
            ViewKey::Schematic { sheet } => sheet_path(sheet).unwrap_or_else(Path::root),
            ViewKey::Board | ViewKey::File { .. } | ViewKey::Diff { .. } => Path::root(),
        }
    }

    /// [`Drawn::trace`] with what the views of `build` share.
    pub(crate) fn trace_in(&self, build: &Build, shared: &Shared) -> Traced {
        let used = self.scene.used_sources();
        trace_in(build, &shared.netlist, &self.sources, &used, &self.sheet())
    }

    /// What made each item, in the text of `build`.
    pub fn provenance(&self, build: &Build) -> BTreeMap<SourceId, Provenance> {
        self.trace(build).all(build).into_iter().collect()
    }
}

/// What changed from `old` to `new`; nothing to compare when it is the same drawing.
pub(crate) fn changed(old: &Drawn, new: &Drawn) -> Option<SceneDelta> {
    (!Arc::ptr_eq(&old.scene, &new.scene))
        .then(|| diff(&old.scene, &new.scene))
        .flatten()
}

/// The designators printed on the board of `build`.
pub(crate) fn printed(build: &Build) -> Arc<Labels> {
    Arc::new(build.labels(&labels::Shown::default()).unwrap_or_default())
}

/// `view` of a design that elaborated, from scratch and with the designators printed on the board; `None` if the view
/// names no sheet path.
pub fn draw(view: &ViewKey, design: Option<&Build>) -> Option<Drawn> {
    draw_labelled(view, design, &design.map(printed).unwrap_or_default())
}

/// [`draw`] with the designators of `labels`.
pub(crate) fn draw_labelled(view: &ViewKey, design: Option<&Build>, labels: &Arc<Labels>) -> Option<Drawn> {
    match view {
        ViewKey::Schematic { sheet } => {
            let sheet = sheet_path(sheet)?;
            Some(match design {
                Some(b) => Kept::default().sheet(view, b, labels, &sheet),
                None => empty(view),
            })
        }
        // Built by the session, which has the file's text and the comparisons.
        ViewKey::File { .. } | ViewKey::Diff { .. } => None,
        ViewKey::Board => Some(match design {
            Some(b) => draw_board(b, labels, &mut SceneCache::default()),
            None => empty(view),
        }),
    }
}

/// The board of `build` with the designators of `labels`; `cache` keeps what the next board may share with it.
pub(crate) fn draw_board(build: &Build, labels: &Arc<Labels>, cache: &mut SceneCache) -> Drawn {
    let shared = Kept::default().shared(build, labels);
    // `board_snapshot` shows a device only once it is put together, which the editor does in the background.
    build.assembly();
    board_snapshot(&ViewKey::Board, build, &build.layout().board, cache, &shared)
}

/// The scene of [`draw`].
pub fn scene_of(view: &ViewKey, design: Option<&Build>) -> Option<SceneSnapshot> {
    draw(view, design).map(|drawn| Arc::unwrap_or_clone(drawn.scene))
}

/// Whether `view` names something a client can look at: the board, the root sheet, or the sheet of an
/// instance of the design. Without an elaborated design every well-formed sheet is taken: it may name
/// something once the design elaborates.
pub fn exists(view: &ViewKey, elaborated: Option<&Elaborated>) -> bool {
    match view {
        ViewKey::Board => true,
        ViewKey::File { .. } | ViewKey::Diff { .. } => false,
        ViewKey::Schematic { sheet } => match (sheet_path(sheet), elaborated) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(path), Some(e)) => path.is_root() || e.design.instance(&path).is_some(),
        },
    }
}

/// The instance path of a sheet key: `""` is the root component.
pub fn sheet_path(sheet: &str) -> Option<Path> {
    if sheet.is_empty() {
        Some(Path::root())
    } else {
        Path::parse(sheet)
    }
}

pub(crate) fn empty(view: &ViewKey) -> Drawn {
    Drawn::unsourced(SceneSnapshot::new(
        view.clone(),
        &Scene::default(),
        Vec::new(),
        Vec::new(),
    ))
}

/// The sheet of the instance at `sheet`. It reads of the build only what [`Kept`] compares between two: a new input of a
/// sheet belongs there too.
pub(crate) fn draw_sheet(
    view: &ViewKey,
    build: &Build,
    sheet: &Path,
    shared: &Shared,
    shown: &Shown,
) -> Drawn {
    let elaborated = &**build.elaborated();
    let arrangement = build.labelled_arrangement(sheet, &shared.labels.texts);
    let nets = DesignNets::with_netlist(&elaborated.design, Arc::clone(&shared.netlist));
    let realizer = crate::schematic::Realizer::with(nets.with_symbols(&elaborated.symbols));
    let inside = |block: &Path| build.labelled_arrangement(block, &shared.labels.texts);
    let realized = realizer.draw_in(sheet, &arrangement, &inside, &shared.colors);
    let picks = realized
        .picks
        .iter()
        .map(|(id, target)| {
            let pick = match target {
                zap_scene::schematic::PickTarget::Instance(path) => {
                    pick(PickKind::Instance, path.to_string())
                }
                zap_scene::schematic::PickTarget::Pin(path) => pick(PickKind::Pin, path.to_string()),
                zap_scene::schematic::PickTarget::Port(path) => pick(PickKind::Port, path.to_string()),
                zap_scene::schematic::PickTarget::Bus(path) => pick(PickKind::Bus, path.to_string()),
                zap_scene::schematic::PickTarget::Net(name) => pick(PickKind::Net, name.clone()),
            };
            (*id, pick)
        })
        .collect();
    let sources = Arc::new(realized.sources);
    // The root sheet's symbols are placed in the root's schematic, a block's in the block's own schematic file, for
    // every instance of it alike.
    let symbols = realized.symbols.iter();
    let objects = symbols
        .filter(|s| s.kind != zap_model::schematic::SymbolKind::Port)
        .filter_map(|s| {
            let path = s.instance.to_string();
            // One unit of a part is a step further down than the sheet.
            let sheets = shown.sheets.iter();
            let around = sheets.filter(|(sheet, _)| s.instance.starts_with(sheet) && s.instance != *sheet);
            let (on, of) = around.max_by_key(|(sheet, _)| sheet.segments().len())?;
            let place_as = match of {
                Some(of) => Some(format!(
                    "{}.{}",
                    of.component,
                    path.strip_prefix(&format!("{on}."))?
                )),
                None if on.is_root() => None,
                None => return None,
            };
            let Designated {
                shown,
                print,
                assembly,
            } = shown.designators.get(&s.instance).cloned().unwrap_or_default();
            Some(PlacedObject {
                at: s.origin,
                aside: s.aside,
                open: s.open,
                rotation: zap_base::num::Angle(i64::from(s.quarter_turns) * 90_000_000),

                automatic: s.automatic,
                mirror: s.mirror,
                bottom: false,
                locked: false,
                designator: shown,
                assembly_designator: assembly,
                print_designator: print,
                place_as,
                path,
            })
        })
        .collect();
    let block = |of: &Path| {
        let found = shown.sheets.iter().find(|(sheet, _)| sheet == of);
        found.and_then(|(_, of)| of.as_ref()?.block.clone())
    };
    let open = realized.open.into_iter().map(|open| OpenSheet {
        block: block(&open.sheet),
        sheet: open.sheet.to_string(),
        at: open.at,
        min: open.min,
        max: open.max,
        cuts: open.cuts,
    });
    let open = open.collect();
    let moved = realized.moved.iter().map(Path::to_string).collect();
    let scene = SceneSnapshot::new(view.clone(), &realized.scene, picks, objects)
        .with_block(block(sheet))
        .with_open(realized.cuts, open, moved)
        .with_nets(Arc::clone(&shared.table));
    Drawn::new(scene, sources)
}

/// The colors of the design's nets, the same in every view: with what its schematic files state and the
/// roles its pins' meanings give.
pub fn net_colors(elaborated: &Elaborated, nets: &DesignNets<'_>) -> NetColors {
    NetColors::of(nets, &net_options(elaborated))
}

/// Whether a focus on `path` shows something: a net, a pin, or an instance with a net at it.
pub fn can_focus(build: &Build, path: &str) -> bool {
    if path.is_empty() {
        return false;
    }
    let nets = DesignNets::new(&build.elaborated().design);
    nets.nets()
        .iter()
        .any(|net| net.name == path || net.members.iter().any(|m| within(m, Some(path))))
}
/// Whether `path` has a sheet: the root (`""`) or a block.
pub fn has_sheet(build: &Build, path: &str) -> bool {
    path.is_empty() || blocks(&build.elaborated().design).any(|block| block == path)
}

/// The paths of the instances that are no parts: each is drawn on a sheet of its own.
pub(crate) fn blocks(design: &Design) -> impl Iterator<Item = String> + '_ {
    design
        .instances()
        .iter()
        .filter(|(path, instance)| {
            !path.is_root() && !design.component(&instance.def).is_some_and(|def| def.part)
        })
        .map(|(path, _)| path.to_string())
}
/// The nets of the design with their colors, pins and other names, and its blocks: what a client needs to
/// follow a net or the wiring of an instance through every view.
pub fn net_table(nets: &DesignNets<'_>, colors: &NetColors) -> NetTable {
    let design = nets.design;
    NetTable {
        nets: nets
            .nets()
            .iter()
            .map(|net| SceneNet {
                name: net.name.clone(),
                color: colors.get(&net.name),
                pins: net.pins.iter().map(ToString::to_string).collect(),
                names: net
                    .members
                    .iter()
                    .filter(|m| net.pins.binary_search(m).is_err())
                    .map(ToString::to_string)
                    .collect(),
            })
            .collect(),
        blocks: blocks(design).collect(),
    }
}

/// The board scene of `board` (laid out from `elaborated`, or a preview of it): the parts, copper and
/// ratsnest, the affinity lines measured on its placements with their hover labels, and the placed parts.
/// It has the designators of `shared`. The view's diagnostics (`board.auto_placed`, the solver's) are not the design's
/// findings: findings stay the same whatever a client looks at.
pub fn board_snapshot(
    view: &ViewKey,
    build: &Build,
    board: &zap_geom::board::Board,
    cache: &mut zap_scene::board::SceneCache,
    shared: &Shared,
) -> Drawn {
    if build.device().is_some() {
        let ready = build.is_assembled().then(|| device_view(build)).flatten();
        let shown = ready.unwrap_or_default();
        let labels = BTreeMap::new();
        let picks = shown.picks.iter().map(|(id, of)| (*id, picked(of, &labels)));
        let scene = SceneSnapshot::new(view.clone(), &shown.scene, picks.collect(), Vec::new());
        let scene = scene.with_nets(Arc::clone(&shared.table));
        return Drawn::new(scene, Arc::new(shown.sources));
    }
    let elaborated = &**build.elaborated();
    let affinities = &elaborated.affinities;
    let board = &*build.labelled(board, &shared.labels);

    let (view_scene, statuses) = board_view(
        elaborated,
        board,
        build.ready_footprints(),
        &shared.colors,
        cache,
        |_| {},
    );
    let labels: BTreeMap<usize, String> = statuses
        .iter()
        .filter_map(|s| {
            let a = affinities.get(s.index)?;
            Some((
                s.index,
                zap_geom::board::affinity::label(a, &elaborated.purposes, s),
            ))
        })
        .collect();
    let picks = view_scene
        .picks
        .iter()
        .map(|(id, target)| (*id, picked(target, &labels)))
        .collect();
    let objects = board
        .placements
        .iter()
        .filter_map(|(path, _)| {
            let placement = board.placements.on_board(path)?;
            let Designated {
                shown,
                print,
                assembly,
            } = Designated::of(&shared.labels, path);
            Some(PlacedObject {
                path: path.to_string(),
                at: placement.position,
                aside: Point2::ORIGIN,
                open: false,
                rotation: placement.rotation,

                automatic: false,
                bottom: placement.side == zap_geom::layers::Side::Bottom,
                locked: placement.locked,
                mirror: false,
                place_as: None,
                designator: shown,
                assembly_designator: assembly,
                print_designator: print,
            })
        })
        .collect();
    let scene = SceneSnapshot::new(view.clone(), &view_scene.scene, picks, objects);
    let scene = scene
        .with_nets(Arc::clone(&shared.table))
        .with_clearance(build.target().map(|t| t.min_clearance));
    Drawn::new(scene, Arc::new(view_scene.sources))
}

/// What `target` is for a client; `labels` are those of the affinities, by index.
pub(crate) fn picked(target: &zap_scene::board::Pick, labels: &BTreeMap<usize, String>) -> Pick {
    match target {
        zap_scene::board::Pick::Board => pick(PickKind::Board, String::new()),
        zap_scene::board::Pick::Instance(path) => pick(PickKind::Instance, path.to_string()),
        zap_scene::board::Pick::Pad(path) => pick(PickKind::Pad, path.to_string()),
        zap_scene::board::Pick::Net(name) => pick(PickKind::Net, name.clone()),
        zap_scene::board::Pick::Affinity(index) => {
            pick(PickKind::Affinity, labels.get(index).cloned().unwrap_or_default())
        }
    }
}

/// The board scene of `board` as every view draws it (the editor's clients and `zap view`): `zap_geom::board`'s
/// parts, copper and ratsnest in `colors` ([`net_colors`]), the stated dimensions and rooms, then what `mark` adds (`zap view` marks the DRC findings), then the affinity
/// lines measured on the board's placements. Returns the scene and the affinities' statuses.
pub fn board_view(
    elaborated: &Elaborated,
    board: &zap_geom::board::Board,
    footprints: &zap_geom::board::Footprints,
    colors: &NetColors,
    cache: &mut zap_scene::board::SceneCache,
    mark: impl FnOnce(&mut zap_scene::board::BoardView),
) -> (
    zap_scene::board::BoardView,
    Vec<zap_geom::board::affinity::AffinityStatus>,
) {
    let design = &elaborated.design;
    let mut view = zap_scene::board::build_scene_cached(design, board, footprints, colors, cache);
    let dimensions = zap_geom::board::dimension::draw(
        &elaborated.dimensions,
        design,
        &elaborated.layout,
        board,
        footprints,
    );
    zap_scene::board::dimension::draw(&mut view, &dimensions);
    let rooms = zap_geom::board::room::draw(design, &elaborated.layout, board, footprints);
    zap_scene::board::room::draw(&mut view, &rooms);
    mark(&mut view);
    let affinities = &elaborated.affinities;
    let statuses = zap_geom::board::affinity::evaluate(design, affinities, &board.placements, footprints);
    zap_scene::board::affinity::draw(&mut view, affinities, &statuses);
    (view, statuses)
}

/// A device of several boards as every view draws it in 3D, with what is in each other's way coloured; `None` where the
/// design is no device. Lays every board out.
pub fn device_view(build: &Build) -> Option<zap_scene::board::BoardView> {
    use zap_rules::drc::bodies::device::Thing;
    use zap_scene::board::{Pick, Stand, build_device_scene, mark_things};
    let (boards, assembly) = (build.device()?, build.assembly()?);
    let colors: Vec<NetColors> = boards
        .iter()
        .map(|b| {
            let e = b.build.elaborated();
            net_colors(e, &DesignNets::new(&e.design))
        })
        .collect();
    let stands = boards.iter().zip(&assembly.boards).zip(&colors);
    let stands: Vec<Stand<'_>> = stands
        .map(|((b, pose), colors)| Stand {
            path: &b.path,
            pose: *pose,
            design: &b.build.elaborated().design,
            board: &b.build.layout().board,
            footprints: &b.build.with_models().footprints,
            colors,
        })
        .collect();
    let beside = assembly.loose.iter().chain(&assembly.cables);
    let beside: Vec<_> = beside.map(|l| (&l.path, l.pose, &l.body)).collect();
    let mut view = build_device_scene(&stands, &beside);
    let hits = build.device_collisions().into_iter();
    let hits = hits.map(|(Thing::Part(path) | Thing::Board(path))| Pick::Instance(path.clone()).id());
    mark_things(&mut view.scene, &hits.collect());
    Some(view)
}
/// The bodies of `build` that are in each other's way in the fold state `state`, as a board scene names them.
pub fn colliding(build: &Build, state: &FoldState) -> BTreeSet<PickId> {
    use zap_scene::board::Pick;
    let pairs = build.collisions(state).into_iter();
    pairs
        .flat_map(|(a, b)| [Pick::Instance(a), b.map_or(Pick::Board, Pick::Instance)])
        .map(|pick| pick.id())
        .collect()
}
fn pick(kind: PickKind, name: String) -> Pick {
    Pick { kind, name }
}
