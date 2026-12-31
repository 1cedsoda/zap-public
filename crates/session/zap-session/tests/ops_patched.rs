// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! An operation on a value that a patch gives is refused, names the patch and offers to edit it. Every
//! offer is taken here, and the design then has the value.

use zap_base::diag::{Diagnostic, Fix, TextEdit};
use zap_base::world::{Root, VPath, World as _};
use zap_lang::project::stdlib::embedded;
use zap_lang::query::design::{Design, build, diagnostics};
use zap_lang::query::fragment::Patched;
use zap_lang::query::origin::stated;
use zap_lang::query::world::World;
use zap_lang::{Checked, check};
use zap_protocol::op::{LayoutStatement, ObjectPath, Operation, PathItem, Side};
use zap_session::ops::{Project, TextEdits, apply};

const MAIN: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::{Resistor, Capacitor}
use ./cell::{Cell, Fine}

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let c = Cell() { a: a, b: b }
  let f = Fine() { a: a, b: b }
  let d = Capacitor(value: 1uF) { a: a, b: b }
  default Resistor(tolerance: 5%)
  override c.r { value: 3kΩ }
  override c#place@r { at: (2mm, 0mm) }
  transform Capacitor: (c) => { c with { v_rated: 9V } }
  transform d: (d) => { d; let e = Resistor(value: 8kΩ) { a: d.a, b: d.b } } // beside it
}
";

const CELL: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Cell() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  override s { value: 2kΩ }
}
module Fine = Cell with { r.value: 4kΩ }
";

fn project() -> Project {
    of(&[
        ("main.zap", MAIN),
        ("cell.zap", CELL),
        ("cell.pcb.zap", "place(r, at: (1mm, 0mm))\n"),
    ])
}

fn of(files: &[(&str, &str)]) -> Project {
    let std: Vec<(String, String)> = embedded()
        .into_iter()
        .map(|(p, t)| (format!("std/{p}"), t))
        .collect();
    let mut all: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    all.push(("zap.toml", "[package]\n"));
    all.extend(files);
    Project::from_files(&all, "main.zap").unwrap()
}

fn main_text(project: &Project) -> String {
    project.text(project.root()).expect("the main file")
}

fn checked(project: &Project) -> Checked {
    let root = project
        .world()
        .resolve(&Root::Project, project.root())
        .expect("the root");
    check(project.world(), root, project.links())
}

fn refused(project: &Project, op: &Operation) -> Diagnostic {
    apply(project, op)
        .err()
        .unwrap_or_else(|| panic!("{op:?} is written"))
}

#[track_caller]
fn written(project: &Project, op: &Operation) -> Project {
    let edits = apply(project, op).unwrap_or_else(|d| panic!("{} {}", d.code.as_str(), d.message));
    project.with_edits(&edits).unwrap()
}

fn take(project: &Project, fix: &Fix) -> Project {
    assert!(!fix.edits.is_empty(), "{fix:?}");
    let file = fix.edits[0].span.file;
    assert!(fix.edits.iter().all(|e| e.span.file == file), "{fix:?}");
    let path: VPath = project.world().path(file).expect("a file").path;
    let mut edits = TextEdits::new();
    let changes = fix.edits.iter().map(|e| TextEdit {
        start: e.span.start,
        end: e.span.end,
        insert: e.replacement.clone(),
    });
    edits.push_edits(&path, changes.collect()).unwrap();
    project.with_edits(&edits).unwrap()
}

/// The text that gives a value in the design of `project`, which has no errors.
fn given(project: &Project, get: impl Fn(&Design) -> Option<Patched>) -> String {
    let checked = checked(project);
    let w = World::new(&checked);
    let design = build(&w).expect("a design");
    let found = diagnostics(&w, Some(&design))
        .into_iter()
        .chain(checked.diagnostics.iter().cloned());
    let errors: Vec<Diagnostic> = found.filter(Diagnostic::is_error).collect();
    assert!(errors.is_empty(), "{errors:#?}\n{}", main_text(project));
    let by = stated(&checked.program, &get(&design).expect("a patch")).expect("a statement");
    let span = by.value.expect("a value");
    let mut all = checked.program.file_ixs().map(|ix| checked.program.file(ix));
    let file = all.find(|f| f.id == span.file).expect("a file");
    file.text[span.start as usize..span.end as usize].to_owned()
}

