use crate::*;
use std::path::{Path, PathBuf};
use zs_model::Unit;

mod discretes;
mod pinouts;

fn word(x: f32, y: f32, t: &str) -> Word {
    Word {
        text: t.into(),
        bbox: [x, y, x + 5.0 * t.chars().count() as f32, y + 9.0],
    }
}

/// One visual row; every cell becomes its own pdftotext line, as flows split table rows.
fn row(y: f32, cells: &[(f32, &str)]) -> Vec<Line> {
    cells
        .iter()
        .map(|(x, text)| {
            let mut cx = *x;
            let mut words = Vec::new();
            for t in text.split_whitespace() {
                let w = word(cx, y, t);
                cx = w.bbox[2] + 2.5;
                words.push(w);
            }
            let bbox = [words[0].bbox[0], y, cx - 2.5, y + 9.0];
            Line {
                text: text.split_whitespace().collect::<Vec<_>>().join(" "),
                bbox,
                words,
            }
        })
        .collect()
}

fn page(number: u32, rows: Vec<Vec<Line>>) -> Page {
    Page {
        number,
        width: 612.0,
        height: 792.0,
        lines: rows.concat(),
    }
}

/// An LDO datasheet shaped like the AP2112's: pin table with a column per package, absolute maximum
/// ratings, operating conditions, electrical characteristics per output voltage, ordering table.
fn ldo() -> PageText {
    let p1 = page(
        1,
        vec![
            row(60.0, &[(40.0, "AP2112")]),
            row(90.0, &[(40.0, "Pin Descriptions")]),
            row(
                130.0,
                &[(50.0, "Pin Number"), (200.0, "Pin Name"), (300.0, "Function")],
            ),
            row(142.0, &[(20.0, "SOT-23-5"), (100.0, "SOT-89-5")]),
            row(
                160.0,
                &[
                    (35.0, "1"),
                    (115.0, "4"),
                    (205.0, "VIN"),
                    (280.0, "Input Voltage"),
                ],
            ),
            row(
                178.0,
                &[(35.0, "2"), (115.0, "2"), (205.0, "GND"), (280.0, "Ground")],
            ),
            row(
                196.0,
                &[
                    (35.0, "3"),
                    (115.0, "3"),
                    (205.0, "EN"),
                    (280.0, "Chip Enable, H normal, L shutdown"),
                ],
            ),
            row(
                214.0,
                &[(30.0, "—"), (115.0, "1"), (205.0, "NC"), (280.0, "No Connection")],
            ),
            row(
                232.0,
                &[
                    (35.0, "5"),
                    (115.0, "5"),
                    (205.0, "VOUT"),
                    (280.0, "Output Voltage"),
                ],
            ),
            row(300.0, &[(40.0, "Functional Block Diagram")]),
        ],
    );
    let p2 = page(
        2,
        vec![
            row(80.0, &[(40.0, "Absolute Maximum Ratings (Note 5)")]),
            row(
                100.0,
                &[
                    (40.0, "Symbol"),
                    (110.0, "Parameter"),
                    (300.0, "Rating"),
                    (370.0, "Unit"),
                ],
            ),
            row(
                120.0,
                &[
                    (40.0, "VIN"),
                    (110.0, "Input Voltage"),
                    (305.0, "6.5"),
                    (372.0, "V"),
                ],
            ),
            row(
                138.0,
                &[
                    (40.0, "TJ"),
                    (110.0, "Operating Junction Temperature"),
                    (300.0, "+150"),
                    (372.0, "°C"),
                ],
            ),
            row(
                156.0,
                &[
                    (40.0, "TSTG"),
                    (110.0, "Storage Temperature Range"),
                    (292.0, "-65 to +150"),
                    (372.0, "°C"),
                ],
            ),
            row(200.0, &[(40.0, "Recommended Operating Conditions")]),
            row(
                220.0,
                &[
                    (40.0, "Symbol"),
                    (110.0, "Parameter"),
                    (280.0, "Min"),
                    (330.0, "Max"),
                    (380.0, "Unit"),
                ],
            ),
            row(
                240.0,
                &[
                    (40.0, "VIN"),
                    (110.0, "Supply Voltage"),
                    (282.0, "2.5"),
                    (332.0, "6.0"),
                    (382.0, "V"),
                ],
            ),
            row(
                258.0,
                &[
                    (40.0, "TA"),
                    (110.0, "Operating Temperature Range"),
                    (280.0, "-40"),
                    (330.0, "+85"),
                    (382.0, "°C"),
                ],
            ),
            row(
                276.0,
                &[
                    (40.0, "IOUT"),
                    (110.0, "Output Current"),
                    (330.0, "600"),
                    (382.0, "mA"),
                ],
            ),
        ],
    );
    let p3 = page(
        3,
        vec![
            row(80.0, &[(40.0, "AP2112-3.3 Electrical Characteristics")]),
            row(
                100.0,
                &[
                    (40.0, "Symbol"),
                    (100.0, "Parameter"),
                    (200.0, "Conditions"),
                    (300.0, "Min"),
                    (340.0, "Typ"),
                    (380.0, "Max"),
                    (420.0, "Unit"),
                ],
            ),
            row(
                120.0,
                &[
                    (40.0, "VOUT"),
                    (100.0, "Output Voltage"),
                    (200.0, "IOUT = 1mA"),
                    (342.0, "3.3"),
                    (422.0, "V"),
                ],
            ),
            row(
                138.0,
                &[
                    (40.0, "VDROP"),
                    (100.0, "Dropout Voltage"),
                    (200.0, "IOUT = 600mA"),
                    (342.0, "250"),
                    (382.0, "400"),
                    (422.0, "mV"),
                ],
            ),
            row(200.0, &[(40.0, "Ordering Information")]),
            row(
                220.0,
                &[(40.0, "Package"), (150.0, "Part Number"), (280.0, "Marking ID")],
            ),
            row(
                240.0,
                &[(40.0, "SOT-23-5"), (150.0, "AP2112K-3.3TRG1"), (280.0, "G3P")],
            ),
            row(258.0, &[(150.0, "AP2112K-1.8TRG1"), (280.0, "G3M")]),
            row(
                276.0,
                &[(40.0, "SOT-89-5"), (150.0, "AP2112R5-3.3TRG1"), (280.0, "G37G")],
            ),
        ],
    );
    PageText {
        ocr: Vec::new(),
        pages: vec![p1, p2, p3],
    }
}

fn hint(package: Option<&str>) -> Hint {
    Hint {
        mpn: "AP2112K-3.3TRG1".into(),
        package: package.map(str::to_owned),
        pin_count: package.map(|_| 5),
    }
}

fn value<'a>(e: &'a Extraction, property: &str) -> Option<&'a Extracted> {
    e.values.iter().find(|v| v.property == property)
}

fn gold_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/gold.json")
}

