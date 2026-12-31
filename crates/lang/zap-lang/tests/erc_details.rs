// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What the electrical rules say, beyond the code and line the corpus checks: the instance paths of findings inside
//! blocks, the labels a person reads the evidence from, sums of currents, which of two equal returns is the main one.

use zap_base::diag::{Diagnostic, FileId, apply_fixes};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::check;
use zap_lang::facts::lower;
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design::build;
use zap_lang::query::world::World as Queries;

const PRELUDE: &str =
    "use std::units::*\nuse std::electrical::*\nuse std::passive::{Resistor, Capacitor}\n\n";

/// The findings of the electrical rules about `source` after the prelude, with the text and its file.
fn judged(source: &str) -> (Vec<Diagnostic>, String, FileId) {
    judged_text(format!("{PRELUDE}{source}"))
}

fn judged_text(text: String) -> (Vec<Diagnostic>, String, FileId) {
    let files = MemoryWorld::builder().file("main.zap".to_owned(), text.clone());
    let world = ProjectWorld::new(files.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("main.zap").unwrap())
        .unwrap();
    let checked = check(&world, root, &ProjectLinks::default());
    let errors: Vec<&Diagnostic> = checked.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let w = Queries::new(&checked);
    let design = build(&w).expect("a design");
    let mut found = lower(&w, &design, &Options::default(), None).diagnostics;
    found.retain(|d| d.code.as_str().starts_with("erc."));
    (found, text, root)
}

fn erc(source: &str) -> Vec<Diagnostic> {
    judged(source).0
}

fn one<'a>(findings: &'a [Diagnostic], code: &str) -> &'a Diagnostic {
    let matching: Vec<&Diagnostic> = findings.iter().filter(|d| d.code.as_str() == code).collect();
    let [one] = matching.as_slice() else {
        panic!("one {code} in {findings:#?}");
    };
    one
}

/// The message, then the labels, as a person reads them.
fn told(d: &Diagnostic) -> Vec<&str> {
    let labels = d.labels.iter().map(|l| l.message.as_str());
    [d.message.as_str()].into_iter().chain(labels).collect()
}

#[test]
fn findings_inside_blocks_carry_the_instance_path() {
    let found = erc("\
component Chip() {
  port vdd: Net is Supply
  port gnd: Net is Return
  require(vdd, voltage: 3.0V .. 3.6V)
}
module Block() {
  port vdd: Net
  port gnd: Net
  let u = Chip() { vdd: vdd, gnd: gnd }
}
module Main() {
  net v5 is Supply { voltage: 5V }
  net gnd is Return
  let b1 = Block() { vdd: v5, gnd: gnd }
  let b2 = Block() { vdd: v5, gnd: gnd }
}
");
    let paths: Vec<Option<&str>> = found.iter().map(|d| d.path.as_deref()).collect();
    assert_eq!(paths, [Some("b1.u"), Some("b2.u")], "{found:#?}");
    assert!(found.iter().all(|d| d.code.as_str() == "erc.range"));
    assert_eq!(
        told(&found[0]),
        [
            "`b1.u.vdd` requires voltage `3V .. 3.6V`, but its net `v5` carries `5V`",
            "required here",
            "the voltage `5V` of `v5` is stated here",
        ]
    );
}

