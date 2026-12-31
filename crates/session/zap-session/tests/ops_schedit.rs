// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The schematic editing operations over the real std: an RC filter built from an empty project one
//! operation at a time (as the editor's tools send them), every step validated, the result elaborated;
//! renames, removals, wires, labels and `nc` marks across the design and the schematic file; undo and redo.

use std::collections::BTreeSet;

use zap_base::world::VPath;
use zap_protocol::op::{ObjectPath, Operation};
use zap_session::ops::{Project, Session, apply};
use zap_session::rights::Actor;

use crate::designs::{self, project};

const EMPTY: &str = "module Main() {\n}\n";

/// The RC filter as a person writes it: what the operations of [`rc_ops`] must produce.
const RC_MAIN: &str = "\
use std::units::*
use std::passive::{ Resistor, Capacitor }
use std::electrical::Net

module Main() {
  net vin: Net
  net vout: Net
  net gnd: Net

  let r1 = Resistor(value: 1kΩ)
  let c1 = Capacitor(value: 100nF)
  connect vin, r1.a
  connect r1.b, c1.a
  connect vout, r1.b
  connect c1.b, gnd
}
";

const RC_SCH: &str = "\
place(r1, at: (20mm, 30mm))
place(c1, at: (40mm, 25mm), rot: 90deg)
wire(r1.b, to: c1.a, via: [(30mm, 30mm)])
label(vout, style: output)
label(gnd, style: ground)
";

fn vp(s: &str) -> VPath {
    VPath::new(s).unwrap()
}

fn main_comp() -> Option<String> {
    Some("Main".into())
}

fn rc_ops() -> Vec<Operation> {
    let connect = |a: &str, b: &str| Operation::Connect {
        a: a.into(),
        b: b.into(),
        in_component: main_comp(),
    };
    let net = |n: &str| Operation::AddPort {
        name: n.into(),
        type_text: "Net".into(),
        net: true,
        in_component: main_comp(),
    };
    vec![
        Operation::AddImport {
            path: "std::units::*".into(),
            in_component: None,
        },
        Operation::AddInstance {
            component: "std::passive::Resistor".into(),
            name: "r1".into(),
            args: vec![("value".into(), "1kΩ".into())],
            in_component: main_comp(),
        },
        Operation::SetSymbolPlacement {
            instance: ObjectPath::parse("Main.r1"),
            x_nm: 20_000_000,
            y_nm: 30_000_000,
            rot_udeg: None,
            mirror: false,
        },
        Operation::AddInstance {
            component: "std::passive::Capacitor".into(),
            name: "c1".into(),
            args: vec![("value".into(), "100nF".into())],
            in_component: main_comp(),
        },
        Operation::SetSymbolPlacement {
            instance: ObjectPath::parse("Main.c1"),
            x_nm: 40_000_000,
            y_nm: 25_000_000,
            mirror: false,
            rot_udeg: Some(90_000_000),
        },
        Operation::AddImport {
            path: "std::electrical::Net".into(),
            in_component: None,
        },
        net("vin"),
        connect("vin", "r1.a"),
        connect("r1.b", "c1.a"),
        Operation::SetWire {
            in_component: main_comp(),
            a: "r1.b".into(),
            b: "c1.a".into(),
            via_nm: vec![(30_000_000, 30_000_000)],
        },
        net("vout"),
        connect("vout", "r1.b"),
        Operation::SetLabel {
            in_component: main_comp(),
            target: "vout".into(),
            style: "output".into(),
        },
        net("gnd"),
        connect("c1.b", "gnd"),
        Operation::SetLabel {
            in_component: main_comp(),
            target: "gnd".into(),
            style: "ground".into(),
        },
    ]
}

/// Each operation applied on its own, as a tool sends it, each one validated.
fn applied_one_by_one(start: Project, ops: &[Operation]) -> Project {
    let mut p = start;
    for op in ops {
        let edits = apply(&p, op).unwrap_or_else(|d| panic!("{op:?} refused: {d:?}"));
        p = p.with_edits(&edits).unwrap();
    }
    p
}

