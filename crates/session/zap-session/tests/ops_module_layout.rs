// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! "Move to module": the layout of one channel becomes that of its module, and every copy follows.

use std::sync::Arc;

use zap_base::world::{Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::Placements;
use zap_model::Path;
use zap_protocol::op::{Axis, LayoutStatement, ObjectPath, Operation, Side};
use zap_session::ops::{Project, apply_transaction, check_transaction};

const CHANNEL: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Channel() {
  port a: Net
  port b: Net

  let hi = Resistor(value: 10kΩ, package: Chip(I0603)) { a: a, b: b }
  let lo = Resistor(value: 10kΩ, package: Chip(I0603)) { a: b, b: a }
}
";

const MAIN: &str = "\
use std::units::*
use std::electrical::Net
use ./channel::Channel

board Main() {
  net a: [Net; 3]
  net b: [Net; 3]
  let ch: [Channel; 3] = Channel() { a: a, b: b }
}
";

const PCB: &str = "\
place(ch[0], at: (10mm, 5mm))
place(ch[1], at: (30mm, 5mm), rot: 90deg)
place(ch[2], at: (50mm, 5mm), mirror: y)
// The divider.
place(ch[0].hi, at: (0mm, 2mm))
place(ch[0].lo, at: (0mm, -2mm), rot: 180deg)
near(ch[0].hi, ch[0].lo, max: 5mm)
let mid = track([ch[0].hi.b, ch[0].lo.a], width: 0.3mm, path: [node(id: \"n\", at: (13mm, 5mm))])
let pour = copper(ch[0].a, on: top, shape: rect(1mm, 1mm, at: (8mm, 5mm)))
place(ch[1].hi, at: (0mm, 2mm))
place(ch[1].lo, at: (1mm, -2mm))
let mid1 = track([ch[1].hi.b, ch[1].lo.a], width: 0.3mm, path: [node(id: \"n\", at: (30mm, 8mm))])
near(ch[0].hi, ch[1].hi, max: 40mm)
";

fn project(pcb: &str) -> Project {
    let std = zap_lang::project::stdlib::embedded();
    let std: Vec<(String, String)> = std.into_iter().map(|(p, t)| (format!("std/{p}"), t)).collect();
    let mut all: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    all.push(("zap.toml", "[package]\n"));
    all.push(("channel.zap", CHANNEL));
    all.push(("main.zap", MAIN));
    all.push(("main.pcb.zap", pcb));
    Project::from_files(&all, "main.zap").unwrap()
}

fn text(p: &Project, path: &str) -> String {
    p.text(&VPath::new(path).unwrap()).unwrap_or_default()
}

fn moved(pcb: &str, instance: &str) -> Result<Project, zap_base::diag::Diagnostic> {
    let op = Operation::MoveToModule {
        instance: ObjectPath::parse(instance),
    };
    let old = project(pcb);
    let edits = apply_transaction(&old, &[op])?;
    old.with_edits(&edits)
}

#[test]
fn the_layout_of_one_channel_becomes_that_of_all() {
    let new = moved(PCB, "ch[0]").unwrap();
    assert_eq!(
        text(&new, "channel.pcb.zap"),
        "\
place(hi, at: (0mm, 2mm))
place(lo, at: (0mm, -2mm), rot: 180deg)
near(hi, lo, max: 5mm)
let mid = track([hi.b, lo.a], width: 0.3mm, path: [node(id: \"n\", at: (3mm, 0mm))])
let pour = copper(a, on: top, shape: translate(rect(1mm, 1mm, at: (8mm, 5mm)), by: (-10mm, -5mm)))
"
    );
    // What is about two channels stays, and what the second one said the same is gone.
    assert_eq!(
        text(&new, "main.pcb.zap"),
        "\
place(ch[0], at: (10mm, 5mm))
place(ch[1], at: (30mm, 5mm), rot: 90deg)
place(ch[2], at: (50mm, 5mm), mirror: y)
near(ch[0].hi, ch[1].hi, max: 40mm)
"
    );
    let main = text(&new, "main.zap");
    assert!(
        main.contains("override ch[1]#place@lo { at: (1mm, -2mm), rot: 0deg }"),
        "{main}"
    );
    assert!(!main.contains("#mid"), "it was the same in its own frame: {main}");
}

#[test]
fn what_would_mean_something_else_in_the_module_is_refused() {
    let refused = |pcb: &str, instance: &str| {
        let refused = moved(pcb, instance).unwrap_err();
        (refused.code.as_str(), refused.message)
    };
    let turned = "place(ch[0], at: (10mm, 5mm), rot: 90deg)\nalign([ch[0].hi, ch[0].lo], axis: x)\n";
    let (code, why) = refused(turned, "ch[0]");
    assert_eq!(code, "ops.not_movable");
    assert!(why.contains("axis"), "{why}");
    let (code, why) = refused("place(ch[0], at: (10mm, 5mm))\n", "ch[0]");
    assert_eq!(code, "ops.not_movable", "{why}");
    let computed = "place(ch[0], at: (10mm, 5mm))
let w = track([ch[0].hi.b, ch[0].lo.a], path: [node(id: \"n\", at: (2 * 3mm, 5mm))])
";
    assert_eq!(refused(computed, "ch[0]").0, "ops.not_movable");
    assert_eq!(refused(PCB, "ch[0].hi").0, "ops.indirect_path");
}

/// Moves a part of a copy on the board and gives the project after it; where the part lies then is what was asked.
fn dragged(p: &Project, instance: &str, at: (i64, i64), rot: i64) -> Project {
    let mut segments = vec!["Main".to_owned()];
    segments.extend(ObjectPath::parse(instance).segments);
    let op = Operation::SetPlacement {
        instance: ObjectPath::new(segments),
        x_nm: at.0,
        y_nm: at.1,
        rot_udeg: rot * 1_000_000,
        side: Side::Top,
        locked: false,
    };
    let new = p.with_edits(&apply_transaction(p, &[op]).unwrap()).unwrap();
    let root = new.world().resolve(&Root::Project, new.root()).unwrap();
    let build = Build::new(Arc::new(new.world().clone()), root, BuildOptions::default());
    let all = Placements::from_placed(&build.elaborated().placements);
    let placed = all.on_board(&Path::parse(instance).unwrap()).unwrap();
    assert_eq!(
        (placed.position.x.0, placed.position.y.0, placed.rotation.0),
        (at.0, at.1, rot * 1_000_000),
        "{instance}"
    );
    new
}

const COPIES: &str = "\
place(ch[0], at: (10mm, 5mm))
place(ch[1], at: (30mm, 5mm), rot: 90deg)
place(ch[2], at: (50mm, 5mm), mirror: y)
";

/// Whichever copy is under the pointer, the layout of the module changes and with it all copies.
#[test]
fn a_part_dragged_in_one_copy_moves_in_all() {
    let p = project(COPIES);
    let first = dragged(&p, "ch[0].hi", (10_000_000, 7_000_000), 0);
    assert_eq!(text(&first, "channel.pcb.zap"), "place(hi, at: (0mm, 2mm))\n");
    let turned = dragged(&first, "ch[1].hi", (27_000_000, 6_000_000), 90);
    assert_eq!(text(&turned, "channel.pcb.zap"), "place(hi, at: (1mm, 3mm))\n");
    let mirrored = dragged(&turned, "ch[2].hi", (52_000_000, 8_000_000), 180);
    let back = dragged(&mirrored, "ch[0].hi", (11_000_000, 8_000_000), 0);
    assert_eq!(text(&back, "channel.pcb.zap"), "place(hi, at: (1mm, 3mm))\n");
    assert_eq!(text(&back, "main.pcb.zap"), COPIES);
    assert_eq!(text(&back, "main.zap"), MAIN);
}

/// Before the move into the module the statements about one copy stand in the layout that uses it, and stay there.
#[test]
fn a_part_that_the_user_of_a_module_places_moves_there() {
    let p = project(&format!("{COPIES}place(ch[0].hi, at: (0mm, 2mm))\n"));
    let same = dragged(&p, "ch[0].hi", (10_000_000, 8_000_000), 0);
    let first = format!("{COPIES}place(ch[0].hi, at: (0mm, 3mm))\n");
    assert_eq!(text(&same, "main.pcb.zap"), first);
    let other = dragged(&same, "ch[1].hi", (28_000_000, 5_000_000), 90);
    assert_eq!(
        text(&other, "main.pcb.zap"),
        format!("{first}place(ch[1].hi, at: (0mm, 2mm))\n")
    );
    assert_eq!(text(&other, "channel.pcb.zap"), "");
}

/// A copy with an `override` of its own keeps it: moving that one is about that one.
#[test]
fn a_copy_that_is_overridden_moves_alone() {
    let p = moved(PCB, "ch[0]").unwrap();
    let new = dragged(&p, "ch[1].lo", (31_000_000, 5_000_000), 90);
    let main = text(&new, "main.zap");
    assert!(
        main.contains("override ch[1]#place@lo { at: (0mm, -1mm), rot: 0deg }"),
        "{main}"
    );
    assert_eq!(text(&new, "channel.pcb.zap"), text(&p, "channel.pcb.zap"));
}

/// States a relation in the layout of the root and gives the layouts of the module and of the root.
fn related(p: &Project, statement: LayoutStatement) -> (String, String) {
    let op = Operation::SetLayout {
        in_component: Some("Main".to_owned()),
        replace: None,
        statement,
    };
    let new = p.with_edits(&apply_transaction(p, &[op]).unwrap()).unwrap();
    (text(&new, "channel.pcb.zap"), text(&new, "main.pcb.zap"))
}

fn parts_of(copy: &str) -> Vec<String> {
    ["hi", "lo"].map(|part| format!("{copy}.{part}")).to_vec()
}

/// An alignment or a row of parts of one copy holds in all: as it looks from the frame of that copy.
#[test]
fn a_relation_inside_one_copy_is_stated_in_the_module() {
    let p = project(COPIES);
    let same = |copy: &str, axis: Axis| {
        let anchors = parts_of(copy);
        related(&p, LayoutStatement::Align { axis, anchors })
    };
    let row = |copy: &str, column: bool| {
        related(
            &p,
            LayoutStatement::Pattern {
                parts: parts_of(copy),
                column,
                pitch_nm: 3_000_000,
            },
        )
    };
    for (what, (module, user), expected) in [
        ("same x", same("ch[0]", Axis::X), "align([hi, lo], axis: y)\n"),
        (
            "same x, turned",
            same("ch[1]", Axis::X),
            "align([hi, lo], axis: x)\n",
        ),
        (
            "same x, mirrored",
            same("ch[2]", Axis::X),
            "align([hi, lo], axis: y)\n",
        ),
        (
            "row",
            row("ch[0]", false),
            "align([hi, lo], shape: row, pitch: 3mm)\n",
        ),
        (
            "row, turned",
            row("ch[1]", false),
            "align([hi, lo], shape: column, pitch: 3mm)\n",
        ),
        (
            "row, mirrored",
            row("ch[2]", false),
            "align([lo, hi], shape: row, pitch: 3mm)\n",
        ),
        (
            "column",
            row("ch[0]", true),
            "align([hi, lo], shape: column, pitch: 3mm)\n",
        ),
        (
            "column, turned",
            row("ch[1]", true),
            "align([lo, hi], shape: row, pitch: 3mm)\n",
        ),
        (
            "column, mirrored",
            row("ch[2]", true),
            "align([hi, lo], shape: column, pitch: 3mm)\n",
        ),
    ] {
        assert_eq!(module, expected, "{what}");
        assert_eq!(user, COPIES, "{what}");
    }
}

/// A part moves away from its copies only with a word about it.
#[test]
fn aligning_across_copies_says_that_one_part_moves_alone() {
    let p = moved(PCB, "ch[0]").unwrap();
    let op = |anchors: Vec<String>| Operation::SetLayout {
        in_component: Some("Main".to_owned()),
        replace: None,
        statement: LayoutStatement::Align {
            axis: Axis::Y,
            anchors,
        },
    };
    let across = vec!["ch[0].hi".to_owned(), "ch[1].hi".to_owned()];
    let report = check_transaction(&p, &[op(across)]).unwrap();
    let notes: Vec<String> = report
        .notes
        .iter()
        .map(|n| format!("{} {}", n.code, n.message))
        .collect();
    assert_eq!(
        notes,
        ["ops.moves_alone only `ch[1].hi` moves: the other copies of `ch[1]` stay as they are"]
    );
    let inside = check_transaction(&p, &[op(parts_of("ch[0]"))]).unwrap();
    assert!(inside.notes.is_empty(), "{:?}", inside.notes);
}

/// What the user of the module places, or relates across copies, is said there.
#[test]
fn a_relation_that_the_module_cannot_hold_stays_with_its_user() {
    let align = |anchors: Vec<String>| LayoutStatement::Align {
        axis: Axis::Y,
        anchors,
    };
    let own = format!("{COPIES}place(ch[0].hi, at: (0mm, 2mm))\n");
    let (module, user) = related(&project(&own), align(parts_of("ch[0]")));
    assert_eq!(module, "");
    assert!(user.contains("align([ch[0].hi, ch[0].lo], axis: x)"), "{user}");
    let across = vec!["ch[0].hi".to_owned(), "ch[1].hi".to_owned()];
    let (module, user) = related(&project(COPIES), align(across));
    assert_eq!(module, "");
    assert!(user.contains("align([ch[0].hi, ch[1].hi], axis: x)"), "{user}");
}

#[test]
fn one_call_for_every_copy_is_said_once_in_the_module() {
    let pcb = "place(ch, at: axis(n: 3, pitch: 12mm))\nplace(ch.hi, at: (0mm, 2mm))\n";
    let new = moved(pcb, "ch[1]").unwrap();
    assert_eq!(text(&new, "channel.pcb.zap"), "place(hi, at: (0mm, 2mm))\n");
    assert_eq!(
        text(&new, "main.pcb.zap"),
        "place(ch, at: axis(n: 3, pitch: 12mm))\n"
    );
}
