// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! A device of several boards and a test fixture: the boards stand where their connectors have them, what is in each
//! other's way is found and coloured, and the fixture of the sensor node can be ordered.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_base::num::Nm;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_scene::board::{ERROR_COLOR, Pick};
use zap_scene::{Shape, Text};

type Files = BTreeMap<String, String>;

/// A case of `spec/corpus/device.zap` as a project.
fn corpus(case: &str) -> Files {
    let all = include_str!("../../../../spec/corpus/device.zap");
    let (_, rest) = all.split_once(&format!("// --- case: {case}\n")).unwrap();
    let text = rest.split("// --- case: ").next().unwrap();
    let mut files = Files::from([("zap.toml".to_owned(), "[package]\nname = \"device\"\n".to_owned())]);
    let mut parts = text.split("// --- file: ");
    files.insert("src/main.zap".to_owned(), parts.next().unwrap().to_owned());
    for part in parts {
        let (name, text) = part.split_once('\n').unwrap();
        let name = match name.trim() {
            "case.mech.zap" => "main.mech.zap",
            other => other,
        };
        files.insert(format!("src/{name}"), text.to_owned());
    }
    files
}

fn build(files: &Files) -> Build {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    Build::new(Arc::new(world), root, BuildOptions::default())
}

fn edited(mut files: Files, path: &str, from: &str, to: &str) -> Files {
    let text = files.get_mut(path).unwrap();
    assert!(text.contains(from), "{path} has no `{from}`");
    *text = text.replace(from, to);
    files
}

/// The findings of one area, as code and message.
fn found(build: &Build, area: &str) -> Vec<String> {
    let analysis = build.analysis(Checks::All);
    let of = analysis
        .diagnostics
        .iter()
        .filter(|d| d.code.as_str().starts_with(area));
    of.map(|d| format!("{} {}", d.code, d.message)).collect()
}