#[test]
fn bbox_xhtml_parses_pages_lines_words() {
    let xhtml = r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd"><html xmlns="http://www.w3.org/1999/xhtml">
<head>
<title>AP2112</title>
<meta name="Author" content="Diodes Incorporated"/>
</head>
<body>
<doc>
  <page width="612.000000" height="792.000000">
    <flow>
      <block xMin="321.840000" yMin="57.600000" xMax="482.400000" yMax="68.700000">
        <line xMin="321.840000" yMin="57.600000" xMax="482.400000" yMax="68.700000">
          <word xMin="321.840000" yMin="57.600000" xMax="337.320000" yMax="68.700000">Pin</word>
          <word xMin="340.090000" yMin="57.600000" xMax="402.400000" yMax="68.700000">Descriptions</word>
        </line>
        <line xMin="364.700000" yMin="287.500000" xMax="380.000000" yMax="300.100000">
          <word xMin="364.700000" yMin="287.500000" xMax="380.000000" yMax="300.100000">VIN</word>
        </line>
      </block>
    </flow>
  </page>
  <page width="595.276000" height="841.890000">
    <flow>
      <block xMin="10" yMin="20" xMax="60" yMax="30">
        <line xMin="10" yMin="20" xMax="60" yMax="30">
          <word xMin="10" yMin="20" xMax="30" yMax="30">R&amp;D</word>
          <word xMin="40" yMin="20" xMax="60" yMax="30">&#176;C&lt;</word>
        </line>
      </block>
    </flow>
  </page>
</doc>
</body>
</html>
"#;
    let doc = parse_bbox(xhtml).unwrap();
    assert_eq!(doc.pages.len(), 2);
    let p = &doc.pages[0];
    assert_eq!((p.number, p.width, p.height), (1, 612.0, 792.0));
    assert_eq!(p.lines.len(), 2);
    assert_eq!(p.lines[0].text, "Pin Descriptions");
    assert_eq!(p.lines[0].words[1].bbox, [340.09, 57.6, 402.4, 68.7]);
    assert_eq!(p.lines[1].words[0].text, "VIN");
    let q = &doc.pages[1];
    assert_eq!(q.number, 2);
    assert_eq!(q.lines[0].text, "R&D °C<");
    assert!(parse_bbox("<html></html>").is_err());
}

fn tiny_pdf() -> Vec<u8> {
    let content = "BT /F1 12 Tf 20 60 Td (Hello World) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_owned(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    let mut x = format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1);
    for o in offsets {
        x.push_str(&format!("{o:010} 00000 n \n"));
    }
    x.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objs.len() + 1
    ));
    pdf.extend_from_slice(x.as_bytes());
    pdf
}

#[test]
fn poppler_reads_and_renders_a_pdf() {
    if !Path::new("/usr/bin/pdftotext").exists() || !Path::new("/usr/bin/pdftocairo").exists() {
        eprintln!("skipped: poppler not installed");
        return;
    }
    let pdf = tiny_pdf();
    let doc = pages(&pdf).unwrap();
    assert_eq!(doc.pages.len(), 1);
    assert_eq!((doc.pages[0].width, doc.pages[0].height), (200.0, 100.0));
    let hello = doc.pages[0]
        .lines
        .iter()
        .flat_map(|l| &l.words)
        .find(|w| w.text == "Hello")
        .expect("word");
    assert!((hello.bbox[0] - 20.0).abs() < 1.0, "{:?}", hello.bbox);
    assert!(hello.bbox[1] > 20.0 && hello.bbox[3] < 45.0, "{:?}", hello.bbox);
    let png = render_page(&pdf, 1, 72).unwrap();
    assert_eq!(&png[..4], b"\x89PNG");
    assert!(render_page(&pdf, 2, 72).is_err());
    assert!(pages(b"not a pdf").is_err());
}

