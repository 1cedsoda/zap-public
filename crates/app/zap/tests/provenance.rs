//! Every item of a scene knows the statement that made it: the jump from the sensor
//! node's views to the code and back, the whole corpus, and what std, transforms and the router make.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use zap_base::diag::Location;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};

use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_protocol::ViewKey;
use zap_protocol::scene::{ChangeKind, Provenance, SceneSnapshot, Tool, diff};
use zap_scene::SourceId;
use zap_session::editor::provenance::Traced;
use zap_session::editor::views::draw;
use zap_test::{CASE_PATH, discover};

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

const MANIFEST: &str = "[package]\nname = \"case\"\nversion = \"0.1.0\"\n";
/// A view with what made its items.
struct Sourced {
    scene: SceneSnapshot,
    sources: BTreeMap<SourceId, Provenance>,
    traced: Traced,
}

impl std::ops::Deref for Sourced {
    type Target = SceneSnapshot;
    fn deref(&self) -> &SceneSnapshot {
        &self.scene
    }
}

impl Sourced {
    fn source(&self, id: SourceId) -> Option<&Provenance> {
        self.sources.get(&id)
    }

    /// What [`Traced::made_by`] means, item by item: the innermost statement around `byte` of `file`.
    fn made_by(&self, file: &str, byte: u32) -> Vec<SourceId> {
        let around = |at: &Location| {
            (at.file == file && at.start_byte <= byte && byte <= at.end_byte)
                .then(|| at.end_byte - at.start_byte)
        };
        let stated = self.sources.iter().filter(|(_, p)| p.tool != Some(Tool::Outline));
        let sizes: Vec<(SourceId, u32)> = stated
            .filter_map(|(id, p)| Some((*id, p.statements().filter_map(around).min()?)))
            .collect();
        let best = sizes.iter().map(|(_, size)| *size).min();
        let of_best = sizes.iter().filter(|(_, size)| Some(*size) == best);
        of_best.map(|(id, _)| *id).collect()
    }
}

/// A project in memory and its build.
struct Project {
    files: BTreeMap<String, String>,
    build: Build,
}

impl Project {
    fn new(files: BTreeMap<String, String>) -> Project {
        let mut builder = MemoryWorld::builder().file("zap.toml", MANIFEST);
        for (path, text) in &files {
            builder = builder.file(path.clone(), text.clone());
        }
        let world = ProjectWorld::new(builder.build().unwrap(), embedded());
        let root = world
            .resolve(&Root::Project, &VPath::new(CASE_PATH).unwrap())
            .unwrap();
        let build = Build::new(Arc::new(world), root, BuildOptions::default());
        Project { files, build }
    }

    /// A circuit and its layout.
    fn of(circuit: &str, layout: &str) -> Project {
        let files = [(CASE_PATH.to_owned(), circuit), (layout_path(), layout)];
        Project::new(files.map(|(path, text)| (path, text.to_owned())).into())
    }

    fn view(&self, key: &ViewKey) -> Sourced {
        let drawn = draw(key, Some(&self.build)).unwrap();
        let traced = drawn.trace(&self.build);
        Sourced {
            sources: traced.all(&self.build).into_iter().collect(),
            traced,
            scene: (*drawn.scene).clone(),
        }
    }

    fn sheet(&self, sheet: &str) -> Sourced {
        self.view(&ViewKey::Schematic {
            sheet: sheet.to_owned(),
        })
    }

    /// The board and the sheet of the root and of every block.
    fn views(&self) -> Vec<Sourced> {
        let instances = self.build.elaborated().design.instances();
        let paths: Vec<_> = instances.keys().cloned().collect();
        let blocks = paths
            .iter()
            .filter(|p| paths.iter().any(|q| q != *p && q.starts_with(p)))
            .map(ToString::to_string);
        let sheets: BTreeSet<String> = blocks.chain([String::new()]).collect();
        let mut views: Vec<_> = sheets.iter().map(|sheet| self.sheet(sheet)).collect();
        views.push(self.view(&ViewKey::Board));
        views
    }

    fn text(&self, at: &zap_base::diag::Location) -> &str {
        let text = self
            .files
            .get(&at.file)
            .unwrap_or_else(|| panic!("{at:?} is not of the project"));
        text.get(at.start_byte as usize..at.end_byte as usize).unwrap()
    }
}

/// The sources of all items and bodies; fails for one without.
fn sources(scene: &Sourced, of: &str) -> BTreeSet<SourceId> {
    let items = scene.layers.iter().flat_map(|l| {
        let items = l.groups.iter().flat_map(|g| g.items.iter());
        items.map(|item| (l.info.name.as_str(), item.pick, item.source))
    });
    let bodies = scene.bodies.iter().map(|b| ("body", b.pick, b.source));
    let mut out = BTreeSet::new();
    for (what, pick, source) in items.chain(bodies) {
        let pick = pick.and_then(|p| scene.pick(p));
        let id = source.unwrap_or_else(|| panic!("{of}: {:?} {what} {pick:?} has no source", scene.view));
        assert!(
            scene.source(id).is_some(),
            "{of}: {:?} {what} {pick:?} has no provenance",
            scene.view
        );
        out.insert(id);
    }
    out
}