/// The circuit built by the operations and committed.
fn rc() -> Project {
    let mut p = applied_one_by_one(project(&[("main.zap", EMPTY)]), &rc_ops());
    p.mark_committed();
    p
}
/// The nets of the elaborated project as sets of pins, with their names.
fn nets(p: &Project) -> BTreeSet<(String, BTreeSet<String>)> {
    designs::elaborated(p)
        .nets
        .iter()
        .map(|n| {
            (
                n.name.to_string(),
                n.pins.iter().map(ToString::to_string).collect(),
            )
        })
        .collect()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn an_rc_filter_from_an_empty_project_equals_the_hand_written_one() {
    let p = rc();
    let main = p.text(&vp("main.zap")).unwrap();
    let sch = p.text(&vp("main.sch.zap")).unwrap();
    assert_eq!(main, RC_MAIN);
    assert_eq!(sch, RC_SCH);
    assert_eq!(zap_syntax::format::format(&main).as_deref(), Some(RC_MAIN));
    assert_eq!(zap_syntax::format::format(&sch).as_deref(), Some(RC_SCH));
    let hand = project(&[("main.zap", RC_MAIN), ("main.sch.zap", RC_SCH)]);
    assert_eq!(nets(&p), nets(&hand));
    assert_eq!(
        nets(&p),
        BTreeSet::from([
            ("vin".to_owned(), set(&["r1.a"])),
            ("vout".to_owned(), set(&["r1.b", "c1.a"])),
            ("gnd".to_owned(), set(&["c1.b"])),
        ])
    );
}

#[test]
fn the_same_steps_as_one_transaction() {
    let start = project(&[("main.zap", EMPTY)]);
    let edits = zap_session::ops::apply_transaction(&start, &rc_ops()).unwrap();
    let p = start.with_edits(&edits).unwrap();
    assert_eq!(p.text(&vp("main.zap")).unwrap(), RC_MAIN);
    assert_eq!(p.text(&vp("main.sch.zap")).unwrap(), RC_SCH);
}

#[test]
fn undo_and_redo_across_every_step() {
    let me = Actor::person("charlie");
    let mut s = Session::new(project(&[("main.zap", EMPTY)]));
    let ops = rc_ops();
    for op in &ops {
        s.execute(&me, std::slice::from_ref(op)).unwrap();
    }
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), RC_MAIN);
    for _ in &ops {
        s.undo(&me).unwrap();
    }
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), EMPTY);
    assert_eq!(s.project().text(&vp("main.sch.zap")), None);
    for _ in &ops {
        s.redo(&me).unwrap();
    }
    assert_eq!(s.project().text(&vp("main.zap")).unwrap(), RC_MAIN);
    assert_eq!(s.project().text(&vp("main.sch.zap")).unwrap(), RC_SCH);
}

const BLOCK_MAIN: &str = "use ./bar::Bar\n\nmodule Main() {\n  let b = Bar()\n  let b2 = Bar()\n}\n";
const BLOCK_EMPTY: &str = "module Bar() {\n}\n";

/// The block as a person writes it: what the tools on the sheet of `b` must produce in `bar.zap`.
const BLOCK_BAR: &str = "\
use std::units::*
use std::passive::{ Resistor, Capacitor }
use std::electrical::Net

module Bar() {
  net mid: Net

  let r1 = Resistor(value: 1kΩ)
  let c1 = Capacitor(value: 100nF)
  connect r1.b, c1.a
  connect mid, r1.b
}
";

const BLOCK_SCH: &str = "\
place(r1, at: (20mm, 30mm))
place(c1, at: (40mm, 25mm), rot: 90deg)
wire(r1.b, to: c1.a, via: [(30mm, 30mm)])
label(mid, style: output)
";

/// What the editor's tools send on the sheet of `b` (an instance of `Bar`): every statement for `Bar`,
/// paths relative to it, the imports into `Bar`'s file.
fn block_ops() -> Vec<Operation> {
    let bar = || Some("Bar".to_owned());
    vec![
        Operation::AddImport {
            path: "std::units::*".into(),
            in_component: bar(),
        },
        Operation::AddInstance {
            component: "std::passive::Resistor".into(),
            name: "r1".into(),
            args: vec![("value".into(), "1kΩ".into())],
            in_component: bar(),
        },
        Operation::SetSymbolPlacement {
            instance: ObjectPath::parse("Bar.r1"),
            x_nm: 20_000_000,
            y_nm: 30_000_000,
            rot_udeg: None,
            mirror: false,
        },
        Operation::AddInstance {
            component: "std::passive::Capacitor".into(),
            name: "c1".into(),
            args: vec![("value".into(), "100nF".into())],
            in_component: bar(),
        },
        Operation::SetSymbolPlacement {
            instance: ObjectPath::parse("Bar.c1"),
            x_nm: 40_000_000,
            y_nm: 25_000_000,
            rot_udeg: Some(90_000_000),
            mirror: false,
        },
        Operation::Connect {
            a: "r1.b".into(),
            b: "c1.a".into(),
            in_component: bar(),
        },
        Operation::SetWire {
            in_component: bar(),
            a: "r1.b".into(),
            b: "c1.a".into(),
            via_nm: vec![(30_000_000, 30_000_000)],
        },
        Operation::AddImport {
            path: "std::electrical::Net".into(),
            in_component: bar(),
        },
        Operation::AddPort {
            name: "mid".into(),
            type_text: "Net".into(),
            net: true,
            in_component: bar(),
        },
        Operation::Connect {
            a: "mid".into(),
            b: "r1.b".into(),
            in_component: bar(),
        },
        Operation::SetLabel {
            in_component: bar(),
            target: "mid".into(),
            style: "output".into(),
        },
    ]
}

