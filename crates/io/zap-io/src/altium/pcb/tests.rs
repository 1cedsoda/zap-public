use super::*;
use crate::altium::ole::tests::compound;

fn text(records: &[&str]) -> Vec<u8> {
    let one = |r: &&str| {
        [
            (r.len() as u32 + 1).to_le_bytes().to_vec(),
            r.bytes().collect(),
            vec![0],
        ]
        .concat()
    };
    records.iter().flat_map(one).collect()
}

fn block(bytes: &[u8]) -> Vec<u8> {
    [(bytes.len() as u32).to_le_bytes().to_vec(), bytes.to_vec()].concat()
}

/// A block with the common header and `fields` at their offsets.
fn figure(layer: u8, net: u16, length: usize, fields: &[(usize, &[u8])]) -> Vec<u8> {
    let mut out = vec![0; length];
    out[0] = layer;
    out[3..5].copy_from_slice(&net.to_le_bytes());
    out[5..13].fill(0xFF);
    for (at, bytes) in fields {
        out[*at..at + bytes.len()].copy_from_slice(bytes);
    }
    out
}

fn mil(v: i32) -> [u8; 4] {
    (v * 10_000).to_le_bytes()
}

const BOARD: &str = "|RECORD=Board|ORIGINX=1000mil|ORIGINY=1000mil|LAYER1NAME=Top|LAYER1NEXT=2|LAYER1COPTHICK=1.4mil\
|LAYER1DIELHEIGHT=10mil|LAYER1DIELCONST=4.200|LAYER2NAME=In|LAYER2NEXT=32|LAYER32NAME=Bottom|LAYER32NEXT=0\
|KIND0=0|VX0=1000mil|VY0=1000mil|KIND1=1|VX1=1200mil|VY1=1000mil|CX1=1200mil|CY1=1100mil|R1=100mil\
|SA1= 2.70000000000000E+0002|EA1= 9.00000000000000E+0001|KIND2=0|VX2=1200mil|VY2=1200mil|KIND3=0|VX3=1000mil|VY3=1000mil";

#[test]
fn a_board_with_its_figures() {
    let ends = [mil(1010), mil(1020), mil(1030), mil(1020), mil(8)].concat();
    let track = [vec![4], block(&figure(1, 1, 0x21, &[(0x0D, &ends)]))].concat();
    let pad = figure(
        74,
        0,
        0x70,
        &[
            (0x0D, &[mil(1050), mil(1060), mil(60), mil(40)].concat()),
            (0x2D, &mil(20)),
            (0x31, &[2, 2, 2]),
            (0x34, &90f64.to_le_bytes()),
            (0x3C, &[1]),
            (0x5A, &mil(4)),
        ],
    );
    let pad = [
        vec![2],
        block(b"\x02A1"),
        block(b"x"),
        block(b""),
        block(b""),
        block(&pad),
        block(b""),
    ]
    .concat();
    let bytes = compound(&[
        ("Board6/Data", &text(&[BOARD])),
        ("Nets6/Data", &text(&["|NAME=GND", "|NAME=VCC"])),
        ("Tracks6/Data", &track),
        ("Pads6/Data", &pad),
        (
            "Classes6/Data",
            &text(&[
                "|NAME=All Nets|SUPERCLASS=TRUE",
                "|NAME=Power|SUPERCLASS=FALSE|KIND=0|M0=GND|M1=VCC",
            ]),
        ),
    ]);
    let b = Board::parse(&bytes).unwrap();
    let at = |x: i64, y: i64| At {
        x: x * 10_000,
        y: y * 10_000,
    };
    assert_eq!(b.copper(), [1, 2, 32]);
    let corners: Vec<_> = b.outline.iter().map(|c| (c.at, c.through)).collect();
    assert_eq!(
        corners,
        [
            (at(0, 0), None),
            (at(200, 0), Some(at(300, 100))),
            (at(200, 200), None)
        ]
    );
    let t = &b.tracks[0];
    assert_eq!(
        (t.ends, t.width, b.net(&t.common)),
        ([at(10, 20), at(30, 20)], 80_000, Some("VCC"))
    );
    let p = &b.pads[0];
    assert_eq!(
        (p.name.as_str(), p.at, p.hole, p.plated, p.mask),
        ("A1", at(50, 60), 200_000, true, 40_000)
    );
    assert_eq!(
        (p.figures[2].shape, p.figures[2].size, p.angle),
        (Shape::Rect, (600_000, 400_000), Angle(90_000_000))
    );
    assert_eq!(b.classes[0].members, ["GND", "VCC"]);
    let Stacked::Dielectric { height, constant, .. } = &b.stack[1] else {
        panic!("{:?}", b.stack)
    };
    assert_eq!((*height, *constant), (100_000, 4_200));
}

#[test]
fn a_file_cut_off_is_an_error() {
    let bytes = compound(&[
        ("Board6/Data", &text(&[BOARD])),
        ("Tracks6/Data", b"\x04\x21\0\0\0ab"),
    ]);
    assert_eq!(
        Board::parse(&bytes).unwrap_err(),
        AltiumError::record("Tracks6".to_owned(), 5)
    );
    assert!(Board::parse(&compound(&[("FileHeader", b"")])).is_err());
}

#[test]
fn layers_by_their_tokens() {
    let known = [
        "TOP",
        "MID1",
        "MID30",
        "BOTTOM",
        "PLANE16",
        "MECHANICAL16",
        "MECHANICAL17",
        "UNKNOWN",
    ];
    let numbers = [
        Some(1),
        Some(2),
        Some(31),
        Some(32),
        Some(54),
        Some(72),
        None,
        None,
    ];
    assert_eq!(known.map(layer_number), numbers);
}