fn set(instance: &str, param: &str, value: &str) -> Operation {
    Operation::SetArgument {
        instance: ObjectPath::parse(&format!("Main.{instance}")),
        param: param.to_owned(),
        value_text: value.to_owned(),
    }
}

fn value_at(project: &Project, path: &str, name: &str) -> String {
    given(project, |design| {
        let at = design.instances.iter().find(|i| i.path.to_string() == path)?;
        design.patched(&at.path, name).cloned()
    })
}

#[test]
fn a_patched_value_names_its_patch_and_each_offer_sets_it() {
    // The instance, the field, the patch and how many ways lead to the value.
    let cases = [
        ("c.r", "value", "9kΩ", "the `override` in `Main`", 1),
        ("c.s", "value", "9kΩ", "the `override` in `Cell`", 2),
        ("r", "tolerance", "2%", "the `default` in `Main`", 2),
        ("f.r", "value", "9kΩ", "the derived module in `Fine`", 2),
        ("d", "v_rated", "16V", "the `transform` in `Main`", 1),
    ];
    let project = project();
    for (path, field, value, by, ways) in cases {
        let refusal = refused(&project, &set(path, field, value));
        assert_eq!(
            refusal.code.as_str(),
            "ops.patched",
            "{path}.{field}: {}",
            refusal.message
        );
        let start = format!("`{field}` of `{path}` comes from {by}");
        assert!(refusal.message.starts_with(&start), "{}", refusal.message);
        assert_eq!(refusal.fixes.len(), ways, "{path}: {:?}", refusal.fixes);
        for fix in &refusal.fixes {
            assert_eq!(
                value_at(&take(&project, fix), path, field),
                value,
                "{path}: {}",
                fix.message
            );
        }
    }
}

#[test]
fn a_value_of_the_let_stays_writable() {
    let project = project();
    let after = main_text(&written(&project, &set("r", "value", "7kΩ")));
    assert!(after.contains("let r = Resistor(value: 7kΩ)"), "{after}");
    let after = main_text(&written(&project, &set("d", "value", "7uF")));
    assert!(after.contains("let d = Capacitor(value: 7uF)"), "{after}");
}

#[test]
fn an_override_is_added_where_it_wins_and_edited_where_it_stands() {
    let project = project();
    let add = |path: &str, field: &str, value: &str| Operation::AddOverride {
        path: ObjectPath::parse(&format!("Main.{path}")),
        field: field.to_owned(),
        value_text: value.to_owned(),
    };
    // Over a derived module, over an `override` further in, in place, and on what a transform made.
    for path in ["f.r", "c.s", "c.r", "d#lambda.e"] {
        let after = written(&project, &add(path, "value", "9kΩ"));
        assert_eq!(value_at(&after, path, "value"), "9kΩ");
        assert_eq!(
            main_text(&after).matches(&format!("override {path} {{")).count(),
            1
        );
    }
    // A transform runs after every `override`.
    assert_eq!(
        refused(&project, &add("d", "v_rated", "16V")).code.as_str(),
        "ops.patched"
    );
}

#[test]
fn a_patched_pose_is_moved_in_its_patch() {
    let project = project();
    let (path, x_nm, y_nm) = (ObjectPath::parse("Main.c.r"), 5_500_000, -1_000_000);
    let (rot_udeg, side, locked) = (0, Side::Top, false);
    let set = Operation::SetPlacement {
        instance: path.clone(),
        x_nm,
        y_nm,
        rot_udeg,
        side,
        locked,
    };
    let patch = Operation::OverridePlacement {
        path,
        x_nm,
        y_nm,
        rot_udeg,
        side,
        locked,
    };
    for op in [set, patch] {
        let after = main_text(&written(&project, &op));
        assert!(
            after.contains("override c#place@r { at: (5.5mm, -1mm)"),
            "{after}"
        );
        assert_eq!(after.matches("override c#place@r").count(), 1, "{after}");
    }
}

#[test]
fn what_a_transform_made_is_read_only_and_takes_an_override() {
    let project = project();
    let refusal = refused(&project, &set("d#lambda.e", "value", "9kΩ"));
    assert_eq!(refusal.code.as_str(), "ops.read_only");
    let after = take(&project, &refusal.fixes[0]);
    assert!(main_text(&after).contains("// beside it\n  override d#lambda.e { value: 9kΩ }\n}"));
    assert_eq!(value_at(&after, "d#lambda.e", "value"), "9kΩ");

    let object = ObjectPath::parse("Main.d#lambda.e");
    let refusal = refused(
        &project,
        &Operation::RemoveInstance {
            instance: object.clone(),
        },
    );
    assert_eq!(
        value_at(&take(&project, &refusal.fixes[0]), "d#lambda.e", "fitted"),
        "false"
    );
    let rename = Operation::RenameDeclaration {
        path: object,
        new_name: "x".to_owned(),
    };
    let refusal = refused(&project, &rename);
    assert_eq!(refusal.code.as_str(), "ops.read_only");
    assert!(refusal.fixes.is_empty());
}

