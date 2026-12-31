use std::collections::BTreeMap;

use crate::gerber::tests::{board, design, footprints};
use crate::gerber::{Assembler, FabInput, Options, export};

#[test]
fn the_files_have_the_columns_of_pcbway_and_the_place_of_the_first_pad() {
    let (d, b, f) = (design(), board(), footprints());
    let designators = zap_model::refdes::assign(&d, &BTreeMap::new());
    let input = FabInput {
        designators: Some(&designators),
        ..FabInput::new("demo", &d, &b, &f)
    };
    let options = Options {
        assembler: Some(Assembler::Pcbway),
        ..Options::default()
    };
    let fab = export(&input, &options);
    let text = |name: &str| {
        let file = fab.files.iter().find(|f| f.name == name).unwrap();
        String::from_utf8(file.bytes.clone()).unwrap()
    };
    let cpl = text("demo-pcbway-cpl.csv");
    let rows: Vec<&str> = cpl.lines().collect();
    assert_eq!(rows[0], super::CPL_HEADER);
    let r1 = rows.iter().find(|r| r.starts_with("\"R1\"")).unwrap();
    let cells: Vec<&str> = r1.split(',').collect();
    assert_eq!(
        (&cells[2..6], cells[8], cells[9]),
        (&["10mm", "10mm", "10mm", "10mm"][..], "T", "0")
    );
    assert_ne!(cells[6], "10mm", "the first pad is beside the middle: {cpl}");
    // Turned by 45 degrees on the bottom, from the zero of IPC-7351 there.
    assert!(
        rows.iter()
            .any(|r| r.starts_with("\"R2\"") && r.contains(",B,225,")),
        "{cpl}"
    );
    let bom = text("demo-pcbway-bom.csv");
    let rows: Vec<&str> = bom.lines().collect();
    assert_eq!(rows[0].split(',').count(), 11);
    assert!(
        rows.iter()
            .any(|r| r.contains("\"J1\"") && r.contains("\"Thru-hole\"")),
        "{bom}"
    );
}
