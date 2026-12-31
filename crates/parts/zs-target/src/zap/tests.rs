use super::number::quantity;
use super::*;
use zs_ir::{IR_VERSION, PartRecord};

fn package(outline: &str, family: &str, terminals: u32, pitch: Option<f64>, body: (f64, f64)) -> Package {
    Package {
        ir: IR_VERSION,
        name: outline.into(),
        outline: outline.into(),
        family: family.into(),
        terminals,
        pitch,
        body_length: Some(body.0),
        body_width: Some(body.1),
        height: None,
        exposed_pad: None,
        std: None,
        standards: vec![],
    }
}

fn rated(property: &str, min: Option<f64>, max: Option<f64>, page: Option<u32>) -> Rated {
    Rated {
        property: property.into(),
        min,
        max,
        unit: "V".into(),
        page,
        words: "Supply   Voltage \"VCC\"".into(),
        sources: vec!["jlcpcb".into()],
        ..Rated::default()
    }
}

fn ldo() -> PartBundle {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/AP2112K-3.3.kicad_sym"),
    )
    .unwrap();
    let output = Rated {
        property: "output_voltage.nominal".into(),
        value: Some(3.3),
        unit: "V".into(),
        page: Some(8),
        words: "Output Voltage".into(),
        ..Rated::default()
    };
    PartBundle {
        record: PartRecord {
            mpn: "AP2112K-3.3TRG1".into(),
            manufacturer: "Diodes Incorporated".into(),
            datasheet: Some("https://example.com/a.pdf".into()),
            reference: "U".into(),
            licence: "no redistribution".into(),
            ..PartRecord::default()
        },
        symbol: Some(crate::kicad::read_symbol(&text, Some("AP2112K-3.3")).unwrap()),
        facts: Facts {
            id: "part_7qff9c872hcbngw8fv0tntsv8h".into(),
            day: "2026-12-29".into(),
            shared_number: true,
            category: "Voltage Regulators - Linear, Low Drop Out (LDO) Regulators".into(),
            package: Some(Package {
                std: Some("Sot23(5)".into()),
                ..package("sot-5_1.6x2.9_p0.95_s2.8_ccw", "sot", 5, Some(0.95), (2.9, 1.6))
            }),
            values: vec![
                rated("supply_voltage.abs_max", None, Some(6.5), Some(3)),
                rated("supply_voltage.recommended", Some(2.5), Some(6.0), Some(3)),
                output,
                Rated {
                    unit: "A".into(),
                    words: "Output Current".into(),
                    ..rated("output_current.recommended", None, Some(0.6), Some(8))
                },
            ],
            left_out: vec!["dropout_voltage.typical 250 mV: only jlcpcb states it".into()],
        },
        ..PartBundle::default()
    }
}

fn source(part: &PartBundle) -> String {
    let files = ZapTarget.write(part, &Profile::default());
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    let module = "src/ap2112k_3_3trg1_diodes_incorporated.zap";
    assert_eq!(
        paths,
        ["index.json", module],
        "{:?}",
        ZapTarget.plan(part, &Profile::default())
    );
    String::from_utf8(files[1].bytes.clone()).unwrap()
}

#[test]
fn a_part_has_its_generator_its_limits_and_its_id() {
    let text = source(&ldo());
    for line in [
        "component AP2112K_3_3TRG1_Diodes_Incorporated(",
        "package: Package = Sot23(5),",
        "voltage: <= 6.5V",
        "level: abs_max",
        "voltage: 2.5V .. 6V",
        "ds page 3: Supply Voltage \\\"VCC\\\"",
        "Range { nominal: 3.3V }",
        "regulates(",
        "limit: <= 600mA",
        "limits(datasheet(\"ds page 3\"))",
        "id: \"part_7qff9c872hcbngw8fv0tntsv8h\"",
        "// dropout_voltage.typical 250 mV: only jlcpcb states it",
    ] {
        assert!(text.contains(line), "no `{line}` in\n{text}");
    }
    assert!(!text.contains("limits(unknown)"), "{text}");
}

/// The folder that the tests of `zap library` read. It is what this writes, so neither side changes the form alone.
#[test]
fn a_library_is_what_zap_reads() {
    let there =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/zap/tests/fixtures/zapsourcing");
    for file in ZapTarget.write(&ldo(), &Profile::default()) {
        let text = String::from_utf8(file.bytes).unwrap();
        if std::env::var_os("ZS_UPDATE_GOLDEN").is_some() {
            std::fs::create_dir_all(there.join("src")).unwrap();
            std::fs::write(there.join(&file.path), &text).unwrap();
        }
        let kept = std::fs::read_to_string(there.join(&file.path)).unwrap_or_default();
        assert_eq!(text, kept, "{} differs from what is written now", file.path);
    }
}

#[test]
fn limits_of_a_distributor_are_no_datasheet() {
    let mut part = ldo();
    part.facts.values = vec![rated("supply_voltage.recommended", Some(2.5), Some(6.0), None)];
    assert!(source(&part).contains("limits(catalogue(\"jlcpcb\"))"));
    part.facts.values.clear();
    assert!(source(&part).contains("limits(unknown)"));
}

