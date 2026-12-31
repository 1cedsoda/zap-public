use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Diagnostic;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_solvers::board::pinned::{Solve, Wanted};
use zap_solvers::solver::{PinFile, State};

use super::PinWrite;
use crate::{Build, BuildOptions, Checks};

const MAIN: &str = "use std::units::*
use std::passive::Resistor

board Main() {
  net a
  net b
  net c
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: b, b: c }
  let r3 = Resistor(value: 1kΩ ± 1%) { a: c, b: a }
}
";

const LAYOUT: &str = "board_outline(rect(40mm, 30mm))
place(r1, at: (-12mm, 0mm))
place(r2, at: (12mm, 0mm))
near(r3, r1.b, max: 6mm)
route(all)
";

const CONTEXTS: &str = "use std::build::*
use ./main::Main
context Default { root: Main() }
context Lab extends Default { quantity: 3 }
context Still extends Default { allow: Frozen }
";

type Files = BTreeMap<String, String>;

fn project() -> Files {
    [
        ("zap.toml", "[package]\nname = \"three\"\n"),
        ("src/main.zap", MAIN),
        ("src/main.pcb.zap", LAYOUT),
        ("src/contexts.zap", CONTEXTS),
    ]
    .map(|(path, text)| (path.to_owned(), text.to_owned()))
    .into()
}

fn build(files: &Files, context: &str, solve: Solve) -> Build {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file(path.clone(), text.clone());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let options = BuildOptions {
        context: Some(context.to_owned()),
        solve,
        ..BuildOptions::default()
    };
    let build = Build::new(Arc::new(world), root, options);
    let e = build.elaborated();
    assert!(
        e.elaborated && !e.diagnostics.has_errors(),
        "{:#?}",
        e.diagnostics
    );
    build
}

fn all() -> Solve {
    Solve {
        place: Some(Wanted::default()),
        route: Some(Wanted::default()),
        arrange: None,
        designators: Some(Wanted::default()),
        panel: Some(Wanted::default()),
        gap: false,
        read: false,
    }
}

fn keep(files: &mut Files, writes: Vec<PinWrite>) {
    files.extend(writes.into_iter().map(|w| (w.path, w.text)));
}

/// Keeps what a build with `wanted` finds.
fn solve(files: &mut Files, context: &str, wanted: Solve) {
    let writes = build(files, context, wanted).pin_writes();
    keep(files, writes);
}

/// The pin findings of a build that solves nothing it is not asked for, with whether each is an error.
fn told(files: &Files, context: &str) -> Vec<(String, bool)> {
    let build = build(files, context, Solve::default());
    let found = &build.analysis(Checks::All).diagnostics;
    found
        .iter()
        .filter(|d| d.code.as_str().starts_with("pin."))
        .map(|d| (d.code.as_str().to_owned(), d.is_error()))
        .collect()
}

fn moved(files: &Files) -> Files {
    let mut files = files.clone();
    let layout = files.get_mut("src/main.pcb.zap").unwrap();
    *layout = layout.replace("(12mm, 0mm)", "(12mm, 5mm)");
    files
}

fn claims(files: &Files, path: &str) -> Vec<Vec<String>> {
    let file = PinFile::from_text(&files[path]).unwrap();
    file.claims()
        .iter()
        .map(|c| c.used_by.iter().cloned().collect())
        .collect()
}

#[test]
fn contexts_that_build_the_same_board_share_its_pins() {
    let mut files = project();
    let first = build(&files, "Default", all()).pin_writes();
    let paths: Vec<&str> = first.iter().map(|w| w.path.as_str()).collect();
    let numbers = "zap.lock/designators/Main.print.toml";
    let board = ["zap.lock/place/Main.toml", "zap.lock/route/Main.toml"];
    assert_eq!(paths, [numbers, board[0], board[1]]);
    keep(&mut files, first);

    let lab = build(&files, "Lab", all());
    let pinned = lab.layout().pinned.as_ref().unwrap();
    assert_eq!(
        (pinned.place.state, pinned.route.state),
        (State::Reused, State::Reused)
    );
    keep(&mut files, lab.pin_writes());
    for path in [numbers, board[0], board[1]] {
        assert_eq!(claims(&files, path), [["Default", "Lab"]], "{path}");
    }
    assert!(build(&files, "Lab", all()).pin_writes().is_empty());
    assert_eq!(told(&files, "Lab"), []);
}

#[test]
fn a_build_that_nobody_asked_to_route_reads_the_pins_only() {
    let mut files = project();
    // Nothing is pinned: the board is laid out all the same, and only what runs by itself may be kept.
    let quiet = build(&files, "Default", Solve::default());
    let paths: Vec<String> = quiet.pin_writes().into_iter().map(|w| w.path).collect();
    let numbers = "zap.lock/designators/Main.print.toml";
    assert_eq!(paths, [numbers, "zap.lock/place/Main.toml"]);
    assert_eq!(told(&files, "Default"), [("pin.missing".to_owned(), false)]);

    solve(&mut files, "Default", all());
    let files = moved(&files);
    assert_eq!(told(&files, "Default"), [("pin.stale".to_owned(), false)]);
    let stale = build(&files, "Default", Solve::default());
    assert!(stale.pin_writes().iter().all(|w| w.path.contains("/place/")));
}

