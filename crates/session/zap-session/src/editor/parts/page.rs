//! The page of one part ([`Query::Part`]). The part is compiled alone, in a file that exists only for the answer: beside
//! the project's root for what the project has, else in a project made of what the library gives. So the page shows what
//! the design would get, from the same compiler and drawings, and nothing is written to look at a part.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::Nm;
use zap_base::world::{
    Bytes, Date, FileId, IdeWorld, Inputs, MemoryWorld, PackageName, PackageSpec, Root, RootedPath, Source,
    VPath, World, WorldError,
};
use zap_build::library::{Request, adopt};
use zap_build::{Build, BuildOptions, Files};
use zap_geom::board::footprint::resolve;
use zap_lang::project::{ProjectWorld, stdlib};
use zap_model::Path;
use zap_protocol::ViewKey;
use zap_protocol::parts::{PartBody, PartHit, PartPage, PartPin};
use zap_protocol::scene::PickKind;
use zap_scene::{LayerRole, PickId, Scene, SvgOptions, bodies_to_svg, to_svg_with};

use crate::editor::query::{NoAnswer, params_text};
use crate::editor::{codes, views};

/// The file of the page, beside the root file. One of this name in the project would be hidden from the page only.
const FILE: &str = "zap_part_page.zap";
const PART: &str = "part";

/// The files of a project and one more.
struct Beside {
    base: Files,
    at: RootedPath,
    text: Arc<str>,
}

/// No world gives this id: they count up from 0.
const ID: FileId = FileId(u32::MAX);

impl World for Beside {
    fn resolve(&self, root: &Root, path: &VPath) -> Result<FileId, WorldError> {
        if *root == self.at.root && *path == self.at.path {
            return Ok(ID);
        }
        self.base.resolve(root, path)
    }

    fn path(&self, id: FileId) -> Option<RootedPath> {
        if id == ID {
            return Some(self.at.clone());
        }
        self.base.path(id)
    }

    fn source(&self, id: FileId) -> Result<Source, WorldError> {
        if id == ID {
            return Ok(Source::new(id, Arc::clone(&self.text)));
        }
        self.base.source(id)
    }

    fn bytes(&self, id: FileId) -> Result<Bytes, WorldError> {
        if id == ID {
            return Ok(Bytes::new(id, self.text.as_bytes().to_vec()));
        }
        self.base.bytes(id)
    }

    fn package(&self, name: &PackageName) -> Result<PackageSpec, WorldError> {
        self.base.package(name)
    }

    fn inputs(&self) -> &Inputs {
        self.base.inputs()
    }
}

impl IdeWorld for Beside {
    fn files(&self) -> Result<Vec<FileId>, WorldError> {
        self.base.files()
    }

    fn packages(&self) -> Vec<PackageSpec> {
        self.base.packages()
    }
}

/// `Resistor(value: 10kΩ, package: Chip(I0603))`.
fn call(name: &str, arguments: &BTreeMap<String, String>) -> String {
    let arguments: Vec<String> = arguments
        .iter()
        .map(|(p, value)| format!("{p}: {value}"))
        .collect();
    format!("{name}({})", arguments.join(", "))
}

fn uses(import: &str, arguments: &BTreeMap<String, String>) -> String {
    let mut text = format!("use {import}\n");
    if !arguments.is_empty() {
        // What the values of a family are written with.
        text.push_str("use std::units::*\nuse std::package::*\n");
    }
    text
}

fn probe(import: &str, name: &str, arguments: &BTreeMap<String, String>) -> String {
    let (uses, call) = (uses(import, arguments), call(name, arguments));
    format!("{uses}\nmodule Main() {{\n  let {PART} = {call}\n}}\n")
}

/// The component behind the last `::`.
fn own(import: &str) -> &str {
    import.rsplit("::").next().unwrap_or(import)
}

