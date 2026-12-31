use std::sync::Arc;

use zap_base::num::{Angle, Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_lang::project::{ProjectWorld, stdlib};

use super::{Change, Kind, Nature, Subject, compare, point, turn};
use crate::{Build, BuildOptions};

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Pair {
  port x: Net
  port y: Net
  net m
  let up = Resistor(value: 4.7kΩ ± 1%) { a: x, b: m }
  let down = Resistor(value: 4.7kΩ ± 1%) { a: m, b: y }
}

board Main() {
  net a
  net b
  net c
  let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: b, b: c }
  let r3 = Resistor(value: 1kΩ ± 1%) { a: c, b: a }
  let pair = Pair() { x: a, y: b }
}
";

const LAYOUT: &str = "board_outline(rect(40mm, 30mm))
place(r1, at: (-12mm, 0mm))
place(r2, at: (12mm, 0mm))
place(r3, at: (0mm, 8mm))
place(pair.up, at: (0mm, -8mm))
place(pair.down, at: (6mm, -8mm))
";

fn build(main: &str, layout: &str) -> Build {
    let world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"p\"\n")
        .file("src/main.zap", main)
        .file("src/main.pcb.zap", layout)
        .build()
        .unwrap();
    let world = ProjectWorld::new(world, stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    let e = build.elaborated();
    assert!(
        e.elaborated && !e.diagnostics.has_errors(),
        "{:#?}",
        e.diagnostics
    );
    build
}

fn changes(main: &str, layout: &str) -> Vec<Change> {
    compare(&build(MAIN, LAYOUT), &build(main, layout))
}

/// `text` with `from`, which is in it, replaced.
fn with(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "{from}");
    text.replacen(from, to, 1)
}

fn of(changes: &[Change], subject: Subject) -> Vec<&Change> {
    changes.iter().filter(|c| c.subject == subject).collect()
}

fn detail<'a>(change: &'a Change, what: &str) -> (Option<&'a str>, Option<&'a str>) {
    let found = change.details.iter().find(|d| d.what == what);
    let found = found.unwrap_or_else(|| panic!("no `{what}` in {change:#?}"));
    (found.was.as_deref(), found.is.as_deref())
}

#[test]
fn what_only_moved_in_the_text_is_no_change() {
    let main = with(MAIN, "board Main", "// A comment.\n\nboard Main");
    let layout = with(LAYOUT, "place(r1", "\n// Another one.\nplace(r1");
    assert_eq!(changes(&main, &layout), []);
}

#[test]
fn a_value_is_electrical_and_a_line_of_the_parts_list() {
    let found = changes(
        &with(
            MAIN,
            "let r2 = Resistor(value: 1kΩ",
            "let r2 = Resistor(value: 2kΩ",
        ),
        LAYOUT,
    );
    let [part] = of(&found, Subject::Part)[..] else {
        panic!("{found:#?}")
    };
    assert_eq!((part.kind, part.nature), (Kind::Changed, Nature::Electrical));
    assert_eq!(part.name(), "r2");
    detail(part, "value");
    let bom = of(&found, Subject::Bom);
    assert_eq!(bom.len(), 2, "one line lost a part, another is new: {bom:#?}");
    let lost = bom.iter().find(|c| c.kind == Kind::Changed).unwrap();
    assert_eq!(detail(lost, "quantity"), (Some("3"), Some("2")));
    assert!(bom.iter().any(|c| c.kind == Kind::Added));
    assert!(of(&found, Subject::Net).is_empty() && of(&found, Subject::Placement).is_empty());
}

#[test]
fn a_part_that_is_stated_elsewhere_is_layout() {
    let found = changes(MAIN, &with(LAYOUT, "(0mm, 8mm)", "(2.5mm, 8mm)"));
    let [moved] = of(&found, Subject::Placement)[..] else {
        panic!("{found:#?}")
    };
    assert_eq!(
        (moved.kind, moved.nature, moved.name()),
        (Kind::Moved, Nature::Layout, "r3")
    );
    assert_eq!(
        detail(moved, "position"),
        (Some("(0mm, 8mm)"), Some("(2.5mm, 8mm)"))
    );
    assert!(found.iter().all(|c| c.nature >= Nature::Layout), "{found:#?}");
}

#[test]
fn a_part_that_the_solver_put_elsewhere_is_solved() {
    let layout = with(LAYOUT, "place(r3, at: (0mm, 8mm))\n", "near(r3, r1)\n");
    let moved = with(&layout, "(-12mm, 0mm)", "(-6mm, 0mm)");
    let found = compare(&build(MAIN, &layout), &build(MAIN, &moved));
    let nature = |name: &str| {
        let all = of(&found, Subject::Placement);
        all.iter().find(|c| c.name() == name).map(|c| c.nature)
    };
    assert_eq!(nature("r1"), Some(Nature::Layout), "{found:#?}");
    assert_eq!(nature("r3"), Some(Nature::Solved), "{found:#?}");
}