#[test]
fn a_frozen_context_takes_pins_and_makes_none() {
    let mut files = project();
    let frozen = |files: &Files| told(files, "Still");
    let unpinned = frozen(&files);
    assert!(!unpinned.is_empty() && unpinned.iter().all(|(code, error)| code == "pin.stale" && *error));
    assert!(build(&files, "Still", all()).pin_writes().is_empty());

    solve(&mut files, "Default", all());
    assert_eq!(frozen(&files), []);
    let changed = frozen(&moved(&files));
    assert!(changed.contains(&("pin.stale".to_owned(), true)), "{changed:?}");
}

#[test]
fn a_context_with_another_result_than_the_one_it_extends_is_told() {
    let mut files = project();
    solve(&mut files, "Default", all());
    // `Lab` alone was solved again after the change.
    let mut files = moved(&files);
    solve(&mut files, "Lab", all());
    assert_eq!(claims(&files, "zap.lock/route/Main.toml").len(), 2);
    let diverged = ("pin.diverged".to_owned(), false);
    assert!(told(&files, "Lab").contains(&diverged));
    solve(&mut files, "Default", all());
    assert_eq!(told(&files, "Lab"), []);
}

/// An editor writes what runs by itself and a command does not: both say the same of it.
#[test]
fn a_result_that_nobody_kept_yet_is_told_as_if_it_were() {
    let mut files = project();
    solve(&mut files, "Default", all());
    solve(&mut files, "Lab", all());
    let layout = files.get_mut("src/main.pcb.zap").unwrap();
    *layout = layout.replace("near(r3, r1.b, max: 6mm)", "near(r3, r2.a, max: 3mm)");
    let command = told(&files, "Lab");
    assert!(
        command.contains(&("pin.diverged".to_owned(), false)),
        "{command:?}"
    );
    solve(&mut files, "Lab", Solve::default());
    assert_eq!(told(&files, "Lab"), command);
}

#[test]
fn a_pin_file_nobody_can_read_is_told_and_left_alone() {
    let mut files = project();
    solve(&mut files, "Default", all());
    files.insert("zap.lock/route/Main.toml".to_owned(), "<<<<<<< ours\n".to_owned());
    let open = build(&files, "Default", all());
    let codes: Vec<&str> = open.pin_findings().iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["lock.unreadable"]);
    assert!(open.pin_writes().is_empty());
    let fresh = Solve {
        route: Some(Wanted {
            fresh: true,
            ..Wanted::default()
        }),
        ..Solve::default()
    };
    solve(&mut files, "Default", fresh);
    assert_eq!(told(&files, "Default"), []);
}

#[test]
fn a_renamed_part_keeps_its_place_and_wires() {
    let mut files = project();
    solve(&mut files, "Default", all());
    let before = files.clone();
    // `r1` came first in the names of its wires, `z1` comes last.
    for (path, text) in [("src/main.zap", MAIN), ("src/main.pcb.zap", LAYOUT)] {
        files.insert(path.to_owned(), text.replace("r1", "z1").replace("r3", "a3"));
    }
    let main = files.get_mut("src/main.zap").unwrap();
    *main = main.replace("  net a\n", "  net a\n  moved r1 -> z1\n  moved r3 -> a3\n");
    let codes = |files: &Files| -> BTreeSet<String> {
        let build = build(files, "Default", Solve::default());
        let found = &build.analysis(Checks::All).diagnostics;
        let codes = found.iter().map(|d| d.code.as_str().to_owned());
        codes
            .filter(|c| c.starts_with("pin.") || c.starts_with("moved."))
            .collect()
    };
    let copper = |files: &Files| {
        let build = build(files, "Default", Solve::default());
        let copper = &build.layout().board.copper;
        let either_way = |c: &CopperItem| match &c.geometry {
            CopperGeometry::Track { points, width } => {
                let back = points.iter().rev().copied().collect();
                format!("{:?} {width:?}", points.clone().min(back))
            }
            other => format!("{other:?}"),
        };
        let mut out: Vec<String> = copper.iter().map(either_way).collect();
        out.sort();
        out
    };
    assert_eq!(codes(&files), BTreeSet::from(["pin.stale".to_owned()]));
    solve(&mut files, "Default", all());
    assert_eq!(copper(&files), copper(&before));
    assert_eq!(codes(&files), BTreeSet::from(["moved.stale".to_owned()]));
}

