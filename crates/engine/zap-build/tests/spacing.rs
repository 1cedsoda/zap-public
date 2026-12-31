// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Spacing by voltage on whole boards: the relay board with and without its slot, and what the router and the pours keep.
//! What the rules find is in `spec/corpus/spacing.zap`; here the distances are measured without them.

use std::path::Path;
use std::sync::Arc;

use zap_base::diag::Severity;
use zap_base::num::{Nm, Point2};
use zap_base::world::{Inputs, MemoryDisk, MemoryWorld, Root, VPath, World};
use zap_build::project::Project;
use zap_build::{Build, BuildOptions, Checks};
use zap_geom::board::apart::{Prepared, length_between};
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;

const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
const BOARD: &str = "src/main.pcb.zap";
const PINS: &str = "zap.lock/route/Main.toml";

fn read(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = format!("{prefix}{}", path.file_name().unwrap().to_string_lossy());
        if path.is_dir() {
            read(&path, &format!("{name}/"), out);
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            out.push((name, text));
        }
    }
}

/// The errors and warnings about spacing on `examples/boards/mains-relay`, with `edit` applied to each of its files.
fn relay(edit: impl Fn(&str, String) -> String) -> Vec<String> {
    let mut disk = MemoryDisk::new().file("/repo/.git/HEAD", "");
    for project in ["mains-relay", "shop"] {
        let mut files = Vec::new();
        read(
            &Path::new(REPO).join("examples/boards").join(project),
            "",
            &mut files,
        );
        for (name, text) in files {
            let text = if project == "shop" {
                text
            } else {
                edit(&name, text)
            };
            disk = disk.file(Path::new("/repo").join(project).join(name), text);
        }
    }
    let project = Project::discover(&disk, Path::new("/repo/mains-relay")).expect("a project");
    let linked = project.link(&disk, None).expect("a readable project");
    let base = project.world(&disk, &linked, Inputs::new()).expect("a world");
    let world = ProjectWorld::new(base, embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(&project.main).unwrap())
        .expect("the root file");
    let build = Build::new(Arc::new(world), root, BuildOptions::linked(linked.links.clone()));
    let drc = build.drc().expect("a target");
    let of = drc.violations.iter().filter(|v| v.severity != Severity::Info);
    of.filter(|v| v.code.as_str().starts_with("spacing."))
        .map(|v| format!("{} {}", v.code.as_str(), v.diagnostic().message))
        .collect()
}

#[test]
fn the_relay_board_is_clean() {
    assert_eq!(relay(|_, text| text), Vec::<String>::new());
}

#[test]
fn the_relay_board_fails_without_its_slot() {
    let found = relay(|name, text| {
        let without = text.replace(" - apart)", ")");
        assert!(name != BOARD || without != text, "the slot has moved");
        without
    });
    assert!(
        found.iter().any(|f| f.starts_with("spacing.creepage")),
        "{found:#?}"
    );
}

/// F14: 3.25 mm straight from the mains track to a pin of the coil, with board all the way.
#[test]
fn mains_copper_past_the_coil_is_found() {
    let case = Path::new(REPO).join("crates/engine/zap-build/tests/cases/mains-past-the-coil");
    let found = relay(|name, text| match name {
        BOARD => std::fs::read_to_string(case.join("main.pcb.zap")).unwrap(),
        PINS => std::fs::read_to_string(case.join("route.toml")).unwrap(),
        _ => text,
    });
    let is_it = |f: &&String| f.starts_with("spacing.creepage") && f.contains("3.25");
    assert!(found.iter().any(|f| is_it(&f)), "{found:#?}");
}

const HEAD: &str = "\
use std::units::*
use std::electrical::*
use std::insulation::*
use std::fab::JlcpcbStandard2L
use std::passive::{Resistor, TestPoint}

board Main() {
  net line { voltage: -375V .. 375V }
  net sig { voltage: 0V .. 5V }
  let on = TestPoint() { p: line }
  let a = Resistor(value: 1kΩ) { a: sig, b: sig }
  let b = Resistor(value: 1kΩ) { a: sig, b: sig }
";
/// Basic insulation of 230 V in category II at degree 2 on group IIIa: 1.5 mm of clearance, 2.5 mm of creepage distance.
const INSULATED: &str = "\
  mains([line], nominal: 230V, category: cat_ii)
  insulation([line], class: basic, others: [sig])
";
const CONTEXT: &str = "\
}
context Default {
  root: Main()
  target: JlcpcbStandard2L
  environment: Environment { pollution: degree_2, altitude: 2000m, material: group_iiia }
}
";

/// `pcb` beside a block of `line` on both sides of the board, 4 mm by 4 mm around the origin. Where nothing is `insulated`
/// it has no voltage either.
fn board(insulated: &str, pcb: &str) -> Build {
    let block = "use std::layers::*\nplace(on, at: (0mm, 0mm))\n\
        copper(line, on: top, shape: rect(4mm, 4mm))\n\
        copper(line, on: bottom, shape: rect(4mm, 4mm))\n";
    let head = if insulated.is_empty() {
        HEAD.replace(" { voltage: -375V .. 375V }", "")
    } else {
        HEAD.to_owned()
    };
    let world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"case\"\n")
        .file("main.zap", format!("{head}{insulated}{CONTEXT}"))
        .file("main.pcb.zap", format!("{block}{pcb}"));
    let world = ProjectWorld::new(world.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("main.zap").unwrap())
        .unwrap();
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    let analysis = build.analysis(Checks::All);
    let errors: Vec<String> = analysis
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.code.as_str() != "drc.unrouted")
        .map(|d| format!("{} {}", d.code.as_str(), d.message))
        .collect();
    assert_eq!(errors, Vec::<String>::new());
    build
}

