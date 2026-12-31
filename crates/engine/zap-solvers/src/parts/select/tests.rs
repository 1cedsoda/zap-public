use zap_base::num::{Decimal, Limits};
use zap_base::units::Dim;
use zap_model::field::ValueSet;

use super::{Catalog, Kind, Requirement, package_key, select};

fn d(text: &str) -> Decimal {
    Decimal::parse(text).expect("decimal")
}

fn between(dim: Dim, lo: &str, hi: &str) -> ValueSet {
    ValueSet::exact_between(dim, d(lo), d(hi))
}

fn at_least(dim: Dim, lo: &str) -> ValueSet {
    ValueSet::quantity(dim, Limits::at_least(d(lo)))
}

#[test]
fn a_one_percent_resistor_finds_its_value_in_every_size() {
    let req = Requirement::new(Kind::Resistor).field("value", between(Dim::RESISTANCE, "9900", "10100"));
    let s = select(&Catalog::standard(), &req);
    let mpns: Vec<&str> = s.matches.iter().map(|c| c.part.mpn.as_str()).collect();
    assert_eq!(
        mpns,
        [
            "RC0201FR-0710KL",
            "RC0402FR-0710KL",
            "0402WGF1002T*",
            "RC0603FR-0710KL",
            "0603WAF1002T*",
            "RC0805FR-0710KL",
            "0805W8F1002T*",
            "RC1206FR-0710KL",
            "1206W4F1002T*"
        ]
    );
    // Yageo and Uniroyal, the 1 % parts first in size order; the 5 % parts at 10 kΩ were ruled out by their value.
    assert_eq!(s.ruled_out.get("value"), Some(&9));
}

#[test]
fn looser_requirements_rank_the_cheaper_tolerance_first() {
    let req = Requirement::new(Kind::Resistor)
        .field("value", between(Dim::RESISTANCE, "4465", "4935"))
        .field("power_rated", at_least(Dim::POWER, "0.1"))
        .package("Chip(I0603)");
    let s = select(&Catalog::standard(), &req);
    let mpns: Vec<&str> = s.matches.iter().map(|c| c.part.mpn.as_str()).collect();
    assert_eq!(mpns[0], "RC0603JR-074K7L");
    assert!(mpns.contains(&"RC0603FR-074K7L"));
    assert!(mpns.contains(&"RC0603FR-074K75L"));
    assert_eq!(mpns[1], "0603WAJ0472T*");
    assert!(mpns.contains(&"0603WAF4751T*"));
    assert!(
        mpns.iter()
            .all(|m| m.starts_with("RC0603") || m.starts_with("0603WA"))
    );
}

#[test]
fn power_and_voltage_rule_out_small_sizes() {
    let req = Requirement::new(Kind::Resistor)
        .field("value", between(Dim::RESISTANCE, "99", "101"))
        .field("power_rated", at_least(Dim::POWER, "0.2"))
        .field("v_rated", at_least(Dim::VOLTAGE, "100"));
    let s = select(&Catalog::standard(), &req);
    let mpns: Vec<&str> = s.matches.iter().map(|c| c.part.mpn.as_str()).collect();
    assert_eq!(mpns, ["RC1206FR-07100RL", "1206W4F1000T*"]);
    assert!(s.ruled_out["power_rated"] >= 4);
}

#[test]
fn a_field_no_family_knows_is_reported_unchecked() {
    let req = Requirement::new(Kind::Resistor)
        .field("value", between(Dim::RESISTANCE, "9900", "10100"))
        .field("pulse_energy", at_least(Dim::ENERGY, "1"));
    let s = select(&Catalog::standard(), &req);
    assert_eq!(s.matches.len(), 9);
    assert!(s.unchecked.contains("pulse_energy"));
}

#[test]
fn capacitors_filter_by_dielectric_voltage_and_dc_bias() {
    // 10 µF ± 20 %, >= 10 V, X5R: 0603 at 10 V and up; Samsung CL21A106KA adds one 0805.
    let base = Requirement::new(Kind::Capacitor)
        .field("value", between(Dim::CAPACITANCE, "0.000008", "0.000012"))
        .field("v_rated", at_least(Dim::VOLTAGE, "10"))
        .choice("dielectric", "X5R");
    let s = select(&Catalog::standard(), &base);
    let packages: Vec<&str> = s.matches.iter().map(|c| c.package.as_str()).collect();
    assert_eq!(
        packages,
        [
            "ChipCap(I0603)",
            "ChipCap(I0805)",
            "ChipCap(I0805)",
            "ChipCap(I0805)",
            "ChipCap(I1206)",
            "ChipCap(I1206)",
            "ChipCap(I1206)"
        ]
    );
    assert!(s.matches.iter().all(|c| c.choices["dielectric"] == "X5R"));

    // At 5 V of bias at least 6 µF must remain: the 0603 at 10 V loses up to 80 % of its rating's share.
    let biased = base
        .field("v_bias", between(Dim::VOLTAGE, "5", "5"))
        .field("c_eff", at_least(Dim::CAPACITANCE, "0.000006"));
    let s = select(&Catalog::standard(), &biased);
    assert!(
        s.matches.iter().all(|c| c.package != "ChipCap(I0603)"),
        "{:?}",
        s.matches
    );
    assert!(!s.matches.is_empty());
    assert!(s.ruled_out.contains_key("c_eff"));
}

