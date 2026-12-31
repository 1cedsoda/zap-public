use super::*;
use std::collections::HashSet;
use zs_model::ArtifactKind;

fn volt(x: f64) -> Value {
    Value::qty(x, Unit::Volt)
}

fn range(min: Option<f64>, max: Option<f64>, unit: Unit) -> Value {
    Value::Range { min, max, unit }
}

fn condition(name: &str, value: Value) -> Condition {
    Condition {
        name: name.into(),
        value,
    }
}

#[test]
fn definitions_are_consistent() {
    let mut ids = HashSet::new();
    for d in REGISTRY {
        assert!(ids.insert(d.id), "{} twice", d.id);
        match d.basis {
            Some(b) => {
                assert_eq!(d.id, format!("{}.{}", d.quantity, b.suffix()));
                assert!(d.unit.is_some(), "{} has no unit", d.id);
            }
            None => assert_eq!(d.id, d.quantity),
        }
        for c in d.conditions {
            assert!(condition_unit(c).is_some(), "{}: condition {c}", d.id);
        }
        assert_eq!(d.order[0], Route::Review, "{}", d.id);
    }
    for k in [
        ArtifactKind::Document,
        ArtifactKind::PageText,
        ArtifactKind::SourceFile,
        ArtifactKind::Package,
        ArtifactKind::Footprint,
        ArtifactKind::Symbol,
        ArtifactKind::Body,
        ArtifactKind::Model3d,
        ArtifactKind::PinMap,
        ArtifactKind::PinTable,
        ArtifactKind::Emission,
        ArtifactKind::Report,
    ] {
        assert!(is_known(&format!("locator.{}", k.name())));
    }
    assert!(!is_known("vin_max"));
    assert!(!is_known("attr.features"));
    assert_eq!(parse_free("attr.jlcpcb.features"), Some(("jlcpcb", "features")));
}

#[test]
fn source_tables_name_each_field_once_and_registered_properties() {
    for s in SOURCES {
        let mut seen = HashSet::new();
        for f in s.fields() {
            assert!(seen.insert(slug(f.name)), "{}: {} twice", s.connection, f.name);
            let ids = match f.to {
                To::Is(id) | To::UpTo(id) => vec![id],
                To::ByForm { single, range } => vec![single, range],
                To::OperatingTemperature | To::Free | To::Ignored => vec![],
            };
            for id in ids {
                assert!(get(id).is_some(), "{}: {id}", s.connection);
            }
        }
    }
}

/// The attribute names a store of 313 orderables held (as its old ids wrote them).
#[test]
fn every_field_seen_in_a_store_is_declared() {
    for (s, names) in [
        (&JLCPCB, include_str!("../tests/fixtures/jlcpcb-fields.txt")),
        (&JLCPARTS, include_str!("../tests/fixtures/jlcparts-fields.txt")),
        (&LIBREPCB, include_str!("../tests/fixtures/librepcb-fields.txt")),
    ] {
        for n in names.lines() {
            assert!(s.field(n).is_some(), "{}: {n}", s.connection);
        }
    }
}

#[test]
fn values_take_the_shape_of_their_property() {
    let supply = get("supply_voltage.recommended").unwrap();
    assert_eq!(supply.fit(&volt(6.0)), None);
    assert_eq!(
        supply.fit_upper_end(&volt(6.0)),
        Some(range(None, Some(6.0), Unit::Volt))
    );
    assert_eq!(
        supply.fit(&range(Some(5.0), Some(2.0), Unit::Volt)),
        None,
        "inverted"
    );
    let limit = get("collector_emitter_voltage.abs_max").unwrap();
    assert_eq!(limit.fit(&volt(-45.0)), Some(volt(45.0)));
    assert_eq!(limit.fit(&Value::qty(1.0, Unit::Ampere)), None);
    assert_eq!(
        supply.fit(&range(Some(-0.3), Some(5.8), Unit::Volt)),
        None,
        "no recommended supply starts below ground"
    );
}

