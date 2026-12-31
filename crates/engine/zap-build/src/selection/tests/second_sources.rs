//! Second sources (spec section 10.5): a component of its own that is bought where the source names another.

use zap_model::Path;

use super::{Files, SELECT, build, chosen, lock, offer, parts, project, told};
use crate::Checks;
use crate::testing::Outcome;
use zap_solvers::supply::Snapshot;

const PARTS: &str = "use std::units::*
use std::electrical::*
use std::package::*
use std::parts::PartId
use std::model::regulates


component Reg(
  part: PartId = PartId { manufacturer: \"Acme\", mpn: \"REG1\" },
  package: Package = Sot23(3),
  pads: {Pin: PadId} = {vin: 1, gnd: 2, vout: 3},
) {
  port vin: Net
  port gnd: Net
  port vout: Net
  require(vin, voltage: 0V .. 6V)
  out i_max: Current = 600mA
}
component RegOther(
  part: PartId = PartId { manufacturer: \"Other\", mpn: \"REG1\" },
  package: Package = Sot23(3),
  pads: {Pin: PadId} = {vin: 1, gnd: 2, vout: 3},
) for Reg {
  port vin: Net
  port gnd: Net
  port vout: Net
  require(vin, voltage: 0V .. 5.5V)
  out i_max: Current = 500mA
}
component RegBare(
  part: PartId = PartId { manufacturer: \"Bare\", mpn: \"REG9\" },
  package: Package = Sot23(3),
  pads: {Pin: PadId} = {vin: 1, gnd: 2, vout: 3},
) for Reg {
  port vin: Net
  port gnd: Net
  port vout: Net
  out i_max: Current = 600mA
}
";

pub(super) const MAIN: &str = "use std::units::*
use std::electrical::*
use ./parts::Reg

module Main(low: Resistance = 10kΩ) {
  net vin
  net gnd
  vin.voltage = 4V .. 5.25V
  let reg = Reg() { vin: vin, gnd: gnd, vout: nc }
}
";

pub(super) const ALONE: &str = "context Alone extends Proto { quantity: 10 }";

pub(super) fn regulated(main: &str) -> Files {
    let mut files = project(main);
    files.insert("src/parts.zap".to_owned(), PARTS.to_owned());
    files
}

/// `makers` sell the regulator, each with its number.
pub(super) fn sold(makers: &[(&str, &str, &str)]) -> Snapshot {
    let mut out = Snapshot::new("2026-12-16");
    let numbers: std::collections::BTreeSet<&str> = makers.iter().map(|(_, mpn, _)| *mpn).collect();
    for mpn in numbers {
        let of = makers.iter().filter(|(_, m, _)| *m == mpn);
        let offers = of.map(|(maker, mpn, price)| {
            let mut offer = offer(&format!("C-{maker}"), mpn, &[(1, price)]);
            (*maker).clone_into(&mut offer.manufacturer);
            offer
        });
        out.insert(mpn, offers.collect());
    }
    out
}

const OTHER: (&str, &str, &str) = ("Other", "REG1", "0.10");
const BARE: (&str, &str, &str) = ("Bare", "REG9", "0.01");
pub(super) const NAMED: (&str, &str, &str) = ("Acme", "REG1", "0.50");

fn component(files: &Files) -> String {
    chosen(&build(files, "Alone")).lock.parts["reg"].component.clone()
}

/// The component the design is built with.
fn stands(files: &Files) -> String {
    let build = build(files, "Alone");
    let design = &build.elaborated().design;
    let name = design.instance(&Path::parse("reg").unwrap()).unwrap().type_name();
    name.rsplit("::").next().unwrap().to_owned()
}

#[test]
fn the_design_is_built_with_the_second_source_that_is_bought() {
    let mut files = regulated(MAIN);
    let market = sold(&[NAMED, OTHER]);
    let new = lock(&mut files, "Alone", &market);
    assert_eq!(parts(&new.locked.lock), [("reg", "REG1")]);
    assert_eq!(
        (component(&files).as_str(), stands(&files).as_str()),
        ("RegOther", "RegOther")
    );
    assert!(
        files[SELECT].contains("component = \"RegOther\""),
        "{}",
        files[SELECT]
    );
    assert!(told(&files, "Alone").is_empty(), "{:?}", told(&files, "Alone"));
    // The other part can be bought instead.
    let alternates = build(&files, "Alone").alternate_values();
    assert_eq!(
        alternates["reg"]
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>(),
        ["REG1"]
    );
    // The choice starts from what the source says, so choosing again with the choice in place changes nothing.
    let before = files.clone();
    let again = lock(&mut files, "Alone", &market);
    assert!(again.locked.changes.is_empty());
    assert_eq!(files, before);
}

#[test]
fn one_whose_limits_the_design_exceeds_is_not_taken() {
    let main = MAIN.replace("5.25V", "5.8V");
    let mut files = regulated(&main);
    let new = lock(&mut files, "Alone", &sold(&[OTHER]));
    assert_eq!(stands(&files), "Reg");
    let excluded = &new.locked.resolved.excluded;
    let (_, part, why) = excluded.iter().find(|(_, part, _)| part == "Other REG1").unwrap();
    assert_eq!(part, "Other REG1");
    assert!(
        why.starts_with("it breaks erc.range") && why.contains("5.5V"),
        "{why}"
    );
}

#[test]
fn one_that_was_pinned_before_the_limits_were_exceeded_is_an_error() {
    let mut files = regulated(MAIN);
    lock(&mut files, "Alone", &sold(&[OTHER]));
    files.insert("src/main.zap".to_owned(), MAIN.replace("5.25V", "5.8V"));
    let build = build(&files, "Alone");
    let found = &build.analysis(Checks::Design).diagnostics;
    for code in ["lock.violated", "erc.range"] {
        assert!(
            found.iter().any(|d| d.code.as_str() == code && d.is_error()),
            "{code}: {found:?}"
        );
    }
}

#[test]
fn an_assert_reads_the_part_that_is_bought() {
    let main = MAIN.replace("vout: nc }\n", "vout: nc }\n  assert reg.i_max >= 550mA\n");
    let mut files = regulated(&main);
    let new = lock(&mut files, "Alone", &sold(&[OTHER]));
    assert_eq!(stands(&files), "Reg");
    let excluded = &new.locked.resolved.excluded;
    assert!(
        excluded
            .iter()
            .any(|(_, _, why)| why.starts_with("it breaks assert.failed")),
        "{excluded:?}"
    );
}

#[test]
fn one_that_states_less_is_taken_only_where_the_context_allows_it() {
    let mut files = regulated(MAIN);
    let new = lock(&mut files, "Alone", &sold(&[BARE]));
    assert_eq!(stands(&files), "Reg");
    let excluded = &new.locked.resolved.excluded;
    assert!(
        excluded.iter().any(|(_, part, why)| part == "Bare REG9"
            && why.contains("`RegBare` does not state the voltage of `vin`")),
        "{excluded:?}"
    );

    let contexts = files["src/contexts.zap"]
        .replace(
            ALONE,
            "context Alone extends Proto { quantity: 10\n  selection: Selection { unrated: [RegBare] } }",
        )
        .replace("use ./main::Main\n", "use ./main::Main\nuse ./parts::RegBare\n");
    files.insert("src/contexts.zap".to_owned(), contexts);
    // What is pinned stays until somebody lets go of it.
    files.remove(SELECT);
    lock(&mut files, "Alone", &sold(&[BARE]));
    assert_eq!(stands(&files), "RegBare");
    let build = build(&files, "Alone");
    let found = &build.analysis(Checks::Design).diagnostics;
    let unrated: Vec<_> = found
        .iter()
        .filter(|d| d.code.as_str() == "lock.unrated")
        .collect();
    let [unrated] = unrated[..] else {
        panic!("{found:?}")
    };
    assert!(!unrated.is_error() && unrated.path.as_deref() == Some("reg"));
    assert!(unrated.message.contains("`RegBare`") && unrated.message.contains("the voltage of `vin`"));
    let of_ratings =
        |r: &crate::ready::Reason| r.cause == crate::ready::Cause::Ratings && r.finding == *unrated;
    assert_eq!(build.ready().blocks.iter().filter(|r| of_ratings(r)).count(), 1);
}

/// Regulators with a dropout: of the named one the most is known, of the other one `other`.
fn with_dropout(other: &str, assert: &str) -> Files {
    let main = MAIN.replace("vout: nc }\n", &format!("vout: nc }}\n  assert {assert}\n"));
    let mut files = regulated(&main);
    let i_max = |amps: &str| format!("  out i_max: Current = {amps}\n");
    let parts = PARTS
        .replace(
            &i_max("600mA"),
            &format!("{}  out drop: Voltage = <= 400mV\n", i_max("600mA")),
        )
        .replace(
            &i_max("500mA"),
            &format!("{}  out drop: Voltage = {other}\n", i_max("500mA")),
        );
    files.insert("src/parts.zap".to_owned(), parts);
    files
}

/// What the design is told, without the lints of the source.
fn judged(files: &Files) -> Vec<zap_base::diag::Diagnostic> {
    let build = build(files, "Alone");
    let found = build.analysis(Checks::Design).diagnostics.iter().cloned();
    found.filter(|d| !d.code.as_str().starts_with("lint.")).collect()
}
/// The context allows `RegOther`.
fn allow_other(files: &mut Files) {
    let allowing =
        "context Alone extends Proto { quantity: 10\n  selection: Selection { unrated: [RegOther] }\n}";
    let contexts = files["src/contexts.zap"].replace(ALONE, allowing).replace(
        "use ./main::Main\n",
        "use ./main::Main\nuse ./parts::RegOther\nuse std::design::waive\n",
    );
    files.insert("src/contexts.zap".to_owned(), contexts);
    files.remove(SELECT);
}

#[test]
fn a_typical_value_is_no_limit() {
    let mut files = with_dropout("Range { nominal: 320mV }", "vin.voltage >= 3.3V + reg.drop");
    let new = lock(&mut files, "Alone", &sold(&[OTHER]));
    assert_eq!(stands(&files), "Reg");
    let excluded = &new.locked.resolved.excluded;
    let states_less = |why: &String| why.contains("`RegOther` does not state `drop`");
    assert!(
        excluded.iter().any(|(_, _, why)| states_less(why)),
        "{excluded:?}"
    );

    // Allowed by name it is taken, and the assert that rests on the value is open.
    allow_other(&mut files);
    lock(&mut files, "Alone", &sold(&[OTHER]));
    assert_eq!(stands(&files), "RegOther");
    let found = judged(&files);
    let codes: Vec<&str> = found.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["lock.unrated", "assert.undecided"], "{found:?}");
    let open = &found[1].message;
    assert!(
        open.contains("`reg.drop` of `RegOther` is only typical (320mV)"),
        "{open}"
    );

    // Whoever takes it says why.
    let because = "  waive(\"lock.unrated\", at: reg, because: \"why\")\n  \
                   waive(\"assert.undecided\", at: reg, because: \"why\")\n";
    let text = files["src/contexts.zap"].replace("[RegOther] }\n", &format!("[RegOther] }}\n{because}"));
    files.insert("src/contexts.zap".to_owned(), text);
    assert!(judged(&files).is_empty(), "{:?}", judged(&files));
    // What does not look at the lock does not call the waiver idle.
    let build = build(&files, "Alone");
    let rules = &build.analysis(Checks::Rules).diagnostics;
    assert!(
        rules.iter().all(|d| d.code.as_str() != "waive.unused"),
        "{rules:?}"
    );
}

#[test]
fn leave_to_state_less_does_not_excuse_other_open_asserts() {
    let mut files = with_dropout("Range { nominal: 320mV }", "reg.i_max >= 550mA");
    let parts = files["src/parts.zap"].replace("= 500mA", "= 500mA .. 600mA");
    files.insert("src/parts.zap".to_owned(), parts);
    allow_other(&mut files);
    let new = lock(&mut files, "Alone", &sold(&[OTHER]));
    assert_eq!(stands(&files), "Reg");
    let excluded = &new.locked.resolved.excluded;
    assert!(
        excluded
            .iter()
            .any(|(_, _, why)| why.starts_with("it breaks assert.undecided")),
        "{excluded:?}"
    );
}

#[test]
fn a_sealed_block_keeps_the_part_it_names() {
    let mut files = regulated(&MAIN.replace("let reg", "sealed let reg"));
    lock(&mut files, "Alone", &sold(&[OTHER]));
    assert_eq!((component(&files).as_str(), stands(&files).as_str()), ("", "Reg"));
}

#[test]
fn a_test_runs_with_the_part_that_is_bought() {
    let main = MAIN
        .replace(
            "use std::electrical::*\n",
            "use std::electrical::*\nuse std::test::*\n",
        )
        .replace(
            "  net vin\n  net gnd\n",
            "  net vin is Supply\n  net gnd is Return\n  net out\n",
        )
        .replace("vout: nc", "vout: out");
    let test = "test Output for Main {
  let r = operating_point(supply: [ramp(vin, from: 5V, to: 5V, in: 0s)])
  assert r.v(out).min >= 3.2V
}
";
    let mut files = regulated(&format!("{main}{test}"));
    let model = |amount: &str| {
        format!(
            "  out v_out: Voltage = 3.3V ± {amount}
  regulates(vin, vout, gnd, voltage: v_out, quiescent: 10µA, dropout: 300mV, limit: i_max)
"
        )
    };
    let named = "  out i_max: Current = 600mA\n}\ncomponent RegOther(";
    let other = "  out i_max: Current = 500mA\n";
    let parts = PARTS
        .replace(named, &format!("{}{named}", model("1%")))
        .replace(other, &format!("{}{other}", model("5%")));
    let parts = parts.replace(
        ") for Reg {\n  port vin: Net\n  port gnd: Net\n  port vout: Net\n  out",
        ") {\n  port vin: Net\n  port gnd: Net\n  port vout: Net\n  out",
    );
    files.insert("src/parts.zap".to_owned(), parts);
    let run = |files: &Files| {
        let report = build(files, "Alone").test(None, &|_| true, &[]);
        (report.tests[0].outcome, format!("{report:#?}"))
    };
    let (outcome, report) = run(&files);
    assert_eq!(outcome, Outcome::Passed, "{report}");
    lock(&mut files, "Alone", &sold(&[OTHER]));
    assert_eq!(stands(&files), "RegOther");
    let (outcome, report) = run(&files);
    assert_eq!(outcome, Outcome::Failed, "{report}");
}

/// A resistor whose range follows from the output of the regulator: 9.26 to 10.9 kΩ with ± 1 %, 9.63 to 10.4 kΩ with ± 5 %.
fn followed() -> Files {
    let main = MAIN
        .replace("use ./parts::Reg\n", "use std::passive::Resistor\nuse std::package::*\nuse ./parts::Reg\n")
        .replace(
            "vout: nc }\n",
            "vout: nc }
  net a
  let r = Resistor(value: reg.v_out.max / 0.36mA .. reg.v_out.min / 0.30mA, package: Chip(I0402)) { a: a, b: gnd }
",
        );
    let mut files = regulated(&main);
    let parts = PARTS
        .replace(
            "  out i_max: Current = 500mA\n",
            "  out i_max: Current = 500mA\n  out v_out: Voltage = 3.3V ± 5%\n",
        )
        .replace(
            "  out i_max: Current = 600mA\n",
            "  out i_max: Current = 600mA\n  out v_out: Voltage = 3.3V ± 1%\n",
        );
    files.insert("src/parts.zap".to_owned(), parts);
    files
}

/// The regulators of `makers`, and resistors: cheap ones of 5 %, dear ones of 1 %.
fn sold_with_resistors(makers: &[(&str, &str, &str)]) -> Snapshot {
    let mut out = super::market();
    out.parts.extend(sold(makers).parts);
    out
}

#[test]
fn the_parts_around_it_are_chosen_for_its_data() {
    let mut files = followed();
    let new = lock(&mut files, "Alone", &sold_with_resistors(&[NAMED]));
    assert_eq!(new.locked.lock.parts["r"].mpn, "RC0402JR-0710KL");

    let mut files = followed();
    let new = lock(&mut files, "Alone", &sold_with_resistors(&[OTHER]));
    assert_eq!(stands(&files), "RegOther");
    assert_eq!(
        new.locked.lock.parts["r"].mpn, "RC0402FR-0710KL",
        "{:?}",
        new.locked.resolved.excluded
    );
    assert!(told(&files, "Alone").is_empty(), "{:?}", told(&files, "Alone"));
}

#[test]
fn an_alternate_beside_it_fits_its_data_too() {
    let mut files = followed();
    let market = sold_with_resistors(&[OTHER, NAMED]);
    lock(&mut files, "Alone", &market);
    // Chosen again for more boards, where the parts are kept and the named regulator is the alternate.
    let more = files["src/contexts.zap"].replace("Proto { quantity: 10 }", "Proto { quantity: 20 }");
    files.insert("src/contexts.zap".to_owned(), more);
    let new = lock(&mut files, "Alone", &market);
    let parts = &new.locked.lock.parts;
    let alternates =
        |path: &str| -> Vec<&str> { parts[path].alternates.iter().map(|a| a.mpn.as_str()).collect() };
    assert_eq!(alternates("reg"), ["REG1"]);
    assert_eq!(parts["r"].mpn, "RC0402FR-0710KL");
    assert!(
        !alternates("r").contains(&"RC0402JR-0710KL"),
        "{:?}",
        alternates("r")
    );
}

#[test]
fn a_pinned_part_that_its_data_leaves_no_room_for_is_an_error() {
    let mut files = followed();
    lock(&mut files, "Alone", &sold_with_resistors(&[OTHER]));
    let pins = files[SELECT].replace("RC0402FR-0710KL", "RC0402JR-0710KL");
    files.insert(SELECT.to_owned(), pins);
    let build = build(&files, "Alone");
    let found = &build.analysis(Checks::Design).diagnostics;
    let violated: Vec<_> = found
        .iter()
        .filter(|d| d.code.as_str() == "lock.violated")
        .collect();
    let [violated] = violated[..] else {
        panic!("{found:?}")
    };
    assert_eq!(violated.path.as_deref(), Some("r"));
    assert!(
        violated.message.contains("RC0402JR-0710KL"),
        "{}",
        violated.message
    );
    // Only that part is chosen again.
    let new = lock(&mut files, "Alone", &sold_with_resistors(&[OTHER]));
    assert_eq!(stands(&files), "RegOther");
    assert_eq!(new.locked.lock.parts["r"].mpn, "RC0402FR-0710KL");
}

#[test]
fn one_that_leaves_no_part_for_its_neighbour_is_not_taken() {
    let mut files = followed();
    // 9.95 to 10.05 kΩ with ± 5 %.
    let main = files["src/main.zap"]
        .replace("0.36mA", "0.3482mA")
        .replace("0.30mA", "0.3119mA");
    files.insert("src/main.zap".to_owned(), main);
    let new = lock(&mut files, "Alone", &sold_with_resistors(&[OTHER]));
    assert_eq!(stands(&files), "Reg");
    let excluded = &new.locked.resolved.excluded;
    assert!(
        excluded
            .iter()
            .any(|(_, _, why)| why == "with it no part fits `r`"),
        "{excluded:?}"
    );
}
