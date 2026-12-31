use super::super::super::super::tests::main;
use super::super::super::design::check;

const HEAD: &str = "use std::units::*\nuse std::electrical::*\nuse std::passive::{Resistor, Capacitor, TestPoint}\n\
    module Inner(n: Int = 1) {\n  port p: Net\n  let r = Resistor(value: 47kΩ) { a: p, b: p }\n  \
    let t: [TestPoint; n] = TestPoint() { p }\n}\n";

/// The codes of a module body between two resistors, and the paths of its instances.
fn built(body: &str) -> (Vec<String>, Vec<String>) {
    let checked = main(&format!(
        "{HEAD}module Main() {{\n  net v {{ voltage: 5V }}\n  net g\n  let r1 = Resistor(value: 1kΩ) {{ a: v, b: g }}\n\
         {body}\n  let r2 = Resistor(value: 10kΩ) {{ a: v, b: g }}\n}}\n"
    ));
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let (design, found) = check(&checked);
    let design = design.unwrap();
    let paths = design.instances.iter().skip(1).map(|i| i.path.to_string());
    let paths = paths.collect();
    (found.iter().map(|d| d.code.as_str().to_owned()).collect(), paths)
}

fn sound(body: &str) -> String {
    let (codes, mut paths) = built(body);
    assert_eq!(codes, Vec::<String>::new(), "{paths:?}");
    paths.retain(|p| p != "r1" && p != "r2");
    paths.sort();
    paths.join(" ")
}

#[test]
fn a_query_over_parameters_is_a_length_a_loop_and_a_guard() {
    let big = "(Resistor where value >= 5kΩ)";
    assert_eq!(
        sound(&format!(
            "  let t: [TestPoint; {big}.len] = TestPoint() {{ p: v }}"
        )),
        "t[0]"
    );
    assert_eq!(
        sound(
            "  gen { for (r, i) in [(1, 2)] { for x in Resistor where value < 5kΩ { let t[i] = TestPoint() { p: x.a } } } }"
        ),
        "t[2]"
    );
    assert_eq!(
        sound(&format!(
            "  when {big}.len == 1 {{ let t = TestPoint() {{ p: v }} }}"
        )),
        "t"
    );
    assert_eq!(
        sound(&format!(
            "  when {big}.len > 1 {{ let t = TestPoint() {{ p: v }} }}"
        )),
        ""
    );
    assert_eq!(
        sound("  gen { for i in 0..(Resistor where true).len { let t[i] = TestPoint() { p: v } } }"),
        "t[0] t[1]"
    );
}

#[test]
fn it_sees_what_is_below_and_what_a_guard_adds() {
    assert_eq!(
        sound(
            "  let t: [TestPoint; (Resistor where value > r1.value).len] = TestPoint() { p: v }\n  \
             let i = Inner(n: 0) { p: v }"
        ),
        "i i.r t[0] t[1]"
    );
    assert_eq!(
        sound(
            "  when (Resistor where true).len == 3 { let t = TestPoint() { p: v } }\n  \
             when r1.value > 0Ω { let r3 = Resistor(value: 1Ω) { a: v, b: g } }"
        ),
        "r3 t"
    );
    // A whole number of a child is structure too.
    assert_eq!(
        sound("  let i = Inner(n: (pins of r1).len) { p: v }"),
        "i i.r i.t[0] i.t[1]"
    );
}

#[test]
fn two_queries_wait_for_each_other_in_either_order() {
    let first = "  let c: [Capacitor; (TestPoint where true).len] = Capacitor(value: 1nF) { a: v, b: g }\n";
    let second = "  let t: [TestPoint; (Resistor where true).len] = TestPoint() { p: v }\n";
    let both = "c[0] c[1] t[0] t[1]";
    assert_eq!(sound(&format!("{first}{second}")), both);
    assert_eq!(sound(&format!("{second}{first}")), both);
}

#[test]
fn an_answer_that_its_own_statement_changes_is_a_circle() {
    let (codes, _) = built("  let t: [TestPoint; (TestPoint where true).len + 1] = TestPoint() { p: v }");
    assert_eq!(codes, ["elab.cycle"]);
    let (codes, _) =
        built("  when (Resistor where true).len == 2 { let r3 = Resistor(value: 1Ω) { a: v, b: g } }");
    assert_eq!(codes, ["elab.cycle"]);
}

#[test]
fn a_query_over_fields_comes_too_late() {
    let (codes, _) = built("  let t: [TestPoint; (nets where voltage >= 3V).len] = TestPoint() { p: v }");
    assert_eq!(codes, ["phase.too_late"]);
    let (codes, _) = built("  when (pins of r1 where is Supply).len == 0 { let t = TestPoint() { p: v } }");
    assert_eq!(codes, ["phase.too_late"]);
}
