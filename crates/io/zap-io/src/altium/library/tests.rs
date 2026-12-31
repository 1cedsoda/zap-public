use std::io::Write as _;

use super::*;
use crate::altium::ole::tests::compound;
use crate::kicad::{read_footprint, sexpr};
use zap_geom::footprint::PadKind;

fn block(bytes: &[u8]) -> Vec<u8> {
    [&(bytes.len() as u32).to_le_bytes(), bytes].concat()
}

fn record(text: &str) -> Vec<u8> {
    block(&[text.as_bytes(), b"\0"].concat())
}

fn short(text: &str) -> Vec<u8> {
    [&[text.len() as u8], text.as_bytes()].concat()
}

fn packed(bytes: &[u8]) -> Vec<u8> {
    let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    out.write_all(bytes).unwrap();
    out.finish().unwrap()
}

/// A pin as a library has it: bytes, with a one among the flags of its block.
fn pin_bytes(name: &str, number: &str, (x, y): (i16, i16), look: u8, outer: u8, part: i16) -> Vec<u8> {
    let mut out = 2u32.to_le_bytes().to_vec();
    out.push(0);
    out.extend(part.to_le_bytes());
    out.extend([0, 0, outer, 0, 0]);
    out.extend(short("about it"));
    out.extend([1, 0, look]);
    for v in [20, x, y] {
        out.extend(v.to_le_bytes());
    }
    out.extend([0; 4]);
    out.extend(short(name));
    out.extend(short(number));
    let mut out = block(&out);
    out[3] = 1;
    out
}

fn text(of: &Converted) -> &str {
    std::str::from_utf8(&of.data).unwrap()
}

fn symbols() -> Vec<u8> {
    let data = [
        record("|RECORD=1|LIBREFERENCE=Gate/2|COMPONENTDESCRIPTION=two gates|CURRENTPARTID=1"),
        record("|RECORD=14|OWNERPARTID=1|LOCATION.X=0|LOCATION.Y=-20|CORNER.X=40|CORNER.Y=0|ISSOLID=T|AREACOLOR=7"),
        record("|RECORD=12|OWNERPARTID=2|LOCATION.X=10|LOCATION.Y=0|RADIUS=5|STARTANGLE=0|ENDANGLE=180"),
        record("|RECORD=30|OWNERPARTID=1"),
        pin_bytes("A", "1", (0, -10), 2, 0, 1),
        pin_bytes("O\\E\\", "2", (40, -10), 0, 1, 2),
        record("|RECORD=34|TEXT=U?"),
        record("|RECORD=41|NAME=Comment|TEXT==Manufacturer Part Number"),
        record("|RECORD=41|NAME=Manufacturer Part Number|TEXT=74X2"),
        record("|RECORD=44"),
        record("|RECORD=45|OWNERINDEX=9|MODELTYPE=PCBLIB|MODELNAME=SOT/5|ISCURRENT=T"),
    ]
    .concat();
    // The second pin is half a step to the right, and a tenth longer.
    let parts: Vec<u8> = [50_000i32, 0, 10_000]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    let parts = packed(&parts);
    let entry = [
        &[0xD0],
        &short("1")[..],
        &(parts.len() as u32).to_le_bytes(),
        &parts,
    ]
    .concat();
    compound(&[
        (
            "FileHeader",
            &record(
                "|HEADER=Protel for Windows - Schematic Library Editor Binary File Version 5.0|COMPCOUNT=1|LIBREF0=Gate/2",
            ),
        ),
        (
            "SectionKeys",
            &record("|KEYCOUNT=1|LIBREF0=Gate/2|SECTIONKEY0=Gate2"),
        ),
        ("Gate2/Data", &data),
        (
            "Gate2/PinFrac",
            &[record("|HEADER=PinFrac"), block(&entry)].concat(),
        ),
    ])
}

/// The files that the tests of other crates read are made here; `ZAP_BLESS=1` writes them.
#[test]
fn the_fixtures_are_these_libraries() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/altium");
    for (name, made) in [("part.SchLib", symbols()), ("part.PcbLib", library())] {
        let path = format!("{folder}/{name}");
        if std::env::var_os("ZAP_BLESS").is_some() {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(&path, &made).unwrap();
        }
        let there = std::fs::read(&path).unwrap();
        assert_eq!(read(&there, "x").unwrap(), read(&made, "x").unwrap(), "{path}");
    }
}