/// The tools of a block's sheet: the source and schematic of the block change, the root's files do not,
/// the result equals the hand-written block and elaborates to the same nets in both of its instances; one
/// undo takes the whole gesture sequence back, redo brings it again.
#[test]
fn edits_on_a_block_sheet_go_into_the_block() {
    let start = project(&[("main.zap", BLOCK_MAIN), ("bar.zap", BLOCK_EMPTY)]);
    let p = applied_one_by_one(start.clone(), &block_ops());
    assert_eq!(p.text(&vp("bar.zap")).unwrap(), BLOCK_BAR);
    assert_eq!(p.text(&vp("bar.sch.zap")).unwrap(), BLOCK_SCH);
    assert_eq!(p.text(&vp("main.zap")).unwrap(), BLOCK_MAIN);
    assert_eq!(p.text(&vp("main.sch.zap")), None);
    assert_eq!(zap_syntax::format::format(BLOCK_BAR).as_deref(), Some(BLOCK_BAR));
    assert_eq!(zap_syntax::format::format(BLOCK_SCH).as_deref(), Some(BLOCK_SCH));
    let hand = project(&[
        ("main.zap", BLOCK_MAIN),
        ("bar.zap", BLOCK_BAR),
        ("bar.sch.zap", BLOCK_SCH),
    ]);
    assert_eq!(nets(&p), nets(&hand));
    let all = nets(&p);
    for b in ["b", "b2"] {
        let pins = set(&[&format!("{b}.r1.b"), &format!("{b}.c1.a")]);
        assert!(all.iter().any(|(_, n)| *n == pins), "{b}'s mid net in {all:?}");
    }

    let me = Actor::person("charlie");
    let mut s = Session::new(start);
    s.execute(&me, &block_ops()).unwrap();
    assert_eq!(s.project().text(&vp("bar.zap")).unwrap(), BLOCK_BAR);
    s.undo(&me).unwrap();
    assert_eq!(s.project().text(&vp("bar.zap")).unwrap(), BLOCK_EMPTY);
    assert_eq!(s.project().text(&vp("bar.sch.zap")), None);
    s.redo(&me).unwrap();
    assert_eq!(s.project().text(&vp("bar.zap")).unwrap(), BLOCK_BAR);
    assert_eq!(s.project().text(&vp("bar.sch.zap")).unwrap(), BLOCK_SCH);
}

/// An import for a block is refused like the root's when its file already has it.
#[test]
fn an_import_into_a_block_file_already_written_is_refused() {
    let p = project(&[("main.zap", BLOCK_MAIN), ("bar.zap", BLOCK_BAR)]);
    let op = Operation::AddImport {
        path: "std::electrical::Net".into(),
        in_component: Some("Bar".into()),
    };
    assert_eq!(apply(&p, &op).unwrap_err().code.as_str(), "ops.already_imported");
}

#[test]
fn rename_an_instance_reaches_the_schematic_file() {
    let p = applied_one_by_one(
        rc(),
        &[Operation::RenameDeclaration {
            path: ObjectPath::parse("Main.r1"),
            new_name: "r_in".into(),
        }],
    );
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        with_moved(&RC_MAIN.replace("r1", "r_in"), "moved r1 -> r_in")
    );
    assert_eq!(p.text(&vp("main.sch.zap")).unwrap(), RC_SCH.replace("r1", "r_in"));
}

/// The filter with a `moved` at its end: with rules the module has enough parts for the formatter to give them headings.
fn with_moved(main: &str, moved: &str) -> String {
    main.replace("  net vin:", "  // Nets\n  net vin:")
        .replace("  let r", "  // Content\n  let r")
        .replace("  connect vin,", "\n  // Wiring\n  connect vin,")
        .replace("gnd\n}\n", &format!("gnd\n\n  // Rules\n  {moved}\n}}\n"))
}

