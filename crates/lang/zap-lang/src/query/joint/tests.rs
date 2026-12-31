use super::super::super::tests::main;
use super::super::design::build;
use super::*;

/// Two resistors from 5 V to ground, with `body` about them.
fn joints(body: &str) -> Vec<Joint> {
    let text = format!(
        "module Main() {{\n  net a\n  net m\n  net g\n  let top = Resistor(value: 1kΩ .. 1MΩ) {{ a: a, b: m }}\n  \
         let bottom = Resistor(value: 1kΩ .. 1MΩ) {{ a: m, b: g }}\n  let load = Resistor(value: 1MΩ ± 1%) {{ a: m, b: g }}\n  \
         {body}\n}}\n"
    );
    let checked = main(&text);
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let w = World::new(&checked);
    let design = build(&w).expect("a design");
    let parts = ["top", "bottom"].map(|p| (p.to_owned(), &["value"][..]));
    of_design(&w, &design, &parts.into())
}

fn ohms(lo: i64, hi: i64) -> Limits {
    Limits::new(lo, hi)
}

/// The values of `top` and `bottom` in the order the condition reads them.
fn sets(joint: &Joint, top: Limits, bottom: Limits) -> Vec<Limits> {
    let of = |(part, _): &(String, String)| if part == "top" { top } else { bottom };
    joint.reads().iter().map(of).collect()
}

#[test]
fn a_condition_is_followed_through_the_fields_between() {
    let bodies = [
        "assert 5V / (1 + top.value / bottom.value) in 2.4V .. 2.6V",
        "out v_mid: Voltage = 5V / (1 + top.value / bottom.value)\n  assert v_mid in 2.4V .. 2.6V",
        "out k: Ratio = 1 + top.value / bottom.value\n  out v_mid: Voltage = 5V / k\n  assert v_mid in 2.4V .. 2.6V",
    ];
    for body in bodies {
        let joints = joints(body);
        let [joint] = &joints[..] else {
            panic!("{} for {body}", joints.len())
        };
        let at = |top, bottom| joint.judge(&sets(joint, top, bottom), false);
        let same = at(ohms(9_900, 10_100), ohms(9_900, 10_100));
        assert_eq!((same.holds, same.miss), (Some(true), 0.0), "{body}");
        assert!(same.off < 0.01, "{same:?}");
        // One half of the values is beyond the edge.
        let edge = at(ohms(9_000, 11_000), ohms(9_000, 11_000));
        assert_eq!(edge.holds, None);
        assert!((edge.miss - (2.75 - 2.6) / 2.6).abs() < 1e-9, "{edge:?}");
        assert_eq!(at(ohms(1_000, 1_000), ohms(9_000, 9_000)).holds, Some(false));
    }
}

#[test]
fn only_what_two_open_parts_decide_is_joint() {
    let of = |body: &str| joints(body).len();
    assert_eq!(of("assert top.value >= 2kΩ"), 0, "one part");
    assert_eq!(
        of("assert top.value + load.value <= 3MΩ"),
        0,
        "`load` is not among the parts"
    );
    assert_eq!(of("assert top.value + bottom.value + load.value <= 3MΩ"), 1);
    assert_eq!(
        of("out free: Resistance\n  assert top.value + bottom.value <= free"),
        0,
        "nothing says what `free` is"
    );
}

/// A bound of one part, as `x.max`, is anywhere in the values that many parts have.
#[test]
fn many_parts_are_ruled_out_only_if_each_of_them_is() {
    let joints = joints("assert top.value.max <= 2 * bottom.value.min");
    let joint = &joints[0];
    let wide = joint.judge(&sets(joint, ohms(1_000, 100_000), ohms(1_000, 100_000)), true);
    assert_eq!((wide.holds, wide.miss), (None, 0.0));
    let none = joint.judge(&sets(joint, ohms(50_000, 100_000), ohms(1_000, 10_000)), true);
    assert_eq!(none.holds, Some(false));
    let one = joint.judge(&sets(joint, ohms(9_900, 10_100), ohms(9_900, 10_100)), false);
    assert_eq!(one.holds, Some(true));
}

#[test]
fn the_text_says_what_it_comes_to() {
    let joints = joints("assert 5V / (1 + top.value / bottom.value) in 2.4V .. 2.6V");
    let joint = &joints[0];
    let told = joint.told(&sets(joint, ohms(9_000, 11_000), ohms(9_000, 11_000)));
    assert_eq!(told, "it comes to 2.25 .. 2.75, not within 2.4 .. 2.6");
}

/// The key follows what is asked for, and no other part of the design.
#[test]
fn the_key_is_that_of_the_condition() {
    let key = |body: &str| joints(body)[0].key();
    let asked = "assert 5V / (1 + top.value / bottom.value) in 2.4V .. 2.6V";
    let more = format!("let t = TestPoint() {{ p: m }}\n  assert load.value >= 1kΩ\n  {asked}");
    assert_eq!(key(asked), key(&more));
    assert_ne!(key(asked), key(&asked.replace("2.6V", "2.7V")));
}
