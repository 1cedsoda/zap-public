// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! One value for many parts: it is written where each part has it from, a `default` keeps its own.

use zap_base::world::VPath;
use zap_protocol::op::{ObjectPath, Operation};
use zap_session::ops::{CheckReport, Outcome, Project, Session, check};
use zap_session::rights::Actor;

use crate::designs;

const USES: &str = "\
use std::units::*
use std::electrical::Net
use std::package::*
use std::passive::{Capacitor, Resistor}
";

/// Every way a capacitor of 100 nF gets its value.
const MAIN: &str = "
module Filter(c: Capacitance = 1µF) {
  port a: Net
  port b: Net
  let handed = Capacitor(value: c, package: ChipCap(I0402)) { a: a, b: b }
  let fixed = Capacitor(value: 100nF ± 10%, package: ChipCap(I0402)) { a: a, b: b }
}

module Main() {
  port vin: Net
  port gnd: Net
  let own = 100nF ± 10%

  // the first
  let c1 = Capacitor(value: 100nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let c2 = Capacitor(package: ChipCap(I0402), value: 100nF ± 10%) { a: vin, b: gnd }
  let c3 = Capacitor(package: ChipCap(I0402)) { a: vin, b: gnd }
  let c4 = Capacitor(value: own, package: ChipCap(I0402)) { a: vin, b: gnd }
  let row: [Capacitor; 3] = Capacitor(value: 100nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }
  let x = Filter(c: 100nF ± 10%) { a: vin, b: gnd }
  let y = Filter(c: 100nF ± 10%) { a: vin, b: gnd }
  let r = Resistor(value: 1kΩ) { a: vin, b: gnd }

  default Capacitor(value: 100nF ± 10%)
}
";

fn main_file() -> VPath {
    VPath::new("main.zap").unwrap()
}

fn project(main: &str) -> Project {
    designs::project(&[("main.zap", &format!("{USES}{main}"))])
}

fn set(paths: &[&str], param: &str, value: &str) -> Operation {
    Operation::SetArguments {
        instances: paths.iter().map(|p| ObjectPath::parse(p)).collect(),
        param: param.to_owned(),
        value_text: value.to_owned(),
    }
}

fn done(project: &Project, op: &Operation) -> (String, Vec<String>) {
    let CheckReport {
        edits,
        new_errors,
        notes,
        ..
    } = check(project, op).unwrap_or_else(|d| panic!("{op:?} refused: {d:?}"));
    assert!(new_errors.is_empty(), "{new_errors:?}");
    let text = project.with_edits(&edits).unwrap().text(&main_file()).unwrap();
    let notes = notes.iter().map(|n| format!("{} {}", n.code.as_str(), n.message));
    (text, notes.collect())
}

fn changed(before: &str, after: &str) -> Vec<String> {
    let old: Vec<&str> = before.lines().collect();
    let new = after.lines().filter(|l| !old.contains(l));
    new.map(|l| l.trim().to_owned()).collect()
}

#[test]
fn every_value_is_written_where_it_is_stated_and_a_default_stays() {
    let all = [
        "c1", "c2", "c3", "c4", "row[0]", "row[1]", "row[2]", "x.handed", "x.fixed", "y.handed", "y.fixed",
    ];
    let before = project(MAIN);
    let (text, notes) = done(&before, &set(&all, "value", "220nF ± 10%"));
    let lines = changed(&format!("{USES}{MAIN}"), &text);
    assert_eq!(
        lines,
        [
            "let fixed = Capacitor(value: 220nF ± 10%, package: ChipCap(I0402)) { a: a, b: b }",
            "let c1 = Capacitor(value: 220nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }",
            "let c2 = Capacitor(package: ChipCap(I0402), value: 220nF ± 10%) { a: vin, b: gnd }",
            "let row: [Capacitor; 3] = Capacitor(value: 220nF ± 10%, package: ChipCap(I0402)) { a: vin, b: gnd }",
            "let x = Filter(c: 220nF ± 10%) { a: vin, b: gnd }",
            "let y = Filter(c: 220nF ± 10%) { a: vin, b: gnd }",
        ]
    );
    assert_eq!(
        notes,
        [
            "ops.computed `value` of `c4` is made from other values (`own`); it stays as it is",
            "ops.from_default `value` of `c3` comes from the `default` in `Main`; it stays as it is",
        ]
    );
}

#[test]
fn a_statement_that_gives_others_their_value_says_so_and_an_element_gets_an_override() {
    let before = project(MAIN);
    let (text, notes) = done(&before, &set(&["x.fixed"], "value", "220nF ± 10%"));
    assert_eq!(changed(&format!("{USES}{MAIN}"), &text).len(), 1);
    assert_eq!(
        notes,
        ["ops.also_changed `y.fixed` has `value` from the same place as `x.fixed`"]
    );

    let (text, notes) = done(&before, &set(&["row[1]"], "value", "220nF ± 10%"));
    assert_eq!(
        changed(&format!("{USES}{MAIN}"), &text),
        ["override row[1] { value: 220nF ± 10% }"]
    );
    assert!(notes.is_empty(), "{notes:?}");
    // The override is where it is written now.
    let (text, _) = done(
        &project(text.strip_prefix(USES).unwrap()),
        &set(&["row[1]"], "value", "1µF"),
    );
    assert!(text.contains("override row[1] { value: 1µF }"), "{text}");

    // Nothing says a rated voltage: the calls get one.
    let (text, _) = done(&before, &set(&["c1", "c3"], "v_rated", ">= 16V"));
    assert_eq!(
        text.matches("package: ChipCap(I0402), v_rated: >= 16V").count(),
        2,
        "{text}"
    );
}

/// All of them in one transaction, which one undo takes back.
#[test]
fn an_edit_of_all_is_one_transaction() {
    let mut session = Session::new(project(MAIN));
    let ada = Actor::person("ada");
    let before = session.project().text(&main_file()).unwrap();
    let start = session.revision();
    let op = set(
        &["c1", "c2", "c3", "x.handed", "y.handed"],
        "value",
        "220nF ± 10%",
    );
    let outcome = session.execute(&ada, &[op]).unwrap();
    assert_eq!(outcome, Outcome::Committed(start.next()));
    assert_eq!(
        session
            .project()
            .text(&main_file())
            .unwrap()
            .matches("220nF")
            .count(),
        4
    );
    session.undo(&ada).unwrap();
    assert_eq!(session.project().text(&main_file()).unwrap(), before);
}

#[test]
fn a_parameter_that_one_part_does_not_have_changes_nothing() {
    let wrong = check(&project(MAIN), &set(&["c1", "r"], "dielectric", "X7R")).unwrap_err();
    assert_eq!(wrong.code.as_str(), "ops.unknown_param");
    let nothing = check(&project(MAIN), &set(&["c9"], "value", "1µF")).unwrap_err();
    assert_eq!(nothing.code.as_str(), "ops.unknown_path");
}
