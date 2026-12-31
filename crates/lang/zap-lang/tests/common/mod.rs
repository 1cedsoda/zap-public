//! A small part library and assertions shared by the examples.
#![allow(dead_code, clippy::expect_used, clippy::panic)]

use zap_lang::sdk::prelude::*;

pub fn resistor() -> ComponentBuilder {
    part("Resistor")
        .pin("a")
        .pin("b")
        .param("value", Kind::resistance().nonnegative())
}

pub fn led() -> ComponentBuilder {
    part("Led")
        .pin("a")
        .pin("k")
        .field("v_f", Kind::voltage().nonnegative().defaults_to(volt(2)))
        .field("i", Kind::current().nonnegative())
}

pub fn power() -> InterfaceBuilder {
    interface("Power")
        .net("vcc")
        .net("gnd")
        .field("voltage", Kind::voltage())
}

pub fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

/// The narrowed field at `path` is `lo .. hi` (within rounding).
pub fn assert_between(resolved: &Resolved, path: &str, lo: f64, hi: f64) {
    let iv = resolved
        .interval(path)
        .unwrap_or_else(|| panic!("`{path}` is not a quantity field\n{}", resolved.render()));
    assert!(
        near(iv.lo(), lo) && near(iv.hi(), hi),
        "`{path}` is {} .. {}, expected {lo} .. {hi}\n{}",
        iv.lo(),
        iv.hi(),
        resolved.source()
    );
}
