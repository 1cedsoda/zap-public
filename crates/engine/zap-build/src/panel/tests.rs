use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::Angle;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_model::Path;
use zap_solvers::board::pinned::{Solve, Wanted};
use zap_solvers::solver::State;

use crate::{Build, BuildOptions, Checks};

const MAIN: &str = "use std::units::*
use std::passive::Resistor

board Main() {
  net a
  net b
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: b, b: a }
}
";
const LAYOUT: &str = "board_outline(rect(40mm, 30mm))
place(r1, at: (-12mm, 0mm))
near(r2, r1.b, max: 6mm)
route(all)
";
const SMALL: &str = "use std::units::*
use std::passive::Resistor

board Small() {
  net a
  net b
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
}
";
const SMALL_LAYOUT: &str = "board_outline(rect(20mm, 24mm))
place(r1, at: (0mm, 0mm))
";
const CONTEXTS: &str = "use std::build::*
use std::panel::Panel
use ./main::Main
use ./small::Small
context Default { root: Main() }
context Pair { root: Panel(of: [Main], array: (2, 1)) }
context Both { root: Panel(of: [Main, Small], array: (2, 2)) }
context Free { root: Panel(of: [Main], most: 4) }
context Unlike { root: Panel(of: [Main, Small], array: (2, 1), by: score) }
";

type Files = BTreeMap<String, String>;

fn project() -> Files {
    [
        ("zap.toml", "[package]\nname = \"two\"\n"),
        ("src/main.zap", MAIN),
        ("src/main.pcb.zap", LAYOUT),
        ("src/small.zap", SMALL),
        ("src/small.pcb.zap", SMALL_LAYOUT),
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
    let main = VPath::new("src/main.zap").unwrap();
    let root = world.resolve(&Root::Project, &main).unwrap();
    let options = BuildOptions {
        context: Some(context.to_owned()),
        solve,
        ..BuildOptions::default()
    };
    let build = Build::new(Arc::new(world), root, options);
    let found = &build.elaborated().diagnostics;
    assert!(!found.has_errors(), "{found:#?}");
    build
}

fn all() -> Solve {
    Solve {
        place: Some(Wanted::default()),
        route: Some(Wanted::default()),
        panel: Some(Wanted::default()),
        ..Solve::default()
    }
}

/// Solves everything open and keeps the pins.
fn solve(files: &mut Files, context: &str) {
    let writes = build(files, context, all()).pin_writes();
    files.extend(writes.into_iter().map(|w| (w.path, w.text)));
}

fn path(text: &str) -> Path {
    Path::parse(text).unwrap()
}

/// How one part lies to another on a board of the panel, as that board sees it.
fn apart(build: &Build, board: &str, from: &str, to: &str) -> (i64, i64) {
    let placements = &build.layout().board.placements;
    let of = |part: &str| {
        let at = path(&format!("{board}.{part}"));
        placements.world(&at).unwrap().frame.translation
    };
    let (from, to) = (of(from), of(to));
    let turn = placements.frame(&path(board)).unwrap().rotation;
    unturned((to.x.0 - from.x.0, to.y.0 - from.y.0), turn)
}

/// What became `(x, y)` on a board that is turned by a quarter or not at all, as it was before.
fn unturned((x, y): (i64, i64), turn: Angle) -> (i64, i64) {
    match turn.0.rem_euclid(Angle::FULL_TURN.0) {
        0 => (x, y),
        90_000_000 => (y, -x),
        other => panic!("turned by {other}"),
    }
}

#[test]
fn every_copy_is_the_board_as_it_is_alone() {
    let mut files = project();
    solve(&mut files, "Default");
    let alone = build(&files, "Default", Solve::default());
    let panel = build(&files, "Pair", Solve::default());
    let near = {
        let of = |at: &str| {
            let world = alone.layout().board.placements.world(&path(at)).unwrap();
            world.frame.translation
        };
        (of("r2").x.0 - of("r1").x.0, of("r2").y.0 - of("r1").y.0)
    };
    for board in ["board[(0, 0)]", "board[(1, 0)]"] {
        assert_eq!(apart(&panel, board, "r1", "r2"), near, "{board}");
    }
    // The wires come along, twice.
    let wires = |b: &Build| b.layout().board.copper.len();
    assert!(wires(&alone) > 0);
    assert_eq!(wires(&panel), 2 * wires(&alone));
    // The pins are those of the board, and nothing of them is asked for again.
    let (_, outcomes) = panel.board_outcomes().remove(0);
    assert_eq!(
        (outcomes.place.state, outcomes.route.state),
        (State::Reused, State::Reused)
    );
}

#[test]
fn an_edit_of_the_board_reaches_all_copies() {
    let mut files = project();
    solve(&mut files, "Pair");
    let before = build(&files, "Pair", Solve::default());
    let layout = files.get_mut("src/main.pcb.zap").unwrap();
    *layout = layout.replace("(-12mm, 0mm)", "(-10mm, 3mm)");
    let after = build(&files, "Pair", Solve::default());
    let at = |b: &Build, board: &str| {
        let r1 = path(&format!("{board}.r1"));
        b.layout().board.placements.world(&r1).unwrap().frame.translation
    };
    for board in ["board[(0, 0)]", "board[(1, 0)]"] {
        let (from, to) = (at(&before, board), at(&after, board));
        let placements = &after.layout().board.placements;
        let turn = placements.frame(&path(board)).unwrap().rotation;
        let moved = unturned((to.x.0 - from.x.0, to.y.0 - from.y.0), turn);
        assert_eq!(moved, (2_000_000, 3_000_000), "{board}");
    }
}

#[test]
fn the_array_is_pinned_and_a_build_keeps_it() {
    let mut files = project();
    solve(&mut files, "Free");
    assert!(files.contains_key("zap.lock/panel/Panel.toml"));
    let again = build(&files, "Free", Solve::default());
    assert_eq!(again.panel_outcome().unwrap().state, State::Reused);
    let copies = again.boards_per_panel();
    assert!(
        matches!(&copies[..], [(name, 1..=4)] if name == "Main"),
        "{copies:?}"
    );
}

#[test]
fn two_designs_share_a_panel() {
    let both = build(&project(), "Both", all());
    assert_eq!(
        both.boards_per_panel(),
        [("Main".to_owned(), 2), ("Small".to_owned(), 2)]
    );
}

#[test]
fn what_cannot_be_scored_is_told() {
    let build = build(&project(), "Unlike", all());
    let found = &build.analysis(Checks::All).diagnostics;
    let told: Vec<_> = found
        .iter()
        .filter(|d| d.code.as_str() == "panel.unsolved")
        .collect();
    let [told] = &told[..] else {
        panic!("{told:?}");
    };
    assert!(told.is_error() && told.message.contains("V-score"), "{told:?}");
}
