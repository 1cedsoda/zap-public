use zap_base::num::{Nm, Point2};
use zap_geom::drawing::{DrawingErrorKind, Pick};
use zap_geom::value::{Drawn, Region};

use super::*;

fn svg(body: &str) -> Drawing {
    let text = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='100mm' height='100mm' viewBox='0 0 100 100'>{body}</svg>"
    );
    read(text.as_bytes()).unwrap_or_else(|e| panic!("{}: {body}", e.message()))
}

fn drawn(drawing: &Drawing) -> Drawn {
    drawing
        .shape(&Pick::default())
        .unwrap_or_else(|e| panic!("{}", e.message()))
}

/// The painted area in square millimetres.
fn painted(body: &str) -> f64 {
    area(&drawn(&svg(body)).painted().unwrap())
}

fn area(region: &Region) -> f64 {
    region.area().unwrap().to_f64() / 1e12
}

#[track_caller]
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.02, "{a} is not {b}");
}

fn dxf(entities: &str) -> Drawing {
    let text = format!(
        "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nEOF\n"
    );
    read(text.as_bytes()).unwrap_or_else(|e| panic!("{}", e.message()))
}

fn notes(drawing: &Drawing) -> Vec<&str> {
    drawing.notes.iter().map(|n| n.text.as_str()).collect()
}
fn line(a: (f64, f64), b: (f64, f64)) -> String {
    format!(
        "0\nLINE\n8\nB\n10\n{}\n20\n{}\n11\n{}\n21\n{}\n",
        a.0, a.1, b.0, b.1
    )
}

fn why(bytes: &[u8]) -> String {
    read(bytes).map(|_| ()).unwrap_err().message()
}

// ---- SVG ------------------------------------------------------------------------------------------------------------

#[test]
fn fill_rules_decide_what_a_ring_holds() {
    // Both squares run the same way round.
    let path = "d='M10 10h20v20h-20z M15 15h10v10h-10z'";
    near(painted(&format!("<path {path}/>")), 400.0);
    near(painted(&format!("<path fill-rule='evenodd' {path}/>")), 300.0);
    near(painted("<path d='M10 10h20v20h-20z M15 15v10h10v-10z'/>"), 300.0);
    // The outlines alone: one inside another is a hole, whatever the rule.
    near(
        area(&drawn(&svg(&format!("<path {path}/>"))).closed().unwrap()),
        300.0,
    );
}

#[test]
fn strokes_have_width_caps_and_joins() {
    let line = |more: &str| {
        painted(&format!(
            "<path fill='none' stroke='red' stroke-width='2' {more}/>"
        ))
    };
    let quarter = core::f64::consts::PI;
    near(line("d='M10 10h10'"), 20.0);
    near(line("d='M10 10h10' stroke-linecap='square'"), 24.0);
    near(line("d='M10 10h10' stroke-linecap='round'"), 20.0 + quarter);
    near(line("d='M10 10h10v10h-10z'"), 80.0);
    near(line("d='M10 10h10v10h-10z' stroke-linejoin='bevel'"), 78.0);
    // A line has no inside, and the width grows with the transform.
    near(
        painted("<line x1='1' y1='1' x2='1' y2='6' stroke='red' transform='scale(2)'/>"),
        20.0,
    );
    near(
        painted("<rect width='10' height='10' stroke='red' stroke-width='2'/>"),
        144.0,
    );
}

#[test]
fn styles_win_by_their_strength() {
    let sheet = "<style>/* x */ @media print { rect { fill: none } } rect, .b { fill: none } #c { fill: red }</style>";
    let one = |attributes: &str| {
        let drawing = svg(&format!("{sheet}<rect width='10' height='10' {attributes}/>"));
        drawn(&drawing).is_painted()
    };
    assert!(!one("fill='red'"));
    assert!(!one("class='a b'"));
    assert!(one("id='c' class='b'"));
    assert!(one("style='fill:red'"));
    assert!(!one("id='c' style='fill: none'"));
    assert!(!drawn(&svg("<g fill='none'><rect width='1' height='1'/></g>")).is_painted());
}

