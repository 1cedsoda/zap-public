// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The LDO block of milestone M1/M2 built in Rust: interfaces, defaults, reasons and propagation.

mod common;

use common::{assert_between, power};
use zap_lang::sdk::prelude::*;

fn ldo() -> ComponentBuilder {
    part("Ldo")
        .port("input", iface("Power"))
        .port("output", iface("Power"))
        .field("dropout", Kind::voltage().nonnegative().defaults_to(mvolt(300)))
        .field("headroom", Kind::voltage())
        .field("i_out", Kind::current().nonnegative())
        .field("i_q", Kind::current().nonnegative())
        .field("i_in", Kind::current().nonnegative())
        .field("p", Kind::power().nonnegative())
        .relate(Rel::difference("headroom", "input.voltage", "output.voltage"))
        .relate(Rel::ge("headroom", "dropout"))
        .relate(Rel::sum("i_in", ["i_out", "i_q"]))
        .relate(Rel::product("p", ["headroom", "i_out"]))
}

fn design() -> DesignBuilder {
    DesignBuilder::new("Top")
        .interface(power())
        .component(ldo())
        .component(
            block("Top")
                .port("usb", iface("Power"))
                .port("rail", iface("Power")),
        )
        .inst("u1", "Ldo")
        .connect("usb", "u1.input")
        .connect("u1.output", "rail")
        .connect("usb.gnd", "rail.gnd")
        .must(
            "usb.voltage",
            volt(3).to(volt(5.5)).because("USB or a single Li-ion cell"),
        )
        .must("rail.voltage", volt(3.3).tol(pct(2)))
        .must("u1.i_q", uamp(50).because("LDO datasheet, table 5"))
        .must("u1.i_out", at_most(mamp(500)))
}

#[test]
fn ldo_block() {
    let resolved = design().resolve().expect("resolves");
    assert!(resolved.is_consistent(), "{}", resolved.render());

    assert_between(&resolved, "u1.input.voltage", 3.534, 5.5);
    assert_between(&resolved, "usb.voltage", 3.534, 5.5);
    assert_between(&resolved, "u1.output.voltage", 3.234, 3.366);
    assert_between(&resolved, "u1.headroom", 0.3, 5.5 - 3.234);
    assert_between(&resolved, "u1.i_in", 50e-6, 0.5 + 50e-6);
    assert_between(&resolved, "u1.p", 0.0, (5.5 - 3.234) * 0.5);

    let dropout = resolved.field("u1.dropout").expect("field");
    assert!(
        dropout
            .bounds()
            .iter()
            .any(|b| b.origin.kind == OriginKind::Default),
        "{:#?}",
        dropout.bounds()
    );
    let i_q = resolved.field("u1.i_q").expect("field");
    assert!(
        i_q.bounds()
            .iter()
            .any(|b| b.origin.reason.as_deref() == Some("LDO datasheet, table 5")),
        "{:#?}",
        i_q.bounds()
    );
}

#[test]
fn a_bound_points_at_its_line_of_the_generated_source() {
    let resolved = design().resolve().expect("resolves");
    let usb = resolved.field("usb.voltage").expect("field");
    let stated = usb
        .bounds()
        .iter()
        .find(|b| b.origin.kind == OriginKind::Stated)
        .expect("the stated bound");
    let line = resolved.line(stated.origin.span).expect("a line of the source");
    assert!(line.contains("usb.voltage = 3V .. 5.5V"), "{line}");
}
