//! The layouts pin and package rules were written for, as short pages: each test names the one reason a rule
//! reads a page the way it does.

use super::{page, row};
use crate::*;

fn doc(pages: Vec<Vec<Vec<Line>>>) -> PageText {
    PageText {
        ocr: Vec::new(),
        pages: (1..).zip(pages).map(|(n, rows)| page(n, rows)).collect(),
    }
}

fn part(mpn: &str, package: Option<&str>, n: Option<u32>) -> Hint {
    Hint {
        mpn: mpn.into(),
        package: package.map(str::to_owned),
        pin_count: n,
    }
}

/// `1=VIN 2=GND …`
fn pins(doc: &PageText, h: &Hint) -> String {
    PinTable
        .extract(doc, h)
        .unwrap()
        .pins
        .iter()
        .map(|p| format!("{}={}", p.number, p.name))
        .collect::<Vec<_>>()
        .join(" ")
}

fn package(doc: &PageText, h: &Hint) -> Option<String> {
    PackageText
        .extract(doc, h)
        .unwrap()
        .values
        .iter()
        .find(|v| v.property == "package")
        .and_then(|v| v.value.as_text().map(str::to_owned))
}

fn pitch(doc: &PageText, h: &Hint) -> Option<f64> {
    PackageText
        .extract(doc, h)
        .unwrap()
        .values
        .iter()
        .find(|v| v.property == "pitch")
        .and_then(|v| match v.value {
            Value::Quantity { value, .. } => Some((value * 1e6).round() / 1e3),
            _ => None,
        })
}

fn table(head: &[(f32, &str)], body: &[&[(f32, &str)]]) -> Vec<Vec<Line>> {
    let mut rows = vec![row(80.0, &[(40.0, "Pin Description")]), row(100.0, head)];
    rows.extend(
        body.iter()
            .enumerate()
            .map(|(i, r)| row(118.0 + 16.0 * i as f32, r)),
    );
    rows
}

#[test]
fn a_line_of_assignments_is_the_pinout_of_the_part_it_names() {
    let d = doc(vec![vec![
        row(100.0, &[(40.0, "Pinning for TSOP25..:")]),
        row(112.0, &[(40.0, "1 = OUT, 2 = GND, 3 = VS")]),
        row(140.0, &[(40.0, "Pinning for TSOP45..:")]),
        row(152.0, &[(40.0, "1 = OUT, 2 = VS, 3 = GND")]),
    ]]);
    assert_eq!(pins(&d, &part("TSOP2538", None, Some(3))), "1=OUT 2=GND 3=VS");
    assert_eq!(pins(&d, &part("TSOP4538", None, Some(3))), "1=OUT 2=VS 3=GND");
}

#[test]
fn of_two_lists_the_one_beside_the_wanted_package() {
    let d = doc(vec![vec![
        row(100.0, &[(400.0, "1 − Source")]),
        row(112.0, &[(400.0, "2 − Gate")]),
        row(124.0, &[(400.0, "3 − Drain")]),
        row(140.0, &[(400.0, "TO−92")]),
        row(300.0, &[(400.0, "1 − Gate")]),
        row(312.0, &[(400.0, "2 − Source")]),
        row(324.0, &[(400.0, "3 − Drain")]),
        row(340.0, &[(400.0, "SOT−23")]),
    ]]);
    let of = |k: &str| pins(&d, &part("2N7002", Some(k), Some(3)));
    assert_eq!(of("SOT-23-3"), "1=Gate 2=Source 3=Drain");
    assert_eq!(of("TO-92-3"), "1=Source 2=Gate 3=Drain");
}