#[test]
fn pin_table_picks_the_package_column() {
    let doc = ldo();
    let got = PinTable.extract(&doc, &hint(Some("SOT-23-5"))).unwrap();
    let pins: Vec<(&str, &str)> = got
        .pins
        .iter()
        .map(|p| (p.number.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(
        pins,
        vec![
            ("1", "VIN"),
            ("2", "GND"),
            ("3", "EN"),
            ("4", "NC"),
            ("5", "VOUT")
        ]
    );
    let types: Vec<Option<zs_ir::PinType>> = got.pins.iter().map(|p| p.pin_type).collect();
    use zs_ir::PinType::*;
    assert_eq!(
        types,
        vec![
            Some(PowerIn),
            Some(PowerIn),
            Some(Input),
            Some(NoConnect),
            Some(PowerOut)
        ]
    );
    assert!(got.pins.iter().all(|p| p.page == 1 && p.bbox.is_some()));
    assert_eq!(got.pins[0].description, "Input Voltage");

    let sot89 = PinTable.extract(&doc, &hint(Some("SOT-89-5"))).unwrap();
    let pins: Vec<(&str, &str)> = sot89
        .pins
        .iter()
        .map(|p| (p.number.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(
        pins,
        vec![
            ("1", "NC"),
            ("2", "GND"),
            ("3", "EN"),
            ("4", "VIN"),
            ("5", "VOUT")
        ]
    );

    // Without a package hint the ordering row of the MPN names the package.
    let by_mpn = PinTable.extract(&doc, &hint(None)).unwrap();
    assert_eq!(by_mpn.pins.len(), 5);
    assert_eq!(by_mpn.pins[0].name, "VIN");
}

#[test]
fn the_part_number_tells_the_chip_size_of_a_family_datasheet() {
    for (_, s) in package::chip_series() {
        let read = s.checked.as_deref().is_some_and(|c| c.starts_with("https://"));
        assert!(read != s.unverified, "{}: read or unverified", s.source);
    }
    let size = |mpn: &str| package::chip_code(mpn).map(|c| c.size.name());
    for (mpn, want) in [
        ("GRM155R60J105KE19D", "0402"),
        ("GRM188B30J106ME47D", "0603"),
        ("CL10B104KB8NNNC", "0603"),
        ("CL21A106KOQNNNE", "0805"),
        ("CRCW04021K00FKED", "0402"),
        ("0805W8F1001T5E", "0805"),
        ("RC0603FR-0710KL", "0603"),
        ("LMK107BJ106MALTD", "0603"),
        ("C1608X7R1H104K080AA", "0603"),
        ("C0402C104K4RACTU", "0402"),
    ] {
        assert_eq!(size(mpn).as_deref(), Some(want), "{mpn}");
    }
    for mpn in ["AP2112K-3.3TRG1", "CL05", "GRM555", "C1005", "CL99A106"] {
        assert_eq!(size(mpn), None, "{mpn}");
    }
}

/// NXP's HVQFN is a QFN to the parser; unread in the text, a right hint counted as never mentioned.
#[test]
fn the_text_search_knows_the_no_lead_words_of_the_parser() {
    for (text, name) in [
        ("HVQFN40", "QFN-40"),
        ("HVQFN-24", "QFN-24"),
        ("TDFN-8", "DFN-8"),
        ("UDFN-6", "DFN-6"),
    ] {
        let keys = package::package_keys(text);
        assert_eq!(keys.len(), 1, "{text}");
        assert_eq!(keys[0].2.name(), name, "{text}");
    }
}

#[test]
fn package_and_pitch() {
    let doc = ldo();
    let got = PackageText.extract(&doc, &hint(Some("SOT23-5"))).unwrap();
    let pkg = value(&got, "package").expect("package");
    assert_eq!(pkg.value, Value::text("SOT-23-5"));
    assert_eq!(pkg.page, 3, "anchored at the ordering row");
    assert!(pkg.text.contains("AP2112K-3.3TRG1"));
    let pitch = value(&got, "pitch").expect("pitch");
    match pitch.value {
        Value::Quantity {
            value,
            unit: Unit::Metre,
        } => assert!((value - 0.95e-3).abs() < 1e-9),
        ref other => panic!("pitch {other:?}"),
    }
    let other = PackageText
        .extract(
            &doc,
            &Hint {
                mpn: "AP2112R5-3.3TRG1".into(),
                package: None,
                pin_count: None,
            },
        )
        .unwrap();
    assert_eq!(value(&other, "package").unwrap().value, Value::text("SOT-89-5"));
    assert_eq!(
        package::package_keys("SOT25, SO-8, QFN-32 5x5, TSSOP-20").len(),
        4
    );
}

#[test]
fn ratings_from_the_tables() {
    let doc = ldo();
    let got = Ratings.extract(&doc, &hint(Some("SOT-23-5"))).unwrap();
    for x in &got.values {
        let def = zs_schema::get(&x.property).unwrap_or_else(|| panic!("{} unknown", x.property));
        assert_eq!(def.fit(&x.value).as_ref(), Some(&x.value), "{}", x.property);
    }
    let v = |p: &str| value(&got, p).unwrap_or_else(|| panic!("{p} missing in {got:#?}"));
    assert_eq!(v("supply_voltage.abs_max").value, Value::qty(6.5, Unit::Volt));
    assert_eq!(v("supply_voltage.abs_max").page, 2);
    assert!(v("supply_voltage.abs_max").text.contains("Input Voltage"));
    assert!(v("supply_voltage.abs_max").bbox.is_some());
    assert_eq!(
        v("supply_voltage.recommended").value,
        Value::Range {
            min: Some(2.5),
            max: Some(6.0),
            unit: Unit::Volt
        }
    );
    assert_eq!(
        v("ambient_temperature.recommended").value,
        Value::Range {
            min: Some(-40.0),
            max: Some(85.0),
            unit: Unit::Celsius
        }
    );
    assert_eq!(
        v("storage_temperature.abs_max").value,
        Value::Range {
            min: Some(-65.0),
            max: Some(150.0),
            unit: Unit::Celsius
        }
    );
    assert_eq!(v("junction_temperature.abs_max").value, up_to_celsius(150.0));
    assert!((v("output_current.recommended").value.as_f64().unwrap() - 0.6).abs() < 1e-9);
    assert_eq!(v("output_voltage.nominal").value, Value::qty(3.3, Unit::Volt));
    assert_eq!(v("output_voltage.nominal").page, 3);

    let adj = Ratings
        .extract(
            &doc,
            &Hint {
                mpn: "AP2112K-ADJ".into(),
                ..Hint::default()
            },
        )
        .unwrap();
    assert!(value(&adj, "output_voltage.nominal").is_none());
}

/// Number and package text of the ordering rows.
fn numbers(x: &Extraction) -> Vec<(String, String)> {
    let row = |r: &OrderRow| (r.mpn.clone(), r.package.clone());
    x.ordering.iter().map(row).collect()
}

#[test]
fn ordering_rows_fill_merged_package_cells() {
    let got = OrderingTable.extract(&ldo(), &Hint::default()).unwrap();
    assert_eq!(
        numbers(&got),
        vec![
            ("AP2112K-3.3TRG1".to_owned(), "SOT-23-5".to_owned()),
            ("AP2112K-1.8TRG1".to_owned(), "SOT-23-5".to_owned()),
            ("AP2112R5-3.3TRG1".to_owned(), "SOT-89-5".to_owned()),
        ]
    );
    let row = &got.ordering[0];
    assert_eq!(row.page, 3);
    assert!(row.bbox.is_some() && row.text.contains("AP2112K-3.3TRG1"));
}

#[test]
fn ordering_package_text_is_a_package_name_never_a_temperature() {
    // Nexperia: `Package` spans `Temperature range | Name | Description`; TI: `SOIC` and `8` apart.
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            2,
            vec![
                row(100.0, &[(40.0, "Ordering information")]),
                row(130.0, &[(52.0, "Type number"), (124.0, "Package")]),
                row(
                    145.0,
                    &[
                        (124.0, "Temperature range"),
                        (215.0, "Name"),
                        (275.0, "Description"),
                    ],
                ),
                row(
                    160.0,
                    &[
                        (52.0, "74HCT595D"),
                        (124.0, "-40 °C to +125 °C"),
                        (215.0, "SO16"),
                        (275.0, "plastic small outline"),
                    ],
                ),
                row(
                    186.0,
                    &[
                        (52.0, "74HCT595PW"),
                        (124.0, "-40 °C to +125 °C"),
                        (215.0, "TSSOP16"),
                        (275.0, "plastic thin shrink"),
                    ],
                ),
            ],
        )],
    };
    let got = OrderingTable.extract(&doc, &Hint::default()).unwrap();
    assert_eq!(
        numbers(&got),
        vec![
            ("74HCT595D".to_owned(), "SOIC-16".to_owned()),
            ("74HCT595PW".to_owned(), "TSSOP-16".to_owned()),
        ]
    );
    let ti = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            35,
            vec![
                row(
                    100.0,
                    &[
                        (64.0, "Orderable Device"),
                        (200.0, "Package Type"),
                        (297.0, "Pins"),
                        (330.0, "Op Temp (°C)"),
                    ],
                ),
                row(
                    120.0,
                    &[
                        (64.0, "LMV358M/NOPB"),
                        (200.0, "SOIC"),
                        (297.0, "8"),
                        (330.0, "-40 to 85"),
                    ],
                ),
                row(
                    135.0,
                    &[
                        (64.0, "LMV358MMX/NOPB"),
                        (200.0, "PDIP"),
                        (297.0, "8"),
                        (330.0, "-40 to 85"),
                    ],
                ),
            ],
        )],
    };
    let got = OrderingTable.extract(&ti, &Hint::default()).unwrap();
    assert_eq!(
        numbers(&got),
        vec![
            ("LMV358M/NOPB".to_owned(), "SOIC-8".to_owned()),
            ("LMV358MMX/NOPB".to_owned(), "DIP-8".to_owned()),
        ]
    );
}

#[test]
fn a_package_named_by_family_only_keeps_the_hint() {
    // NE555: `SOIC – D` in the ordering table, the pins only in the drawing; `V` `CC` a subscript.
    let mut rows = vec![
        row(60.0, &[(40.0, "SOIC – D"), (200.0, "NE555D")]),
        row(100.0, &[(100.0, "GND"), (130.0, "1"), (200.0, "8"), (215.0, "V")]),
        row(
            120.0,
            &[(100.0, "TRIG"), (130.0, "2"), (200.0, "7"), (215.0, "DISCH")],
        ),
        row(
            140.0,
            &[(100.0, "OUT"), (130.0, "3"), (200.0, "6"), (215.0, "THRES")],
        ),
        row(
            160.0,
            &[(100.0, "RESET"), (130.0, "4"), (200.0, "5"), (215.0, "CONT")],
        ),
    ];
    let v = &rows[1][3].words[0].bbox.clone();
    rows.push(vec![Line {
        text: "CC".into(),
        bbox: [v[2], v[1] + 5.0, v[2] + 6.0, v[1] + 10.0],
        words: vec![Word {
            text: "CC".into(),
            bbox: [v[2], v[1] + 5.0, v[2] + 6.0, v[1] + 10.0],
        }],
    }]);
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(1, rows)],
    };
    let h = Hint {
        mpn: "NE555DR".into(),
        package: Some("SOIC-8".into()),
        pin_count: Some(8),
    };
    let pins = PinTable.extract(&doc, &h).unwrap().pins;
    let got: Vec<(&str, &str)> = pins
        .iter()
        .map(|p| (p.number.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("1", "GND"),
            ("2", "TRIG"),
            ("3", "OUT"),
            ("4", "RESET"),
            ("5", "CONT"),
            ("6", "THRES"),
            ("7", "DISCH"),
            ("8", "VCC")
        ]
    );
}

