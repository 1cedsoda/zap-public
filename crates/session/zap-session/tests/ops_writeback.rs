// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Write-back of what the views show but no line states by itself (R checkpoint P1 4): one element of an
//! array, an array whose value depends on `index`, an element or instance code mode places, and a part placed
//! by constraint. Each case: apply, the source written, and the design it elaborates to.

use zap_base::world::VPath;
use zap_lang::outcome::Elaborated;
use zap_model::{LayoutRule, Path};
use zap_protocol::op::{Axis, LayoutStatement, ObjectPath, Operation, Side};
use zap_session::ops::{Project, apply};

use crate::designs;

const MAIN: &str = "\
use std::electrical::Net
use ./bar::{Bar, R}

module Main() {
  port vin: Net

  let bar = Bar() { vin: vin }
  let c = R(value: 1) { a: vin }
  let d = R(value: 2) { a: vin }

  gen {
    for i in 0..2 {
      let g[i] = R(value: 1) { a: vin }
    }
  }
}
";

const BAR: &str = "\
use std::electrical::Net

component R(value: Int) {
  port a: Net
}

module Bar() {
  port vin: Net

  let led: [R; 3] = R(value: 10 + index) { a: vin }
  let fixed: [R; 2] = R(value: 7) { a: vin }
}
";

const BAR_LAYOUT: &str = "\
gen {
  for i in 0..2 {
    place(fixed[i], at: (i * 3mm, 0mm))
  }
}
";

const LAYOUT: &str = "\
near(c, d.a, max: 2mm)
place(c, rot: 90deg)
place(d, at: (10mm, 10mm))
";

fn vp(s: &str) -> VPath {
    VPath::new(s).unwrap()
}

fn project() -> Project {
    designs::project(&[
        ("main.zap", MAIN),
        ("main.pcb.zap", LAYOUT),
        ("bar.zap", BAR),
        ("bar.pcb.zap", BAR_LAYOUT),
    ])
}

fn applied(p: &Project, op: &Operation) -> Project {
    let edits = apply(p, op).unwrap_or_else(|d| panic!("{op:?} refused: {d:?}"));
    p.with_edits(&edits).unwrap()
}

fn text(p: &Project, file: &str) -> String {
    p.text(&vp(file)).unwrap()
}

fn elaborate(p: &Project) -> Elaborated {
    let e = designs::elaborated(p);
    let errors: Vec<_> = e.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    e
}

fn value(e: &Elaborated, path: &str) -> String {
    let inst = e.design.instance(&Path::parse(path).unwrap()).unwrap();
    inst.params["value"].to_string()
}

fn mm(e: &Elaborated, path: &str) -> (i64, i64) {
    let placed = &e.placements[&Path::parse(path).unwrap()];
    (placed.position.x.0 / 1_000_000, placed.position.y.0 / 1_000_000)
}

fn set_value(instance: &str, value: &str) -> Operation {
    Operation::SetArgument {
        instance: ObjectPath::parse(instance),
        param: "value".into(),
        value_text: value.into(),
    }
}

fn place(instance: &str, x_mm: i64, y_mm: i64) -> Operation {
    Operation::SetPlacement {
        instance: ObjectPath::parse(instance),
        x_nm: x_mm * 1_000_000,
        y_nm: y_mm * 1_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    }
}

/// [`place`] as an `override` at the path.
fn over(path: &str, x_mm: i64, y_mm: i64) -> Operation {
    Operation::OverridePlacement {
        path: ObjectPath::parse(path),
        x_nm: x_mm * 1_000_000,
        y_nm: y_mm * 1_000_000,
        rot_udeg: 0,
        side: Side::Top,
        locked: false,
    }
}

#[test]
fn the_base_project_elaborates() {
    let e = elaborate(&project());
    assert_eq!(value(&e, "bar.led[2]"), "12");
    assert_eq!(mm(&e, "bar.fixed[1]"), (3, 0));
}

#[test]
fn a_value_on_one_element_is_an_override_at_the_element() {
    let p = applied(&project(), &set_value("Bar.led[2]", "5"));
    let main = text(&p, "bar.zap");
    assert!(main.contains("  override led[2] { value: 5 }\n"), "{main}");
    assert!(
        main.contains("R(value: 10 + index)"),
        "the array's expression stays: {main}"
    );
    let e = elaborate(&p);
    assert_eq!(value(&e, "bar.led[2]"), "5");
    assert_eq!(value(&e, "bar.led[1]"), "11");

    // Again: the same override is updated, not doubled.
    let p = applied(&p, &set_value("Bar.led[2]", "6"));
    let main = text(&p, "bar.zap");
    assert_eq!(main.matches("override led[2]").count(), 1, "{main}");
    assert_eq!(value(&elaborate(&p), "bar.led[2]"), "6");

    // The field form writes the same override.
    let field = Operation::SetField {
        instance: ObjectPath::parse("Bar.fixed[0]"),
        field: "value".into(),
        value_text: "9".into(),
    };
    let p = applied(&project(), &field);
    assert!(text(&p, "bar.zap").contains("override fixed[0] { value: 9 }"));
    assert_eq!(value(&elaborate(&p), "bar.fixed[0]"), "9");
}