#[test]
fn the_pins_of_an_earlier_state_bring_its_board_back() {
    let mut files = project();
    solve(&mut files, "Default", all());
    let first = files.clone();
    let mut later = moved(&files);
    solve(&mut later, "Default", all());
    let route = "zap.lock/route/Main.toml";
    assert_ne!(later[route], first[route]);
    let copper = |files: &Files| {
        build(files, "Still", Solve::default())
            .layout()
            .board
            .copper
            .clone()
    };
    let before = copper(&first);

    // Everything taken back, the context that allows no change included.
    for path in ["src/main.pcb.zap", "zap.lock/place/Main.toml", route] {
        later.insert(path.to_owned(), first[path].clone());
    }
    assert_eq!(copper(&later), before);
    assert_eq!(told(&later, "Still"), []);

    // The routes alone, on the board of today: what still fits is used, and nothing is made up.
    let mut routes = moved(&files);
    routes.insert(route.to_owned(), first[route].clone());
    let build = build(&routes, "Default", Solve::default());
    let state = &build.layout().pinned.as_ref().unwrap().route;
    assert_eq!(state.state, State::Stale);
    assert!(!state.conflicts.is_empty() && state.conflicts.len() < state.items);
}

/// A build that shows what there is, for a fab: its rules look for open nets too.
fn read(files: &Files) -> Build {
    let options = |build: &Build| BuildOptions {
        solve: Solve {
            read: true,
            ..Solve::default()
        },
        target: zap_geom::layers::fab::profile("JlcpcbStandard2L"),
        ..build.options().clone()
    };
    let plain = build(files, "Default", Solve::default());
    Build::new(plain.files().clone(), plain.root(), options(&plain))
}

/// What is said of the copper: the codes, each as often as it is a finding.
fn of_copper(build: &Build) -> Vec<String> {
    let found = &build.analysis(Checks::All).diagnostics;
    let codes = found.iter().map(|d| d.code.as_str().to_owned());
    let mut out: Vec<String> = codes
        .filter(|c| {
            ["pin.", "route.", "drc.unrouted"]
                .iter()
                .any(|p| c.starts_with(p))
        })
        .collect();
    out.sort();
    out
}

fn with_layout(text: &str) -> Files {
    let mut files = project();
    let layout = files.get_mut("src/main.pcb.zap").unwrap();
    *layout = layout.replace("route(all)\n", text);
    files
}

#[test]
fn a_board_nobody_has_routed_is_one_finding_and_is_not_routed() {
    // The stated track is measured all the same; one that still waits for its wire is not.
    let files = with_layout(
        "let there = track([r1.b, r2.a], width: 0.2mm, path: [manual])
let open = track([r2.b, r3.a], width: 0.2mm)
tune(there, to: 5mm)
tune(open, to: 5mm)
route(all)
",
    );
    let read = read(&files);
    assert_eq!(of_copper(&read), ["pin.missing", "route.tune"]);
    let found = &read.analysis(Checks::All).diagnostics;
    let missing = found.iter().find(|d| d.code.as_str() == "pin.missing").unwrap();
    assert!(missing.message.contains("2 connections wait"), "{missing:?}");
    let layout = read.layout();
    assert_eq!(layout.pinned.as_ref().unwrap().route.state, State::Open);
    let tracks = layout.board.copper.iter();
    let tracks = tracks.filter(|c| matches!(c.geometry, CopperGeometry::Track { .. }));
    assert_eq!(tracks.count(), 1, "the router was not asked");

    // Without the option the router says what it would do, and that nobody asked for it.
    let shown = build(&files, "Default", Solve::default());
    assert_eq!(
        shown.layout().pinned.as_ref().unwrap().route.state,
        State::Provisional
    );
    assert!(of_copper(&shown).contains(&"pin.missing".to_owned()));
}

#[test]
fn a_waived_or_denied_open_net_is_still_told_apart() {
    let mut files = project();
    let manifest = files.get_mut("zap.toml").unwrap();
    manifest.push_str("[lints]\n\"drc.unrouted\" = \"deny\"\n");
    let read = read(&files);
    let found = &read.analysis(Checks::All).diagnostics;
    let denied = found.iter().filter(|d| d.code.as_str() == "drc.unrouted");
    assert!(denied.clone().count() > 0 && denied.clone().all(Diagnostic::is_error));
}

#[test]
fn what_the_router_could_not_reach_is_read_from_the_pins() {
    let mut files = with_layout(
        "let wall = keepout(rect(2mm, 30mm, at: (0mm, 0mm)), on: [top, bottom], of: copper)
route(all)
",
    );
    solve(&mut files, "Default", all());
    // For the same rules as it was solved for: a target has its own.
    let only_read = Solve {
        read: true,
        ..Solve::default()
    };
    let read = build(&files, "Default", only_read);
    assert_eq!(read.layout().pinned.as_ref().unwrap().route.state, State::Reused);
    let said = of_copper(&read);
    assert!(said.contains(&"route.unrouted".to_owned()), "{said:?}");
    assert!(!said.iter().any(|c| c.starts_with("pin.")), "{said:?}");
    // The background job of the editor has the same.
    let late = read.rule_findings().found;
    let late: Vec<&str> = late.iter().map(|d| d.code.as_str()).collect();
    assert!(late.contains(&"route.unrouted"), "{late:?}");
}

#[test]
fn the_checks_an_edit_waits_for_lay_out_no_board() {
    let build = build(&project(), "Default", Solve::default());
    for checks in [Checks::Program, Checks::Footprints, Checks::Edit, Checks::Design] {
        build.analysis(checks);
        assert!(build.laid_out().is_none(), "{checks:?}");
    }
    assert!(build.checks_board());
}
