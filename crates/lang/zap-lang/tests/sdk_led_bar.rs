// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! A four-channel LED bar as a keyed collection, written once as a design and once as a code component.

mod common;

use common::{assert_between, led, resistor};
use zap_lang::sdk::prelude::*;

fn channels() -> Vec<Key> {
    ["A", "B", "C", "D"].into_iter().map(atom).collect()
}

/// One LED with its series resistor: the resistor follows from drive voltage, forward voltage and current.
fn channel() -> ComponentBuilder {
    block("Channel")
        .pin("drive")
        .pin("gnd")
        .field("v_drive", Kind::voltage())
        .field("v_r", Kind::voltage())
        .field("i_led", Kind::current().nonnegative())
        .body(
            Fragment::new()
                .inst("r", "Resistor")
                .inst("d", "Led")
                .connect("drive", "r.a")
                .connect("r.b", "d.a")
                .connect("d.k", "gnd"),
        )
        .relate(Rel::difference("v_r", "v_drive", "d.v_f"))
        .relate(Rel::equal("i_led", "d.i"))
        .relate(Rel::quotient("i_led", "v_r", "r.value"))
}

fn library(top: ComponentBuilder) -> DesignBuilder {
    DesignBuilder::new("Top")
        .component(resistor())
        .component(led())
        .component(channel())
        .component(top)
}

fn top() -> ComponentBuilder {
    block("Top").port("gpio", keyed(net(), channels())).pin("gnd")
}

fn bar_netlist(prefix: &str) -> String {
    let mut text = String::new();
    for k in ["A", "B", "C", "D"] {
        text.push_str(&format!(
            "{prefix}ch[{k}].d.a: {prefix}ch[{k}].d.a, {prefix}ch[{k}].r.b\n"
        ));
    }
    let gnd: Vec<String> = ["A", "B", "C", "D"]
        .iter()
        .map(|k| format!("{prefix}ch[{k}].d.k"))
        .collect();
    text.push_str(&format!("gnd: {}\n", gnd.join(", ")));
    for k in ["A", "B", "C", "D"] {
        text.push_str(&format!("gpio[{k}]: {prefix}ch[{k}].r.a\n"));
    }
    text
}

#[test]
fn four_channels_as_a_keyed_collection() {
    let currents = [10, 10, 15, 20];
    let resolved = library(top())
        .keyed("ch", "Channel", channels())
        .connect("gpio", "ch.drive")
        .connect("gnd", "ch.gnd")
        .each(channels().into_iter().zip(currents), |d, (k, ma)| {
            let ch = Path::root().child("ch").key(k);
            d.must(ch.child("v_drive"), volt(3.3))
                .must(ch.child("i_led"), mamp(ma))
        })
        .resolve()
        .expect("resolves");
    assert!(resolved.is_consistent(), "{}", resolved.render());
    assert_eq!(resolved.netlist_text(), bar_netlist(""));
    assert!(resolved.diagnostics().is_empty(), "{}", resolved.render());

    assert_between(&resolved, "ch[A].r.value", 130.0, 130.0);
    assert_between(&resolved, "ch[C].r.value", 1.3 / 0.015, 1.3 / 0.015);
    assert_between(&resolved, "ch[D].r.value", 65.0, 65.0);
    assert_between(&resolved, "ch[D].d.i", 0.02, 0.02);
}

#[derive(Clone, Debug)]
struct BarParams {
    current: Q,
}

impl Params for BarParams {
    fn to_values(&self) -> ParamValues {
        ParamValues::from([("current".to_owned(), self.current.clone())])
    }
    fn from_values(values: &ParamValues) -> Result<BarParams, SdkError> {
        Ok(BarParams {
            current: param_q(values, "current", Dim::CURRENT)?,
        })
    }
}

/// The bar as a code component: parameters in, fragment out.
fn led_bar(p: BarParams) -> Result<Fragment, SdkError> {
    Ok(Fragment::new()
        .keyed("ch", "Channel", channels())
        .connect("gpio", "ch.drive")
        .connect("gnd", "ch.gnd")
        .each(channels(), |f, k| {
            let ch = Path::root().child("ch").key(k);
            f.must(ch.child("v_drive"), volt(3.3))
                .must(ch.child("i_led"), p.current.clone())
        }))
}

fn led_bar_block() -> ComponentBuilder {
    block("LedBar")
        .port("gpio", keyed(net(), channels()))
        .pin("gnd")
        .param("current", Kind::current().nonnegative())
}

fn placed() -> DesignBuilder {
    library(top())
        .component(led_bar_block())
        .place("bar", "LedBar", led_bar, &BarParams { current: mamp(10) })
        .connect("gpio", "bar.gpio")
        .connect("gnd", "bar.gnd")
}

#[test]
fn the_bar_as_a_code_component() {
    let resolved = placed().resolve().expect("resolves");
    assert!(resolved.is_consistent(), "{}", resolved.render());
    assert_between(&resolved, "bar.ch[B].r.value", 130.0, 130.0);
    assert_between(&resolved, "bar.current", 0.01, 0.01);
    let bar = resolved
        .design()
        .instance(&path("bar").expect("path"))
        .expect("instance");
    // The bar is a component of its own in the generated source, since its body depends on its parameters.
    assert!(bar.def.starts_with("LedBar"), "{}", bar.def);
    // A quantity parameter is a field of the instance (`bar.current` above), declared by its component.
    assert!(
        resolved
            .design()
            .component(&bar.def)
            .is_some_and(|c| c.params.contains_key("current"))
    );
    assert_eq!(resolved.netlist_text(), bar_netlist("bar."));

    // Pure: the same parameters give the same design, statement for statement.
    let again = placed().resolve().expect("resolves");
    assert_eq!(again.source(), resolved.source());
    assert_eq!(again.netlist_text(), resolved.netlist_text());
}

fn broken(_: ()) -> Result<Fragment, SdkError> {
    Err(SdkError::missing_param("turns".to_owned()))
}

#[test]
fn a_failing_code_component_ends_the_elaboration() {
    let error = library(top())
        .component(block("Broken"))
        .place("x", "Broken", broken, &())
        .resolve()
        .expect_err("the component fails");
    assert_eq!(error.code(), "sdk.missing_param");
}

#[test]
fn parameters_are_checked_at_the_boundary() {
    let wrong = BarParams { current: volt(1) };
    let error = run(led_bar, &wrong).expect_err("a voltage is not a current");
    assert_eq!(error.code(), "sdk.wrong_param");
}
