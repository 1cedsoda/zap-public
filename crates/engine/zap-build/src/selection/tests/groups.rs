//! Parts chosen together (spec section 10.5): a divider, a filter and the feedback of a converter from std.

use super::{Files, PARTS, SELECT, build, chosen, lock, offer, parts, project, told};
use crate::Checks;
use zap_solvers::solver::State;
use zap_solvers::supply::Snapshot;

const USES: &str = "use std::units::*
use std::electrical::*
use std::package::*
use std::passive::*
use std::parts::Tps563201

module Main(low: Resistance = 10kΩ) {
  net a
  net m
  net g
";

fn main(body: &str) -> Files {
    project(&format!("{USES}{body}}}\n"))
}

fn divider(v_out: &str) -> Files {
    main(&format!(
        "  let d = Divider(v_in: 5V, v_out: {v_out}, package: Chip(I0402)) {{ top: a, tap: m, bot: g }}\n"
    ))
}

/// The resistors `values` of 1 %, each at its price.
fn sold(values: &[(&str, &str)]) -> Snapshot {
    let mut out = Snapshot::new("2026-12-16");
    for (value, price) in values {
        let mpn = format!("RC0402FR-07{value}L");
        out.insert(&mpn, vec![offer(&format!("C{value}"), &mpn, &[(1, price)])]);
    }
    out
}

const SHOP: [(&str, &str); 5] = [
    ("1K", "0.001"),
    ("5K1", "0.001"),
    ("10K", "0.001"),
    ("20K", "0.001"),
    ("47K", "0.001"),
];

/// The asserts that do not hold, or not for certain.
fn open(files: &Files) -> Vec<(String, bool)> {
    let build = build(files, "Alone");
    let found = &build.analysis(Checks::Design).diagnostics;
    let of = found.iter().filter(|d| d.code.as_str().starts_with("assert."));
    of.map(|d| (d.code.as_str().to_owned(), d.is_error())).collect()
}

#[test]
fn a_divider_gets_two_resistors_that_can_be_bought_and_hold_it() {
    let mut files = divider("3.3V ± 3%");
    assert!(!open(&files).is_empty(), "nothing is chosen yet");
    let new = lock(&mut files, "Alone", &sold(&SHOP));
    let expected = [("d.r_bottom", "RC0402FR-0710KL"), ("d.r_top", "RC0402FR-075K1L")];
    assert_eq!(parts(&new.locked.lock), expected);
    let reason = &new.locked.lock.parts["d.r_top"].reason;
    assert!(reason.contains("fit together with `d.r_bottom`"), "{reason}");
    assert_eq!(open(&files), []);
    assert_eq!(told(&files, "Alone"), []);
    assert_eq!(chosen(&build(&files, "Alone")).outcome.state, State::Reused);
}

#[test]
fn another_voltage_changes_what_it_has_to() {
    let mut files = divider("3.3V ± 3%");
    lock(&mut files, "Alone", &sold(&SHOP));
    let before = files[SELECT].clone();
    // Still held by the pair: nothing changes, though there are cheaper ones now.
    let mut shop = SHOP.to_vec();
    shop.extend([("10K2", "0.0001"), ("5K23", "0.0001")]);
    files.insert(
        "src/main.zap".into(),
        divider("3.32V ± 3%")["src/main.zap"].clone(),
    );
    let kept = lock(&mut files, "Alone", &sold(&shop));
    let pair = [("d.r_bottom", "RC0402FR-0710KL"), ("d.r_top", "RC0402FR-075K1L")];
    assert_eq!(parts(&kept.locked.lock), pair);
    assert_ne!(files[SELECT], before, "it was asked for something else");

    files.insert(
        "src/main.zap".into(),
        divider("2.5V ± 3%")["src/main.zap"].clone(),
    );
    assert!(
        told(&files, "Alone")
            .iter()
            .any(|(code, error)| code == "lock.violated" && *error)
    );
    let moved = lock(&mut files, "Alone", &sold(&SHOP));
    let now = parts(&moved.locked.lock);
    assert_eq!(now[0].1, now[1].1, "one part for both: {now:?}");
    assert!(
        pair.iter().any(|(_, mpn)| *mpn == now[0].1),
        "one of them stayed: {now:?}"
    );
    assert_eq!(open(&files), []);
}

#[test]
fn without_a_pair_the_lock_names_the_nearest() {
    let mut files = divider("3.3V ± 0.1%");
    let new = lock(&mut files, "Alone", &sold(&SHOP));
    let why = new.locked.lock.parts["d.r_top"].breaks.join("; ");
    for said in [
        "no parts that can be had hold this together",
        "the nearest are",
        "% off",
        "not within 3.297 .. 3.303",
    ] {
        assert!(why.contains(said), "`{said}` in: {why}");
    }
    let reason = &new.locked.lock.parts["d.r_top"].reason;
    assert!(reason.contains("this is the nearest"), "{reason}");
    assert!(told(&files, "Alone").contains(&("lock.violated".to_owned(), true)));
}

#[test]
fn a_filter_gets_a_resistor_and_a_capacitor() {
    let mut files = main(
        "  let f = RcFilter(cutoff: 1.6kHz ± 25%, package: Chip(I0402), cap_package: ChipCap(I0402)) \
         { input: a, output: m, gnd: g }\n",
    );
    let new = lock(&mut files, "Alone", &sold(&SHOP));
    let chosen = parts(&new.locked.lock);
    assert!(
        chosen.len() == 2 && chosen.iter().all(|(_, mpn)| !mpn.is_empty()),
        "{chosen:?}"
    );
    let reason = &new.locked.lock.parts["f.c"].reason;
    assert!(reason.contains("fit together with `f.r`"), "{reason}");
    assert!(new.locked.lock.parts.values().all(|p| p.breaks.is_empty()));
    assert_eq!(open(&files), []);
}

/// The real case: the reference of the TPS563201 is known to 2.5 %, and the resistors have to live with it.
#[test]
fn the_feedback_of_a_converter_is_sized_for_its_output() {
    let feedback = |tolerance: &str| {
        main(&format!(
            "  net sw\n  net bst\n  let u = Tps563201() {{ vin: a, gnd: g, en: a, sw: sw, fb: m, bst: bst }}\n  net out_\n  \
             let d = Divider(v_in: 3.3V, current: 20µA .. 500µA, package: Chip(I0402)) {{ top: out_, tap: m, bot: g }}\n  \
             out v_reached: Voltage = u.v_fb / d.ratio\n  \
             assert v_reached in 3.3V ± {tolerance}\n"
        ))
    };
    let mut files = feedback("5%");
    let shop = [
        ("10K", "0.001"),
        ("33K", "0.001"),
        ("33K2", "0.001"),
        ("47K", "0.001"),
    ];
    let new = lock(&mut files, "Alone", &sold(&shop));
    let of = |path: &str| new.locked.lock.parts[path].mpn.as_str();
    assert_eq!(of("d.r_bottom"), "RC0402FR-0710KL");
    assert!(of("d.r_top").starts_with("RC0402FR-0733K"), "{}", of("d.r_top"));
    assert_eq!(open(&files), []);
    // The tolerance of the reference alone is more than that.
    let mut files = feedback("2%");
    lock(&mut files, "Alone", &sold(&shop));
    assert!(files.contains_key(PARTS) && told(&files, "Alone").contains(&("lock.violated".to_owned(), true)));
}