#[test]
fn a_column_that_numbers_too_many_leads_is_another_packages() {
    let d = doc(vec![table(
        &[
            (40.0, "NAME"),
            (120.0, "HSOIC"),
            (180.0, "VQFN"),
            (260.0, "DESCRIPTION"),
        ],
        &[
            &[(40.0, "REF"), (130.0, "1"), (190.0, "—"), (260.0, "Reference")],
            &[
                (40.0, "VIN-"),
                (130.0, "2"),
                (190.0, "3"),
                (260.0, "Inverting input"),
            ],
            &[
                (40.0, "VIN+"),
                (130.0, "3"),
                (190.0, "4"),
                (260.0, "Noninverting input"),
            ],
            &[
                (40.0, "VS-"),
                (130.0, "4"),
                (190.0, "7, 8"),
                (260.0, "Negative supply"),
            ],
            &[(40.0, "NC"), (130.0, "5"), (190.0, "2, 9"), (260.0, "No connect")],
            &[
                (40.0, "VOUT"),
                (130.0, "6"),
                (190.0, "10, 11"),
                (260.0, "Amplifier output"),
            ],
            &[
                (40.0, "VS+"),
                (130.0, "7"),
                (190.0, "13, 14"),
                (260.0, "Positive supply"),
            ],
            &[(40.0, "PD"), (130.0, "8"), (190.0, "16"), (260.0, "Power down")],
        ],
    )]);
    assert_eq!(
        pins(&d, &part("THS3491", None, Some(8))),
        "1=REF 2=VIN- 3=VIN+ 4=VS- 5=NC 6=VOUT 7=VS+ 8=PD"
    );
}

#[test]
fn a_pad_without_a_number_is_the_terminal_the_count_leaves_over() {
    let d = doc(vec![table(
        &[(40.0, "Pin"), (140.0, "Symbol"), (220.0, "Function")],
        &[
            &[(40.0, "1"), (140.0, "GND"), (220.0, "Ground connection")],
            &[(40.0, "2"), (140.0, "IN"), (220.0, "Input signal")],
            &[(40.0, "3"), (140.0, "DEN"), (220.0, "Diagnostic enable")],
            &[(40.0, "4"), (140.0, "OUT"), (220.0, "Power output")],
            &[(40.0, "Cooling Tab"), (140.0, "VS"), (220.0, "Battery voltage")],
        ],
    )]);
    let of = |n| pins(&d, &part("BTS5030", None, n));
    assert_eq!(of(Some(5)), "1=GND 2=IN 3=DEN 4=OUT 5=VS");
    // Without a count nothing says that the tab counts.
    assert!(of(None).ends_with("EP=VS"));
}

#[test]
fn a_groups_title_is_no_part_of_the_name_below_it() {
    let d = doc(vec![table(
        &[
            (40.0, "Symbol"),
            (120.0, "Pin"),
            (180.0, "Type"),
            (260.0, "Description"),
        ],
        &[
            &[
                (40.0, "A0N"),
                (120.0, "1"),
                (180.0, "I/O"),
                (260.0, "differential signal"),
            ],
            &[
                (40.0, "A0P"),
                (120.0, "2"),
                (180.0, "I/O"),
                (260.0, "differential signal"),
            ],
            &[(40.0, "Control signal")],
            &[
                (40.0, "SEL"),
                (120.0, "3"),
                (180.0, "I"),
                (260.0, "selects the port"),
            ],
            &[(40.0, "Power")],
            &[
                (40.0, "VDD"),
                (120.0, "4"),
                (180.0, "P"),
                (260.0, "supply voltage"),
            ],
        ],
    )]);
    assert_eq!(
        pins(&d, &part("CBTU02043", None, Some(4))),
        "1=A0N 2=A0P 3=SEL 4=VDD"
    );
}

#[test]
fn a_circuits_resistors_below_the_table_are_no_pins() {
    let d = doc(vec![table(
        &[(40.0, "Pin"), (140.0, "Name"), (220.0, "Function")],
        &[
            &[(40.0, "1"), (140.0, "VIN"), (220.0, "Supply input")],
            &[(40.0, "2"), (140.0, "GND"), (220.0, "Ground")],
            &[(40.0, "3"), (140.0, "FB"), (220.0, "Feedback input")],
            &[(40.0, "4"), (140.0, "SW"), (220.0, "Switch output")],
            &[(40.0, "R1"), (140.0, "R2"), (220.0, "Divider")],
        ],
    )]);
    assert_eq!(pins(&d, &part("MP1584", None, Some(4))), "1=VIN 2=GND 3=FB 4=SW");
}