#[test]
fn rename_a_net_reaches_its_label() {
    let p = applied_one_by_one(
        rc(),
        &[Operation::RenameDeclaration {
            path: ObjectPath::parse("Main.vout"),
            new_name: "v_filt".into(),
        }],
    );
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        with_moved(&RC_MAIN.replace("vout", "v_filt"), "moved vout -> v_filt")
    );
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        RC_SCH.replace("vout", "v_filt")
    );
    assert!(nets(&p).iter().any(|(n, _)| n == "v_filt"));
}

#[test]
fn rename_a_component_leaves_the_drawing_of_its_instance() {
    let main = "module Filter() {}\n\nmodule Main() {\n  let f = Filter()\n}\n";
    let sch = "place(f, at: (1mm, 2mm))\n";
    let p = applied_one_by_one(
        project(&[("main.zap", main), ("main.sch.zap", sch)]),
        &[Operation::RenameDeclaration {
            path: ObjectPath::parse("Filter"),
            new_name: "Lowpass".into(),
        }],
    );
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        main.replace("Filter", "Lowpass")
    );
    assert_eq!(p.text(&vp("main.sch.zap")).unwrap(), sch);
}

#[test]
fn removing_an_instance_takes_its_connections_and_schematic_statements() {
    let p = applied_one_by_one(
        rc(),
        &[Operation::RemoveInstance {
            instance: ObjectPath::parse("Main.c1"),
        }],
    );
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        RC_MAIN
            .replace("{ Resistor, Capacitor }", "Resistor")
            .replace("  let c1 = Capacitor(value: 100nF)\n", "")
            .replace("  connect r1.b, c1.a\n", "")
            .replace("  connect c1.b, gnd\n", "")
    );
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        RC_SCH
            .replace("place(c1, at: (40mm, 25mm), rot: 90deg)\n", "")
            .replace("wire(r1.b, to: c1.a, via: [(30mm, 30mm)])\n", "")
    );
}

#[test]
fn mirroring_a_symbol_writes_one_argument_after_the_turn() {
    let mirrored = |mirror: bool| Operation::SetSymbolPlacement {
        instance: ObjectPath::parse("Main.c1"),
        x_nm: 40_000_000,
        y_nm: 25_000_000,
        rot_udeg: Some(90_000_000),
        mirror,
    };
    let p = applied_one_by_one(rc(), &[mirrored(true)]);
    let sch = p.text(&vp("main.sch.zap")).unwrap();
    assert!(
        sch.contains("place(c1, at: (40mm, 25mm), rot: 90deg, mirror: true)\n"),
        "{sch}"
    );
    // And back: the argument goes again, nothing else changes.
    let p = applied_one_by_one(p, &[mirrored(false)]);
    assert_eq!(p.text(&vp("main.sch.zap")).unwrap(), RC_SCH);
}

#[test]
fn removing_the_last_part_of_a_kind_removes_its_import() {
    let main = "\
use std::units::*
use std::passive::{ Resistor, Capacitor }
use std::electrical::Net

module Main() {
  net vin: Net

  let r1 = Resistor(value: 1kΩ)
  let r2 = Resistor(value: 2kΩ)
  let c1 = Capacitor(value: 100nF)
}
";
    let remove = |p: Project, name: &str| {
        applied_one_by_one(
            p,
            &[Operation::RemoveInstance {
                instance: ObjectPath::parse(&format!("Main.{name}")),
            }],
        )
    };
    // Another resistor still names `Resistor`: its import stays.
    let one = remove(project(&[("main.zap", main)]), "r1");
    assert_eq!(
        one.text(&vp("main.zap")).unwrap(),
        main.replace("  let r1 = Resistor(value: 1kΩ)\n", "")
    );
    let two = remove(one, "r2");
    assert_eq!(
        two.text(&vp("main.zap")).unwrap(),
        main.replace("{ Resistor, Capacitor }", "Capacitor").replace(
            "  let r1 = Resistor(value: 1kΩ)\n  let r2 = Resistor(value: 2kΩ)\n",
            ""
        )
    );
    let three = remove(two, "c1");
    assert_eq!(
        three.text(&vp("main.zap")).unwrap(),
        "use std::units::*\nuse std::electrical::Net\n\nmodule Main() {\n  net vin: Net\n}\n"
    );
}

