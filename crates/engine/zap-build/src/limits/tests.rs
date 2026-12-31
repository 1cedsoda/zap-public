use std::sync::Arc;

use zap_base::diag::Severity;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_model::Path;

use crate::{Build, BuildOptions, Checks};

/// Two regulators with `inside` in the component and `beside` in the module that uses them.
fn build(inside: &str, beside: &str, release: bool) -> Build {
    let main = format!(
        "use std::units::*
use std::electrical::*
use std::design::*
use std::parts::PartId

component Regulator(part: PartId = PartId {{ manufacturer: \"Maker\", mpn: \"R-1\" }}) {{
  port vin: Net is SupplyIn
  port vout: Net is Supply
  port gnd: Net is Return
  {inside}
}}
component Clamp() {{
  port a: Net
  port k: Net
  limits(unknown)
}}
module Main() {{
  net rail is Supply
  net out is Supply
  net other is Supply
  net gnd is Return
  let u1 = Regulator() {{ vin: rail, vout: out, gnd: gnd }}
  let u2 = Regulator() {{ vin: rail, vout: other, gnd: gnd }}
  {beside}
}}
context Default {{
  root: Main()
  release: {release}
}}
"
    );
    let files = [
        ("zap.toml", "[package]\nname = \"p\"\n".to_owned()),
        ("src/main.zap", main),
    ];
    let files = files.map(|(path, text)| (path.to_owned(), text.into_bytes()));
    let world = Arc::new(ProjectWorld::new(
        MemoryWorld::from_files(files).unwrap(),
        stdlib::embedded(),
    ));
    let main = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    Build::new(world, main, BuildOptions::default())
}

fn told(build: &Build) -> Vec<(Severity, String)> {
    let found = &build.analysis(Checks::Design).diagnostics;
    let errors: Vec<_> = found
        .iter()
        .filter(|d| {
            d.is_error() && !["limits", "release"].contains(&d.code.as_str().split('.').next().unwrap())
        })
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    let of = found.iter().filter(|d| d.code == super::LIMITS_UNKNOWN);
    of.map(|d| (d.severity, d.message.clone())).collect()
}

const VIN: &str = "require(vin, voltage: <= 6V, level: abs_max, because: \"ds page 4\")";
const VOUT: &str = "provide(vout, voltage: 3.3V ± 2%, because: \"ds page 5\")";

#[test]
fn a_part_without_limits_is_told_once_whether_it_says_so_or_not() {
    for inside in ["limits(unknown)", ""] {
        assert_eq!(
            told(&build(inside, "", false)),
            [(
                Severity::Warning,
                "nobody says what `Regulator` bears at `vin`, `vout`: `u1`, `u2`".to_owned()
            )],
            "{inside}"
        );
        let found = told(&build(inside, "", true));
        assert!(
            matches!(found.as_slice(), [(Severity::Error, _)]),
            "{inside}: {found:?}"
        );
    }
}

#[test]
fn a_source_without_limits_and_limits_without_a_source_are_told() {
    let sourced = "limits(datasheet(\"ds page 4\"))";
    let found = told(&build(&format!("{VIN}\n  {sourced}"), "", false));
    assert_eq!(
        found[0].1,
        "`Regulator` has its limits from a datasheet and states none for `vout`: `u1`, `u2`"
    );
    let found = told(&build(&format!("{VIN}\n  {VOUT}\n  limits(unknown)"), "", false));
    assert_eq!(
        found[0].1,
        "`Regulator` states limits for `vin`, `vout` and says that they are unknown: `u1`, `u2`"
    );
    let whole = build(&format!("{VIN}\n  {VOUT}\n  {sourced}"), "", true);
    assert_eq!(told(&whole), []);
    let limits = whole.part_limits(&Path::root().child("u1")).unwrap();
    assert_eq!(limits.text(), "datasheet: ds page 4");
}

#[test]
fn a_design_adds_what_the_library_does_not_know() {
    let beside = "require(u1.vin, voltage: <= 6V, level: abs_max)
  provide(u1.vout, voltage: 3.3V ± 2%)
  limits(catalogue(\"LCSC\"), at: u1)";
    let build = build("limits(unknown)", beside, false);
    let found = told(&build);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.ends_with(": `u2`"), "{found:?}");
    let limits = build.part_limits(&Path::root().child("u1")).unwrap();
    assert_eq!(limits.text(), "catalogue: LCSC");
}

#[test]
fn a_pin_the_library_did_not_understand_is_a_supply_when_it_lies_on_one() {
    let both = format!("{VIN}\n  {VOUT}\n  limits(datasheet(\"ds page 4\"))");
    let found = told(&build(&both, "let d = Clamp() { a: gnd, k: rail }", false));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].1, "nobody says what `Clamp` bears at `k`: `d`");
    // Nobody asks for the limits of a part that is on no supply.
    assert_eq!(
        told(&build(
            &both,
            "net x\n  net y\n  let d = Clamp() { a: x, k: y }",
            false
        )),
        []
    );
}