#[test]
fn a_net_tells_which_pins_joined_and_left() {
    let found = changes(&with(MAIN, "a: b, b: c }", "a: a, b: c }"), LAYOUT);
    let nets = of(&found, Subject::Net);
    let net = |name: &str| *nets.iter().find(|c| c.name() == name).unwrap();
    assert_eq!(nets.len(), 2, "{nets:#?}");
    assert_eq!(detail(net("a"), "pins_joined"), (None, Some("r2.a")));
    assert_eq!(detail(net("b"), "pins_left"), (Some("r2.a"), None));
    assert!(nets.iter().all(|c| c.nature == Nature::Electrical));
}

#[test]
fn a_net_with_another_name_is_no_other_circuit() {
    let main = with(MAIN, "net c\n", "net carry\n")
        .replace("b: c }", "b: carry }")
        .replace("a: c,", "a: carry,");
    let found = changes(&main, LAYOUT);
    let nets = of(&found, Subject::Net);
    assert_eq!(nets.len(), 1, "{found:#?}");
    assert_eq!(nets[0].nature, Nature::Naming);
    assert_eq!((nets[0].was.as_deref(), nets[0].name()), (Some("c"), "carry"));
}

#[test]
fn a_module_comes_with_all_its_parts_as_one_change() {
    let main = with(
        MAIN,
        "  let pair = Pair() { x: a, y: b }\n",
        "  let pair = Pair() { x: a, y: b }\n  let more = Pair() { x: b, y: c }\n",
    );
    let found = changes(&main, LAYOUT);
    // The parts after it have other designators now, which is no other circuit.
    let (parts, renumbered): (Vec<&Change>, Vec<&Change>) = of(&found, Subject::Part)
        .into_iter()
        .partition(|c| c.nature == Nature::Electrical);
    assert!(
        renumbered.iter().all(|c| c.nature == Nature::Naming),
        "{renumbered:#?}"
    );
    assert_eq!(parts.len(), 1, "{parts:#?}");
    assert_eq!((parts[0].kind, parts[0].name()), (Kind::Added, "more"));
    assert_eq!(detail(parts[0], "parts"), (None, Some("2")));
    // The other way round it is gone.
    let back = compare(&build(&main, LAYOUT), &build(MAIN, LAYOUT));
    let gone = of(&back, Subject::Part);
    let gone = gone.iter().find(|c| c.nature == Nature::Electrical).unwrap();
    assert_eq!((gone.kind, gone.name()), (Kind::Removed, "more"));
}

#[test]
fn the_outline_is_a_change_of_the_board() {
    let found = changes(MAIN, &with(LAYOUT, "rect(40mm, 30mm)", "rect(42mm, 30mm)"));
    let [board] = of(&found, Subject::Board)[..] else {
        panic!("{found:#?}")
    };
    assert_eq!(board.nature, Nature::Layout);
    assert_eq!(
        detail(board, "outline"),
        (Some("40mm × 30mm"), Some("42mm × 30mm"))
    );
}

#[test]
fn a_track_is_told_with_its_net_and_layer() {
    let layout = format!("{LAYOUT}track([r1.a, r3.b], width: 0.3mm)\n");
    let old = build(MAIN, LAYOUT);
    let new = build(MAIN, &layout);
    let found = compare(&old, &new);
    let copper = of(&found, Subject::Copper);
    assert_eq!(copper.len(), 1, "{found:#?}");
    assert_eq!(copper[0].name(), "a");
    assert_eq!(copper[0].nature, Nature::Layout);
    assert_eq!(copper[0].layers.len(), 1);
}

#[test]
fn lengths_and_turns_are_written_without_rounding() {
    let at = Point2::new(Nm(12_500_000), Nm(-1_000));
    assert_eq!(point(at), "(12.5mm, -0.001mm)");
    assert_eq!(turn(Angle(-90_000_000)), "270°");
    assert_eq!(turn(Angle(22_500_000)), "22.5°");
}

#[test]
fn a_board_laid_out_beside_another_is_the_one_it_is_by_itself() {
    let layout = format!("{LAYOUT}zone(a, on: top)\nzone(b, on: bottom)\n");
    let moved = with(&layout, "place(r3, at: (0mm, 8mm))", "place(r3, at: (2mm, 7mm))");
    let (new, old) = (build(MAIN, &moved), build(MAIN, &layout));
    old.layout_beside(&new);
    let by_itself = build(MAIN, &layout);
    assert!(!by_itself.layout().board.copper.is_empty());
    assert_eq!(old.layout().board, by_itself.layout().board);
    assert_ne!(old.layout().board, new.layout().board);
}