#[test]
fn transforms_and_references_apply_from_the_inside_out() {
    let corners = |body: &str| {
        let b = drawn(&svg(body)).closed().unwrap().bbox().unwrap();
        [b.min.x.0, b.min.y.0, b.max.x.0, b.max.y.0].map(|v| v as f64 / 1e6)
    };
    let square = "<rect width='10' height='10'/>";
    assert_eq!(corners(square), [0.0, 90.0, 10.0, 100.0]);
    assert_eq!(
        corners(&format!("<g transform='translate(20 5) scale(2)'>{square}</g>")),
        [20.0, 75.0, 40.0, 95.0]
    );
    assert_eq!(
        corners(&format!("<g transform='rotate(90 20,20)'>{square}</g>")),
        [30.0, 90.0, 40.0, 100.0]
    );
    let shared = "<defs><rect id='r' width='10' height='10'/></defs>";
    assert_eq!(
        corners(&format!("{shared}<use href='#r' x='3' transform='scale(2)'/>")),
        [6.0, 80.0, 26.0, 100.0]
    );
    // A view box of 1 by 2 in the middle of 20 by 20.
    let nested =
        "<svg x='10' y='10' width='20' height='20' viewBox='0 0 1 2'><rect width='1' height='2'/></svg>";
    assert_eq!(corners(nested), [15.0, 70.0, 25.0, 90.0]);
    let symbol = "<symbol id='s' viewBox='0 0 1 2'><rect width='1' height='2'/></symbol>";
    let used = format!("{symbol}<use href='#s' x='10' y='10' width='20' height='20'/>");
    assert_eq!(corners(&used), [15.0, 70.0, 25.0, 90.0]);
    // An inch is 96 units, whatever the view box makes of them.
    assert_eq!(
        corners("<rect width='10%' height='1in'/>"),
        [0.0, 4.0, 10.0, 100.0]
    );
}

#[test]
fn units_come_from_the_size_of_the_document() {
    let unit = |head: &str| {
        read(format!("<svg {head}><path d='M0 0h1'/></svg>").as_bytes())
            .unwrap()
            .unit
            .unwrap()
    };
    assert_eq!(unit("width='100mm' viewBox='0 0 50 10'"), 2e6);
    assert_eq!(unit("width='1in' height='1in'"), 25.4e6 / 96.0);
    assert_eq!(unit("width='100%' viewBox='0 0 24 24'"), 25.4e6 / 96.0);
}

#[test]
fn wrong_path_data_draws_up_to_the_mistake() {
    let drawing = svg("<path d='M10 10h10v10z M 5 5 L x'/>");
    assert_eq!(notes(&drawing), ["a path is wrong; it is drawn up to there"]);
    assert_eq!(drawn(&drawing).curves().len(), 1);
    // Flags of arcs and numbers without gaps, as optimizers write them.
    let tight = drawn(&svg("<path d='M10,10a5 5 0 0110 0l.5.5-1-1z'/>"));
    let loose = drawn(&svg(
        "<path d='M 10 10 A 5 5 0 0 1 20 10 L 20.5 10.5 L 19.5 9.5 Z'/>",
    ));
    assert_eq!(tight, loose);
}

#[test]
fn hostile_xml_is_an_error_and_ends() {
    let laughs = "<!DOCTYPE svg [<!ENTITY a 'aaaaaaaaaa'><!ENTITY b '&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;'>\
        <!ENTITY c '&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;'><!ENTITY d '&c;&c;&c;&c;&c;&c;&c;&c;&c;&c;'>]><svg>&d;&d;&d;</svg>";
    let _ = read(laughs.as_bytes());
    let deep = format!("<svg>{}{}</svg>", "<g>".repeat(100_000), "</g>".repeat(100_000));
    assert!(why(deep.as_bytes()).contains("nested deeper"));
    assert!(why(b"<svg><g id='a'><use href='#a'/></g></svg>").contains("contains itself"));
    // Each level draws the one below ten times.
    let mut bomb = "<svg><defs><path id='x0' d='M0 0h1'/>".to_owned();
    for i in 1..9 {
        let uses = format!("<use href='#x{}'/>", i - 1).repeat(10);
        bomb += &format!("<g id='x{i}'>{uses}</g>");
    }
    bomb += "</defs><use href='#x8'/></svg>";
    assert!(why(bomb.as_bytes()).contains("more than"));
    assert!(why(b"<svg><g></svg>").contains("no sound XML"));
    assert!(why(b"<html/>").contains("`html`"));
}

// ---- DXF ------------------------------------------------------------------------------------------------------------

