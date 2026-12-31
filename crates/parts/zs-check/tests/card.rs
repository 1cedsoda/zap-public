//! The quality card on real library footprints, and on the mistakes it exists to name.

use zs_check::card::*;
use zs_ir::*;

fn kicad(name: &str) -> Footprint {
    let path = format!(
        "{}/tests/fixtures/kicad/{name}.kicad_mod",
        env!("CARGO_MANIFEST_DIR")
    );
    zs_target::kicad::read_footprint(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn librepcb(name: &str) -> Footprint {
    let path = format!("{}/tests/fixtures/librepcb/{name}.lp", env!("CARGO_MANIFEST_DIR"));
    zs_target::librepcb::read_package(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn pin(number: &str, name: &str, pin_type: PinType) -> Pin {
    Pin {
        number: number.into(),
        name: name.into(),
        pin_type,
        at: Pt::new(0.0, 0.0),
        direction: Direction::Right,
        length: 2.0,
        hidden: false,
        alternates: vec![],
    }
}

fn symbol(pins: Vec<Pin>) -> Symbol {
    Symbol {
        ir: IR_VERSION,
        name: "S".into(),
        reference: "U".into(),
        value: String::new(),
        description: String::new(),
        units: vec![SymbolUnit {
            name: "A".into(),
            body: vec![],
            pins,
            alternate_body: None,
        }],
    }
}

fn ldo() -> Symbol {
    symbol(vec![
        pin("1", "VIN", PinType::PowerIn),
        pin("2", "GND", PinType::PowerIn),
        pin("3", "~{EN}", PinType::Input),
        pin("4", "NC", PinType::NoConnect),
        pin("5", "VOUT", PinType::PowerOut),
    ])
}

fn row(number: &str, name: &str, t: PinType) -> TablePin {
    TablePin {
        number: number.into(),
        name: name.into(),
        pin_type: Some(t),
    }
}

fn ldo_table() -> PinTable {
    PinTable {
        source: "datasheet p. 2".into(),
        assumed: None,
        pins: vec![
            row("1", "VIN", PinType::PowerIn),
            row("2", "GND", PinType::PowerIn),
            row("3", "EN", PinType::Input),
            row("4", "NC", PinType::Free),
            row("5", "VOUT", PinType::Output),
        ],
    }
}

fn sot23_5() -> Dimensions {
    Dimensions {
        source: "MO-178 AA".into(),
        assumed: None,
        terminals: Some(5),
        pitch: Some(0.95),
        lead_span: Some(2.8),
        body: Some(Pt::new(1.6, 2.9)),
        exposed_pad: None,
        order: Some(PadOrder::CounterClockwise),
    }
}

fn body(w: f64, h: f64) -> BodyExtent {
    BodyExtent {
        lo: Pt::new(-w / 2.0, -h / 2.0),
        hi: Pt::new(w / 2.0, h / 2.0),
        pin1: Some(Pt::new(-w / 2.0, h / 2.0)),
    }
}

fn status(card: &QualityCard, id: &str) -> CardStatus {
    card.item(id).unwrap_or_else(|| panic!("no item {id}")).status
}

#[test]
fn a_good_part_passes_everything() {
    let fp = kicad("SOT-23-5");
    let libraries = [("KiCad".to_owned(), kicad("SOT-23-5"))];
    let (s, d, t) = (ldo(), sot23_5(), ldo_table());
    let inputs = [InputFact {
        property: "pitch".into(),
        value: "0.95 mm".into(),
        sources: vec!["datasheet".into(), "KiCad".into()],
        assumed: None,
    }];
    let card = quality_card(&CardInput {
        footprint: Some(&fp),
        symbol: Some(&s),
        pin_map: None,
        body: Some(body(2.8, 2.9)),
        dimensions: Some(&d),
        pin_table: Some(&t),
        libraries: &libraries,
        inputs: &inputs,
    });
    for i in &card.items {
        assert_eq!(i.status, CardStatus::Passed, "{i:#?}");
    }
    assert_eq!(card.failures().count(), 0);
    let pitch = &card.item("pads.package").unwrap().numbers[1];
    assert_eq!((pitch.name.as_str(), pitch.value), ("pitch", 0.95));
}

#[test]
fn libraries_that_place_the_rows_differently_are_told_apart() {
    let fp = kicad("SOT-23-5");
    let libraries = [("LibrePCB".to_owned(), librepcb("SOT23-5"))];
    let card = quality_card(&CardInput {
        footprint: Some(&fp),
        libraries: &libraries,
        ..Default::default()
    });
    let i = card.item("pads.library:LibrePCB").unwrap();
    assert_eq!(i.status, CardStatus::Failed);
    assert_eq!(i.detail, "pads are up to 0.262 mm apart");
}

#[test]
fn nothing_known_is_not_checked_and_never_passed() {
    let card = quality_card(&CardInput::default());
    assert!(!card.items.is_empty());
    for i in &card.items {
        assert_eq!(i.status, CardStatus::NotChecked, "{i:#?}");
        assert!(!i.detail.is_empty());
    }
}

#[test]
fn an_assumed_outline_shows_on_what_it_was_compared_with() {
    let fp = kicad("SOT-23-5");
    let mut d = sot23_5();
    d.assumed = Some("the name SOT-23-5 has two outlines".into());
    let mut input = CardInput {
        footprint: Some(&fp),
        dimensions: Some(&d),
        ..Default::default()
    };
    assert_eq!(status(&quality_card(&input), "pads.package"), CardStatus::Assumed);
    // An assumption does not soften a failure.
    let wrong = Dimensions {
        pitch: Some(0.65),
        ..d.clone()
    };
    input.dimensions = Some(&wrong);
    let card = quality_card(&input);
    let item = card.item("pads.package").unwrap();
    assert_eq!(item.status, CardStatus::Failed);
    assert!(item.detail.contains("assumed"), "{}", item.detail);
}

#[test]
fn exposed_pads_are_measured_and_missed() {
    let with = kicad("SOIC-8-1EP_3.9x4.9mm_P1.27mm_EP2.29x3mm");
    let without = kicad("SOIC-8_3.9x4.9mm_P1.27mm");
    let d = Dimensions {
        source: "drawing".into(),
        terminals: Some(8),
        pitch: Some(1.27),
        lead_span: Some(6.0),
        exposed_pad: Some(Pt::new(2.29, 3.0)),
        order: Some(PadOrder::CounterClockwise),
        ..Default::default()
    };
    let card = |fp: &Footprint, libraries: &[(String, Footprint)]| {
        quality_card(&CardInput {
            footprint: Some(fp),
            dimensions: Some(&d),
            libraries,
            ..Default::default()
        })
    };
    let good = card(&with, &[]);
    assert_eq!(status(&good, "pads.package"), CardStatus::Passed);
    assert_eq!(status(&good, "pads.numbering"), CardStatus::Passed);
    let bad = card(&without, &[("KiCad".to_owned(), with)]);
    assert_eq!(status(&bad, "pads.package"), CardStatus::Failed);
    let library = bad.item("pads.library:KiCad").unwrap();
    assert_eq!(library.status, CardStatus::Failed);
    assert_eq!(library.elements, ["9"]);
}

#[test]
fn swapped_pads_are_named() {
    let mut fp = kicad("SOIC-8_3.9x4.9mm_P1.27mm");
    for p in &mut fp.pads {
        p.number = match p.number.as_str() {
            "3" => "4".into(),
            "4" => "3".into(),
            n => n.into(),
        };
    }
    let d = Dimensions {
        source: "MS-012".into(),
        order: Some(PadOrder::CounterClockwise),
        ..Default::default()
    };
    let libraries = [("KiCad".to_owned(), kicad("SOIC-8_3.9x4.9mm_P1.27mm"))];
    let card = quality_card(&CardInput {
        footprint: Some(&fp),
        dimensions: Some(&d),
        libraries: &libraries,
        ..Default::default()
    });
    assert_eq!(status(&card, "pads.numbering"), CardStatus::Failed);
    let library = card.item("pads.library:KiCad").unwrap();
    assert_eq!(library.elements, ["3", "4"]);
}

#[test]
fn symbol_mistakes_are_told_apart() {
    let mut s = ldo();
    let pins = &mut s.units[0].pins;
    pins[0].name = "VOUT".into();
    pins[2].pin_type = PinType::Output;
    pins.remove(3);
    pins.push(pin("6", "X", PinType::Passive));
    let t = ldo_table();
    let fp = kicad("SOT-23-5");
    let card = quality_card(&CardInput {
        symbol: Some(&s),
        pin_table: Some(&t),
        footprint: Some(&fp),
        ..Default::default()
    });
    let elements = |id: &str| card.item(id).unwrap().elements.clone();
    assert_eq!(elements("symbol.pins"), ["4", "6"]);
    assert_eq!(elements("symbol.names"), ["1"]);
    assert_eq!(elements("symbol.types"), ["3"]);
    assert_eq!(elements("symbol.footprint"), ["6", "4"]);
}

#[test]
fn a_reversed_diode_fails() {
    let fp = kicad("D_SMA");
    let d = Dimensions {
        source: "DO-214AC".into(),
        order: Some(PadOrder::Polarized { marked: "1".into() }),
        ..Default::default()
    };
    let check = |k: &str, a: &str| {
        let s = symbol(vec![pin(k, "K", PinType::Passive), pin(a, "A", PinType::Passive)]);
        let card = quality_card(&CardInput {
            footprint: Some(&fp),
            symbol: Some(&s),
            dimensions: Some(&d),
            ..Default::default()
        });
        assert_eq!(status(&card, "pads.pin_1"), CardStatus::Passed);
        status(&card, "pads.numbering")
    };
    assert_eq!(check("1", "2"), CardStatus::Passed);
    assert_eq!(check("2", "1"), CardStatus::Failed);
}

#[test]
fn a_body_that_is_off_or_turned_fails() {
    let fp = kicad("SOT-23-5");
    let check = |b: BodyExtent| {
        let card = quality_card(&CardInput {
            footprint: Some(&fp),
            body: Some(b),
            ..Default::default()
        });
        (
            status(&card, "body.footprint"),
            status(&card, "body.pin_1"),
            status(&card, "footprint.courtyard"),
        )
    };
    use CardStatus::{Failed, Passed};
    let good = body(2.8, 2.9);
    assert_eq!(check(good), (Passed, Passed, Passed));
    let turned = BodyExtent {
        pin1: Some(Pt::new(1.4, -1.45)),
        ..good
    };
    assert_eq!(check(turned), (Passed, Failed, Passed));
    let off = BodyExtent {
        lo: Pt::new(0.6, -1.45),
        hi: Pt::new(3.4, 1.45),
        pin1: None,
    };
    assert_eq!(check(off), (Failed, CardStatus::NotChecked, Failed));
}

#[test]
fn ink_on_a_pad_and_a_missing_courtyard_fail() {
    let mut fp = kicad("R_0603_1608Metric");
    fp.graphics.retain(|d| d.layer.role != Role::Courtyard);
    let at = fp.pads[0].at;
    fp.graphics.push(Drawn {
        layer: Layer::top(Role::Silkscreen),
        graphic: Graphic::Line {
            a: Pt::new(at.x, -2.0),
            b: Pt::new(at.x, 2.0),
            width: 0.12,
        },
    });
    let card = quality_card(&CardInput {
        footprint: Some(&fp),
        ..Default::default()
    });
    let silk = card.item("footprint.silkscreen").unwrap();
    assert_eq!(silk.status, CardStatus::Failed);
    assert_eq!(silk.elements, [fp.pads[0].number.clone()]);
    assert_eq!(silk.numbers[0].value, 0.0);
    assert_eq!(status(&card, "footprint.courtyard"), CardStatus::Failed);
}

#[test]
fn inputs_say_what_they_rest_on() {
    let fact = |p: &str, sources: &[&str], assumed: Option<&str>| InputFact {
        property: p.into(),
        value: "1".into(),
        sources: sources.iter().map(|s| (*s).into()).collect(),
        assumed: assumed.map(str::to_owned),
    };
    let inputs = [
        fact("pitch", &["datasheet", "KiCad"], None),
        fact("height", &["datasheet"], None),
        fact("outline", &["KiCad", "LibrePCB"], Some("default of two")),
    ];
    let card = quality_card(&CardInput {
        inputs: &inputs,
        ..Default::default()
    });
    assert_eq!(status(&card, "inputs.confirmed"), CardStatus::Passed);
    assert_eq!(status(&card, "inputs.single_source"), CardStatus::NotChecked);
    assert_eq!(status(&card, "inputs.assumed"), CardStatus::Assumed);
    let json = serde_json::to_string(&card).unwrap();
    assert_eq!(serde_json::from_str::<QualityCard>(&json).unwrap(), card);
}

/// Library footprints are the calibration of the limits: what KiCad ships should not look broken.
/// The one exception is real: that crystal has its ink edge at 0.735 mm and its pads at 0.75 mm.
#[test]
fn library_footprints_keep_courtyard_and_silkscreen_clear() {
    let dir = format!("{}/tests/fixtures/kicad", env!("CARGO_MANIFEST_DIR"));
    let mut failed = Vec::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let name = e.unwrap().file_name().into_string().unwrap();
        let fp = kicad(name.trim_end_matches(".kicad_mod"));
        let card = quality_card(&CardInput {
            footprint: Some(&fp),
            ..Default::default()
        });
        for id in ["footprint.courtyard", "footprint.silkscreen"] {
            let i = card.item(id).unwrap();
            if i.status == CardStatus::Failed {
                failed.push(format!("{name} {id}: {}", i.detail));
            }
        }
    }
    assert_eq!(
        failed,
        ["Crystal_SMD_3215-2Pin_3.2x1.5mm.kicad_mod footprint.silkscreen: \
          ink 0.015 mm from the openings of pads 1, 2"]
    );
}

#[test]
fn three_leads_have_the_pitch_of_the_step_along_the_row() {
    let fp = kicad("SOT-23-5");
    let mut three = fp.clone();
    // Leads 1 and 3 stay, 5 and 4 make room for one in the middle of the other side.
    three
        .pads
        .retain(|p| ["1", "3", "5"].contains(&p.number.as_str()));
    for p in &mut three.pads {
        if p.number == "5" {
            p.at.y = 0.0;
        }
    }
    let d = Dimensions {
        terminals: Some(3),
        ..sot23_5()
    };
    let card = |pitch| {
        quality_card(&CardInput {
            footprint: Some(&three),
            dimensions: Some(&Dimensions {
                pitch: Some(pitch),
                ..d.clone()
            }),
            ..Default::default()
        })
    };
    assert_eq!(status(&card(0.95), "pads.package"), CardStatus::Passed);
    assert_eq!(status(&card(1.9), "pads.package"), CardStatus::Failed);
}

#[test]
fn a_footprint_with_its_origin_on_pin_1_passes() {
    let mut fp = kicad("SOT-23-5");
    let first = fp.pads.iter().find(|p| p.number == "1").unwrap().at;
    for p in &mut fp.pads {
        p.at = Pt::new(p.at.x - first.x, p.at.y - first.y);
    }
    fp.pin1 = None;
    let card = quality_card(&CardInput {
        footprint: Some(&fp),
        ..Default::default()
    });
    assert_eq!(status(&card, "pads.pin_1"), CardStatus::Passed);
}

#[test]
fn a_name_written_out_is_the_same_name() {
    let transistor = |names: [&str; 3]| {
        symbol(
            names
                .iter()
                .zip(["1", "2", "3"])
                .map(|(name, number)| pin(number, name, PinType::Passive))
                .collect(),
        )
    };
    let table = PinTable {
        source: "datasheet".into(),
        assumed: None,
        pins: ["GATE", "SOURCE", "DRAIN"]
            .iter()
            .zip(["1", "2", "3"])
            .map(|(name, number)| row(number, name, PinType::Passive))
            .collect(),
    };
    let names = |s: &Symbol| {
        let card = quality_card(&CardInput {
            symbol: Some(s),
            pin_table: Some(&table),
            ..Default::default()
        });
        status(&card, "symbol.names")
    };
    assert_eq!(names(&transistor(["G", "S", "D"])), CardStatus::Passed);
    assert_eq!(names(&transistor(["S", "G", "D"])), CardStatus::Failed);
}