#[test]
fn currents_add_up_against_sources_and_absolute_maxima() {
    let found = erc("\
component Reg(active: Bool = true) {
  port vout: Net is Supply
  port gnd: Net is Return
  when active { provide(vout, voltage: 3.3V, current: <= 100mA) }
}
component Load() {
  port vdd: Net is Supply
  port gnd: Net is Return
  require(vdd, current: 80mA)
  require(vdd, current: <= 150mA, level: abs_max)
}
module Main() {
  net v3 is Supply
  net gnd is Return
  let r1 = Reg() { vout: v3, gnd: gnd }
  let r2 = Reg() { vout: v3, gnd: gnd }
  let a = Load() { vdd: v3, gnd: gnd }
  let b = Load() { vdd: v3, gnd: gnd }
  let c = Load() { vdd: v3, gnd: gnd }
}
");
    let overload = one(&found, "erc.overload");
    assert_eq!(overload.path.as_deref(), Some("r1"));
    assert_eq!(
        told(overload),
        [
            "the pins on `v3` draw `240mA` together, but its sources deliver `<= 200mA`",
            "`r1.vout` delivers `<= 100mA`",
            "`r2.vout` delivers `<= 100mA`",
            "`a.vdd` draws `80mA`",
            "`b.vdd` draws `80mA`",
            "`c.vdd` draws `80mA`",
        ]
    );
    let maxima: Vec<&Diagnostic> = found
        .iter()
        .filter(|d| d.code.as_str() == "erc.abs_max")
        .collect();
    let paths: Vec<Option<&str>> = maxima.iter().map(|d| d.path.as_deref()).collect();
    assert_eq!(paths, [Some("a"), Some("b"), Some("c")]);
    assert_eq!(
        told(maxima[0]),
        [
            "`a.vdd` carries at most `<= 150mA` (absolute maximum), but the pins on `v3` draw `240mA` together",
            "absolute maximum rating here",
            "`a.vdd` draws `80mA`",
            "`b.vdd` draws `80mA`",
            "`c.vdd` draws `80mA`",
        ]
    );
}

#[test]
fn a_source_that_a_condition_switches_off_delivers_nothing() {
    let found = erc("\
component Reg(active: Bool = true) {
  port vout: Net is Supply
  port gnd: Net is Return
  when active { provide(vout, voltage: 3.3V, current: <= 100mA) }
}
component Load() {
  port vdd: Net is Supply
  port gnd: Net is Return
  require(vdd, current: 150mA)
}
module Main() {
  net v3 is Supply
  net gnd is Return
  let r1 = Reg() { vout: v3, gnd: gnd }
  let r2 = Reg(active: false) { vout: v3, gnd: gnd }
  let a = Load() { vdd: v3, gnd: gnd }
}
");
    assert_eq!(
        told(one(&found, "erc.overload")),
        [
            "the pins on `v3` draw `150mA` together, but its sources deliver `<= 100mA`",
            "`r1.vout` delivers `<= 100mA`",
            "`a.vdd` draws `150mA`",
        ]
    );
}

