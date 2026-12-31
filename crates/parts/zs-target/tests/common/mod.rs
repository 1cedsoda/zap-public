//! The six reference parts, from KiCad library files.

use zs_ir::{Body, BodyShape, IR_VERSION, PartRecord, PinMap, PinMapEntry};
use zs_target::PartBundle;
use zs_target::library::{LibraryItem, Notice};

pub fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

const PARTS: [(&str, &str, &str, &str, &str); 6] = [
    (
        "AP2112K-3.3TRG1",
        "Diodes Incorporated",
        "AP2112K-3.3",
        "SOT-23-5",
        "C51118",
    ),
    (
        "NE555DR",
        "Texas Instruments",
        "NE555D",
        "SOIC-8_3.9x4.9mm_P1.27mm",
        "C7593",
    ),
    (
        "STSPIN220",
        "STMicroelectronics",
        "STSPIN220",
        "VQFN-16-1EP_3x3mm_P0.5mm_EP1.8x1.8mm",
        "",
    ),
    ("RC0402FR-0710KL", "Yageo", "R", "R_0402_1005Metric", "C60490"),
    ("SS14", "onsemi", "D_Schottky", "D_SMA", "C2480"),
    (
        "TYPE-C-31-M-12",
        "Korean Hroparts Elec",
        "USB_C_Receptacle_USB2.0_16P",
        "USB_C_Receptacle_HRO_TYPE-C-31-M-12",
        "C165948",
    ),
];

pub fn part(mpn: &str) -> PartBundle {
    let (mpn, manufacturer, symbol, footprint, lcsc) =
        *PARTS.iter().find(|p| p.0 == mpn).expect("reference part");
    let symbol = zs_target::kicad::read_symbol(&fixture(&format!("{symbol}.kicad_sym")), None);
    let symbol = symbol.unwrap();
    let footprint = fixture(&format!("{footprint}.kicad_mod"));
    PartBundle {
        record: PartRecord {
            mpn: mpn.into(),
            manufacturer: manufacturer.into(),
            description: symbol.description.clone(),
            datasheet: Some(format!("https://example.com/{mpn}.pdf")),
            orderables: vec![("lcsc".into(), lcsc.into())],
            reference: symbol.reference.clone(),
            licence: "share-alike".into(),
            ..Default::default()
        },
        pin_map: Some(PinMap {
            ir: IR_VERSION,
            entries: symbol
                .pin_numbers()
                .into_iter()
                .map(|n| PinMapEntry {
                    pin: n.clone(),
                    pads: vec![n],
                })
                .collect(),
        }),
        symbol: Some(symbol),
        facts: Default::default(),
        footprint: Some(zs_target::kicad::read_footprint(&footprint).unwrap()),
        body: Some(Body {
            ir: IR_VERSION,
            shape: BodyShape::Box {
                length: 1.0,
                width: 1.0,
                height: 1.0,
                standoff: 0.0,
            },
            offset: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            degraded: true,
        }),
        model_files: vec![],
    }
}

pub fn parts() -> Vec<PartBundle> {
    PARTS.iter().map(|p| part(p.0)).collect()
}

pub fn items() -> Vec<LibraryItem> {
    parts()
        .into_iter()
        .map(|part| LibraryItem {
            part,
            notices: vec![Notice {
                source: "KiCad libraries".into(),
                licence: "CC-BY-SA 4.0 with the KiCad library exception".into(),
                attribution: "KiCad Libraries Team".into(),
                url: Some("https://gitlab.com/kicad/libraries".into()),
            }],
        })
        .collect()
}
