use zap_base::num::Decimal;
use zap_base::units::Dim;
use zap_model::field::ValueSet;

use super::{Dielectric, Family, capacitance_code, resistance_code, resistance_figures};
use crate::parts::select::{Kind, Requirement};

fn d(text: &str) -> Decimal {
    Decimal::parse(text).expect("decimal")
}

fn shipped(name: &str) -> Family {
    let found = Family::shipped().into_iter().find(|f| f.name() == name);
    found.unwrap_or_else(|| panic!("no family {name}"))
}

fn numbers(of: &Family) -> Vec<String> {
    let all = of.candidates(&Requirement::new(of.kind()));
    all.into_iter().map(|c| c.part.mpn).collect()
}

#[test]
fn resistance_codes_put_the_unit_letter_at_the_decimal_point() {
    for (value, code) in [
        ("1", "1R"),
        ("4.7", "4R7"),
        ("49.9", "49R9"),
        ("100", "100R"),
        ("1000", "1K"),
        ("4700", "4K7"),
        ("4990", "4K99"),
        ("10000", "10K"),
        ("100000", "100K"),
        ("1000000", "1M"),
        ("2200000", "2M2"),
    ] {
        assert_eq!(resistance_code(d(value)), code, "{value}");
    }
}

#[test]
fn yageo_part_numbers_follow_the_scheme() {
    let numbers = numbers(&shipped("Yageo RC"));
    for number in ["RC0402FR-0710KL", "RC0603JR-074K7L", "RC0402FR-0749R9L"] {
        assert!(numbers.iter().any(|n| n == number), "{number}");
    }
}

#[test]
fn capacitance_codes() {
    for (farads, code) in [
        ("0.0000001", Some("104")),
        ("0.000001", Some("105")),
        ("0.0000022", Some("225")),
        ("0.000000000015", Some("150")),
        ("0.00000000001", Some("100")),
        ("0.0000000000047", Some("4R7")),
        ("0.000000000001", Some("1R0")),
        ("0.0000000499", None),
    ] {
        assert_eq!(capacitance_code(d(farads)).as_deref(), code, "{farads}");
    }
}

#[test]
fn the_resistor_family_covers_its_sizes_grades_and_values() {
    let all = shipped("Yageo RC").candidates(&Requirement::new(Kind::Resistor));
    // 1 %: E24 and E96 from 10 Ω to 10 MΩ; 5 %: E24 from 1 Ω to 10 MΩ; five sizes.
    let of = |tolerance: &str| {
        all.iter()
            .filter(|c| c.tolerance.cmp_value(&d(tolerance)).is_eq())
            .count()
    };
    let (f, j) = (of("0.01") / 5, of("0.05") / 5);
    assert_eq!(j, 7 * 24 + 1);
    assert!(f > 6 * 96 && f < 6 * 120 + 1, "{f}");
    assert_eq!(all.len(), 5 * (f + j));
    let mpns: std::collections::BTreeSet<&str> = all.iter().map(|c| c.part.mpn.as_str()).collect();
    assert_eq!(mpns.len(), all.len(), "part numbers are unique");
    assert!(all.iter().all(|c| c.part.orderable()));
}

#[test]
fn mlcc_part_numbers_leave_open_what_the_family_cannot_decide() {
    let all = shipped("Murata GRM").candidates(&Requirement::new(Kind::Capacitor));
    let find = |mpn: &str| all.iter().find(|c| c.part.mpn == mpn).map(|c| c.package.clone());
    assert_eq!(find("GRM155R71C104K*").as_deref(), Some("ChipCap(I0402)"));
    assert_eq!(find("GRM1885C1H100J*").as_deref(), Some("ChipCap(I0603)"));
    assert!(find("GRM21?R61A226K*").is_some());
    assert!(all.iter().all(|c| !c.part.orderable()));
    assert!(all.iter().all(|c| c.choices.contains_key("dielectric")));
}

#[test]
fn murata_grm_starts_where_its_catalog_starts() {
    let all = shipped("Murata GRM").candidates(&Requirement::new(Kind::Capacitor));
    let has = |prefix: &str| all.iter().any(|c| c.part.mpn.starts_with(prefix));
    // 0603 X7R 16 V: the catalog's smallest is 1 nF, no 100 pF.
    assert!(has("GRM188R71C102K"));
    assert!(!has("GRM188R71C101K"));
    // 0805 X5R 6.3 V reaches 47 µF but starts at 1.5 µF.
    assert!(has("GRM21?R60J476M") || has("GRM21?R60J476K"));
    assert!(!has("GRM21?R60J105K"));
}