const FACTS: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  let load: [Resistor; 2] = Resistor(value: 1kΩ) { a: a, b: b }
  override #layout::place@r { at: (2mm, 0mm) }
  override #schematic::place@r { rot: 90deg }
  override #label@a { style: input }
}
";

fn argument(fact: &str, param: &str, value: Option<&str>) -> Operation {
    Operation::SetFactArgument {
        in_component: None,
        fact: fact.to_owned(),
        param: param.to_owned(),
        value_text: value.map(str::to_owned),
    }
}

#[test]
fn a_patched_fact_is_edited_in_its_patch() {
    let layout =
        "place(r, at: (1mm, 0mm))\nplace(s, at: (5mm, 0mm))\nplace(load, at: axis(n: 2, pitch: 5mm))\n";
    let drawing = "place(r, at: (20mm, 40mm))\nlabel(a)\n";
    let project = of(&[
        ("main.zap", FACTS),
        ("main.pcb.zap", layout),
        ("main.sch.zap", drawing),
    ]);
    let symbol = Operation::SetSymbolPlacement {
        instance: ObjectPath::parse("r"),
        x_nm: 20_000_000,
        y_nm: 40_000_000,
        rot_udeg: Some(180_000_000),
        mirror: false,
    };
    let label = Operation::SetLabel {
        in_component: None,
        target: "a".to_owned(),
        style: "output".to_owned(),
    };
    let cases = [
        (
            argument("layout::place@r", "at", Some("(3mm, 0mm)")),
            "override #layout::place@r { at: (3mm, 0mm) }",
        ),
        (symbol, "override #schematic::place@r { rot: 180deg }"),
        (label, "override #label@a { style: output }"),
    ];
    for (op, after) in cases {
        let refusal = refused(&project, &op);
        assert_eq!(
            refusal.code.as_str(),
            "ops.patched",
            "{op:?}: {}",
            refusal.message
        );
        assert_eq!(refusal.fixes.len(), 1, "{op:?}");
        let text = main_text(&take(&project, &refusal.fixes[0]));
        assert!(text.contains(after), "{text}");
    }
    // To leave the argument out would change nothing either, and there is no value to offer.
    let refusal = refused(&project, &argument("layout::place@r", "at", None));
    assert_eq!((refusal.code.as_str(), refusal.fixes.len()), ("ops.patched", 0));

    // What no patch holds is written where it stands.
    let after = written(&project, &argument("layout::place@r", "rot", Some("90deg")));
    let pcb = after.text(&VPath::new("main.pcb.zap").unwrap()).unwrap();
    assert!(pcb.starts_with("place(r, at: (1mm, 0mm), rot: 90deg)\n"), "{pcb}");
    // One element of a call for all has only its `override`: the second edit changes the first one.
    let once = written(&project, &argument("place@load[1]", "rot", Some("90deg")));
    let twice = main_text(&written(&once, &argument("place@load[1]", "rot", Some("180deg"))));
    assert_eq!(twice.matches("override #place@load[1] {").count(), 1, "{twice}");
    assert!(
        twice.contains("override #place@load[1] { rot: 180deg }"),
        "{twice}"
    );
}