#[test]
fn a_name_centred_between_its_numbers_belongs_to_both() {
    let d = doc(vec![vec![
        row(
            100.0,
            &[(40.0, "NAME"), (120.0, "PIN NO."), (200.0, "DESCRIPTION")],
        ),
        row(120.0, &[(40.0, "VCC1"), (130.0, "1"), (200.0, "Power supply")]),
        row(140.0, &[(130.0, "2")]),
        row(150.0, &[(40.0, "GND1"), (200.0, "Ground connection")]),
        row(160.0, &[(130.0, "5")]),
        row(180.0, &[(40.0, "INA"), (130.0, "3"), (200.0, "Input channel A")]),
        row(
            200.0,
            &[(40.0, "OUTA"), (130.0, "4"), (200.0, "Output channel A")],
        ),
    ]]);
    let got = pins(&d, &part("ISO7330", None, Some(5)));
    assert!(got.contains("2=GND1") && got.contains("5=GND1"), "{got}");
}

#[test]
fn letters_of_an_outline_drawing_are_no_pins() {
    let d = doc(vec![vec![
        row(100.0, &[(100.0, "K"), (130.0, "1")]),
        row(120.0, &[(100.0, "E"), (130.0, "2")]),
        row(140.0, &[(100.0, "A"), (130.0, "3")]),
    ]]);
    assert_eq!(pins(&d, &part("SS8050", None, Some(3))), "");
}

#[test]
fn a_dual_row_drawing_is_proved_by_its_grid() {
    let names = ["NC", "A16", "A14", "CE", "I/O1", "OE", "WE", "VCC"];
    let rows = (0..4)
        .map(|i| {
            row(
                300.0 + 12.0 * i as f32,
                &[
                    (150.0, names[i]),
                    (180.0, ["1", "2", "3", "4"][i]),
                    (240.0, ["8", "7", "6", "5"][i]),
                    (255.0, names[7 - i]),
                ],
            )
        })
        .collect();
    let d = doc(vec![rows]);
    assert_eq!(
        pins(&d, &part("CY62128", None, Some(8))),
        "1=NC 2=A16 3=A14 4=CE 5=I/O1 6=OE 7=WE 8=VCC"
    );
}

#[test]
fn a_power_transistors_open_edge_is_the_drain() {
    let d = doc(vec![vec![
        row(200.0, &[(100.0, "S"), (112.0, "1")]),
        row(212.0, &[(100.0, "S"), (112.0, "2")]),
        row(224.0, &[(100.0, "S"), (112.0, "3")]),
        row(236.0, &[(100.0, "G"), (112.0, "4")]),
    ]]);
    assert_eq!(pins(&d, &part("SIR422DP", None, Some(5))), "1=S 2=S 3=S 4=G 5=D");
}

#[test]
fn a_module_box_picks_the_column_of_the_single_or_the_dual() {
    let d = doc(vec![vec![
        row(100.0, &[(40.0, "Pin"), (100.0, "Single"), (180.0, "Dual")]),
        row(114.0, &[(43.0, "1"), (100.0, "+Vin"), (180.0, "+Vin")]),
        row(128.0, &[(43.0, "2"), (100.0, "–Vin"), (180.0, "–Vin")]),
        row(142.0, &[(43.0, "4"), (100.0, "+Vout"), (180.0, "+Vout")]),
        row(156.0, &[(43.0, "5"), (100.0, "No pin"), (180.0, "Common")]),
        row(170.0, &[(43.0, "6"), (100.0, "–Vout"), (180.0, "–Vout")]),
    ]]);
    let dual = pins(&d, &part("TMR3-2422", None, Some(5)));
    assert!(dual.contains("5=Common"), "{dual}");
}

