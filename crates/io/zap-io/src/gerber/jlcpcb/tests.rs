use std::collections::BTreeMap;

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::layers::Side;

use super::{Unmatched, assembly, is_offset_known, rotation, rotation_offset};
use crate::gerber::bom::{BomLine, BomSupplier, BomSupply, BomValue, Chosen, PartName};
use crate::gerber::model::PlacedPart;
use crate::gerber::tests::{board, design, footprints};
use crate::gerber::{Assembler, FabInput, Options, StageParts, codes, export, without_number};

fn supply(sku: &str, distributor: &str) -> BomSupply {
    BomSupply {
        manufacturer: "Yageo".to_owned(),
        mpn: "RC0402FR-0710KL".to_owned(),
        distributor: distributor.to_owned(),
        sku: sku.to_owned(),
        ordered: 10,
        currency: "USD".to_owned(),
        unit_price: None,
        extended_price: None,
        alternates: Vec::new(),
    }
}

fn line(references: &[&str], value: Option<&str>, footprint: &str, supply: Option<BomSupply>) -> BomLine {
    BomLine {
        part: "Resistor".to_owned(),
        manufacturer: None,
        mpn: None,
        value: value.map(|v| BomValue {
            text: v.to_owned(),
            min: None,
            max: None,
            nominal: None,
        }),
        package: String::new(),
        footprint: footprint.to_owned(),
        params: BTreeMap::new(),
        references: references.iter().map(|r| (*r).to_owned()).collect(),
        supply,
        market: None,
    }
}

fn part(reference: &str, footprint: &str, x_um: i64, degrees: i64, side: Side) -> PlacedPart {
    PlacedPart {
        cpl_rotation: None,
        reference: reference.to_owned(),
        path: reference.to_lowercase(),
        part: String::new(),
        value: String::new(),
        package: String::new(),
        footprint: footprint.to_owned(),
        position: Point2::new(Nm(x_um * 1000), Nm(2_500_000)),
        rotation: Angle(degrees * 1_000_000),
        side,
        smd: true,
        tht: false,
        pins: Vec::new(),
        courtyard: Vec::new(),
        outline: Vec::new(),
        height: Nm::ZERO,
    }
}

#[test]
fn offsets_take_the_longest_prefix() {
    assert_eq!(rotation_offset("SOT-23-3_N"), 180);
    assert_eq!(rotation_offset("SOT-23-5_Z3.2-G1.6-X0.55"), 180);
    assert_eq!(rotation_offset("TSOT-23-5"), 180);
    assert_eq!(rotation_offset("SOIC-8_3.9x4.91mm_P1.27mm_N"), 270);
    assert_eq!(rotation_offset("QFN-56-1EP_7x7mm_P0.4mm_EP3.2x3.2mm"), 270);
    assert_eq!(rotation_offset("R_0402_1005Metric_N"), 0);
    assert_eq!(rotation_offset("USB_C_Receptacle_16P_N"), 0);
    let known = ["R_0402_1005Metric_N", "LED_0603_1608Metric_N", "SOT-23-3_N"];
    assert!(known.iter().all(|f| is_offset_known(f)));
    let guessed = [
        "USB_C_Receptacle_16P_N",
        "CP_Elec_6.3x7.7",
        "D_SMA",
        "JST_PH_S2B-PH-SM4-TB",
    ];
    assert!(!guessed.iter().any(|f| is_offset_known(f)));
}

#[test]
fn rotations_wrap_and_mirror_on_the_bottom() {
    let top = part("U1", "SOIC-8", 0, 180, Side::Top);
    assert_eq!(rotation(&top), Angle(90_000_000));
    // On the bottom ours is counted after turning the part over about its y axis, IPC-7351 about x: half a turn less.
    let bottom = |footprint: &str| rotation(&part("D1", footprint, 0, 90, Side::Bottom));
    assert_eq!(bottom("LED_0603_1608Metric_N"), Angle(270_000_000));
    assert_eq!(bottom("SOT-23-3_N"), Angle(90_000_000));
    assert_eq!(bottom("SOIC-8"), Angle(180_000_000));
}

#[test]
fn a_part_offset_replaces_the_family_offset() {
    let mut qfn = part("U4", "QFN-56-1EP_7x7mm_P0.4mm_EP3.2x3.2mm", 0, 90, Side::Top);
    assert_eq!(rotation(&qfn), Angle(0));
    qfn.cpl_rotation = Some(0);
    assert_eq!(rotation(&qfn), Angle(90_000_000));
    let mut sot = part("U1", "SOT-23-6_Z3.5-G1.1-X0.6", 0, 90, Side::Top);
    sot.cpl_rotation = Some(270);
    assert_eq!(rotation(&sot), Angle(0));
}