#[test]
fn fields_map_by_value_form_and_condition() {
    let map = |name: &str, v: Value, c: Vec<Condition>| JLCPCB.map(name, v, c).unwrap();
    assert_eq!(
        map(
            "Voltage - Supply",
            range(Some(4.5), Some(16.0), Unit::Volt),
            vec![]
        )
        .property,
        "supply_voltage.recommended"
    );
    assert_eq!(
        map("Output Voltage", volt(3.3), vec![]).property,
        "output_voltage.nominal"
    );
    assert_eq!(
        map("Output Voltage", range(Some(0.8), Some(6.0), Unit::Volt), vec![]).property,
        "output_voltage.recommended"
    );
    let t = range(Some(-40.0), Some(125.0), Unit::Celsius);
    let junction = map(
        "Operating Temperature",
        t.clone(),
        vec![condition("at", Value::text("Tj"))],
    );
    assert_eq!(junction.property, "junction_temperature.recommended");
    assert_eq!(junction.conditions, vec![]);
    assert_eq!(
        map("Operating Temperature", t, vec![]).property,
        "ambient_temperature.recommended"
    );
    let dropout = map(
        "Voltage Dropout",
        volt(0.25),
        vec![condition("current", Value::qty(0.6, Unit::Ampere))],
    );
    assert_eq!(dropout.property, "dropout_voltage.typical");
    assert_eq!(dropout.conditions[0].name, "load_current");
    // What does not fit stays the source's own: a list of voltages, a sensor's accuracy.
    assert_eq!(
        map("Voltage - Supply", Value::text("3.3V、5V"), vec![]).property,
        "attr.jlcpcb.voltage_supply"
    );
    assert_eq!(
        map("Tolerance", range(Some(-1.0), Some(1.0), Unit::Celsius), vec![]).property,
        "attr.jlcpcb.tolerance"
    );
    assert_eq!(LIBREPCB.map("V_R", Value::text(""), vec![]), None);
}

#[test]
fn old_ids_migrate() {
    let m = |c: &str, r: Route, id: &str, v: Value| migrate_property(c, r, id, &v);
    let import = Route::Import;
    let extract = Route::Extract;
    let up_to = |x| range(None, Some(x), Unit::Volt);
    assert_eq!(
        m("jlcpcb", import, "vin_max", volt(6.0)),
        Some(("supply_voltage.recommended".into(), up_to(6.0)))
    );
    assert_eq!(
        m("zapsourcing", extract, "vin_max", volt(6.5)),
        Some(("supply_voltage.abs_max".into(), volt(6.5)))
    );
    assert_eq!(
        m("zapsourcing", extract, "tj_max", Value::qty(150.0, Unit::Celsius)),
        Some((
            "junction_temperature.abs_max".into(),
            range(None, Some(150.0), Unit::Celsius)
        ))
    );
    assert_eq!(
        m(
            "zapsourcing",
            extract,
            "vin_range",
            range(Some(-0.3), Some(5.8), Unit::Volt)
        ),
        Some(("supply_voltage.abs_max".into(), volt(5.8)))
    );
    let t = range(Some(-55.0), Some(150.0), Unit::Celsius);
    assert_eq!(m("zapsourcing", extract, "temperature_range", t.clone()), None);
    assert_eq!(
        m("review", Route::Review, "temperature_range", t.clone()),
        Some(("ambient_temperature.recommended".into(), t.clone()))
    );
    assert_eq!(
        m("jlcpcb", import, "attr.voltage___dc_reverse_vr", volt(40.0)),
        Some(("reverse_voltage.abs_max".into(), volt(40.0)))
    );
    assert_eq!(
        m("jlcparts", import, "attr.output_type", Value::text("Fixed")),
        Some(("attr.jlcparts.output_type".into(), Value::text("Fixed")))
    );
    assert_eq!(
        m("librepcb", import, "vceo_max", volt(45.0)),
        Some(("collector_emitter_voltage.abs_max".into(), volt(45.0)))
    );
    assert_eq!(m("librepcb", import, "attr.v_r", Value::text("")), None);
    // Unknown ids are kept as the connection's own, registered ones as they are.
    assert_eq!(
        m("acme", import, "colour", Value::text("red")),
        Some(("attr.acme.colour".into(), Value::text("red")))
    );
    for id in ["mpn", "attr.jlcpcb.features", "output_voltage.nominal"] {
        assert_eq!(
            m("jlcpcb", import, id, Value::text("x")),
            Some((id.into(), Value::text("x")))
        );
    }
}