#[test]
fn no_pin_table_for_chip_passives_or_a_section_list() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(100.0, &[(40.0, "Pin No."), (120.0, "Name")]),
                row(120.0, &[(40.0, "1"), (120.0, "CL31F")]),
                row(140.0, &[(40.0, "2"), (120.0, "CL31F10")]),
            ],
        )],
    };
    let chip = Hint {
        mpn: "CL10B104KB8NNNC".into(),
        package: Some("0603".into()),
        pin_count: Some(2),
    };
    assert!(PinTable.extract(&doc, &chip).unwrap().pins.is_empty());
    let sections = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(100.0, &[(40.0, "Pin"), (120.0, "Name")]),
                row(120.0, &[(40.0, "1"), (120.0, "Description")]),
                row(140.0, &[(40.0, "2"), (120.0, "Applications")]),
                row(160.0, &[(40.0, "3"), (120.0, "Features")]),
            ],
        )],
    };
    let h = Hint {
        mpn: "AMS1117-3.3".into(),
        package: None,
        pin_count: Some(3),
    };
    assert!(PinTable.extract(&sections, &h).unwrap().pins.is_empty());
}

#[test]
#[ignore = "needs parts/data/gold, tools/data.py pull"]
fn synthetic_ldo_scores_full_against_the_gold_entry() {
    let gold = load_gold(&gold_path()).unwrap();
    let doc = ldo();
    let h = hint(Some(gold.package.as_str()));
    let got = merge(extractors().iter().map(|e| e.extract(&doc, &h).unwrap()));
    let s = score(&got, &gold);
    assert_eq!(
        s,
        Score {
            pins_correct: 5,
            pins_total: 5,
            package_correct: true,
            pitch_correct: Some(true),
            values_correct: 7,
            values_total: 7
        },
        "{got:#?}"
    );
}

#[test]
fn pins_from_a_drawing_and_from_a_style_list() {
    let drawing = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(
                    100.0,
                    &[(100.0, "I/O1"), (130.0, "1"), (200.0, "6"), (215.0, "I/O1")],
                ),
                row(
                    120.0,
                    &[(100.0, "GND"), (130.0, "2"), (200.0, "5"), (215.0, "VBUS")],
                ),
                row(
                    140.0,
                    &[(100.0, "I/O2"), (130.0, "3"), (200.0, "4"), (215.0, "I/O2")],
                ),
            ],
        )],
    };
    let h = Hint {
        mpn: "USBLC6-2SC6".into(),
        package: None,
        pin_count: Some(6),
    };
    let pins = PinTable.extract(&drawing, &h).unwrap().pins;
    let got: Vec<(&str, &str)> = pins
        .iter()
        .map(|p| (p.number.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("1", "I/O1"),
            ("2", "GND"),
            ("3", "I/O2"),
            ("4", "I/O2"),
            ("5", "VBUS"),
            ("6", "I/O1")
        ]
    );

    let styles = PageText {
        ocr: Vec::new(),
        pages: vec![
            page(1, vec![row(100.0, &[(400.0, "CASE 318"), (480.0, "STYLE 21")])]),
            page(
                2,
                vec![
                    row(300.0, &[(50.0, "STYLE 6:"), (200.0, "STYLE 21:")]),
                    row(312.0, &[(55.0, "PIN 1. BASE"), (205.0, "PIN 1. GATE")]),
                    row(324.0, &[(65.0, "2. EMITTER"), (215.0, "2. SOURCE")]),
                    row(336.0, &[(65.0, "3. COLLECTOR"), (215.0, "3. DRAIN")]),
                ],
            ),
        ],
    };
    let h = Hint {
        mpn: "2N7002LT1G".into(),
        package: None,
        pin_count: Some(3),
    };
    let pins = PinTable.extract(&styles, &h).unwrap().pins;
    let got: Vec<(&str, &str)> = pins
        .iter()
        .map(|p| (p.number.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(got, [("1", "GATE"), ("2", "SOURCE"), ("3", "DRAIN")]);
}

#[test]
fn numbers_with_spaced_signs_and_ground_offsets() {
    let v = |t: &str| units::numbers(t).iter().map(|n| n.value).collect::<Vec<_>>();
    assert_eq!(v("- 55 to + 150"), [-55.0, 150.0]);
    assert_eq!(v("range - 40 ~ + 85"), [-40.0, 85.0]);
    assert_eq!(v("2.5 - 6.0"), [2.5, 6.0]);
    assert_eq!(v("VSS-0.3~VSS+9.0"), [-0.3, 9.0]);
}

#[test]
fn score_counts_with_tolerances() {
    let gold = GoldEntry {
        mpn: "X".into(),
        lcsc: None,
        package: "SOT-23-5".into(),
        pitch: Some(0.95),
        source: None,
        store_package: None,
        pins: vec![
            ("1".into(), "VIN".into()),
            ("2".into(), "GND".into()),
            ("3".into(), "EN".into()),
        ],
        values: vec![
            ("supply_voltage.abs_max".into(), Value::qty(6.0, Unit::Volt)),
            ("output_voltage.nominal".into(), Value::qty(3.3, Unit::Volt)),
            (
                "ambient_temperature.recommended".into(),
                Value::Range {
                    min: Some(-40.0),
                    max: Some(85.0),
                    unit: Unit::Celsius,
                },
            ),
        ],
    };
    let ex = |property: &str, value: Value| Extracted {
        property: property.into(),
        value,
        conditions: vec![],
        page: 1,
        bbox: None,
        text: String::new(),
        confidence: 1.0,
    };
    let pin = |n: &str, name: &str| PinRow {
        number: n.into(),
        name: name.into(),
        pin_type: None,
        description: String::new(),
        page: 1,
        bbox: None,
    };
    let got = Extraction {
        values: vec![
            ex("package", Value::text("SOT25")),
            ex("pitch", Value::qty(0.955e-3, Unit::Metre)),
            ex("supply_voltage.abs_max", Value::qty(6.1, Unit::Volt)),
            ex("output_voltage.nominal", Value::qty(3.4, Unit::Volt)),
            ex(
                "ambient_temperature.recommended",
                Value::Range {
                    min: Some(-40.0),
                    max: Some(125.0),
                    unit: Unit::Celsius,
                },
            ),
        ],
        pins: vec![pin("1", " vin "), pin("2", "GND"), pin("3", "CE")],
        ..Extraction::default()
    };
    let s = score(&got, &gold);
    assert_eq!(
        s,
        Score {
            pins_correct: 2,
            pins_total: 3,
            package_correct: true,
            pitch_correct: Some(true),
            values_correct: 1,
            values_total: 3
        }
    );
    let none = score(&Extraction::default(), &gold);
    assert_eq!(
        (none.package_correct, none.pitch_correct, none.values_correct),
        (false, Some(false), 0)
    );
}

#[test]
fn model_answer_becomes_an_extraction() {
    let content = r#"{"values":[{"property":"supply_voltage.abs_max","value":6.5,"unit":"V","page":3,"text":"VCC Power Supply Voltage 6.5 V"},
        {"property":"ambient_temperature.recommended","min":-40,"max":85,"unit":"°C","page":3,"text":"TA"},
        {"property":"package","value":"SOT25","page":1,"text":"SOT25"},
                {"property":"junction_temperature.abs_max","value":150,"unit":"°C","page":2,"text":"TJ"},
                {"property":"brightness","value":3,"unit":"V","page":2,"text":"?"}],
        "pins":[{"number":1,"name":"VIN","description":"Input Voltage","page":2}],
        "ordering":[{"mpn":"AP2112K-3.3TRG1","package":"SOT25"}]}"#;
    let body =
        serde_json::json!({"choices": [{"message": {"role": "assistant", "content": content}}]}).to_string();
    let got = model::parse_answer(&body).unwrap();
    assert_eq!(got.values[0].value, Value::qty(6.5, Unit::Volt));
    assert_eq!(
        got.values[1].value,
        Value::Range {
            min: Some(-40.0),
            max: Some(85.0),
            unit: Unit::Celsius
        }
    );
    assert_eq!(got.values[2].value, Value::text("SOT25"));
    assert_eq!(got.values[3].value, up_to_celsius(150.0));
    assert_eq!(got.values.len(), 4, "an unregistered property is dropped");
    assert_eq!(got.pins[0].number, "1");
    assert_eq!(got.pins[0].pin_type, Some(zs_ir::PinType::PowerIn));
    assert_eq!(got.ordering.len(), 1);
}