#[test]
fn c0g_does_not_derate() {
    let req = Requirement::new(Kind::Capacitor)
        .field(
            "value",
            between(Dim::CAPACITANCE, "0.000000000017", "0.000000000019"),
        )
        .field("v_bias", between(Dim::VOLTAGE, "3.3", "3.3"))
        .field("c_eff", at_least(Dim::CAPACITANCE, "0.000000000017"))
        .package("ChipCap(I0402)");
    let s = select(&Catalog::standard(), &req);
    let mpns: Vec<&str> = s.matches.iter().map(|c| c.part.mpn.as_str()).collect();
    assert_eq!(mpns, ["GRM1555C1H180J*"]);
}

#[test]
fn requirements_of_other_kinds_find_nothing() {
    let req = Requirement::new(Kind::Capacitor).field("value", between(Dim::RESISTANCE, "1", "2"));
    assert!(select(&Catalog::standard(), &req).matches.is_empty());
}

#[test]
fn package_keys() {
    use zap_model::Value;
    let mut chip = Value::variant("Package", "Chip");
    if let Value::Variant { fields, .. } = &mut chip {
        fields.insert("0".to_owned(), Value::variant("ChipSize", "I0402"));
    }
    assert_eq!(package_key(&chip).as_deref(), Some("Chip(I0402)"));
    assert_eq!(
        package_key(&Value::variant("Package", "UsbC16")).as_deref(),
        Some("UsbC16")
    );
    assert_eq!(package_key(&Value::variant("Package", "Unspecified")), None);
    assert_eq!(Kind::of_def("std::passive::Capacitor"), Some(Kind::Capacitor));
    assert_eq!(Kind::of_def("Led"), None);
}

#[test]
fn where_nothing_fits_each_way_out_gives_up_one_thing() {
    let catalog = Catalog::standard();
    let asked = Requirement::new(Kind::Capacitor)
        .field("value", between(Dim::CAPACITANCE, "0.00000176", "0.00000264"))
        .field("bias_loss", between(Dim::NONE, "0.1", "0.5"))
        .choice("dielectric", "X7R")
        .package("ChipCap(I0603)");
    assert!(select(&catalog, &asked).matches.is_empty());
    let wants = asked.wants();
    assert!(wants.contains(&"package ChipCap(I0603)".to_owned()), "{wants:?}");
    assert!(!wants.iter().any(|w| w.starts_with("bias_loss")), "{wants:?}");
    let ways = asked.ways_out(&catalog);
    let way = |what: &str| ways.iter().find(|w| w.what == what).expect(what);
    // The nearest size first, and the dielectric that this size has.
    assert_eq!(way("package").instead[0], "ChipCap(I0805)");
    assert_eq!(way("dielectric").asked, "X7R");
    assert!(way("dielectric").instead.contains(&"X5R".to_owned()));
    for way in &ways {
        assert!(way.parts >= way.instead.len(), "{way:?}");
    }

    // Where nothing alone helps, the package goes with another thing.
    let far = asked.field("v_rated", at_least(Dim::VOLTAGE, "100000"));
    let ways = far.ways_out(&catalog);
    assert!(
        !ways.is_empty() && ways.iter().all(|w| w.also.is_some()),
        "{ways:?}"
    );
    let farther = far.field("value", between(Dim::CAPACITANCE, "1", "2"));
    assert_eq!(farther.ways_out(&catalog), []);
}

#[test]
fn a_capacitor_in_the_package_of_a_resistor_gets_one_of_its_own_with_a_tolerance() {
    let asked = Requirement::new(Kind::Capacitor)
        .field("value", between(Dim::CAPACITANCE, "0.0000001", "0.0000001"))
        .package("Chip(I0603)");
    let ways = asked.ways_out(&Catalog::standard());
    let way = ways.iter().find(|w| w.what == "value").expect("a way");
    assert!(way.instead[0].starts_with("100nF ±"), "{way}");
    assert_eq!(
        way.also.as_ref().map(|p| p.instead.as_str()),
        Some("ChipCap(I0603)")
    );
}

#[test]
fn a_value_without_a_tolerance_is_offered_the_usual_one_first() {
    let asked = Requirement::new(Kind::Capacitor)
        .field("value", between(Dim::CAPACITANCE, "0.0000001", "0.0000001"))
        .package("ChipCap(I0603)");
    let ways = asked.ways_out(&Catalog::standard());
    let way = ways.iter().find(|w| w.what == "value").expect("a way");
    assert_eq!(way.instead[0], "100nF ± 10%", "{way}");
}