#[test]
fn currents_within_the_absolute_maximum_pass() {
    let found = erc("\
component Load() {
  port vdd: Net is Supply
  port gnd: Net is Return
  require(vdd, current: 50mA)
  require(vdd, current: <= 100mA, level: abs_max)
}
module Main() {
  net v3 is Supply
  net gnd is Return
  let a = Load() { vdd: v3, gnd: gnd }
  let b = Load() { vdd: v3, gnd: gnd }
}
");
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn the_first_of_equally_large_returns_is_the_main_one() {
    let found = erc("\
component Part() {
  port vdd: Net is Supply
  port gnd: Net is Return
}
module Main() {
  net v3 is Supply
  net g1 is Return
  net g2 is Return
  let a = Part() { vdd: v3, gnd: g1 }
  let b = Part() { vdd: v3, gnd: g1 }
  let c = Part() { vdd: v3, gnd: g2 }
  let d = Part() { vdd: v3, gnd: g2 }
}
");
    let island = one(&found, "erc.ground_island");
    assert_eq!(island.path.as_deref(), Some("g2"));
    assert_eq!(
        told(island),
        [
            "the return net `g2` is not tied to `g1`: no part has pins on both",
            "`g1` is the main return",
        ]
    );
}

#[test]
fn rail_voltages_come_from_what_the_sources_provide() {
    let found = erc("\
component Reg(v: Voltage) {
  port vout: Net is Supply
  port gnd: Net is Return
  provide(vout, current: <= 1A, voltage: v)
}
component Part() {
  port vdd: Net is Supply
  port gnd: Net is Return
  port io: Net
}
module Main() {
  net v3 is Supply
  net v5 is Supply
  net gnd is Return
  net sig
  let r3 = Reg(v: 3.3V) { vout: v3, gnd: gnd }
  let r5 = Reg(v: 5V) { vout: v5, gnd: gnd }
  let a = Part() { vdd: v3, gnd: gnd, io: sig }
  let b = Part() { vdd: v5, gnd: gnd, io: sig }
}
");
    assert_eq!(
        told(one(&found, "erc.domain_crossing")),
        [
            "the net `sig` joins `a` (supplied from `v3` at `3.3V`) and `b` (supplied from `v5` at `5V`) without a part in both domains",
            "`a` is here",
            "`b` is here",
            "`r3.vout` provides `3.3V`",
            "`r5.vout` provides `5V`",
        ]
    );
}

#[test]
fn a_part_in_a_block_gets_its_purpose_in_the_names_of_the_block() {
    let source = "\
    use std::design::needs

    meaning NeedsPd: Digital { needs(self, PullDown) }
component Part() {
  port gnd: Net is Return
  port en: Net is NeedsPd
}
module Block() {
  port gnd: Net
  port en: Net
  let u = Part() { gnd: gnd, en: en }
  let r = Resistor(value: 10kΩ) { a: en, b: gnd }
}
module Main() {
  net gnd is Return
  net en
  let blk = Block() { gnd: gnd, en: en }
}
";
    let (found, text, file) = judged(source);
    let implicit = one(&found, "erc.obligation_implicit");
    assert_eq!(implicit.path.as_deref(), Some("blk.r"));
    assert_eq!(
        told(implicit),
        [
            "`blk.r` meets `PullDown` of the net `en` but does not say so",
            "`PullDown` is needed here",
        ]
    );
    let fixes: Vec<_> = implicit.fixes.iter().collect();
    let fixed = apply_fixes(&fixes, &|of| (of == file).then_some(text.as_str()));
    let fixed = &fixed.files[&file];
    assert!(
        fixed.contains("{ a: en, b: gnd }\n  purpose(r, PullDown(en))\n}"),
        "{fixed}"
    );
}

/// Drawn in the editor no net has a name, and nothing imports the meaning.
#[test]
fn a_purpose_is_stated_with_a_pin_and_an_import_where_there_is_no_name() {
    let source = "use std::parts::{ Ap2112k33, Tmp1075 }
use std::passive::Resistor
use std::units::*
module Main() {
  let a = Ap2112k33()
  let t = Tmp1075()
  let r = Resistor(value: 4.7kΩ)
  connect a.vout, t.pwr.vcc
  connect a.gnd, t.pwr.gnd
  connect r.a, a.vout
  connect r.b, t.i2c.scl
}
";
    let (found, text, file) = judged_text(source.to_owned());
    let implicit = one(&found, "erc.obligation_implicit");
    let fixes: Vec<_> = implicit.fixes.iter().collect();
    let fixed = apply_fixes(&fixes, &|of| (of == file).then_some(text.as_str()));
    let fixed = &fixed.files[&file];
    assert!(
        fixed.contains("Resistor(value: 4.7kΩ)\n  purpose(r, PullUp(t.i2c.scl))\n"),
        "{fixed}"
    );
    assert!(
        fixed.starts_with("use std::design::purpose\nuse std::electrical::PullUp\n"),
        "{fixed}"
    );
}

#[test]
fn inputs_are_driven_by_ports_of_the_root_supplies_and_returns() {
    let found = erc("\
component In() { port a: Net is Input }
module Main() {
  port ext: Net
  net v3 is Supply
  net gnd is Return
  net floating
  let i1 = In() { a: ext }
  let i2 = In() { a: v3 }
  let i3 = In() { a: gnd }
  let i4 = In() { a: floating }
  let i5 = In() { a: floating }
}
");
    let floating = one(&found, "erc.no_driver");
    assert_eq!(floating.path.as_deref(), Some("i4"));
    assert_eq!(
        told(floating),
        ["nothing drives the net `floating` of the inputs i4.a, i5.a"]
    );
    assert_eq!(found.len(), 1, "{found:#?}");
}