#[test]
fn a_port_goes_once_nothing_uses_it_and_a_section_keeps_its_heading() {
    let main = "\
use std::electrical::Net
use std::passive::Resistor
use std::units::*

module Main() {
  port vin: Net
  port half: Net

  // Content
  let r1 = Resistor(value: 1kΩ) { a: vin, b: half }
  let r2 = Resistor(value: 2kΩ)
}
";
    let remove = |name: &str| Operation::RemoveInstance {
        instance: ObjectPath::parse(&format!("Main.{name}")),
    };
    let before = project(&[("main.zap", main)]);
    let refused = apply(&before, &remove("half")).unwrap_err();
    assert!(refused.message.contains("`half` is in use"), "{refused:?}");
    let without = applied_one_by_one(before, &[remove("r1")]);
    let without = without.text(&vp("main.zap")).unwrap().to_owned();
    assert_eq!(
        without,
        main.replace("  let r1 = Resistor(value: 1kΩ) { a: vin, b: half }\n", "")
    );
    let gone = applied_one_by_one(project(&[("main.zap", &without)]), &[remove("half")]);
    assert_eq!(
        gone.text(&vp("main.zap")).unwrap(),
        without.replace("  port half: Net\n", "")
    );
}
#[test]
fn disconnect_takes_the_wire_along() {
    let p = applied_one_by_one(
        rc(),
        &[Operation::Disconnect {
            a: "c1.a".into(),
            b: "r1.b".into(),
            in_component: main_comp(),
        }],
    );
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        RC_MAIN.replace("  connect r1.b, c1.a\n", "")
    );
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        RC_SCH.replace("wire(r1.b, to: c1.a, via: [(30mm, 30mm)])\n", "")
    );
}

#[test]
fn wires_and_labels_are_replaced_and_removed() {
    let p = applied_one_by_one(
        rc(),
        &[
            Operation::SetWire {
                in_component: main_comp(),
                a: "c1.a".into(),
                b: "r1.b".into(),
                via_nm: vec![(30_000_000, 30_000_000), (30_000_000, 27_500_000)],
            },
            Operation::SetLabel {
                in_component: main_comp(),
                target: "vout".into(),
                style: "name".into(),
            },
            Operation::RemoveLabel {
                in_component: main_comp(),
                target: "gnd".into(),
            },
        ],
    );
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        RC_SCH
            .replace(
                "wire(r1.b, to: c1.a, via: [(30mm, 30mm)])",
                "wire(r1.b, to: c1.a, via: [(30mm, 27.5mm), (30mm, 30mm)])"
            )
            .replace("label(vout, style: output)", "label(vout, style: name)")
            .replace("label(gnd, style: ground)\n", "")
    );
    let p = applied_one_by_one(
        p,
        &[Operation::RemoveWire {
            in_component: main_comp(),
            a: "r1.b".into(),
            b: "c1.a".into(),
        }],
    );
    assert!(!p.text(&vp("main.sch.zap")).unwrap().contains("wire"));
    // The connection stays; only the drawing is automatic again.
    assert!(p.text(&vp("main.zap")).unwrap().contains("connect r1.b, c1.a"));
}

#[test]
fn refusals() {
    let p = rc();
    let code = |op: Operation| apply(&p, &op).unwrap_err().code.as_str();
    assert_eq!(
        code(Operation::SetLabel {
            in_component: main_comp(),
            target: "vout".into(),
            style: "fancy".into(),
        }),
        "ops.invalid_value"
    );
    assert_eq!(
        code(Operation::RemoveWire {
            in_component: main_comp(),
            a: "vin".into(),
            b: "r1.a".into(),
        }),
        "ops.not_connected"
    );
    assert_eq!(
        code(Operation::AddPort {
            name: "r1".into(),
            type_text: "Net".into(),
            net: true,
            in_component: main_comp(),
        }),
        "ops.name_taken"
    );
    assert_eq!(
        code(Operation::AddImport {
            path: "Resistor".into(),
            in_component: None,
        }),
        "ops.invalid_value"
    );
    // A component that is not in std cannot be imported.
    assert_eq!(
        code(Operation::AddInstance {
            component: "std::passive::Nope".into(),
            name: "x".into(),
            args: Vec::new(),
            in_component: main_comp(),
        }),
        "ops.rejected"
    );
}

#[test]
fn a_written_import_is_refused() {
    let refused = apply(
        &rc(),
        &Operation::AddImport {
            path: "std::passive::Resistor".into(),
            in_component: None,
        },
    )
    .unwrap_err();
    assert_eq!(refused.code.as_str(), "ops.already_imported");
}

