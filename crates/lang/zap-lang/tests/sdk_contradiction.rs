// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! A 3.3 V microcontroller pin on a 5 V rail: the requirements contradict each other, and the compiler's
//! finding comes with the chain of statements that led to it.

mod common;

use common::power;
use zap_lang::sdk::prelude::*;

/// An I/O pin tolerates at most its supply plus 0.3 V.
fn mcu() -> ComponentBuilder {
    part("Mcu")
        .port("vdd", iface("Power"))
        .port("io", iface("Power"))
        .field("io_max", Kind::voltage())
        .relate(Rel::linear("io_max", [(1, "vdd.voltage")], mvolt(300)))
        .relate(Rel::le("io.voltage", "io_max"))
}

fn design() -> DesignBuilder {
    DesignBuilder::new("Top")
        .interface(power())
        .component(mcu())
        .component(block("Top"))
        .declare("rail", iface("Power"))
        .declare("v3", iface("Power"))
        .inst("u3", "Mcu")
        .connect("rail", "u3.io")
        .connect("v3", "u3.vdd")
        .must("rail.voltage", volt(5).tol(pct(5)).because("USB"))
        .must("v3.voltage", volt(3).to(volt(3.6)).because("3.3 V LDO"))
}

#[test]
fn contradiction_comes_with_its_derivation() {
    let resolved = design().resolve().expect("compiles");
    assert!(!resolved.is_consistent());
    let empty = resolved
        .errors()
        .find(|d| d.code.as_str() == "field.empty")
        .unwrap_or_else(|| panic!("an empty field: {}", resolved.render()));
    assert!(!empty.trace.is_empty() || !empty.labels.is_empty(), "{empty:#?}");
    let rendered = resolved.render();
    assert!(rendered.contains("USB"), "{rendered}");
    assert!(rendered.contains("3.3 V LDO"), "{rendered}");
}

#[test]
fn a_relaxed_rail_is_consistent() {
    let resolved = design()
        .must(
            "v3.voltage",
            volt(5).tol(pct(5)).because("5 V tolerant I/O on this board"),
        )
        .resolve()
        .expect("compiles");
    // Narrowing only shrinks: the 3.3 V statement stays and still contradicts.
    assert!(!resolved.is_consistent());

    let fixed = DesignBuilder::new("Top")
        .interface(power())
        .component(mcu())
        .component(block("Top"))
        .declare("rail", iface("Power"))
        .inst("u3", "Mcu")
        .connect("rail", "u3.io")
        .connect("rail", "u3.vdd")
        .must("rail.voltage", volt(5).tol(pct(5)).because("USB"))
        .resolve()
        .expect("compiles");
    assert!(
        fixed.errors().all(|d| !d.code.as_str().starts_with("field.")),
        "{}",
        fixed.render()
    );
}