/// An `override` may stand before its fact does, and outlive it: neither happens without a word.
#[test]
fn a_fact_is_not_added_under_a_patch_nor_taken_from_under_one() {
    let main = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  override #near@r(b: s) { max: 9mm }
  override #t { width: 0.5mm }
}
";
    let layout = "near(r, s, max: 5mm)\nnear(s, r, max: 5mm)\n";
    let project = of(&[("main.zap", main), ("main.pcb.zap", layout)]);
    let track = |width_nm: Option<i64>, name: &str| Operation::AddTrack {
        in_component: None,
        name: name.to_owned(),
        from: "r.a".to_owned(),
        to: "s.a".to_owned(),
        vertices_nm: vec![(1_000_000, 1_000_000)],
        width_nm,
        layer: None,
        vias: Vec::new(),
    };
    let refusal = refused(&project, &track(Some(200_000), "t"));
    assert_eq!(refusal.code.as_str(), "ops.patched", "{}", refusal.message);
    assert_eq!(
        refusal.message,
        "`width` of `#t` would come from the `override` in `Main` and not from `add_track`"
    );
    // What the operation leaves open the patch may say, and another name is free.
    written(&project, &track(None, "t"));
    written(&project, &track(Some(200_000), "u"));

    let remove = |statement: &str| Operation::RemoveLayout {
        in_component: None,
        statement: statement.to_owned(),
    };
    let refusal = refused(&project, &remove("near(r, s, max: 5mm)"));
    assert_eq!(refusal.code.as_str(), "ops.patched", "{}", refusal.message);
    assert_eq!(refusal.path.as_deref(), Some("#near@r(b: s)"));
    let after = written(&project, &remove("near(s, r, max: 5mm)"));
    let pcb = after.text(&VPath::new("main.pcb.zap").unwrap()).unwrap();
    assert_eq!(pcb, "near(r, s, max: 5mm)\n");
}
/// The operations that write a whole call, the path of a track or the way of a wire look at what they change in it.
#[test]
fn a_call_is_not_rewritten_where_a_patch_holds_what_changes() {
    let main = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  override #pour { clearance: 0.5mm }
  override #near@r(b: s) { max: 9mm }
  override #t { path: [node(id: \"n1\", at: (2mm, 1mm))] }
  override #wire@r.a(to: s.a) { via: [(10mm, 10mm)] }
}
";
    let layout = "\
let pour = zone(a, on: top, clearance: 0.2mm)
near(r, s, max: 5mm)
let t = track([r.a, s.a], width: 0.2mm, path: [node(id: \"n1\", at: (1mm, 1mm))])
";
    let project = of(&[
        ("main.zap", main),
        ("main.pcb.zap", layout),
        ("main.sch.zap", "wire(r.a, to: s.a)\n"),
    ]);
    let fact = |statement: &str| Operation::SetFact {
        in_component: None,
        facet: Some("layout".to_owned()),
        statement: statement.to_owned(),
    };
    let near = Operation::SetLayout {
        in_component: None,
        replace: None,
        statement: LayoutStatement::Near {
            part: "r".to_owned(),
            anchor: "s".to_owned(),
            within_nm: Some(3_000_000),
        },
    };
    let node = Operation::SetTrackNode {
        in_component: None,
        track: "t".to_owned(),
        node: "n1".to_owned(),
        x_nm: 3_000_000,
        y_nm: 1_000_000,
    };
    let path = Operation::SetTrackPath {
        in_component: None,
        track: "t".to_owned(),
        after: None,
        before: None,
        items: vec![PathItem::Node {
            id: Some("n1".to_owned()),
            at_nm: Some((4_000_000, 1_000_000)),
            width_nm: None,
        }],
    };
    let wire = Operation::SetWire {
        in_component: None,
        a: "r.a".to_owned(),
        b: "s.a".to_owned(),
        via_nm: vec![(20_000_000, 10_000_000)],
    };
    let cases = [
        (
            fact("let pour = zone(a, on: top, clearance: 0.3mm)"),
            "override #pour { clearance: 0.3mm }",
        ),
        (near, "override #near@r(b: s) { max: 3mm }"),
        (node, "override #t { path: [node(id: \"n1\", at: (3mm, 1mm))] }"),
        (path, "override #t { path: [node(id: \"n1\", at: (4mm, 1mm))] }"),
        (wire, "override #wire@r.a(to: s.a) { via: [(20mm, 10mm)] }"),
    ];
    for (op, after) in cases {
        let refusal = refused(&project, &op);
        assert_eq!(
            refusal.code.as_str(),
            "ops.patched",
            "{op:?}: {}",
            refusal.message
        );
        let text = main_text(&take(&project, &refusal.fixes[0]));
        assert!(text.contains(after), "{text}");
    }
    // What no patch holds is written where it stands.
    let after = written(
        &project,
        &fact("let pour = zone(a, on: bottom, clearance: 0.2mm)"),
    );
    let pcb = after.text(&VPath::new("main.pcb.zap").unwrap()).unwrap();
    assert!(
        pcb.starts_with("let pour = zone(a, on: bottom, clearance: 0.2mm)\n"),
        "{pcb}"
    );
}