#[test]
fn a_value_on_an_array_that_depends_on_index_is_refused() {
    let d = apply(&project(), &set_value("Bar.led", "5")).expect_err("must not replace a value per element");
    assert_eq!(d.code.as_str(), "ops.indexed_value");
    assert_eq!(d.path.as_deref(), Some("Bar.led"));
    assert!(d.message.contains("10 + index"), "{}", d.message);
    assert!(d.hints.iter().any(|h| h.contains("Bar.led[0]")), "{:?}", d.hints);

    // An array with one value for all elements is set as before.
    let p = applied(&project(), &set_value("Bar.fixed", "8"));
    assert!(text(&p, "bar.zap").contains("R(value: 8) { a: vin }"));
    let e = elaborate(&p);
    assert_eq!(value(&e, "bar.fixed[0]"), "8");
    assert_eq!(value(&e, "bar.fixed[1]"), "8");
}

#[test]
fn placing_an_element_writes_a_place_statement_for_it() {
    let p = applied(&project(), &place("Bar.led[2]", 4, 1));
    let layout = text(&p, "bar.pcb.zap");
    assert!(layout.contains("place(led[2], at: (4mm, 1mm))\n"), "{layout}");
    assert_eq!(mm(&elaborate(&p), "bar.led[2]"), (4, 1));
}

#[test]
fn placing_an_element_code_mode_places_writes_an_override() {
    let p = applied(&project(), &place("Bar.fixed[1]", 6, 2));
    let main = text(&p, "bar.zap");
    assert!(
        main.contains("  override #place@fixed[1] { at: (6mm, 2mm) }\n"),
        "{main}"
    );
    let e = elaborate(&p);
    assert_eq!(mm(&e, "bar.fixed[1]"), (6, 2));
    assert_eq!(
        mm(&e, "bar.fixed[0]"),
        (0, 0),
        "the other element keeps the code's position"
    );

    // Moving it again replaces the override.
    let p = applied(&p, &place("Bar.fixed[1]", 7, 2));
    let main = text(&p, "bar.zap");
    assert_eq!(main.matches("override #place@fixed[1]").count(), 1, "{main}");
    assert_eq!(mm(&elaborate(&p), "bar.fixed[1]"), (7, 2));
}

/// Nothing in the module names what its `gen` block makes, so a pose of it has no place to stand there. The refusal says
/// what gives it one.
#[test]
fn a_generated_instance_is_not_placed_in_its_module() {
    let p = project();
    let op = place("Main.g[1]", 9, 9);
    let fix = over("Main.g[1]", 9, 9);
    let symbol = Operation::SetSymbolPlacement {
        instance: ObjectPath::parse("Main.g[1]"),
        x_nm: 0,
        y_nm: 0,
        rot_udeg: None,
        mirror: false,
    };
    let row = Operation::SetLayout {
        in_component: None,
        replace: None,
        statement: LayoutStatement::Align {
            axis: Axis::X,
            anchors: vec!["c".into(), "g[1]".into()],
        },
    };
    for op in [op, fix, symbol, row] {
        let refusal = apply(&p, &op).unwrap_err();
        assert_eq!(refusal.code.as_str(), "ops.read_only", "{}", refusal.message);
        assert_eq!(
            refusal.message,
            "code in `Main` makes `g[1]`, and a facet file of `Main` cannot name it"
        );
        assert!(
            refusal.hints[0].starts_with("make `g` a collection"),
            "{refusal:?}"
        );
    }
}

/// From outside its module a generated instance has a path like any other.
#[test]
fn a_generated_instance_is_placed_from_the_module_around() {
    let bar = BAR.replace(
        "  let led:",
        "  gen {\n    for i in 0..2 {\n      let h[i] = R(value: 1) { a: vin }\n    }\n  }\n\n  let led:",
    );
    let p = designs::project(&[
        ("main.zap", MAIN),
        ("main.pcb.zap", LAYOUT),
        ("bar.zap", &bar),
        ("bar.pcb.zap", BAR_LAYOUT),
    ]);
    let refusal = apply(&p, &place("Bar.h[1]", 9, 9)).unwrap_err();
    assert_eq!(refusal.code.as_str(), "ops.read_only");
    assert_eq!(
        refusal.hints,
        ["place `bar.h[1]` from the module that uses `Bar`"]
    );
    let op = over("Main.bar.h[1]", 9, 9);
    let p = applied(&p, &op);
    let layout = text(&p, "main.pcb.zap");
    assert!(layout.contains("place(bar.h[1], at: (9mm, 9mm))\n"), "{layout}");
    assert_eq!(mm(&elaborate(&p), "bar.h[1]"), (9, 9));
    // And again, where it has one.
    let op = over("Main.bar.h[1]", 4, 5);
    assert_eq!(mm(&elaborate(&applied(&p, &op)), "bar.h[1]"), (4, 5));
}

#[test]
fn dragging_a_part_placed_near_a_pin_keeps_the_constraint() {
    let p = applied(&project(), &place("Main.c", 11, 12));
    let layout = text(&p, "main.pcb.zap");
    assert_eq!(
        layout,
        "near(c, d.a, max: 2mm)\nplace(c, at: (11mm, 12mm))\nplace(d, at: (10mm, 10mm))\n"
    );
    let e = elaborate(&p);
    assert!(
        matches!(e.layout.constraints.as_slice(), [k] if matches!(k.rule, LayoutRule::Gap { .. })),
        "the constraint stays: {:?}",
        e.layout.constraints
    );
    assert_eq!(mm(&e, "c"), (11, 12));

    // A second drag moves it again, the constraint still stays.
    let p = applied(&p, &place("Main.c", 12, 12));
    let layout = text(&p, "main.pcb.zap");
    assert!(
        layout.contains("near(c, d.a, max: 2mm)\nplace(c, at: (12mm, 12mm))\n"),
        "{layout}"
    );
}