/// The page of `hit`, which the project has: `import` is what `use` takes in a file beside the root file.
pub(super) fn of_project(
    build: &Build,
    hit: PartHit,
    import: &str,
    is_drawn: bool,
) -> Result<PartPage, NoAnswer> {
    let root = build.world().path(build.root());
    let root = root.ok_or_else(|| NoAnswer::new(codes::NO_DESIGN, "the project has no root file"))?;
    let path = match root.path.as_str().rsplit_once('/') {
        Some((directory, _)) => format!("{directory}/{FILE}"),
        None => FILE.to_owned(),
    };
    let path = VPath::new(&path).map_err(|e| NoAnswer::new(codes::BAD_QUERY, e.to_string()))?;
    let world = Beside {
        base: Arc::clone(build.files()),
        at: RootedPath {
            root: root.root,
            path,
        },
        text: probe(import, own(import), &hit.arguments).into(),
    };
    let options = BuildOptions {
        context: None,
        module: None,
        layouts: Default::default(),
        ..build.options().clone()
    };
    let name = own(import).to_owned();
    let mut page = page(&Build::new(Arc::new(world), ID, options), hit, is_drawn);
    page.import = page.hit.import.clone().or_else(|| Some(name.clone()));
    let statement = call(&name, &page.hit.arguments);
    page.statement = match &page.hit.import {
        Some(import) => format!("{}let u1 = {statement}\n", uses(import, &page.hit.arguments)),
        // The root file declares it.
        None => format!("let u1 = {statement}\n"),
    };
    Ok(page)
}

/// The page of `hit`, which a library on this machine has.
pub(super) fn of_library(build: &Build, hit: PartHit, is_drawn: bool) -> Result<PartPage, NoAnswer> {
    let unreadable = |why: String| NoAnswer::new(codes::UNREADABLE, why);
    let libraries = build.options().libraries.as_ref();
    let libraries = libraries.ok_or_else(|| unreadable("this session has no libraries".to_owned()))?;
    let (files, licence) = libraries
        .fetch(&hit.source, &hit.id)
        .map_err(|e| unreadable(e.to_string()))?;
    // The page does not show when it was fetched.
    let today = Date::from_unix_seconds(0).map_err(|e| unreadable(e.to_string()))?;
    let request = Request {
        source: &hit.source,
        licence: &licence,
        today,
    };
    let adopted = adopt(&request, &files, &|_| None).map_err(|e| unreadable(format!("`{}`: {e}", hit.id)))?;
    let module = zap_io::kicad::library::file_name(&adopted.name);
    let is_part = files.is_part();
    let mut notes: Vec<String> = Vec::new();
    notes.extend(files.missing.iter().map(|what| format!("not found: {what}")));
    notes.extend(adopted.mismatches.iter().map(|m| format!("does not fit: {m}")));
    notes.extend(
        adopted
            .losses
            .iter()
            .map(|l| format!("not carried over: {}", l.message)),
    );
    let root = format!("src/{FILE}");
    let import = format!("./{module}::{}", adopted.name);
    let text = match is_part {
        true => probe(&import, &adopted.name, &BTreeMap::new()),
        // A land pattern is shown under a part without pins.
        false => format!(
            "use {import}\nuse std::package::Package\n\ncomponent Bare(package: Package = {}) {{}}\nmodule Main() {{\n  let {PART} = Bare()\n}}\n",
            adopted.name
        ),
    };
    let files = adopted.files.into_iter().map(|f| (f.path, f.data));
    let world = MemoryWorld::from_files(files.chain([(root.clone(), text.into_bytes())]))
        .map_err(|e| unreadable(e.to_string()))?;
    let world = ProjectWorld::new(world, stdlib::embedded());
    let root = VPath::new(&root).map_err(|e| unreadable(e.to_string()))?;
    let root = world
        .resolve(&Root::Project, &root)
        .map_err(|e| unreadable(e.to_string()))?;
    let options = BuildOptions {
        models: build.options().models.clone(),
        ..BuildOptions::default()
    };
    let source = hit.source.clone();
    let mut page = page(&Build::new(Arc::new(world), root, options), hit, is_drawn);
    if is_part {
        let name = &adopted.name;
        page.import = Some(format!("{source}::{module}::{name}"));
        page.statement = format!("use {source}::{module}::{name}\nlet u1 = {name}()\n");
    }
    notes.append(&mut page.notes);
    page.notes = notes;
    Ok(page)
}

