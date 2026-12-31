use crate::sdk::prelude::*;

fn resistor() -> ComponentBuilder {
    part("Resistor")
        .pin("a")
        .pin("b")
        .param("value", Kind::resistance().nonnegative())
}

#[test]
fn a_design_is_written_as_one_zap_module() {
    let source = DesignBuilder::new("Top")
        .interface(
            interface("Power")
                .net("vcc")
                .net("gnd")
                .field("voltage", Kind::voltage()),
        )
        .component(resistor())
        .component(block("Top").port("rail", iface("Power")).pin("out"))
        .inst("r1", "Resistor")
        .param("r1", "value", kohm(10).tol(pct(1)).because("sets the gain"))
        .connect("rail.vcc", "r1.a")
        .connect("r1.b", "out")
        .must("rail.voltage", volt(3).to(volt(5.5)))
        .prefer("r1.value", Pref::toward(kohm(10)))
        .source()
        .expect("source");
    assert_eq!(
        source,
        "use std::units::*\nuse std::electrical::Net\n\
         \ninterface Power {\n  net vcc\n  net gnd\n  field voltage: Voltage\n}\n\
         \ncomponent Resistor(value: Resistance) {\n  port a: Net\n  port b: Net\n  value = >= 0Ohm\n}\n\
         \nmodule Top() {\n  port rail: Power\n  port out: Net\n\
         \x20 let r1 = Resistor(value: 10kOhm +- 1% because \"sets the gain\")\n\
         \x20 connect rail.vcc, r1.a\n  connect r1.b, out\n  rail.voltage = 3V .. 5.5V\n\
         \x20 r1.value = Range {} prefer 10kOhm\n}\n"
    );
}

#[test]
fn keyed_collections_get_an_enum_and_code_components_a_component() {
    fn bar(_: ()) -> Result<Fragment, SdkError> {
        Ok(Fragment::new()
            .keyed("ch", "Resistor", [atom("B"), atom("A")])
            .connect("ch.a", "gnd"))
    }
    let source = DesignBuilder::new("Top")
        .component(resistor())
        .component(block("Bar").pin("gnd"))
        .component(
            block("Top")
                .port("io", keyed(net(), [atom("A"), atom("B")]))
                .pin("gnd"),
        )
        .place("bar", "Bar", bar, &())
        .connect("bar.gnd", "gnd")
        .source()
        .expect("source");
    assert!(source.contains("\nenum Keys_A_B { A, B }\n"), "{source}");
    assert!(source.contains("  port io: {Keys_A_B: Net}\n"), "{source}");
    assert!(source.contains("  let bar = Bar_1()\n"), "{source}");
    assert!(
        source.contains("module Bar_1() {\n  port gnd: Net\n  let ch: {Keys_A_B: Resistor} = Resistor()\n  connect ch.a, gnd\n}\n"),
        "{source}"
    );
}

#[test]
fn misuse_is_an_error_before_compiling() {
    let missing = DesignBuilder::new("Top").component(resistor()).source();
    assert_eq!(missing.expect_err("no top").code(), "sdk.missing_top");
    let bad_path = DesignBuilder::new("Top")
        .component(block("Top"))
        .must("a..b", volt(1))
        .source();
    assert_eq!(bad_path.expect_err("path").code(), "sdk.invalid_path");
    let bad_unit = DesignBuilder::new("Top")
        .component(block("Top").field("f", Kind::voltage()))
        .must("f", Q::with_unit(1, "furlong"))
        .source();
    assert_eq!(bad_unit.expect_err("unit").code(), "sdk.unknown_unit");
    let nested_inst = DesignBuilder::new("Top")
        .component(resistor())
        .component(block("Top"))
        .inst("a.b", "Resistor")
        .source();
    assert_eq!(nested_inst.expect_err("nested").code(), "sdk.invalid_path");
}

#[test]
fn the_same_builder_writes_the_same_text() {
    let build = || {
        DesignBuilder::new("Top")
            .component(resistor())
            .component(block("Top").pin("a"))
            .array("r", "Resistor", 3)
            .connect("a", "r.a")
            .source()
            .expect("source")
    };
    assert_eq!(build(), build());
    assert!(build().contains("let r: [Resistor; 3] = Resistor()"));
}

#[test]
fn open_pins_stand_where_the_instance_is_made() {
    let design = |open: &'static str| {
        DesignBuilder::new("Top")
            .interface(interface("Bus").net("sda").net("scl"))
            .component(
                part("Chip")
                    .port("io", array(net(), 2))
                    .port("bus", iface("Bus"))
                    .pin("vdd"),
            )
            .component(block("Top").pin("v").pin("spare"))
            .inst("u", "Chip")
            .connect("v", "u.vdd")
            .connect("v", "u.bus.scl")
            .nc("u.io[1]")
            .nc("u.io[0]")
            .nc("u.bus.sda")
            .nc(open)
    };
    let resolved = design("spare").resolve().expect("resolves");
    let source = resolved.source();
    assert!(source.contains("  port spare: Net = nc\n"), "{source}");
    assert!(
        source.contains("  let u = Chip() { bus: { sda: nc }, io[0]: nc, io[1]: nc }\n"),
        "{source}"
    );
    assert!(resolved.is_consistent(), "{}", resolved.render());
    let wrong = design("elsewhere.a").source().expect_err("no such instance");
    assert_eq!(wrong.code(), "sdk.not_a_port");
}