/// Every item of every view has a statement in the project's own text. Returns how many sources there are.
fn all_have_statements(project: &Project, of: &str) -> usize {
    let mut count = 0;
    for scene in project.views() {
        for id in sources(&scene, of) {
            let made = scene.source(id).unwrap();
            let automatic = made.tool == Some(Tool::Outline);
            let text = project.text(&made.statement);
            assert!(
                automatic || !text.trim().is_empty(),
                "{of}: {:?} {made:?}",
                scene.view
            );
            count += 1;
        }
    }
    count
}

fn corpus(dir: &str) -> Vec<(String, BTreeMap<String, String>)> {
    let mut out = Vec::new();
    for file in discover(&repository().join("spec").join(dir)).0 {
        let stem = file.stem().to_owned();
        for case in file.cases {
            let files = case.all_files().into_iter();
            let files = files.map(|(p, t)| (p.to_owned(), t.to_owned())).collect();
            out.push((format!("{dir}/{stem}.{}", case.name), files));
        }
    }
    out
}

fn layout_path() -> String {
    CASE_PATH.replace(".zap", ".pcb.zap")
}

fn sensor_node() -> Project {
    let mut all = corpus("corpus").into_iter();
    let (_, files) = all.find(|(name, _)| name == "corpus/sensor_node.ok").unwrap();
    Project::new(files)
}

/// The jump both ways: from each item to its statement, and from the start of that statement to a set of
/// items it is in.
#[test]
fn every_item_of_the_sensor_node_jumps_to_its_statement_and_back() {
    let project = sensor_node();
    let views = project.views();
    assert!(views.len() >= 3, "the root, the LED bar and the board");
    assert!(all_have_statements(&project, "the sensor node") > 300);
    for scene in &views {
        let ids = sources(scene, "the sensor node");
        assert!(ids.len() > 5, "{:?}", scene.view);
        for id in ids {
            let made = scene.source(id).unwrap();
            assert_ne!(made.tool, Some(Tool::Outline), "its outline is stated");
            assert!(!project.text(&made.statement).starts_with("//"), "{made:?}");
            let at = &made.statement;
            let back = scene.traced.made_by(&project.build, &at.file, at.start_byte);
            assert_eq!(back, scene.made_by(&at.file, at.start_byte));
            assert!(
                back.contains(&id),
                "{:?}: back from {:?} to {made:?}",
                scene.view,
                project.text(&made.statement)
            );
        }
    }
    let board = views.last().unwrap();
    assert!(board.bodies.len() > 100, "3D");
}

#[test]
fn every_item_of_the_corpus_has_a_provenance() {
    let mut count = 0;
    let mut drawn = 0;
    for (name, files) in corpus("corpus") {
        let project = Project::new(files);
        if !project.build.elaborated().elaborated {
            continue;
        }
        let here = all_have_statements(&project, &name);
        count += here;
        drawn += usize::from(here > 1);
    }
    assert!(count > 300 && drawn > 20, "{drawn} cases, {count} sources");
}

fn named(project: &Project, scene: &Sourced, path: &str) -> Provenance {
    let made = scene.traced.named(&project.build, path);
    made.unwrap_or_else(|| panic!("{path} in {:?}", scene.view))
}

#[test]
fn wires_and_parts_name_the_statement_a_person_would_look_for() {
    let project = sensor_node();
    let root = project.sheet("");
    let ldo = named(&project, &root, "ldo");
    assert!(project.text(&ldo.statement).starts_with("let ldo = Ap2112k33()"));
    let placed = ldo.changes.iter().filter(|c| c.kind == ChangeKind::Place);
    let placed: Vec<&str> = placed.map(|c| project.text(&c.at)).collect();
    assert_eq!(
        placed,
        ["place(ldo, at: (24mm, 20mm))", "place(ldo, at: (125mm, 220mm))"]
    );
    // Inside the block: the array statement, for each of its parts.
    let bar = project.sheet("bar");
    let led = named(&project, &bar, "bar.led[2]");
    assert!(
        project
            .text(&led.statement)
            .starts_with("let led: [LtstC191kgkt; n]")
    );
}

const PULLS: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

board Main() {
  net v3
  let r1 = Resistor(value: 1kΩ ± 1%) { a: v3, b: nc }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: v3, b: nc }
}
";
const ROUTED: &str = "place(r1, at: (0mm, 0mm))
place(r2, at: (10mm, 5mm))
route(v3)
";