#[test]
fn a_ball_map_names_the_crossings() {
    let mut rows = vec![row(100.0, &[(150.0, "1"), (190.0, "2"), (230.0, "3")])];
    let names = [["VIN", "SW", "GND"], ["EN", "SDA", "SCL"], ["FB", "INT", "AVDD"]];
    for (i, r) in names.iter().enumerate() {
        rows.push(row(
            140.0 + 40.0 * i as f32,
            &[
                (110.0, ["A", "B", "C"][i]),
                (145.0, r[0]),
                (185.0, r[1]),
                (225.0, r[2]),
            ],
        ));
    }
    let got = pins(&doc(vec![rows]), &part("TPS65132", None, Some(9)));
    assert!(got.contains("A1=VIN") && got.contains("C3=AVDD"), "{got}");
}

#[test]
fn body_width_and_codes_tell_the_package() {
    let wide = doc(vec![vec![row(
        100.0,
        &[(40.0, "SO16: plastic small outline package; body width 7.5 mm")],
    )]]);
    let got = package(&wide, &part("SI8662", None, Some(16)));
    let narrow = doc(vec![vec![row(
        100.0,
        &[(40.0, "SO16: plastic small outline package; body width 3.9 mm")],
    )]]);
    assert_ne!(got, package(&narrow, &part("SI8662", None, Some(16))));
}

#[test]
fn package_names_as_the_makers_write_them() {
    let of = |t: &str| package::key_of(t).map(|k| k.name());
    assert_eq!(of("PG-DSO-8"), of("SOIC-8"));
    assert_eq!(of("TO247-3"), of("TO-247-3"));
    assert_eq!(of("PG‑TO247‑3").is_some(), of("PG-TO247-3").is_some());
    assert!(of("SO6L").is_some());
    let text = |t: &str| {
        package::package_keys(t)
            .into_iter()
            .map(|k| k.2.name())
            .collect::<Vec<_>>()
    };
    assert_eq!(text("IRFP4468PbF PG‑TO247‑3"), text("TO-247-3"));
    assert_eq!(text("SOT-23 (5)"), text("SOT-23-5"));
    assert_eq!(text("SOIC (DW, 20)"), text("SOIC-20"));
    assert_eq!(text("8-pin SOIC"), text("SOIC-8"));
}

#[test]
fn a_pitch_is_read_from_the_drawing_never_assumed() {
    let drawing = |rows: Vec<Vec<Line>>| {
        let mut all = vec![row(80.0, &[(40.0, "QFN-16 package outline")])];
        all.extend(rows);
        doc(vec![all])
    };
    let h = part("ABC1234", None, Some(16));
    let row_e = drawing(vec![row(200.0, &[(40.0, "e"), (80.0, "0.65 BSC")])]);
    assert_eq!(pitch(&row_e, &h), Some(0.65));
    let gaps = drawing(vec![row(200.0, &[(40.0, "12X 0.5")])]);
    assert_eq!(pitch(&gaps, &h), Some(0.5));
    assert_eq!(pitch(&drawing(Vec::new()), &h), None);
}

#[test]
fn a_table_in_two_halves_beside_running_text() {
    let mut rows = vec![row(
        90.0,
        &[
            (185.0, "Pin Symbol"),
            (270.0, "Function"),
            (400.0, "Pin"),
            (430.0, "Symbol"),
            (490.0, "Function"),
        ],
    )];
    let left = ["GND", "VDD", "BAUD0", "ADR0"];
    let right = ["RXD", "TXD", "WP", "BUZZ"];
    for i in 0..4 {
        let (a, b) = ((i + 1).to_string(), (i + 5).to_string());
        rows.push(row(
            110.0 + 14.0 * i as f32,
            &[
                (20.0, "wired as shown"),
                (189.0, &a),
                (201.0, left[i]),
                (270.0, "of the logic"),
                (404.0, &b),
                (430.0, right[i]),
                (490.0, "of the interface"),
            ],
        ));
    }
    assert_eq!(
        pins(&doc(vec![rows]), &part("EDIPTFT43", None, Some(8))),
        "1=GND 2=VDD 3=BAUD0 4=ADR0 5=RXD 6=TXD 7=WP 8=BUZZ"
    );
}