/// Of several supply pins a value is of those that its words name; of two rails it is the voltage between them.
#[test]
fn a_supply_voltage_is_of_the_pins_that_are_named() {
    let port = |name: &str| PartPort {
        name: name.into(),
        pads: vec![],
        meaning: Some("SupplyIn"),
    };
    let text = |words: &str, names: &[&str]| {
        let limit = Rated {
            words: words.into(),
            ..rated("supply_voltage.abs_max", None, Some(6.0), Some(3))
        };
        let facts = Facts {
            values: vec![limit],
            ..Facts::default()
        };
        let ports: Vec<PartPort> = names.iter().map(|n| port(n)).collect();
        statements(&facts, &ports, None)
    };
    let sensor = text("V DD Supply voltage 6 V", &["vdd", "vdd_io"]);
    assert!(
        sensor.contains("require(vdd, voltage: <= 6V, level: abs_max"),
        "{sensor}"
    );
    assert!(!sensor.contains("require(vdd_io"), "{sensor}");
    let io = text("Vdd_IO supply voltage 6 V", &["vdd", "vdd_io"]);
    assert!(
        io.contains("require(vdd_io,") && !io.contains("require(vdd,"),
        "{io}"
    );
    let both = text("V IN1 , V IN2 Input Voltage 6 V", &["vin1", "vin2"]);
    assert!(
        both.contains("require(vin1,") && both.contains("require(vin2,"),
        "{both}"
    );
    let amplifier = text("Supply voltage 6 V", &["v_p", "v_n"]);
    assert!(amplifier.contains("require(v_p, voltage: <= 6V"), "{amplifier}");
    assert!(amplifier.contains("require(v_n, voltage: >= -6V"), "{amplifier}");
    let nobody = text("Supply voltage 6 V", &["vdd", "vdd_io"]);
    assert!(
        nobody.contains("limits(unknown)") && !nobody.contains("require("),
        "{nobody}"
    );
}

#[test]
fn a_regulator_is_judged_as_one_of_std() {
    let port = |name: &str, meaning| PartPort {
        name: name.into(),
        pads: vec![],
        meaning,
    };
    let ports = [
        port("vin", Some("SupplyIn")),
        port("gnd", Some("Return")),
        port("en", Some("Input")),
        port("vout", Some("Supply")),
    ];
    assert_eq!(
        model(&ldo().facts, &ports).unwrap().1,
        "regulates(vin, vout, gnd, voltage: Range { nominal: 3.3V }, quiescent: >= 0A, dropout: >= 0V, limit: <= 600mA)"
    );
    // With two outputs nobody knows which one the values are of.
    let two = [&ports[..], &[port("vout2", Some("Supply"))]].concat();
    assert_eq!(model(&ldo().facts, &two), None);
}

#[test]
fn a_diode_is_judged_as_one_of_std() {
    let port = |name: &str| PartPort {
        name: name.into(),
        pads: vec![],
        meaning: None,
    };
    let ports = [port("cathode"), port("anode")];
    let mut facts = Facts {
        category: "Schottky Diodes".into(),
        values: vec![
            Rated {
                conditions: vec![("forward_current".into(), "1 A".into())],
                ..rated("forward_voltage.guaranteed", None, Some(0.5), Some(2))
            },
            rated("reverse_voltage.abs_max", None, Some(40.0), Some(2)),
        ],
        ..Facts::default()
    };
    assert_eq!(
        model(&facts, &ports).unwrap().1,
        "rectifies(anode, cathode, forward: <= 500mV, at: 1A, breakdown: >= 40V)"
    );
    assert_eq!(standard_symbol(&facts.category, &ports), Some("Schottky"));
    // A forward voltage at an unknown current says nothing.
    facts.values[0].conditions.clear();
    assert_eq!(model(&facts, &ports), None);
}

#[test]
fn a_generator_only_where_its_pads_are_those_of_the_pins() {
    let mut part = ldo();
    assert_eq!(generator(&part).as_deref(), Some("Sot23(5)"));
    part.facts.package = Some(Package {
        std: Some("Sot23(3)".into()),
        ..package("sot-3_1.3x2.9_p0.95_s2.4_ccw", "sot", 3, Some(0.95), (2.9, 1.3))
    });
    assert_eq!(generator(&part), None);
}

#[test]
fn a_resistor_is_thinner_than_a_capacitor() {
    let mut chip = package("chip-2_1.6x0.8_s1.6_row", "chip", 2, None, (1.6, 0.8));
    assert_eq!(drawn_by(&chip, "R"), None);
    chip.std = Some("ChipCap(I0603)".into());
    let call = |r: &str| drawn_by(&chip, r).map(|(call, _)| call);
    assert_eq!(call("R").as_deref(), Some("Chip(I0603)"));
    assert_eq!(call("C").as_deref(), Some("ChipCap(I0603)"));
}

#[test]
fn numbers_are_literals_of_the_language() {
    let q = |v, u| quantity(v, u).unwrap();
    assert_eq!(q(0.6, "A"), "600mA");
    assert_eq!(q(6.5, "V"), "6.5V");
    assert_eq!(q(-0.3, "V"), "-300mV");
    assert_eq!(q(1e-7, "F"), "100nF");
    assert_eq!(q(10e-6 * 1.1, "H"), "11µH");
    assert_eq!(q(12_000_000.0, "Hz"), "12MHz");
    assert_eq!(q(2.4e9, "Hz"), "2400MHz");
    assert_eq!(q(0.0, "V"), "0V");
    assert_eq!(quantity(25.0, "°C"), None);
}