#[test]
fn a_symbol_with_its_pins_drawing_and_parameters() {
    let found = read(&symbols(), "x.3dshapes").unwrap();
    let [gate] = &found[..] else { panic!("{found:?}") };
    assert_eq!((gate.kind, gate.name.as_str()), (Kind::Symbol, "Gate_2"));
    assert_eq!(gate.left_out.len(), 1, "the picture: {:?}", gate.left_out);
    let tree = sexpr::parse(text(gate)).unwrap();
    let symbols = crate::kicad::symbol::library(&tree);
    let symbol = &symbols["Gate_2"];
    let about = [
        &symbol.reference,
        &symbol.value,
        &symbol.footprint,
        &symbol.description,
    ];
    assert_eq!(about, ["U", "74X2", "SOT_5", "two gates"]);
    assert!(text(gate).contains("(property \"MPN\" \"74X2\")"));
    let pins: Vec<_> = symbol
        .pins
        .iter()
        .map(|p| (p.name.as_str(), p.unit, p.shape.as_str(), p.at.0.0, p.length.0))
        .collect();
    assert_eq!(
        pins,
        [
            ("A", 1, "line", -5_080_000, 5_080_000),
            ("~{OE}", 2, "inverted", 15_392_400, 5_105_400)
        ]
    );
    assert!(text(gate).contains("(type background)") && text(gate).contains("(arc"));
}

fn mil(v: i32) -> [u8; 4] {
    (v * 10_000).to_le_bytes()
}

fn figure(kind: u8, layer: u8, length: usize, fields: &[(usize, &[u8])]) -> Vec<u8> {
    let mut out = vec![0; length];
    out[0] = layer;
    out[3..13].fill(0xFF);
    for (at, bytes) in fields {
        out[*at..at + bytes.len()].copy_from_slice(bytes);
    }
    [vec![kind], block(&out)].concat()
}

fn pad(name: &str, layer: u8, (x, y): (i32, i32), (w, h): (i32, i32), hole: i32) -> Vec<u8> {
    let sizes = [mil(w), mil(h)].concat().repeat(3);
    let main = figure(
        2,
        layer,
        0x70,
        &[
            (0x0D, &[mil(x), mil(y)].concat()),
            (0x15, &sizes),
            (0x2D, &mil(hole)),
            (0x31, &[2, 2, 2]),
            (0x3C, &[1]),
        ],
    );
    [
        &[2][..],
        &block(&short(name)),
        &block(b""),
        &block(b""),
        &block(b""),
        &main[1..],
        &block(b""),
    ]
    .concat()
}

fn track(layer: u8, ends: [i32; 4]) -> Vec<u8> {
    let fields = [&ends.map(mil).concat()[..], &mil(4)].concat();
    figure(4, layer, 0x21, &[(0x0D, &fields)])
}

fn region(layer: u8, about: &str, corners: &[(f64, f64)]) -> Vec<u8> {
    let mut out = vec![0; 0x12];
    out[0] = layer;
    out[3..13].fill(0xFF);
    out.extend(record(about));
    out.extend((corners.len() as u32).to_le_bytes());
    for (x, y) in corners {
        out.extend((x * 1e4).to_le_bytes());
        out.extend((y * 1e4).to_le_bytes());
    }
    [vec![11], block(&out)].concat()
}

fn body(about: &str) -> Vec<u8> {
    let head = figure(12, 57, 0x12, &[]);
    let rest = [record(about), 0u32.to_le_bytes().to_vec()].concat();
    [vec![12], block(&[&head[5..], &rest].concat())].concat()
}

