//! The rows ratings of transistors and diodes stand in, as short pages.

use super::{page, row};
use crate::*;

fn read(mpn: &str, rows: Vec<Vec<Line>>) -> Vec<Extracted> {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(1, rows)],
    };
    let hint = Hint {
        mpn: mpn.into(),
        ..Hint::default()
    };
    Discretes.extract(&doc, &hint).unwrap().values
}

fn of<'a>(all: &'a [Extracted], property: &str) -> Option<&'a Extracted> {
    all.iter().find(|v| v.property == property)
}

fn number(all: &[Extracted], property: &str) -> Option<f64> {
    of(all, property).and_then(|v| v.value.as_f64())
}

fn limits(name: &str, symbol: &str, value: &str, unit: &str, y: f32) -> Vec<Line> {
    row(y, &[(40.0, name), (220.0, symbol), (300.0, value), (380.0, unit)])
}

fn mosfet(on: Vec<Vec<Line>>) -> Vec<Vec<Line>> {
    let mut rows = vec![
        limits("Parameter", "Symbol", "Value", "Unit", 100.0),
        limits("Drain-Source Voltage", "VDS", "-30", "V", 114.0),
        limits("Gate-Source Voltage", "VGS", "±12", "V", 128.0),
        limits("Continuous Drain Current", "ID", "-4.2", "A", 142.0),
        limits("Pulsed Drain Current", "IDM", "-30", "A", 156.0),
        row(
            300.0,
            &[
                (40.0, "Parameter"),
                (180.0, "Conditions"),
                (320.0, "Min"),
                (360.0, "Typ"),
                (400.0, "Max"),
                (440.0, "Unit"),
            ],
        ),
    ];
    rows.extend(on);
    rows
}

/// The sheet of BC546 to BC550 has a row for each of them, that of 2N3906 a symbol whose index stands a line lower, so that
/// its `V` looks like a unit.
#[test]
fn a_transistor_has_its_row_and_no_other() {
    let head = || limits("Rating", "Symbol", "Value", "Unit", 100.0);
    let current = || limits("Collector Current", "IC", "100", "mA", 160.0);
    let family = vec![
        head(),
        row(
            114.0,
            &[(40.0, "Collector-Emitter Voltage"), (220.0, "VCEO"), (380.0, "V")],
        ),
        row(123.0, &[(50.0, "BC546"), (300.0, "65")]),
        row(132.0, &[(50.0, "BC547 / BC550"), (300.0, "45")]),
        row(141.0, &[(50.0, "BC548 / BC549"), (300.0, "30")]),
        current(),
    ];
    let of_part = |mpn: &str| number(&read(mpn, family.clone()), "collector_emitter_voltage.abs_max");
    assert_eq!(of_part("BC547B"), Some(45.0));
    assert_eq!(of_part("BC549"), Some(30.0));
    // BC817's sheet sets the name between the two rows.
    let between = vec![
        head(),
        row(114.0, &[(150.0, "BC817"), (300.0, "45")]),
        row(
            120.0,
            &[(40.0, "Collector-Emitter Voltage"), (220.0, "VCEO"), (380.0, "V")],
        ),
        row(126.0, &[(225.0, "CEO"), (250.0, "BC818"), (300.0, "25")]),
        current(),
    ];
    for (mpn, volts) in [("BC817", 45.0), ("BC818", 25.0)] {
        let got = read(mpn, between.clone());
        assert_eq!(
            number(&got, "collector_emitter_voltage.abs_max"),
            Some(volts),
            "{mpn}"
        );
    }
    // BC857's has the first of its parts on the line of the name.
    let beside = vec![
        head(),
        row(
            114.0,
            &[
                (40.0, "Collector-Emitter Voltage"),
                (150.0, ": BC856"),
                (300.0, "-65"),
                (380.0, "V"),
            ],
        ),
        row(123.0, &[(150.0, ": BC857"), (300.0, "-45"), (380.0, "V")]),
        current(),
    ];
    for (mpn, volts) in [("BC856", Some(65.0)), ("BC857", Some(45.0)), ("BC859", None)] {
        let got = read(mpn, beside.clone());
        assert_eq!(number(&got, "collector_emitter_voltage.abs_max"), volts, "{mpn}");
    }
    let index = vec![
        head(),
        limits("Collector-Emitter Voltage", "V", "40", "Vdc", 114.0),
        row(124.0, &[(228.0, "CEO")]),
        current(),
    ];
    assert_eq!(
        number(&read("2N3906", index), "collector_emitter_voltage.abs_max"),
        Some(40.0)
    );
}

#[test]
fn a_number_that_begins_with_a_digit_heads_its_column_too() {
    let rows = vec![
        limits("Parameter", "Symbol", "Value", "Unit", 100.0),
        row(110.0, &[(270.0, "1N4001"), (310.0, "1N4002"), (350.0, "1N4007")]),
        row(
            124.0,
            &[
                (40.0, "Maximum repetitive peak reverse voltage"),
                (230.0, "VRRM"),
                (275.0, "50"),
                (315.0, "100"),
                (355.0, "1000"),
                (400.0, "V"),
            ],
        ),
        limits("Average forward rectified current", "IF(AV)", "1.0", "A", 138.0),
    ];
    for (mpn, volts) in [("1N4001", 50.0), ("1N4007", 1000.0)] {
        assert_eq!(
            number(&read(mpn, rows.clone()), "reverse_voltage.abs_max"),
            Some(volts),
            "{mpn}"
        );
    }
}