#[test]
fn lines_in_any_order_become_one_outline() {
    let square = [
        line((0.0, 0.0), (10.0, 0.0)),
        line((10.0, 10.0), (0.0, 10.0)),
        // Off by half a micrometre, as six digits of an inch are.
        line((10.0, 10.0005), (10.0, 0.0)),
        line((0.0, 0.0), (0.0, 10.0)),
        // Drawn twice.
        line((0.0, 10.0), (0.0, 0.0)),
    ];
    let whole = drawn(&dxf(&square.concat()));
    assert_eq!(whole.curves().len(), 1);
    near(area(&whole.closed().unwrap()), 100.0);
    // A gap is a mistake of the file and says where it is.
    let open = drawn(&dxf(&[
        &square[0][..],
        &square[2],
        &square[3],
        &line((0.0, 10.0), (9.9, 10.0)),
    ]
    .concat()));
    let message = open.closed().unwrap_err().message();
    assert_eq!(
        message,
        "an outline has a gap between (10, 10.0005) and (9.9, 10) mm"
    );
}

#[test]
fn a_file_without_a_unit_is_in_millimetres_and_says_so() {
    let text = format!(
        "0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n0\nEOF\n",
        line((0.0, 0.0), (1.0, 0.0))
    );
    let drawing = read(text.as_bytes()).unwrap();
    assert_eq!(drawing.unit, None);
    assert!(drawing.unit_note.as_deref().unwrap().contains("millimetres"));
    assert_eq!(
        drawn(&drawing).curves()[0].end(),
        Point2::new(Nm(1_000_000), Nm(0))
    );
}

#[test]
fn broken_dxf_is_an_error_and_ends() {
    let whole = format!(
        "0\nSECTION\n2\nENTITIES\n{}0\nENDSEC\n0\nEOF\n",
        line((0.0, 0.0), (1.0, 0.0))
    );
    for cut in 1..whole.len() - 4 {
        assert!(read(&whole.as_bytes()[..cut]).is_err(), "cut at {cut}");
    }
    assert!(why(whole.replace("\n11\n1\n", "\n11\nnan\n").as_bytes()).contains("no usable number at 14"));
    // A block that inserts itself, in an array.
    let selfish = "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nA\n0\nLINE\n10\n0\n20\n0\n11\n1\n21\n0\n\
        0\nINSERT\n2\nA\n70\n1000\n71\n1000\n0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nA\n0\nENDSEC\n0\nEOF\n";
    assert!(why(selfish.as_bytes()).contains("more than"));
    let missing = dxf("0\nINSERT\n2\nGONE\n");
    assert_eq!(notes(&missing), ["the block `GONE` is not in the file"]);
    let nothing = missing.shape(&Pick::default()).unwrap_err();
    assert!(matches!(nothing.kind(), DrawingErrorKind::Empty { .. }));
}

#[test]
fn a_wrong_layer_names_the_right_ones() {
    let drawing = dxf(&line((0.0, 0.0), (1.0, 0.0)));
    let pick = Pick {
        layer: Some("EDGE"),
        ..Pick::default()
    };
    let error = drawing.shape(&pick).unwrap_err();
    assert!(error.is_missing());
    assert_eq!(error.message(), "the drawing has no layer `EDGE`; it has `B`");
}

#[test]
fn other_formats_are_named() {
    assert!(why(b"AC1027\0\0").contains("DWG"));
    assert!(why(b"\x1f\x8b\x08").contains("compressed"));
    assert!(why(b"").contains("neither"));
    assert!(why(b"hello").contains("neither"));
}

/// Damaged files give an answer: no panic, no endless loop.
#[test]
fn damaged_files_do_no_harm() {
    let mut seed = 7u64;
    let mut random = move |n: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % n
    };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/drawings");
    for name in ["enclosure.dxf", "enclosure-binary.dxf", "logo.svg"] {
        let whole = std::fs::read(folder.join(name)).unwrap();
        for _ in 0..300 {
            let mut bytes = whole.clone();
            for _ in 0..=random(4) {
                let at = random(bytes.len());
                match random(3) {
                    0 => bytes[at] = b"0123456789-.e\n <"[random(16)],
                    1 => drop(bytes.drain(at..(at + random(40)).min(bytes.len()))),
                    _ => bytes[at] = random(256) as u8,
                }
            }
            if let Ok(drawing) = read(&bytes)
                && let Ok(drawn) = drawing.shape(&Pick::default())
            {
                let _ = (drawn.closed(), drawn.painted());
            }
        }
    }
}