/// The straight distance from the copper of `sig` to that of `line` on the same layer, in nanometres; `None` without `sig`.
fn gap(build: &Build) -> Option<i64> {
    const FAR: i64 = 100_000_000;
    let board = &build.layout().board;
    let of = |net: &str| -> Vec<&CopperItem> {
        let mut items = board.copper.iter();
        items.by_ref().filter(|c| c.net.as_deref() == Some(net)).collect()
    };
    // The outline of an area, or the middle of a track with half of its width.
    let pieces = |item: &CopperItem| -> (Vec<Prepared>, i64) {
        match &item.geometry {
            CopperGeometry::Area(shape) => (vec![Prepared::new(shape)], 0),
            CopperGeometry::Track { points, width } => {
                let lines = points.windows(2).map(|w: &[Point2]| Prepared::line(w[0], w[1]));
                (lines.collect(), width.0 / 2)
            }
        }
    };
    let mut least = None;
    for a in of("sig") {
        for b in of("line").into_iter().filter(|b| b.layer == a.layer) {
            let ((xs, half), (ys, other)) = (pieces(a), pieces(b));
            for (x, y) in xs.iter().flat_map(|x| ys.iter().map(move |y| (x, y))) {
                let (p, q) = x.closest(y, FAR).expect("on one board");
                let found = length_between(p, q) - half - other;
                least = Some(least.map_or(found, |l: i64| l.min(found)));
            }
        }
    }
    least
}

fn mm(v: f64) -> i64 {
    Nm(zap_base::num::round::round_f64_to_i64(v * 1e6).unwrap()).0
}

#[test]
fn the_router_goes_around_as_far_as_the_voltage_asks() {
    let pcb = "board_outline(rect(50mm, 40mm))\n\
        place(a, at: (-15mm, 0mm))\nplace(b, at: (15mm, 0mm))\n\
        route(all, width: 0.2mm, clearance: 0.2mm)\n";
    let kept = gap(&board(INSULATED, pcb)).expect("a route");
    assert!((mm(2.499)..mm(3.2)).contains(&kept), "{kept} nm");
    let without = gap(&board("", pcb)).expect("a route");
    assert!(without < mm(1.0), "{without} nm");
}

/// Between a slot and the edge of the board there is room for the clearance, not for the creepage distance.
#[test]
fn the_router_counts_a_slot() {
    let outline = |cut: &str| {
        format!(
            "board_outline(rect(50mm, 7.9mm, at: (0mm, 0.95mm)){cut})\n\
             place(a, at: (-20mm, 0mm))\nplace(b, at: (20mm, 0mm))\n\
             route(all, width: 0.2mm, clearance: 0.2mm)\n"
        )
    };
    let slot = " - slot(from: (-10mm, 3.5mm), to: (10mm, 3.5mm), width: 1mm)";
    let kept = gap(&board(INSULATED, &outline(slot))).expect("a route behind the slot");
    assert!((mm(1.499)..mm(2.5)).contains(&kept), "{kept} nm");
    // What is left is the copper at the two parts, 15 mm away.
    let closed = gap(&board(INSULATED, &outline(""))).expect("the ends");
    assert!(closed > mm(15.0), "{closed} nm");
}

#[test]
fn a_pour_keeps_what_the_voltage_asks() {
    let pcb = "board_outline(rect(50mm, 40mm))\n\
        place(a, at: (-15mm, 0mm))\nplace(b, at: (15mm, 0mm))\n\
        let pour = zone(sig, on: top, area: rect(46mm, 36mm))\n";
    let kept = gap(&board(INSULATED, pcb)).expect("a pour");
    assert!((mm(2.499)..mm(2.6)).contains(&kept), "{kept} nm");
    let without = gap(&board("", pcb)).expect("a pour");
    assert!(without < mm(1.0), "{without} nm");
}
