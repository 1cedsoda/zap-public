use zap_base::units::{Dim, DisplayOptions, UnitTable};

use super::parse::{QuantityErrorKind, QuantitySpec, parse_quantity};

fn show(text: &str, spec: &QuantitySpec) -> String {
    let table = UnitTable::standard();
    match parse_quantity(text, &table, spec) {
        Ok(p) => p.display(&table, &DisplayOptions::default()),
        Err(e) => format!("error {}", e.code()),
    }
}

fn ohms() -> QuantitySpec {
    QuantitySpec::of(Dim::RESISTANCE, "Ω")
}

#[test]
fn points_print_in_the_written_unit() {
    assert_eq!(show("10kΩ", &ohms()), "10kΩ");
    assert_eq!(
        show("10k", &ohms()),
        "10kΩ",
        "the default unit completes a bare prefix"
    );
    assert_eq!(show("4700", &ohms()), "4.7kΩ");
    assert_eq!(show("  2.2 MOhm ", &ohms()), "2.2MΩ");
    assert_eq!(show("100nF", &QuantitySpec::any()), "100nF");
    assert_eq!(show("3.3V", &QuantitySpec::of(Dim::VOLTAGE, "V")), "3.3V");
}

#[test]
fn tolerances_round_trip() {
    assert_eq!(show("10kΩ ± 1%", &ohms()), "10kΩ ± 1%");
    assert_eq!(show("10k +- 1%", &ohms()), "10kΩ ± 1%");
    assert_eq!(show("10kΩ +5% -10%", &ohms()), "10kΩ +5% -10%");
    assert_eq!(show("10kΩ -10% +5%", &ohms()), "10kΩ +5% -10%");
    assert_eq!(show("10kΩ ± 500Ω", &ohms()), "10kΩ ± 5%");
}

#[test]
fn ranges_and_half_lines() {
    let volts = QuantitySpec::of(Dim::VOLTAGE, "V");
    // A range that is symmetric around a short nominal prints as a tolerance.
    assert_eq!(show("4.5V .. 5.5V", &volts), "5V ± 10%");
    assert_eq!(show("1V .. 7V", &volts), "1V .. 7V");
    assert_eq!(
        show(">= 100nF", &QuantitySpec::of(Dim::CAPACITANCE, "F")),
        ">= 100nF"
    );
    assert_eq!(show("<= 3A", &QuantitySpec::any()), "<= 3A");
    assert_eq!(show("5.5V .. 4.5V", &volts), "error kit.quantity.order");
}

#[test]
fn errors_name_the_problem() {
    let table = UnitTable::standard();
    let err = |t: &str| parse_quantity(t, &table, &ohms()).err().map(|e| e.message());
    assert_eq!(show("", &ohms()), "error kit.quantity.empty");
    assert_eq!(show("abc", &ohms()), "error kit.quantity.number");
    assert_eq!(show("10 kQ", &ohms()), "error kit.quantity.unit");
    assert_eq!(show("10V", &ohms()), "error kit.quantity.dimension");
    assert_eq!(err("10V"), Some("Expected Resistance, found Voltage".into()));
    assert_eq!(show("10k ± 1V", &ohms()), "error kit.quantity.dimension");
    assert_eq!(show("10k ± 150%", &ohms()), "error kit.quantity.tolerance");
    assert_eq!(show("10k ±", &ohms()), "error kit.quantity.number");
    assert_eq!(show("10k ~ 2", &ohms()), "error kit.quantity.syntax");
    assert!(
        matches!(parse_quantity("1 .. x", &table, &ohms()), Err(e) if matches!(e.kind(), QuantityErrorKind::Number { .. }))
    );
}

#[test]
fn exponents_and_signs() {
    assert_eq!(show("1e3", &ohms()), "1kΩ");
    assert_eq!(show("-5V", &QuantitySpec::any()), "-5V");
    assert_eq!(show("1.5e-3 A", &QuantitySpec::any()), "1.5mA");
}
