use super::*;
use crate::altium::ole::tests::compound;

/// The ASCII form of a sheet of these records.
pub(crate) fn sheet(records: &str) -> Vec<u8> {
    let lines = records.lines().map(str::trim).filter(|l| !l.is_empty());
    let lines = lines.map(|l| format!("|RECORD={l}"));
    let head = "|HEADER=Protel for Windows - Schematic Capture Ascii File Version 5.0".to_owned();
    std::iter::once(head)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\r\n")
        .into_bytes()
}

fn at(x: i64, y: i64) -> At {
    At {
        x: x * GRID,
        y: y * GRID,
    }
}

#[test]
fn a_part_with_its_pins_and_parameters() {
    let s = Sheet::parse(&sheet(
        "31|SheetStyle=1
        1|LibReference=RES|CurrentPartId=1|Location.X=100|Location.Y=200|Orientation=1
        2|OwnerIndex=1|OwnerPartId=1|Name=A|Designator=1|Location.X=100|Location.Y=210|PinLength=20|PinConglomerate=33|Electrical=4
        2|OwnerIndex=1|OwnerPartId=2|Name=B|Designator=2|Location.X=100|Location.Y=190|PinLength=20|PinConglomerate=39
        34|OwnerIndex=1|Text=R1
        41|OwnerIndex=1|Name=Comment|Text==Value
        44|OwnerIndex=1
        45|OwnerIndex=6|ModelName=0402|ModelType=PCBLIB|IsCurrent=T
        41|Name=SheetNumber|Text=3",
    ))
    .unwrap();
    let c = &s.components[0];
    assert_eq!(
        (c.designator.as_str(), c.library.as_str(), c.footprint.as_str()),
        ("R1", "RES", "0402")
    );
    assert_eq!(c.parameter("comment"), Some("=Value"));
    let drawn: Vec<_> = c.drawn().map(|p| (p.number.as_str(), p.tip)).collect();
    assert_eq!(drawn, [("1", at(100, 230))]);
    assert_eq!((c.pins[1].tip, c.pins[1].hidden), (at(100, 170), true));
    assert_eq!(s.parameters, [("SheetNumber".to_owned(), "3".to_owned())]);
}

#[test]
fn entries_are_on_the_edges() {
    let s = Sheet::parse(&sheet(
        "31
        15|Location.X=100|Location.Y=300|XSize=80|YSize=60
        16|OwnerIndex=1|Name=A|DistanceFromTop=2
        16|OwnerIndex=1|Name=B|Side=1|DistanceFromTop=1|DistanceFromTop_Frac1=500000
        16|OwnerIndex=1|Name=C|Side=3|DistanceFromTop=4
        32|OwnerIndex=1|Text=Cell
        33|OwnerIndex=1|Text=sub\\Cell.SchDoc
        215|Location.X=500|Location.Y=300|XSize=60|YSize=40|PrimaryConnectionPosition=20|HarnessConnectorSide=1
        216|Name=MOSI|DistanceFromTop=1
        217|Text=SPI
        218|LocationCount=2|X1=560|Y1=280|X2=600|Y2=280",
    ))
    .unwrap();
    let entries: Vec<_> = s.symbols[0].entries.iter().map(|e| e.at).collect();
    assert_eq!(entries, [at(100, 280), at(180, 285), at(140, 240)]);
    assert_eq!(s.symbols[0].file, "sub/Cell.SchDoc");
    let harness = &s.connectors[0];
    assert_eq!(
        (harness.primary, harness.entries[0].at, harness.kind.as_str()),
        (at(560, 280), at(500, 290), "SPI")
    );
    assert_eq!(s.harnesses, [vec![at(560, 280), at(600, 280)]]);
}

#[test]
fn the_binary_form_has_the_same_records() {
    let block = |text: &str| {
        let mut out = (text.len() as u32 + 1).to_le_bytes().to_vec();
        out.extend(text.bytes());
        out.push(0);
        out
    };
    let main = [
        block("|HEADER=Protel"),
        block("|RECORD=25|Text=NET|Location.X=10|Location.X_Frac=50000"),
    ]
    .concat();
    let more = [block("|HEADER=Protel"), block("|RECORD=218|LocationCount=1|Y1=5")].concat();
    let s = Sheet::parse(&compound(&[("FileHeader", &main), ("Additional", &more)])).unwrap();
    assert_eq!(s.labels[0].at, At { x: 1_050_000, y: 0 });
    assert_eq!(s.harnesses, [vec![at(0, 5)]]);
    assert!(Sheet::parse(&compound(&[("Nets6/Data", b"")])).is_err());
    assert!(Sheet::parse(b"PK").is_err());
}