#[test]
fn class_two_loses_more_capacitance_in_small_cases() {
    assert!(Dielectric::C0G.bias_loss(1).hi_f64() < 0.02);
    for size in 0..4 {
        assert!(Dielectric::X7R.bias_loss(size).lo_f64() >= Dielectric::X7R.bias_loss(size + 1).lo_f64());
        assert!(Dielectric::X5R.bias_loss(size).hi_f64() >= Dielectric::X7R.bias_loss(size).hi_f64());
    }
}

#[test]
fn uniroyal_part_numbers_follow_the_scheme() {
    for (value, digits, code) in [
        ("220", 3, Some("2200")),
        ("5100", 3, Some("5101")),
        ("1000", 3, Some("1001")),
        ("10.2", 3, Some("102J")),
        ("10000000", 3, Some("1005")),
        ("4700", 2, Some("0472")),
        ("10000", 2, Some("0103")),
        ("4990", 2, None),
    ] {
        assert_eq!(resistance_figures(d(value), digits).as_deref(), code, "{value}");
    }
    let numbers = numbers(&shipped("Uniroyal UniOhm"));
    for number in ["0402WGF5101T*", "0603WAF1001T*", "0805W8J0103T*"] {
        assert!(numbers.iter().any(|n| n == number), "{number}");
    }
}

#[test]
fn a_resistor_of_zero_ohms_is_the_jumper_of_its_series() {
    let mpns = |family: &str, value: Option<&str>| -> Vec<String> {
        let mut req = Requirement::new(Kind::Resistor);
        req.package = Some("Chip(I0402)".to_owned());
        if let Some(value) = value {
            let set = ValueSet::exact(Dim::RESISTANCE, d(value));
            req.fields.insert("value".to_owned(), set);
        }
        let all = shipped(family).candidates(&req);
        all.into_iter().map(|c| c.part.mpn).collect()
    };
    assert_eq!(mpns("Uniroyal UniOhm", Some("0")), ["0402WGF0000T*"]);
    assert_eq!(mpns("Yageo RC", Some("0")), ["RC0402JR-070RL"]);
    assert!(!mpns("Yageo RC", None).contains(&"RC0402JR-070RL".to_owned()));
}

#[test]
fn the_sense_resistors_begin_where_their_catalog_gives_everything() {
    let family = shipped("FOJAN FRL");
    let all = family.candidates(&Requirement::new(Kind::Resistor));
    let numbers: std::collections::BTreeSet<&str> = all.iter().map(|c| c.part.mpn.as_str()).collect();
    assert_eq!(numbers.len(), all.len(), "part numbers are unique");
    for stocked in [
        "FRL1206FR270TS",
        "FRL0603FR100TS",
        "FRL1206FR510TS",
        "FRL0805FR051TS",
    ] {
        assert!(numbers.contains(stocked), "{stocked}");
    }
    let least = |package: &str| {
        let of = all.iter().filter(|c| c.package == package).map(|c| c.nominal);
        of.min_by(super::Decimal::cmp_value).unwrap().to_string()
    };
    assert_eq!(least("Chip(I0402)"), "0.1");
    assert_eq!(least("Chip(I1206)"), "0.02");
    assert!(
        all.iter()
            .all(|c| c.nominal.cmp_value(&d("1")).is_lt() && !c.fields.contains_key("v_rated"))
    );
}

#[test]
fn a_capacitor_of_4_7_microfarads_at_50_volts_has_two_makers() {
    let mut req = Requirement::new(Kind::Capacitor);
    req.package = Some("ChipCap(I1206)".to_owned());
    req.fields.insert(
        "value".to_owned(),
        ValueSet::exact(Dim::CAPACITANCE, d("0.0000047")),
    );
    let makers = |family: &str| {
        let all = shipped(family).candidates(&req);
        all.into_iter().any(|c| {
            c.choices["dielectric"] == "X7R" && c.fields["v_rated"] == ValueSet::exact(Dim::VOLTAGE, d("50"))
        })
    };
    assert!(makers("Murata GRM") && makers("Samsung CL"));
}

#[test]
fn the_jlcpcb_capacitor_families_name_their_parts() {
    assert_eq!(
        numbers(&shipped("Samsung CL")),
        [
            "CL05B104KO*",
            "CL05A105KA*",
            "CL10A105KB*",
            "CL21A106KA*",
            "CL21B105KB*",
            "CL31B475KB*"
        ]
    );
    assert_eq!(numbers(&shipped("FH general")), ["0402CG270J500*"]);
}