#[test]
fn gold_files_parse() {
    let gold = load_gold(&gold_path()).unwrap();
    assert_eq!(gold.lcsc.as_deref(), Some("C0"));
    assert_eq!(gold.pins.len(), 5);
}

#[test]
#[ignore = "needs the AP2112 datasheet at tmp/ap2112.pdf (or ZS_EXTRACT_PDF)"]
fn ap2112_datasheet() {
    let path = std::env::var("ZS_EXTRACT_PDF")
        .map(PathBuf::from)
        .unwrap_or_else(|_| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../parts/tmp/ap2112.pdf"));
    let Ok(pdf) = std::fs::read(&path) else {
        eprintln!("skipped: {} not found", path.display());
        return;
    };
    let gold = load_gold(&gold_path()).unwrap();
    let doc = pages(&pdf).unwrap();
    let h = Hint {
        mpn: gold.mpn.clone(),
        package: Some(gold.package.clone()),
        pin_count: Some(5),
    };
    let got = merge(extractors().iter().map(|e| e.extract(&doc, &h).unwrap()));
    println!("{got:#?}");
    println!("{:#?}", score(&got, &gold));
}

#[test]
fn type_codes_and_logic_families_are_no_pin_names() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(100.0, &[(40.0, "Pin No."), (120.0, "Name")]),
                row(120.0, &[(40.0, "1"), (120.0, "CMOS")]),
                row(140.0, &[(40.0, "2"), (120.0, "A1")]),
                row(160.0, &[(40.0, "3"), (120.0, "A2")]),
                row(180.0, &[(40.0, "4"), (120.0, "CMOS")]),
                row(200.0, &[(40.0, "5"), (120.0, "SDA")]),
            ],
        )],
    };
    let h = Hint {
        mpn: "AT24C02D-STUM-T".into(),
        package: None,
        pin_count: Some(5),
    };
    assert!(PinTable.extract(&doc, &h).unwrap().pins.is_empty());
}

fn up_to_celsius(max: f64) -> Value {
    Value::Range {
        min: None,
        max: Some(max),
        unit: Unit::Celsius,
    }
}

fn celsius(min: f64, max: f64) -> Value {
    Value::Range {
        min: Some(min),
        max: Some(max),
        unit: Unit::Celsius,
    }
}

fn ratings_of(doc: &PageText, mpn: &str) -> Extraction {
    Ratings
        .extract(
            doc,
            &Hint {
                mpn: mpn.into(),
                ..Hint::default()
            },
        )
        .unwrap()
}

/// A parameter cell over several rows (CH340's `Ambient` / `temperature` / `TA` / `during operation`)
/// names the values beside each of its lines; the row naming the part wins among grades.
#[test]
fn ratings_from_multi_row_parameter_cells() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            8,
            vec![
                row(
                    100.0,
                    &[(
                        40.0,
                        "6.1 Absolute Maximum Value (Critical or exceeding the absolute maximum value will probably cause the",
                    )],
                ),
                row(
                    134.0,
                    &[
                        (40.0, "Name"),
                        (90.0, "Parameter Description"),
                        (330.0, "Min."),
                        (380.0, "Max."),
                        (430.0, "Unit"),
                    ],
                ),
                row(
                    151.0,
                    &[
                        (90.0, "Ambient CH340G/CH340T"),
                        (330.0, "-40"),
                        (380.0, "85"),
                        (430.0, "℃"),
                    ],
                ),
                row(
                    166.0,
                    &[
                        (90.0, "temperature CH340C/CH340N"),
                        (330.0, "-20"),
                        (380.0, "70"),
                        (430.0, "℃"),
                    ],
                ),
                row(174.0, &[(42.0, "TA")]),
                row(182.0, &[(90.0, "during")]),
                row(
                    190.0,
                    &[
                        (90.0, "CH340X/Lot 4 beginning CH340C/N"),
                        (330.0, "-40"),
                        (380.0, "85"),
                        (430.0, "℃"),
                    ],
                ),
                row(198.0, &[(90.0, "operation")]),
                row(
                    214.0,
                    &[
                        (42.0, "TS"),
                        (90.0, "Ambient temperature during storage"),
                        (330.0, "-55"),
                        (380.0, "125"),
                        (430.0, "℃"),
                    ],
                ),
                row(
                    230.0,
                    &[(90.0, "Power supply voltage (VCC is connected to the power")],
                ),
                row(
                    238.0,
                    &[(40.0, "VCC"), (330.0, "-0.5"), (380.0, "6.0"), (430.0, "V")],
                ),
                row(246.0, &[(90.0, "supply, GND is connected to the ground)")]),
                row(
                    262.0,
                    &[
                        (40.0, "VIO"),
                        (90.0, "The voltage on the input or output pin"),
                        (330.0, "-0.5"),
                        (380.0, "VCC+0.5"),
                        (430.0, "V"),
                    ],
                ),
            ],
        )],
    };
    let got = ratings_of(&doc, "CH340C");
    let v = |p: &str| value(&got, p).unwrap_or_else(|| panic!("{p} missing in {got:#?}"));
    assert_eq!(v("supply_voltage.abs_max").value, Value::qty(6.0, Unit::Volt));
    assert_eq!(v("ambient_temperature.abs_max").value, celsius(-20.0, 70.0));
    assert_eq!(v("storage_temperature.abs_max").value, celsius(-55.0, 125.0));
    let g = ratings_of(&doc, "CH340G");
    assert_eq!(
        value(&g, "ambient_temperature.abs_max").unwrap().value,
        celsius(-40.0, 85.0)
    );
}