#[test]
fn an_automatic_route_names_its_tool_and_the_statement_that_asked() {
    let project = Project::of(PULLS, ROUTED);
    let board = project.view(&ViewKey::Board);
    let mut made = board.sources.values();
    let routed = made
        .find(|p| matches!(p.tool, Some(Tool::Router { .. })))
        .unwrap();
    assert_eq!(project.text(&routed.statement), "route(v3)");
    assert_eq!(
        routed.summary(),
        format!("routed automatically for net `v3`, from `{}:3`", layout_path())
    );
}

#[test]
fn a_shape_the_source_draws_leads_to_its_statement() {
    let circuit = "use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net gnd
  let t = TestPoint() { p: gnd }
}
";
    let layout = "place(t, at: (0mm, 0mm))
let dot = marking(on: silk(top), shape: circle(d: 2mm, center: (12mm, 8mm)))
copper(gnd, on: top, shape: rect(1mm, 8mm, at: (15mm, 0mm)))
";
    let project = Project::of(circuit, layout);
    assert!(project.build.elaborated().elaborated);
    let board = project.view(&ViewKey::Board);
    sources(&board, "the drawn shapes");
    let mut stated = board.sources.values().map(|made| project.text(&made.statement));
    let stated: BTreeSet<&str> = stated.by_ref().collect();
    for shape in ["marking(on: silk(top)", "copper(gnd, on: top"] {
        assert!(stated.iter().any(|s| s.contains(shape)), "{shape}: {stated:?}");
    }
}
#[test]
fn copper_by_rule_is_striped_and_names_its_statement() {
    let mut cases = corpus("corpus").into_iter();
    let (_, files) = cases.find(|(name, _)| name == "corpus/generated.ok").unwrap();
    let project = Project::new(files);
    let board = project.view(&ViewKey::Board);
    let mut found = BTreeSet::new();
    for item in board
        .layers
        .iter()
        .flat_map(|l| &l.groups)
        .flat_map(|g| g.items.iter())
    {
        let made = item.source.and_then(|id| board.source(id)).unwrap();
        let (said, statement) = match &made.tool {
            Some(Tool::Teardrops) => ("teardrop by rule", "teardrops("),
            Some(Tool::Fence { net }) if net == "gnd" => ("via of a fence for net `gnd`", "via_fence("),
            Some(Tool::Stitching { net }) if net == "gnd" => {
                ("via of a stitching for net `gnd`", "stitching(")
            }
            other => {
                assert_eq!(item.style.hatch, None, "{other:?}");
                continue;
            }
        };
        assert!(item.style.hatch.is_some(), "{made:?}");
        assert!(made.summary().starts_with(said), "{}", made.summary());
        assert!(project.text(&made.statement).contains(statement), "{made:?}");
        found.insert(said);
    }
    assert_eq!(found.len(), 3, "{found:?}");
}
#[test]
fn a_line_above_moves_the_statements_and_no_item() {
    let before = Project::of(PULLS, ROUTED);
    let after = Project::of(&PULLS.replacen("board", "// A line more.\nboard", 1), ROUTED);
    for (old, new) in before.views().iter().zip(&after.views()) {
        assert_eq!(diff(old, new), None, "{:?}", old.view);
        assert_ne!(old.sources, new.sources, "the statements moved");
    }
}

#[test]
fn what_std_and_a_transform_make_belongs_to_the_statement_of_the_project() {
    // An array of std parts through a module of std: the project's `let`, and std's own statement beside it.
    let mut inner = 0;
    let mut transformed = 0;
    for (name, files) in corpus("corpus") {
        let project = Project::new(files);
        if !project.build.elaborated().elaborated {
            continue;
        }
        for scene in project.views() {
            for made in scene.sources.values() {
                assert!(
                    project.files.contains_key(&made.statement.file),
                    "{name}: {made:?}"
                );
                inner += usize::from(made.inner.is_some());
                transformed += made
                    .changes
                    .iter()
                    .filter(|c| c.kind == ChangeKind::Transform)
                    .count();
            }
        }
    }
    assert!(inner > 0 && transformed > 0, "{inner} {transformed}");
}

#[test]
fn an_exported_drawing_says_where_its_items_come_from() {
    let project = Project::of(PULLS, ROUTED);
    let board = project.view(&ViewKey::Board);
    let sources = board.traced.sources(&project.build);
    let image = zap::api::render::render(&board, sources, zap::api::render::Format::Svg, None).unwrap();
    let svg = String::from_utf8(image.bytes).unwrap();
    assert!(svg.contains(r#"data-zap-path="r1""#));
    assert!(
        svg.contains(&format!(r#"data-zap-src="{CASE_PATH}:7:3""#)),
        "{}",
        &svg[..2000]
    );
    assert!(svg.contains(&format!(r#"data-zap-src="{}:3:1""#, layout_path())));
}