#[test]
fn nc_marks_a_pin() {
    let main = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  net a

  let r1 = Resistor(value: 1kΩ)

  connect a, r1.a
}
";
    let p = applied_one_by_one(
        project(&[("main.zap", main)]),
        &[Operation::Connect {
            a: "r1.b".into(),
            b: "nc".into(),
            in_component: main_comp(),
        }],
    );
    assert_eq!(
        p.text(&vp("main.zap")).unwrap(),
        main.replace("(value: 1kΩ)", "(value: 1kΩ) { b: nc }")
    );
    let open = |p: &Project| designs::elaborated(p).diagnostics.has_errors();
    assert!(open(&project(&[("main.zap", main)])) && !open(&p));
}

#[test]
fn a_second_symbol_is_placed_below_the_first() {
    let main = "\
use std::units::*
use std::passive::Resistor

module Main() {
  let r1 = Resistor(value: 1kΩ)
  let r2 = Resistor(value: 1kΩ)
}
";
    let sch = "place(r1, at: (1mm, 1mm))\n";
    let p = applied_one_by_one(
        project(&[("main.zap", main), ("main.sch.zap", sch)]),
        &[Operation::SetSymbolPlacement {
            instance: ObjectPath::parse("Main.r2"),
            x_nm: 5_000_000,
            mirror: false,
            y_nm: 1_000_000,
            rot_udeg: None,
        }],
    );
    assert_eq!(
        p.text(&vp("main.sch.zap")).unwrap(),
        "place(r1, at: (1mm, 1mm))\nplace(r2, at: (5mm, 1mm))\n"
    );
}

#[test]
fn the_catalog_lists_std_components_with_their_parameters() {
    let std_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/std");
    let mut files: Vec<(String, String)> = std::fs::read_dir(&std_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "zap"))
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (
                zap_session::ops::std_module(&name).unwrap(),
                std::fs::read_to_string(&p).unwrap(),
            )
        })
        .collect();
    files.sort();
    let modules: Vec<(&str, &str)> = files.iter().map(|(m, t)| (m.as_str(), t.as_str())).collect();
    let catalog = zap_session::ops::catalog(&modules);
    let r = catalog
        .iter()
        .find(|c| c.path == "std::passive::Resistor")
        .unwrap();
    assert_eq!(r.ports, ["a", "b"]);
    let value = r.params.iter().find(|p| p.name == "value").unwrap();
    assert_eq!(
        (value.ty.as_str(), value.default.as_deref()),
        ("Resistance", None)
    );
    let symbol = r.params.iter().find(|p| p.name == "symbol").unwrap();
    assert_eq!(symbol.default.as_deref(), Some("Resistor"));
    assert!(r.doc.starts_with("A resistor."), "{}", r.doc);
    assert!(catalog.iter().any(|c| c.path.starts_with("std::parts::")));
}

#[test]
fn a_symbol_on_a_block_sheet_is_placed_in_the_block_schematic_file() {
    let main = "use ./bar::Bar\n\nmodule Main() {\n  let b = Bar()\n}\n";
    let bar = "\
use std::units::*
use std::passive::Resistor

module Bar() {
  let r1 = Resistor(value: 1kΩ)
  let r: [Resistor; 2] = Resistor(value: 1kΩ)
}
";
    let at = |path: &str, x: i64| Operation::SetSymbolPlacement {
        instance: ObjectPath::parse(path),
        x_nm: x,
        y_nm: 5_080_000,
        rot_udeg: Some(90_000_000),
        mirror: false,
    };
    let p = applied_one_by_one(
        project(&[("main.zap", main), ("bar.zap", bar)]),
        &[
            at("Bar.r1", 2_540_000),
            at("Bar.r[1]", 7_620_000),
            at("Bar.r1", 10_160_000),
        ],
    );
    assert_eq!(
        p.text(&vp("main.sch.zap")),
        None,
        "the root's schematic stays untouched"
    );
    assert_eq!(
        p.text(&vp("bar.sch.zap")).unwrap(),
        "place(r1, at: (10.16mm, 5.08mm), rot: 90deg)\nplace(r[1], at: (7.62mm, 5.08mm), rot: 90deg)\n"
    );
    // The elaborated design reads them back for the block's instance.
    let e = designs::elaborated(&p);
    let placed: BTreeSet<String> = e.schematic.placements.keys().map(ToString::to_string).collect();
    assert_eq!(placed, set(&["b.r1", "b.r[1]"]));
}