/// What stands under the operating conditions beside the supply is not the supply: INA226's bus, ADS1115's full scale;
/// AP63203 bears 40 V for a moment only.
#[test]
fn ratings_of_the_supply_are_of_nothing_else() {
    let table = |title: &'static str, y: f32, rows: &[(&'static str, &'static str, &'static str)]| {
        let mut out = vec![
            row(y, &[(40.0, title)]),
            row(
                y + 20.0,
                &[
                    (40.0, "PARAMETER"),
                    (300.0, "MIN"),
                    (380.0, "MAX"),
                    (470.0, "UNIT"),
                ],
            ),
        ];
        for (i, (name, min, max)) in rows.iter().enumerate() {
            let at = y + 40.0 + 15.0 * i as f32;
            out.push(row(at, &[(40.0, name), (300.0, min), (380.0, max), (470.0, "V")]));
        }
        out
    };
    let read = |limits: &[_], operating: &[_]| {
        let mut lines = table("ABSOLUTE MAXIMUM RATINGS", 60.0, limits);
        lines.extend(table("RECOMMENDED OPERATING CONDITIONS", 300.0, operating));
        let doc = PageText {
            ocr: Vec::new(),
            pages: vec![page(1, lines)],
        };
        let got = ratings_of(&doc, "INA226");
        let of = |name: &str| value(&got, name).map(|v| v.value.clone());
        (of("supply_voltage.abs_max"), of("supply_voltage.recommended"))
    };
    let volts = |v| Some(Value::qty(v, Unit::Volt));
    let supply = ("Supply voltage", "-0.3", "6");
    assert_eq!(
        read(&[supply], &[("Bus voltage input range", "0", "36")]),
        (volts(6.0), None)
    );
    assert_eq!(
        read(&[supply], &[("Full-scale input voltage range", "0.256", "6.144")]),
        (volts(6.0), None)
    );
    assert_eq!(
        read(&[supply], &[("Input voltage", "1", "36")]),
        (volts(6.0), None)
    );
    // MCP6001 has its operating range under the title of the maximum ratings, RP2350 the level of its inputs.
    let works = Some(Value::Range {
        min: Some(1.8),
        max: Some(6.0),
        unit: Unit::Volt,
    });
    assert_eq!(read(&[("Supply voltage", "1.8", "6.0")], &[]), (None, works));
    assert_eq!(
        read(&[("Input voltage VIL", "-0.3", "0.35 × IOVDD")], &[]),
        (None, None)
    );
    let brief = ("Supply voltage (400ms)", "-0.3", "40");
    assert_eq!(
        read(&[brief, ("Supply voltage", "-0.3", "35")], &[]).0,
        volts(35.0)
    );
}

/// Microchip's list of maximum ratings: dots up to the value, whose minus is no dot.
#[test]
fn ratings_behind_dots_keep_their_sign() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            2,
            vec![
                row(60.0, &[(40.0, "Absolute Maximum Ratings")]),
                row(80.0, &[(40.0, "VCC ....................6.5V")]),
                row(95.0, &[(40.0, "Storage temperature ..........-65°C to +150°C")]),
            ],
        )],
    };
    let got = ratings_of(&doc, "24AA02");
    assert_eq!(
        value(&got, "supply_voltage.abs_max").unwrap().value,
        Value::qty(6.5, Unit::Volt)
    );
    assert_eq!(
        value(&got, "storage_temperature.abs_max").unwrap().value,
        celsius(-65.0, 150.0)
    );
}

/// One column per part, the values centred over the parts they apply to, a sign set apart.
#[test]
fn ratings_per_part_column_take_the_nearest_value() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(60.0, &[(40.0, "MAXIMUM RATINGS")]),
                row(
                    80.0,
                    &[
                        (40.0, "PARAMETER"),
                        (200.0, "SYMBOL"),
                        (260.0, "SS32"),
                        (300.0, "SS33"),
                        (340.0, "SS34"),
                        (380.0, "SS35"),
                        (420.0, "SS36"),
                        (470.0, "UNIT"),
                    ],
                ),
                row(
                    100.0,
                    &[
                        (40.0, "Operating junction temperature range"),
                        (200.0, "T J"),
                        (270.0, "- 55 to + 125"),
                        (385.0, "- 55 to + 150"),
                        (470.0, "°C"),
                    ],
                ),
                row(
                    115.0,
                    &[
                        (40.0, "Storage temperature range"),
                        (200.0, "T STG"),
                        (320.0, "-"),
                        (335.0, "55 to + 150"),
                        (470.0, "°C"),
                    ],
                ),
            ],
        )],
    };
    let got = ratings_of(&doc, "SS34-E3/57T");
    assert_eq!(
        value(&got, "junction_temperature.abs_max").unwrap().value,
        celsius(-55.0, 125.0)
    );
    assert_eq!(
        value(&got, "storage_temperature.abs_max").unwrap().value,
        celsius(-55.0, 150.0)
    );
    let ss36 = ratings_of(&doc, "SS36");
    assert_eq!(
        value(&ss36, "junction_temperature.abs_max").unwrap().value,
        celsius(-55.0, 150.0)
    );
}

/// Ratings in running text: a label broken from its value at `：-`, a range an electrical header
/// states, which outranks the maximum ratings' operating temperature.
#[test]
fn ratings_stated_in_text() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            2,
            vec![
                row(40.0, &[(300.0, "·Maximum Junction Temperature：145℃")]),
                row(52.0, &[(300.0, "·Operating Ambient Temperature Range：-")]),
                row(64.0, &[(300.0, "40℃~85℃")]),
                row(76.0, &[(300.0, "·Storage Temperature Range：-65℃~125℃")]),
            ],
        )],
    };
    let got = ratings_of(&doc, "TP4056");
    assert_eq!(
        value(&got, "junction_temperature.abs_max").unwrap().value,
        up_to_celsius(145.0)
    );
    assert_eq!(
        value(&got, "ambient_temperature.abs_max").unwrap().value,
        celsius(-40.0, 85.0)
    );
    assert_eq!(
        value(&got, "storage_temperature.abs_max").unwrap().value,
        celsius(-65.0, 125.0)
    );

    let atmel = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            2,
            vec![
                row(60.0, &[(40.0, "Absolute Maximum Ratings*")]),
                row(80.0, &[(40.0, "Operating Temperature ........–55°C to +125°C")]),
                row(200.0, &[(40.0, "DC Characteristics")]),
                row(
                    212.0,
                    &[(
                        40.0,
                        "Applicable over recommended operating range from: TAI = –40°C to +85°C, VCC = 1.7V to 5.5V",
                    )],
                ),
            ],
        )],
    };
    let got = ratings_of(&atmel, "AT24C02C-SSHM-T");
    assert_eq!(
        value(&got, "ambient_temperature.abs_max").unwrap().value,
        celsius(-55.0, 125.0)
    );
    assert_eq!(
        value(&got, "ambient_temperature.recommended").unwrap().value,
        celsius(-40.0, 85.0)
    );
}