fn red(build: &Build) -> Vec<String> {
    let view = zap_session::editor::views::device_view(build).unwrap();
    let red = view.scene.bodies.iter().filter(|b| b.color == ERROR_COLOR);
    let mut names: Vec<String> = red
        .map(|b| match view.pick(b.pick.unwrap()).unwrap() {
            Pick::Instance(path) => path.to_string(),
            other => panic!("{other:?}"),
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

fn mm(at: [f64; 3]) -> [Nm; 3] {
    at.map(|v| Nm((v * 1e6).round() as i64))
}

#[test]
fn the_device_of_the_corpus_is_shown_mated() {
    let build = build(&corpus("ok"));
    let analysis = build.analysis(Checks::All);
    assert!(!analysis.has_errors(), "{:#?}", analysis.diagnostics);
    let names: Vec<String> = build
        .device()
        .unwrap()
        .iter()
        .map(|b| b.path.to_string())
        .collect();
    assert_eq!(names, ["main", "sensor"]);
    let assembly = build.assembly().unwrap();
    assert_eq!(assembly.boards[0].at, mm([5.0, 5.0, 5.0]));
    assert_eq!(assembly.boards[1].at, mm([81.0, 12.0, 5.0]));
    // Nothing places a plug: its face is that of its socket, 4.5 mm before the middle of the header, 2.75 mm above the board.
    let at = |name: &str| {
        let all = &assembly.loose;
        all.iter().find(|l| l.path.to_string() == name).unwrap().pose.at
    };
    assert_eq!(at("loom.plug_a"), mm([5.0 + 35.5 + 4.5, 20.0, 5.0 + 1.6 + 2.75]));
    assert_eq!(at("loom.plug_b"), mm([81.0 + 4.5 - 4.5, 20.0, 5.0 + 1.6 + 2.75]));
    assert_eq!(assembly.cables.len(), 1);
    assert!(red(&build).is_empty());
    // Every thing is in the one view, by its name in the device.
    let view = zap_session::editor::views::device_view(&build).unwrap();
    for name in [
        "main",
        "main.ldo",
        "sensor",
        "sensor.u1",
        "loom.plug_a",
        "loom.cable",
        "case",
    ] {
        let pick = Pick::Instance(zap_model::Path::parse(name).unwrap()).id();
        assert!(view.scene.bodies.iter().any(|b| b.pick == Some(pick)), "{name}");
    }
}

#[test]
fn boards_and_enclosures_in_each_others_way_are_named_and_red() {
    let of = corpus("collision");
    let wanted = [
        "mech.collision `lower.tall` and the board `upper` are in each other's way",
        "mech.collision the board `upper` and `wall` are in each other's way",
    ];
    let made = build(&of);
    let mut said = found(&made, "mech.");
    said.sort();
    assert_eq!(said, wanted);
    assert_eq!(red(&made), ["lower.tall", "upper", "wall"]);
    // Seen from above every thing has its name, and those in each other's way are red there too.
    let view = zap_session::editor::views::device_view(&made).unwrap();
    let items = view.scene.layers.values().flat_map(|l| &l.items);
    let names: Vec<(&Text, bool)> = items
        .filter_map(|item| match &item.shape {
            Shape::Text(text) => Some((text, item.style.color == Some(ERROR_COLOR))),
            _ => None,
        })
        .collect();
    let mut said: Vec<(&str, bool)> = names.iter().map(|(t, red)| (t.text.as_str(), *red)).collect();
    said.sort_unstable();
    assert_eq!(said, [("lower", false), ("upper", true), ("wall", true)]);
    for (i, (one, _)) in names.iter().enumerate() {
        for (other, _) in &names[i + 1..] {
            let ((a, b), (c, d)) = (one.bounds(), other.bounds());
            let apart = b.x <= c.x || d.x <= a.x || b.y <= c.y || d.y <= a.y;
            assert!(apart, "{} is written over {}", one.text, other.text);
        }
    }

    // No fab has to be named for it.
    let without = edited(of.clone(), "src/main.zap", "  target: JlcpcbStandard2L\n", "");
    let mut said = found(&build(&without), "mech.");
    said.sort();
    assert_eq!(said, wanted);

    let lower = edited(of, "src/lower.zap", "14mm", "9mm");
    let waived = "  waive(\"mech.collision\", at: upper, because: \"the wall has a slot\")\n  let wall";
    let waived = edited(lower, "src/main.zap", "  let wall", waived);
    let apart = build(&edited(
        waived,
        "src/main.zap",
        "use std::units::*",
        "use std::units::*\nuse std::design::waive",
    ));
    assert_eq!(found(&apart, "mech."), Vec::<String>::new());
    assert!(red(&apart).is_empty());
}

#[test]
fn a_mate_that_cannot_be_closed_is_told() {
    let mut files = corpus("collision");
    let mech = "place(lower, at: (0mm, 0mm, 0mm))\nplace(upper, at: (3mm, 0mm, 30mm))\n";
    files.insert("src/main.mech.zap".to_owned(), mech.to_owned());
    let said = found(&build(&files), "mech.misfit");
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(said[0].contains("`lower.j` and `upper.j` are 17."), "{said:#?}");

    let short = edited(corpus("ok"), "src/main.zap", "45mm .. 55mm", "20mm .. 25mm");
    let said = found(&build(&short), "mech.");
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].starts_with("mech.short_cable `loom.cable` is 25.0 mm long at most"),
        "{said:#?}"
    );

    let two = "  let k = PlugConnector(family: \"stack\", n: 4, i_rated: 1A, package: PinHeader { n: 4 }) { contact: up }\n  let low";
    let two = edited(corpus("collision"), "src/lower.zap", "  let low", two);
    let said = found(&build(&two), "mech.unclear");
    let why = "`lower.j` and `lower.k` are on the same nets, so either can be the plug";
    assert_eq!(
        said,
        [format!(
            "mech.unclear_mate `plugged` does not say how the boards stand: {why}"
        )]
    );

    let nameless = edited(
        corpus("collision"),
        "src/parts.zap",
        "  mating_face(at: (0mm, 0mm, 8.5mm), rot: 270deg)\n",
        "",
    );
    let said = found(&build(&nameless), "mech.");
    assert!(
        said.iter()
            .any(|s| s.starts_with("mech.no_face nothing says where `upper.j`")),
        "{said:#?}"
    );
}

fn zap(dir: &Path, args: &[&str]) -> (u8, String) {
    let env = zap::cli::Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = zap::cli::run(["zap"].iter().chain(args).copied(), &env, &mut out, &mut err);
    let said = String::from_utf8([out, err].concat()).unwrap();
    (code, said)
}

fn copied(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copied(&entry.path(), &target),
            false => drop(fs::copy(entry.path(), target).unwrap()),
        }
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("device-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_fixture_of_the_sensor_node_can_be_ordered() {
    let dir = scratch("fixture");
    copied(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node"),
        &dir,
    );
    let (code, said) = zap(&dir, &["ready", "--context", "Tester"]);
    assert_eq!(code, 0, "{said}");
    assert!(said.starts_with("`Tester` is ready to be ordered"), "{said}");

    // It is a board: its files are made as those of any other.
    let (code, said) = zap(&dir, &["export", "--context", "Tester", "--fab"]);
    assert_eq!(code, 0, "{said}");
    assert!(dir.join("out/Tester/fab").is_dir(), "{said}");
    // The device with both is none.
    let (code, said) = zap(&dir, &["export", "--context", "OnBench", "--fab"]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("fab.device"), "{said}");
    let (code, said) = zap(&dir, &["check", "--context", "OnBench"]);
    assert_eq!(code, 0, "{said}");

    // Without the reason why it is meant, the needles that meet the pins of the header are in the way.
    let bench = dir.join("src/bench.zap");
    let text = fs::read_to_string(&bench).unwrap();
    let kept = text
        .lines()
        .filter(|l| !l.contains("mech.collision"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&bench, kept).unwrap();
    let (code, said) = zap(&dir, &["check", "--context", "OnBench"]);
    assert_eq!(code, 1, "{said}");
    assert!(
        said.contains("`fixture.needle[0]` and `node.j_uart` are in each other's way"),
        "{said}"
    );
}

#[test]
fn the_needles_stand_under_the_test_points() {
    let main = "use std::units::*
use std::electrical::Net
use std::fixture::*
use std::package::*
use std::package::hole::TestPad
use std::passive::TestPoint

board Main() {
  net a
  net b
  let ta: [TestPoint; 2] = TestPoint(package: Custom(TestPad(d: 1.5mm))) { p: a }
  let tb: [TestPoint; 2] = TestPoint(package: Custom(TestPad(d: 1mm))) { p: b }
}
context Default { root: Main() }
context Below { root: Fixture(plan: needles(of: Main())) }
context Above { root: Fixture(plan: needles(of: Main(), side: top)) }
";
    let layout = "board_outline(rect(40mm, 20mm, at: (30mm, 10mm)))
place(ta, at: [(15mm, 5mm), (45mm, 5mm)], side: bottom)
place(tb, at: [(15mm, 15mm), (25mm, 15mm)])
route(all)
";
    let files = Files::from([
        ("zap.toml".to_owned(), "[package]\nname = \"p\"\n".to_owned()),
        ("src/main.zap".to_owned(), main.to_owned()),
        ("src/main.pcb.zap".to_owned(), layout.to_owned()),
    ]);
    let needles = |context: &str| {
        let made = build(&files);
        let options = BuildOptions {
            context: Some(context.to_owned()),
            ..BuildOptions::default()
        };
        let made = Build::new(made.files().clone(), made.root(), options);
        let board = &made.layout().board;
        let named = (0..).map(|i| zap_model::Path::parse(&format!("needle[{i}]")).unwrap());
        let at = named.map_while(|path| board.placements.world(&path));
        let at: Vec<_> = at
            .map(|w| {
                (
                    w.frame.translation.x.0 / 1_000_000,
                    w.frame.translation.y.0 / 1_000_000,
                )
            })
            .collect();
        (at, found(&made, "fixture."))
    };
    let (below, said) = needles("Below");
    assert_eq!(below, [(15, 5)]);
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(said[0].contains("`b`"), "{said:#?}");
    // The board lies on its face there.
    let (above, _) = needles("Above");
    assert_eq!(above, [(-15, 15)]);
}
