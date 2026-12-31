// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! A voltage divider block: the output narrows from the parts, a part narrows from the voltages. The SDK
//! writes Zap and the compiler resolves it, so these are results of the one pipeline.

mod common;

use common::{assert_between, resistor};
use zap_lang::sdk::prelude::*;

/// Both forms a library states: the ratio form narrows the output from the parts, the current form a part
/// from the voltages. `parts` adds statements about the resistors to the body: from outside, an instance's
/// `let`s are hidden (spec 4.2), so `div.r_hi.value = ..` cannot be written in `Top`.
fn divider(parts: impl FnOnce(Fragment) -> Fragment) -> ComponentBuilder {
    block("Divider")
        .pin("input")
        .pin("output")
        .pin("gnd")
        .field("vin", Kind::voltage())
        .field("vout", Kind::voltage().nonnegative())
        .field("total", Kind::resistance().nonnegative())
        .field("ratio", Kind::ratio())
        .field("v_hi", Kind::voltage())
        .field("i", Kind::current())
        .body(parts(
            Fragment::new()
                .inst("r_hi", "Resistor")
                .inst("r_lo", "Resistor")
                .connect("input", "r_hi.a")
                .connect("r_hi.b", "output")
                .connect("output", "r_lo.a")
                .connect("r_lo.b", "gnd"),
        ))
        .relate(Rel::sum("total", ["r_hi.value", "r_lo.value"]))
        .relate(Rel::quotient("ratio", "r_lo.value", "total"))
        .relate(Rel::product("vout", ["vin", "ratio"]))
        .relate(Rel::difference("v_hi", "vin", "vout"))
        .relate(Rel::quotient("i", "v_hi", "r_hi.value"))
        .relate(Rel::quotient("i", "vout", "r_lo.value"))
}

fn design(parts: impl FnOnce(Fragment) -> Fragment) -> DesignBuilder {
    DesignBuilder::new("Top")
        .component(resistor())
        .component(divider(parts))
        .component(block("Top").pin("vin").pin("vout").pin("gnd"))
        .inst("div", "Divider")
        .connect("vin", "div.input")
        .connect("vout", "div.output")
        .connect("gnd", "div.gnd")
}

#[test]
fn the_output_narrows_from_the_parts() {
    let resolved = design(|f| f.must("r_hi.value", kohm(10)).must("r_lo.value", kohm(10)))
        .must("div.vin", volt(5))
        .resolve()
        .expect("resolves");
    assert!(resolved.is_consistent(), "{}", resolved.render());
    assert_between(&resolved, "div.vout", 2.5, 2.5);
    assert_eq!(
        resolved.netlist_text(),
        "gnd: div.r_lo.b\nvin: div.r_hi.a\nvout: div.r_hi.b, div.r_lo.a\n"
    );
    assert!(resolved.diagnostics().is_empty(), "{}", resolved.render());
}

#[test]
fn a_part_narrows_from_the_voltages() {
    let resolved = design(|f| f.must("r_hi.value", kohm(10)))
        .must("div.vin", volt(5))
        .must("div.vout", volt(2.5))
        .resolve()
        .expect("resolves");
    assert!(resolved.is_consistent(), "{}", resolved.render());
    assert_between(&resolved, "div.r_lo.value", 10e3, 10e3);
    let r_lo = resolved.field("div.r_lo.value").expect("field");
    assert!(
        r_lo.bounds().iter().any(|b| b.origin.kind == OriginKind::Derived),
        "{:#?}",
        r_lo.bounds()
    );
}

#[test]
fn tolerances_reasons_and_preferences_are_kept() {
    let reason = "sets v_out within 2%";
    let resolved = design(|f| {
        f.must("r_hi.value", kohm(10).tol(pct(1)).because(reason))
            .must("r_lo.value", kohm(10).tol(pct(1)))
            .prefer("r_lo.value", Pref::toward(kohm(10)).because("E24"))
    })
    .must("div.vin", volt(5))
    .resolve()
    .expect("resolves");
    assert!(resolved.is_consistent(), "{}", resolved.render());

    let vout = resolved.interval("div.vout").expect("vout");
    assert!(vout.contains(2.5), "{} .. {}", vout.lo(), vout.hi());
    assert!(
        vout.lo() > 2.44 && vout.hi() < 2.56,
        "{} .. {}",
        vout.lo(),
        vout.hi()
    );
    assert!(vout.width() > 0.0);

    let r_hi = resolved.field("div.r_hi.value").expect("field");
    assert!(
        r_hi.bounds()
            .iter()
            .any(|b| b.origin.kind == OriginKind::Stated && b.origin.reason.as_deref() == Some(reason)),
        "{:#?}",
        r_hi.bounds()
    );
    let r_lo = resolved.field("div.r_lo.value").expect("field");
    assert!(r_lo.effective_prefer().is_some());
}

#[test]
fn design_mistakes_are_diagnostics_and_misuse_is_an_error() {
    // An unknown component is a mistake in the design, reported by the compiler like in written source.
    let unknown = design(|f| f).inst("r9", "Capacitor").resolve().expect("compiles");
    assert!(!unknown.is_consistent());
    assert!(unknown.errors().next().is_some());
    let bad_path = design(|f| f).must("div..vin", volt(5)).resolve();
    assert_eq!(bad_path.expect_err("bad path").code(), "sdk.invalid_path");
}

#[test]
fn the_source_is_what_a_designer_would_write() {
    let source = design(|f| f).must("div.vin", volt(5)).source().expect("source");
    assert!(source.contains("  let div = Divider()\n"), "{source}");
    assert!(source.contains("  total = r_hi.value + r_lo.value\n"), "{source}");
    assert!(source.contains("  vout = >= 0V\n"), "{source}");
    assert!(source.contains("  div.vin = 5V\n"), "{source}");
}