#[test]
fn bom_and_cpl_golden() {
    let lines = [
        line(
            &["R1", "R2"],
            Some("10kOhm"),
            "R_0402_1005Metric_N",
            Some(supply("C25744", "LCSC")),
        ),
        line(&["Q1"], None, "SOT-23-3_N", Some(supply("C20917", "JLCPCB"))),
        line(&["J1"], None, "PinHeader_1x04", None),
        line(
            &["R3"],
            Some("1kOhm"),
            "R_0402_1005Metric_N",
            Some(supply("12345", "Mouser")),
        ),
    ];
    let parts = [
        part("R2", "R_0402_1005Metric_N", 2000, 90, Side::Top),
        part("R1", "R_0402_1005Metric_N", 1250, 0, Side::Top),
        part("Q1", "SOT-23-3_N", 30_125, 270, Side::Top),
        part("J1", "PinHeader_1x04", 4000, 0, Side::Top),
        part("R3", "R_0402_1005Metric_N", 5000, 0, Side::Top),
    ];
    let a = assembly(&lines, &parts, Unmatched::LeaveOut);
    assert_eq!(
        a.bom,
        "Comment,Designator,Footprint,LCSC Part #\n\
         \"10kOhm\",\"R1,R2\",\"R_0402_1005Metric_N\",\"C25744\"\n\
         \"Resistor\",\"Q1\",\"SOT-23-3_N\",\"C20917\"\n"
    );
    assert_eq!(
        a.cpl,
        "Designator,Mid X,Mid Y,Layer,Rotation\n\
         \"Q1\",30.125mm,2.5mm,Top,90\n\
         \"R1\",1.25mm,2.5mm,Top,0\n\
         \"R2\",2mm,2.5mm,Top,90\n"
    );
    assert_eq!(a.skipped, ["J1", "R3"]);
}

#[derive(Debug)]
struct Lcsc;

impl BomSupplier for Lcsc {
    fn supply(&self, references: &[String]) -> Option<BomSupply> {
        references
            .iter()
            .any(|r| r.starts_with('r'))
            .then(|| supply("C25744", "LCSC"))
    }

    fn chosen(&self, reference: &str) -> Option<Chosen> {
        let part = PartName {
            manufacturer: "Yageo".to_owned(),
            mpn: "RC0402FR-0710KL".to_owned(),
        };
        let source = String::new();
        reference.starts_with('r').then_some(Chosen {
            part,
            named: None,
            source,
        })
    }
}

#[test]
fn export_writes_jlcpcb_files_with_designators_deterministically() {
    let (d, b, f) = (design(), board(), footprints());
    let designators = zap_model::refdes::assign(&d, &BTreeMap::new());
    let input = FabInput {
        supply: Some(&Lcsc),
        designators: Some(&designators),
        ..FabInput::new("demo", &d, &b, &f)
    };
    let options = Options {
        assembler: Some(Assembler::Jlcpcb),
        ..Options::default()
    };
    let fab = export(&input, &options);
    assert_eq!(fab, export(&input, &options));
    let text = |name: &str| {
        let file = fab.files.iter().find(|x| x.name == name).expect(name);
        String::from_utf8(file.bytes.clone()).expect("utf-8")
    };
    let cpl = text("demo-jlcpcb-cpl.csv");
    assert!(
        cpl.starts_with("Designator,Mid X,Mid Y,Layer,Rotation\n\"R1\",10mm,10mm,Top,0\n"),
        "{cpl}"
    );
    assert!(cpl.contains("\"R2\",15mm,10mm,Bottom,"), "{cpl}");
    assert!(!cpl.contains("J1"), "{cpl}");
    assert!(text("demo-bom.csv").contains("\"R1 R2 R3\""));
    assert!(text("demo-pos.csv").contains("\"R1\""));
}

#[test]
fn a_part_that_is_ordered_needs_a_number_of_its_assembler() {
    let d = design();
    let designators = zap_model::refdes::assign(&d, &BTreeMap::new());
    let lines = [
        line(&["r1"], None, "", Some(supply("C25744", "LCSC"))),
        line(&["j1"], None, "", Some(supply("S1", "DigiKey"))),
        line(&["r2"], None, "", None),
    ];
    let missing = |jlcpcb: bool, by_hand: bool| -> Vec<String> {
        let parts = ["r1", "r2", "j1"]
            .iter()
            .filter_map(|p| zap_model::Path::parse(p));
        let stage = StageParts {
            by: if jlcpcb {
                Assembler::Jlcpcb
            } else {
                Assembler::Generic
            },
            by_hand,
            parts: parts.collect(),
        };
        let found = without_number(&d, &lines, &[stage], &designators);
        assert!(
            found
                .iter()
                .all(|f| f.code == codes::NOT_ASSEMBLED && f.is_error()),
            "{found:?}"
        );
        found.into_iter().filter_map(|f| f.path).collect()
    };
    assert_eq!(
        missing(true, false),
        ["j1", "r2"],
        "JLCPCB orders by its own numbers"
    );
    assert_eq!(missing(false, false), ["r2"]);
    assert!(missing(true, true).is_empty() && missing(false, true).is_empty());
}

#[test]
fn the_board_zip_holds_gerbers_and_drills_only() {
    assert!(crate::gerber::is_board_file("demo-F_Cu.gbr"));
    assert!(crate::gerber::is_board_file("demo-PTH.drl"));
    assert!(!crate::gerber::is_board_file("demo-pos.csv"));
    assert!(!crate::gerber::is_board_file("demo-job.gbrjob"));
}