/// The basis of a temperature comes from its table, its reference from the row: the junction's range among
/// maximum ratings, a table without a known title that holds the storage temperature, a thermal table
/// without one.
#[test]
fn temperatures_carry_reference_and_basis() {
    let head = |y| {
        row(
            y,
            &[
                (40.0, "Parameter"),
                (250.0, "Symbol"),
                (330.0, "Min"),
                (380.0, "Max"),
                (430.0, "Unit"),
            ],
        )
    };
    let line = |y, name, sym, lo, hi| {
        row(
            y,
            &[
                (40.0, name),
                (250.0, sym),
                (330.0, lo),
                (380.0, hi),
                (430.0, "°C"),
            ],
        )
    };
    let doc = |rows| PageText {
        ocr: Vec::new(),
        pages: vec![page(1, rows)],
    };
    let mosfet = doc(vec![
        row(60.0, &[(40.0, "Absolute Maximum Ratings")]),
        head(80.0),
        line(100.0, "Junction temperature", "TJ", "-", "150"),
        line(
            115.0,
            "Operating and storage temperature range",
            "TJ, TSTG",
            "-55",
            "150",
        ),
    ]);
    let got = ratings_of(&mosfet, "AO3400A");
    let v = |p: &str| value(&got, p).unwrap_or_else(|| panic!("{p} missing in {got:#?}"));
    assert_eq!(v("junction_temperature.abs_max").value, celsius(-55.0, 150.0));
    assert_eq!(v("storage_temperature.abs_max").value, celsius(-55.0, 150.0));
    assert!(value(&got, "ambient_temperature.abs_max").is_none());

    let untitled = doc(vec![
        head(80.0),
        line(100.0, "Storage temperature range", "Tstg", "-55", "150"),
        line(115.0, "Operating junction temperature range", "Tj", "-40", "125"),
    ]);
    assert_eq!(
        value(
            &ratings_of(&untitled, "USBLC6-2SC6"),
            "junction_temperature.abs_max"
        )
        .unwrap()
        .value,
        celsius(-40.0, 125.0)
    );

    let untitled_supply = doc(vec![
        head(80.0),
        row(
            100.0,
            &[
                (40.0, "External main supply voltage"),
                (250.0, "VDD"),
                (330.0, "-0.3"),
                (380.0, "5.8"),
                (430.0, "V"),
            ],
        ),
    ]);
    let got = ratings_of(&untitled_supply, "FCM32F103C8T6");
    assert!(value(&got, "supply_voltage.recommended").is_none());
    assert_eq!(
        value(&got, "supply_voltage.abs_max").unwrap().value,
        Value::qty(5.8, Unit::Volt)
    );
    let thermal = doc(vec![
        row(60.0, &[(40.0, "Thermal Performance")]),
        head(80.0),
        line(100.0, "Case Temperature", "TC", "-20", "85"),
    ]);
    assert_eq!(
        value(&ratings_of(&thermal, "RP2040"), "case_temperature.recommended")
            .unwrap()
            .value,
        celsius(-20.0, 85.0)
    );
}
/// Temperatures that belong to something else: the load a resistor carries without derating, the climate
/// of a test room. The operating range beside them still counts.
#[test]
fn condition_temperatures_are_no_operating_range() {
    let property = "ambient_temperature.recommended";
    let derating = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(60.0, &[(40.0, "Item"), (200.0, "Value"), (300.0, "Unit")]),
                row(
                    75.0,
                    &[(
                        40.0,
                        "Resistors shall have a power rating based on continuous load operation at an ambient temperature from -55°C to 70°C",
                    )],
                ),
                row(100.0, &[(40.0, "Tests: Temperature: 15 °C to 35 °C")]),
                row(
                    115.0,
                    &[(
                        40.0,
                        "Ambient temperature: 15 to 35°C, Relative humidity: 45 to 75%",
                    )],
                ),
            ],
        )],
    };
    let got = ratings_of(&derating, "0402WGF1001TCE");
    assert!(value(&got, property).is_none(), "{got:#?}");

    let mut with_range = derating;
    with_range.pages.push(page(
        2,
        vec![row(
            60.0,
            &[(40.0, "Operating Temperature Range: -55°C to +155°C")],
        )],
    ));
    let got = ratings_of(&with_range, "0402WGF1001TCE");
    assert_eq!(value(&got, property).unwrap().value, celsius(-55.0, 155.0));
}

/// A numbered heading ends the section before it even if its wording is unknown, a subheading does not.
#[test]
fn a_table_belongs_to_the_heading_above_it() {
    let head = |y| {
        row(
            y,
            &[
                (40.0, "Symbol"),
                (120.0, "Parameter"),
                (330.0, "Min"),
                (380.0, "Max"),
                (430.0, "Unit"),
            ],
        )
    };
    let supply = |y, name, lo, hi| {
        row(
            y,
            &[
                (40.0, "VDD"),
                (120.0, name),
                (330.0, lo),
                (380.0, hi),
                (430.0, "V"),
            ],
        )
    };
    let doc = |heading: &str, sub: &str| PageText {
        ocr: Vec::new(),
        pages: vec![
            page(
                1,
                vec![
                    row(60.0, &[(40.0, heading)]),
                    row(80.0, &[(40.0, sub)]),
                    head(100.0),
                    supply(115.0, "Main supply voltage", "-0.3", "5.8"),
                ],
            ),
            page(
                2,
                vec![
                    row(60.0, &[(40.0, "6.3.1 普通工作条件")]),
                    head(80.0),
                    supply(95.0, "Standard operating voltage", "1.8", "5.5"),
                    row(300.0, &[(40.0, "6.3.16 ADC 特性")]),
                    head(320.0),
                    supply(335.0, "Analog supply voltage", "2.4", "5.0"),
                ],
            ),
        ],
    };
    for d in [
        doc("6.2 绝对最大值", "6.2.1 Voltage limits"),
        doc("6.2 Absolute maximum ratings", "6.2.1 Voltage limits"),
        // The rows alone decide where no title does.
        doc("6.2 Electrical stress", "6.2.1 Voltage limits"),
    ] {
        let got = ratings_of(&d, "FCM32F103C8T6");
        let v = |p: &str| value(&got, p).unwrap_or_else(|| panic!("{p} missing in {got:#?}"));
        assert_eq!(v("supply_voltage.abs_max").value, Value::qty(5.8, Unit::Volt));
        assert_eq!(
            v("supply_voltage.recommended").value,
            Value::Range {
                min: Some(1.8),
                max: Some(5.5),
                unit: Unit::Volt
            }
        );
    }
}

/// Rows of one parameter for several grades: the value covers them all and says so.
#[test]
fn a_range_over_several_grades_is_marked() {
    let line = |y, name, lo, hi| row(y, &[(60.0, name), (330.0, lo), (380.0, hi), (430.0, "V")]);
    let doc = |rows: Vec<_>| {
        let mut all = vec![
            row(60.0, &[(40.0, "Recommended Operating Conditions")]),
            row(
                80.0,
                &[
                    (40.0, "Parameter"),
                    (330.0, "Min"),
                    (380.0, "Max"),
                    (430.0, "Unit"),
                ],
            ),
            row(95.0, &[(40.0, "Supply voltage")]),
        ];
        all.extend(rows);
        PageText {
            ocr: Vec::new(),
            pages: vec![page(1, all)],
        }
    };
    let of = |d: &PageText| {
        value(&ratings_of(d, "X1234"), "supply_voltage.recommended")
            .cloned()
            .expect("supply")
    };
    let two = of(&doc(vec![
        line(107.0, "at 133 MHz", "3.0", "3.6"),
        line(119.0, "at 104 MHz", "2.7", "3.0"),
    ]));
    assert_eq!(
        two.value,
        Value::Range {
            min: Some(2.7),
            max: Some(3.6),
            unit: Unit::Volt
        }
    );
    assert!(zs_schema::covers_grades(&two.conditions));
    let one = of(&doc(vec![line(107.0, "at 133 MHz", "3.0", "3.6")]));
    assert!(!zs_schema::covers_grades(&one.conditions));
}
/// An exposed pad the name leaves out (`(reduced ePad size)` on the next line, `-PP`, `散热`).
#[test]
fn package_with_a_pad_beside_its_name() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(60.0, &[(40.0, "Pinout for QFN-56")]),
                row(72.0, &[(40.0, "7x7mm (reduced ePad")]),
                row(84.0, &[(40.0, "size)")]),
                row(120.0, &[(40.0, "the RP2040 QFN-56 package")]),
            ],
        )],
    };
    let h = Hint {
        mpn: "RP2040".into(),
        package: None,
        pin_count: Some(56),
    };
    let got = PackageText.extract(&doc, &h).unwrap();
    assert_eq!(
        value(&got, "package").unwrap().value,
        Value::text("QFN-56-1EP_7x7mm")
    );
    let keys = |t: &str| {
        package::package_keys(t)
            .into_iter()
            .map(|(_, _, k)| k.name())
            .collect::<Vec<_>>()
    };
    assert_eq!(keys("SOP8-PP"), ["SOIC-8-1EP"]);
    assert_eq!(keys("封装形式：SOP8(带散热底座)"), ["SOIC-8-1EP"]);
    assert_eq!(keys("SOIC-8, TSSOP-8"), ["SOIC-8", "TSSOP-8"]);
}