fn library() -> Vec<u8> {
    let data = [
        block(&short("SOT/5")),
        pad("1", 1, (-50, 0), (20, 30), 0),
        pad("2", 74, (50, 0), (60, 60), 30),
        // The copper of the first pad reaches further down than its rectangle.
        region(1, "|KIND=0|PADINDEX=1", &[(-60.0, -40.0), (-40.0, -40.0), (-40.0, 0.0), (-60.0, 0.0)]),
        track(33, [-60, 50, 60, 50]),
        track(57, [0, 0, 10, 0]),
        track(71, [-100, -80, 100, -80]),
        track(71, [100, -80, 100, 80]),
        track(71, [100, 80, -100, 80]),
        track(71, [-100, 80, -100, -80]),
        figure(3, 74, 0x4B, &[(0x0D, &[mil(-50), mil(5), mil(16), mil(8)].concat())]),
        body("|MODELID={A}|MODEL.2D.X=10mil|MODEL.2D.Y=20mil|MODEL.2D.ROTATION=90|MODEL.3D.ROTX=90|MODEL.3D.DZ=5mil"),
    ]
    .concat();
    let listed = [
        record("|KIND=x"),
        2u32.to_le_bytes().to_vec(),
        block(&short("SOT/5")),
        block(&short("Gone")),
    ]
    .concat();
    let keys = [
        1u32.to_le_bytes().to_vec(),
        block(&short("SOT/5")),
        block(&short("S5")),
    ]
    .concat();
    compound(&[
        ("FileHeader", &block(&short("PCB 6.0 Binary Library File"))),
        ("SectionKeys", &keys),
        ("Library/Data", &listed),
        (
            "Library/Models/Data",
            &record("EMBED=TRUE|ID={A}|NAME=dir\\S 5.stp"),
        ),
        ("Library/Models/0", &packed(b"ISO-10303-21; body")),
        ("S5/Parameters", &record("|PATTERN=SOT/5|DESCRIPTION=five pads")),
        ("S5/Data", &data),
    ])
}

#[test]
fn a_footprint_with_its_copper_courtyard_and_model() {
    let found = read(&library(), "lib.3dshapes").unwrap();
    let kinds: Vec<_> = found.iter().map(|c| (c.kind, c.name.as_str())).collect();
    assert_eq!(kinds, [(Kind::Model, "S 5"), (Kind::Footprint, "SOT_5")]);
    assert_eq!(unpacked(&found[0].data).unwrap(), b"ISO-10303-21; body");
    let of = &found[1];
    assert_eq!(
        of.left_out.len(),
        1,
        "a line on a mechanical layer: {:?}",
        of.left_out
    );
    let (footprint, losses) = read_footprint(text(of)).unwrap();
    assert!(losses.is_empty(), "{losses:?}");
    let numbers: Vec<_> = footprint.pads.iter().map(|p| p.number.as_str()).collect();
    assert_eq!(numbers, ["1", "2", "1"], "the via is in the first pad");
    let bounds = footprint.pads[0].bounds();
    // 20 mil by 15 up and 40 down.
    assert_eq!((bounds.min.y.0, bounds.max.y.0), (-1_016_000, 381_000));
    assert!(matches!(footprint.pads[1].kind, PadKind::Plated(_)));
    let yard: Vec<i64> = footprint.courtyard.iter().map(|p| p.x.0.abs()).collect();
    assert_eq!(yard, [2_540_000; 4]);
    assert_eq!(footprint.silk.len(), 1);
    let model = sexpr::parse(text(of)).unwrap().child("model").cloned().unwrap();
    assert_eq!(model.arg(0), Some("lib.3dshapes/S 5.step"));
    let xyz = |head: &str| {
        let node = model.child(head).and_then(|c| c.child("xyz")).unwrap().clone();
        [0, 1, 2].map(|i| node.mm(i).unwrap().0)
    };
    assert_eq!(xyz("offset"), [254_000, 508_000, 127_000]);
    assert_eq!(xyz("rotate"), [270_000_000, 0, 270_000_000]);
}

#[test]
fn what_is_no_library_is_an_error_and_a_damaged_one_ends() {
    assert!(read(b"", "x").is_err());
    assert!(
        read(
            &compound(&[(
                "FileHeader",
                &record("|HEADER=Protel for Windows - Schematic Capture Binary File")
            )]),
            "x"
        )
        .is_err()
    );
    let good = library();
    for at in (0..good.len()).step_by(7) {
        for value in [0, 0xFF] {
            let mut bad = good.clone();
            bad[at] = value;
            let _ = read(&bad, "x");
        }
    }
}