#[test]
fn a_protection_diode_has_what_it_is_worked_at() {
    let rows = vec![
        limits("Parameter", "Symbol", "Max", "Unit", 100.0),
        limits("Reverse Working Voltage", "VRWM", "24", "V", 114.0),
    ];
    let got = read("NUP2105L", rows);
    assert_eq!(number(&got, "standoff_voltage.recommended"), Some(24.0));
    assert_eq!(number(&got, "reverse_voltage.abs_max"), None);
}

#[test]
fn on_resistance_comes_with_its_gate_voltage() {
    let got = read(
        "AO3401A",
        mosfet(vec![
            row(
                330.0,
                &[(180.0, "VGS =-10V, ID =-4.2A"), (360.0, "42"), (400.0, "60")],
            ),
            row(
                338.0,
                &[(40.0, "Drain-Source On-Resistance"), (440.0, "m\u{2126}")],
            ),
            row(
                346.0,
                &[(180.0, "VGS =-4.5V, ID =-4A"), (360.0, "52"), (400.0, "75")],
            ),
        ]),
    );
    // A P-channel's limits are magnitudes; the pulsed current is another rating.
    assert_eq!(number(&got, "drain_source_voltage.abs_max"), Some(30.0));
    assert_eq!(number(&got, "drain_current.abs_max"), Some(4.2));
    let on = of(&got, "on_resistance.guaranteed").expect("on resistance");
    assert!((on.value.as_f64().unwrap() - 0.060).abs() < 1e-9);
    assert_eq!(on.conditions[0].name, "gate_source_voltage");
    assert_eq!(on.conditions[0].value.as_f64(), Some(-10.0));
}

#[test]
fn a_value_that_lacks_its_condition_is_left_out() {
    let got = read(
        "AO3401A",
        mosfet(vec![row(
            330.0,
            &[(40.0, "Drain-Source On-Resistance"), (400.0, "60"), (440.0, "mΩ")],
        )]),
    );
    assert!(of(&got, "on_resistance.guaranteed").is_none());
}

#[test]
fn a_rectifier_family_has_a_column_for_each_part() {
    let got = read(
        "SS34",
        vec![
            row(
                100.0,
                &[
                    (40.0, "Parameter"),
                    (220.0, "SYMBOLS"),
                    (280.0, "SS32"),
                    (320.0, "SS33"),
                    (360.0, "SS34"),
                    (420.0, "UNITS"),
                ],
            ),
            row(
                120.0,
                &[
                    (40.0, "Maximum repetitive peak reverse voltage"),
                    (240.0, "VRRM"),
                    (282.0, "20"),
                    (322.0, "30"),
                    (362.0, "40"),
                    (425.0, "V"),
                ],
            ),
            row(
                140.0,
                &[
                    (40.0, "Maximum average forward rectified current"),
                    (260.0, "I(AV)"),
                    (322.0, "3.0"),
                    (425.0, "A"),
                ],
            ),
            row(
                160.0,
                &[
                    (40.0, "Maximum forward voltage at 3.0A"),
                    (240.0, "VF"),
                    (322.0, "0.55"),
                    (425.0, "V"),
                ],
            ),
            row(
                180.0,
                &[
                    (40.0, "Maximum DC reverse current"),
                    (200.0, "TA =25℃"),
                    (322.0, "0.5"),
                    (425.0, "mA"),
                ],
            ),
            row(
                194.0,
                &[
                    (40.0, "at rated DC blocking voltage"),
                    (200.0, "TA =100℃"),
                    (322.0, "5.0"),
                    (425.0, "mA"),
                ],
            ),
        ],
    );
    assert_eq!(number(&got, "reverse_voltage.abs_max"), Some(40.0));
    assert_eq!(number(&got, "forward_current.abs_max"), Some(3.0));
    let vf = of(&got, "forward_voltage.guaranteed").expect("forward voltage");
    assert_eq!(vf.conditions[0].value.as_f64(), Some(3.0));
    // The cold leakage, at the reverse voltage the row calls rated.
    let ir = of(&got, "reverse_current.guaranteed").expect("leakage");
    assert!((ir.value.as_f64().unwrap() - 0.5e-3).abs() < 1e-9);
    assert_eq!(ir.conditions[0].value.as_f64(), Some(40.0));
}

#[test]
fn a_regulator_has_no_ratings_of_a_discrete() {
    let got = read(
        "AP2112K",
        vec![
            limits("Parameter", "Symbol", "Value", "Unit", 100.0),
            limits("Input Voltage", "VIN", "6.5", "V", 114.0),
            limits("Power Dissipation", "PD", "400", "mW", 128.0),
        ],
    );
    assert!(got.is_empty(), "{got:?}");
}