#[test]
fn unnumbered_drawings_follow_the_top_view_convention() {
    // SOT-23-5: `VOUT NC` above, `VIN GND CE` below, under its caption.
    let sot = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(80.0, &[(100.0, "SOT23-5 (Top view)")]),
                row(100.0, &[(110.0, "VOUT"), (160.0, "NC")]),
                row(160.0, &[(110.0, "VIN"), (135.0, "GND"), (160.0, "CE")]),
            ],
        )],
    };
    let h = Hint {
        mpn: "HE9073A33M5R".into(),
        package: None,
        pin_count: Some(5),
    };
    let got: Vec<(String, String)> = PinTable
        .extract(&sot, &h)
        .unwrap()
        .pins
        .into_iter()
        .map(|p| (p.number, p.name))
        .collect();
    let want: Vec<(String, String)> = [
        ("1", "VIN"),
        ("2", "GND"),
        ("3", "CE"),
        ("4", "NC"),
        ("5", "VOUT"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(got, want);

    // SOP-8: four labels right-aligned on the left, four left-aligned on the right.
    let mut rows = Vec::new();
    for (i, (l, r)) in [("TEMP", "CE"), ("PROG", "CHRG"), ("GND", "STDBY"), ("VCC", "BAT")]
        .iter()
        .enumerate()
    {
        let y = 100.0 + 30.0 * i as f32;
        let lx = 150.0 - 5.0 * l.len() as f32;
        rows.push(row(y, &[(lx, l), (300.0, r)]));
    }
    rows.push(row(230.0, &[(200.0, "SOP8-PP")]));
    let sop = PageText {
        ocr: Vec::new(),
        pages: vec![page(1, rows)],
    };
    let h = Hint {
        mpn: "TP4056".into(),
        package: None,
        pin_count: Some(8),
    };
    let names: Vec<String> = PinTable
        .extract(&sop, &h)
        .unwrap()
        .pins
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(
        names,
        ["TEMP", "PROG", "GND", "VCC", "BAT", "STDBY", "CHRG", "CE"]
    );
}

#[test]
fn ocr_words_lose_their_frame_strokes_and_numbers_meet_their_labels() {
    let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
5\t1\t1\t1\t1\t1\t100\t100\t80\t30\t90\t|CE\n\
5\t1\t2\t1\t1\t1\t300\t112\t20\t30\t90\t[1]\n\
5\t1\t3\t1\t1\t1\t340\t100\t60\t30\t90\tVoc\n\
5\t1\t4\t1\t1\t1\t500\t100\t60\t30\t10\tnoise\n";
    let p = crate::ocr::parse_tsv(tsv, 1, 612.0, 792.0, 300);
    let words: Vec<&Word> = p.lines.iter().flat_map(|l| l.words.iter()).collect();
    let texts: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["CE", "1", "VCC"]);
    // `|CE`: the box starts after the stroke; `1` moved to the height of `VCC` beside it.
    assert!(words[0].bbox[0] > 100.0 * 72.0 / 300.0);
    let yc = |w: &Word| (w.bbox[1] + w.bbox[3]) / 2.0;
    assert!((yc(words[1]) - yc(words[2])).abs() < 0.01);
}

#[test]
fn op_amp_inputs_compare_by_function() {
    for (a, b) in [
        ("Inverting Input A", "-IN A"),
        ("Non-Inverting Input A", "IN A+"),
        ("1IN−", "IN1-"),
        ("Inverting input", "IN−"),
    ] {
        assert_eq!(pin_role(a), pin_role(b), "{a} / {b}");
    }
    assert_ne!(pin_role("Inverting Input A"), pin_role("Non-Inverting Input A"));
    assert_ne!(pin_role("-IN A"), pin_role("-IN B"));
    assert_eq!(pin_role("V CC"), "VCC");
}

#[test]
fn transistor_schematic_letters_with_numbers_in_parentheses() {
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(100.0, &[(200.0, "Co"), (212.0, "(3)")]),
                row(128.0, &[(170.0, "(2)")]),
                row(138.0, &[(165.0, "B")]),
                row(170.0, &[(200.0, "E"), (212.0, "(1)")]),
            ],
        )],
    };
    let f = crate::drawing::schematic(&doc, 3).expect("a schematic");
    let got: Vec<(u32, &str)> = f.pins.iter().map(|(n, s)| (*n, s.as_str())).collect();
    assert_eq!(got, [(1, "E"), (2, "B"), (3, "C")]);
}

#[test]
fn box_strokes_go_and_glyph_stems_stay() {
    // A 40 px box with a thin 2 px frame around a thick 8 px stem of 20 px.
    let (w, h) = (60usize, 60usize);
    let mut px = vec![255u8; w * h];
    for i in 10..50 {
        for t in 0..2 {
            px[(10 + t) * w + i] = 0;
            px[(48 + t) * w + i] = 0;
            px[i * w + 10 + t] = 0;
            px[i * w + 48 + t] = 0;
        }
    }
    for y in 20..40 {
        for x in 26..34 {
            px[y * w + x] = 0;
        }
    }
    crate::ocr::remove_strokes(&mut px, w, h, 25, 3);
    assert_eq!(px[10 * w + 30], 255, "frame top removed");
    assert_eq!(px[30 * w + 10], 255, "frame side removed");
    assert_eq!(px[30 * w + 30], 0, "stem kept");
}

#[test]
fn dual_row_drawing_fills_unread_numbers_and_signs_group_labels() {
    // SOIC-8 at a 20 pt pitch: numbers 5 and 6 unread, `Inputs A` between 2 and 3 with `+` on 3.
    let doc = PageText {
        ocr: Vec::new(),
        pages: vec![page(
            1,
            vec![
                row(
                    100.0,
                    &[(150.0, "Output A"), (200.0, "1"), (260.0, "8"), (280.0, "VCC")],
                ),
                row(120.0, &[(200.0, "2"), (260.0, "7"), (280.0, "Output B")]),
                row(130.0, &[(150.0, "Inputs A")]),
                row(140.0, &[(200.0, "3+")]),
                row(150.0, &[(280.0, "Inputs B")]),
                row(160.0, &[(150.0, "VEE"), (200.0, "4")]),
            ],
        )],
    };
    let key = zs_identity::PackageName::parse("SOIC-8");
    let f = crate::drawing::dual_row(&doc, 8, key.as_ref()).expect("a dual-row drawing");
    let got: Vec<(u32, &str)> = f.pins.iter().map(|(n, s)| (*n, s.as_str())).collect();
    assert_eq!(
        got,
        [
            (1, "Output A"),
            (2, "Inputs A"),
            (3, "Inputs A +"),
            (4, "VEE"),
            (5, "Inputs B"),
            (6, "Inputs B"),
            (7, "Output B"),
            (8, "VCC")
        ]
    );
    assert_eq!(f.inferred, [5, 6]);
    assert_eq!(pin_role("Inputs A +"), pin_role("Non-Inverting Input A"));
}
