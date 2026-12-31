// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Both stackups of `examples/hdi-flex` from the command line to the drill files: no finding, and one Excellon file
//! per span and process, as `spec/boards/hdi-flex` keeps them.

use crate::common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use common::{Run, project, zap};

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn hdi_flex(name: &str) -> PathBuf {
    let from = repository().join("examples/hdi-flex");
    let names = [
        "zap.toml",
        "src/main.zap",
        "src/main.pcb.zap",
        "src/contexts.zap",
        "zap.lock/arrange/Main.toml",
        "zap.lock/designators/Main.print.toml",
        "zap.lock/route/Main.toml",
    ];
    let files = names.map(|n| (n, fs::read_to_string(from.join(n)).unwrap()));
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    project(name, &files)
}

fn run(dir: &Path, args: &[&str]) -> Run {
    let run = zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    run
}

/// The drill files of a folder by name.
fn drills(dir: &Path) -> BTreeMap<String, String> {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    entries
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "drl"))
        .map(|p| {
            let name = p.file_name().unwrap().to_str().unwrap().to_owned();
            (name, fs::read_to_string(&p).unwrap())
        })
        .collect()
}

/// No finding but the one that says which limits of the fab nobody compared: these profiles have some; and the one that
/// names the nets without a known voltage, which a board of a few volts may have.
fn assert_clean(out: &str) {
    let findings: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with('{'))
        .filter(|l| !l.contains("\"code\":\"fab.unverified\"") && !l.contains("\"code\":\"spacing.unknown\""))
        .collect();
    assert!(findings.is_empty(), "{findings:#?}");
}
/// Checks, exports and compares one context; `spans` are the X2 functions of its drill files.
fn makes(context: &str, spans: &[(&str, &str)]) {
    let dir = hdi_flex(&format!("spans-{context}"));
    let checked = run(&dir, &["check", "--context", context, "--message-format", "json"]);
    assert_clean(&checked.out);
    run(&dir, &["export", "--context", context]);
    let made = drills(&dir.join("out").join(context).join("fab"));
    let functions: Vec<(&str, &str)> = made
        .iter()
        .map(|(name, text)| {
            let function = text
                .lines()
                .find_map(|l| l.split_once(".FileFunction,").map(|(_, f)| f));
            (name.as_str(), function.expect("a file function"))
        })
        .collect();
    assert_eq!(functions, spans, "{context}");
    let kept = drills(
        &repository()
            .join("spec/boards/hdi-flex-2")
            .join(context)
            .join("fab"),
    );
    let names = |of: &BTreeMap<String, String>| of.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&made), names(&kept), "{context}");
    for (name, text) in &made {
        assert!(*text == kept[name], "{context}: {name} differs");
    }
}

#[test]
fn the_board_around_a_flexible_core_has_a_drill_file_per_span() {
    makes(
        "Folded",
        &[
            ("hdi-flex-Laser-1-2.drl", "Plated,1,2,Blind"),
            ("hdi-flex-PTH-3-4.drl", "Plated,3,4,Buried"),
            ("hdi-flex-PTH.drl", "Plated,1,6,PTH"),
        ],
    );
}

#[test]
fn the_rigid_board_has_a_drill_file_per_span() {
    makes(
        "Flat",
        &[
            ("hdi-flex-Laser-1-2.drl", "Plated,1,2,Blind"),
            ("hdi-flex-PTH.drl", "Plated,1,6,PTH"),
        ],
    );
}

const TAIL: &str = "use std::units::*
use std::electrical::Net
use std::fab::MulticbRigidFlex
use std::package::*
use std::passive::Resistor

board Main() {
  port a: Net
  port b: Net
  let r: [Resistor; 3] = Resistor(value: 1kΩ, package: Chip(I0402)) { a: a, b: b }
}

context Default {
  root: Main()
  target: MulticbRigidFlex
}
";

/// The way from `r[2]` to the tail leads round the inner corner of the outline, and `r[1]` is below the tail.
const TAIL_LAYOUT: &str = "let main = rect(20mm, 20mm, at: (10mm, 10mm))
let tail = rect(40mm, 4mm, at: (40mm, 10mm))
board_outline(main + tail)
stackup_region(RigidFlex6(), area: main)
let flex = stackup_region(Flex2(), area: tail, layers: {\"L1\": \"L3\", \"L2\": \"L4\"})
place(r[0], at: (30mm, 10mm))
place(r[1], at: (50mm, 10mm), side: bottom)
place(r[2], at: (17mm, 3mm))
route(all)
";

#[test]
fn the_router_drills_the_tail_and_keeps_the_gap_of_the_fab_to_the_edge() {
    let manifest = "[package]\nname = \"tail\"\n";
    let files = [
        ("zap.toml", manifest),
        ("src/main.zap", TAIL),
        ("src/main.pcb.zap", TAIL_LAYOUT),
    ];
    let dir = project("spans-tail", &files);
    run(&dir, &["solve"]);
    let checked = run(&dir, &["check", "--deny-warnings", "--message-format", "json"]);
    assert_clean(&checked.out);
    run(&dir, &["export"]);
    let made = drills(&dir.join("out/fab"));
    let names: Vec<&str> = made.keys().map(String::as_str).collect();
    assert_eq!(names, ["tail-PTH-3-4.drl", "tail-PTH.drl"]);
}