fn page(build: &Build, hit: PartHit, is_drawn: bool) -> PartPage {
    let mut page = PartPage {
        hit,
        statement: String::new(),
        import: None,
        symbol: None,
        footprint: None,
        footprint_name: String::new(),
        body: None,
        pins: Vec::new(),
        open_pads: Vec::new(),
        values: BTreeMap::new(),
        notes: Vec::new(),
    };
    let elaborated = build.elaborated();
    let design = &elaborated.design;
    let Some(at) = Path::parse(PART).filter(|at| design.instance(at).is_some()) else {
        // The first one says it; the others follow from it.
        let error = elaborated.diagnostics.errors().next();
        page.notes = vec![match error {
            Some(error) => format!("it does not compile by itself: {}", error.message),
            None => "it does not compile by itself".to_owned(),
        }];
        return page;
    };
    page.values = params_text(design, &at);
    let scene = |view: ViewKey| views::scene_of(&view, Some(build)).filter(|_| is_drawn);
    page.symbol = scene(ViewKey::root_sheet()).map(|sheet| svg(sheet.to_scene()));
    let made = resolve(design, &at, build.ready_footprints());
    let mut pins: Vec<PartPin> = Vec::new();
    for (index, pin) in made.pins.iter().enumerate() {
        let (Some(pin), Some(pad)) = (pin, made.footprint.pads.get(index)) else {
            continue;
        };
        let name = pin.to_string();
        let name = name.strip_prefix(&format!("{PART}.")).unwrap_or(&name).to_owned();
        let pad = pad.number.to_string();
        match pins.iter_mut().find(|p| p.name == name) {
            Some(there) if !there.pads.contains(&pad) => there.pads.push(pad),
            Some(_) => {}
            None => pins.push(PartPin {
                name,
                pads: vec![pad],
            }),
        }
    }
    page.pins = pins;
    let pads = made.footprint.pads.iter().enumerate();
    for (_, pad) in pads.filter(|(index, _)| !matches!(made.pins.get(*index), Some(Some(_)))) {
        if !pad.number.is_empty() && !page.open_pads.contains(&pad.number) {
            page.open_pads.push(pad.number.clone());
        }
    }
    if made.placeholder {
        page.notes
            .push("it states no package, so there is no land pattern yet".to_owned());
        return page;
    }
    let board = scene(ViewKey::Board).map(|board| {
        // The board and its pads are solids too, and would hide the part.
        let parts = board
            .picks
            .iter()
            .filter(|(_, pick)| pick.kind == PickKind::Instance);
        let picks: Vec<PickId> = parts.map(|(id, _)| *id).collect();
        (picks, board.to_scene())
    });
    let drawing = board.as_ref().and_then(|(picks, board)| {
        bodies_to_svg(board, |body| {
            // The copper of a pad without a pin counts as the part too; copper is the only thing kept as a prism.
            let is_copper = board.meshes.get(&body.mesh).is_some_and(|m| m.prism.is_some());
            !is_copper && body.pick.is_some_and(|pick| picks.contains(&pick))
        })
    });
    page.footprint = board.map(|(_, board)| svg(board));
    page.footprint_name.clone_from(&made.footprint.name);
    let body = &made.footprint.body;
    page.body = body.bounds().map(|(lo, hi)| {
        let size = |axis: usize| hi[axis].0.saturating_sub(lo[axis].0);
        PartBody {
            width_nm: size(0),
            depth_nm: size(1),
            height_nm: size(2),
            is_model: !body.models.is_empty(),
            drawing,
        }
    });
    page
}

/// `scene` on its own background, which its colours are made for, without what is there for a design and not for a part:
/// the grid, and the board that the layout draws around whatever it has.
fn svg(mut scene: Scene) -> String {
    scene.grid = None;
    scene.layers.retain(|_, layer| {
        !matches!(
            layer.role,
            LayerRole::Outline | LayerRole::Dimension | LayerRole::Notes
        )
    });
    let options = SvgOptions {
        margin: Nm(500_000),
        background: true,
        frame: None,
    };
    to_svg_with(&scene, &options)
}
