// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `import_shape` from the file to the board: a DXF outline and an SVG logo in a design. That the curves equal those
//! of other programs is shown in zap-io (`tests/drawings.rs`); here they are followed into the design.

use std::path::Path;
use std::sync::Arc;

use zap_base::diag::Diagnostic;
use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_geom::board::copper::CopperGeometry;
use zap_geom::layers::{Side, SideKind};
use zap_geom::poly::Shape;
use zap_io::gerber::read::{Geometry, read_gerber};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_lang::query::{design, world as values};

fn fixture(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../io/zap-io/tests/fixtures/drawings");
    std::fs::read(dir.join(name)).expect("a fixture")
}

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net gnd
  let t = TestPoint() { p: gnd }
}
";

fn build(files: &[(&str, &[u8])]) -> Build {
    let mut base = MemoryWorld::builder().file("zap.toml", "[package]\nname = \"case\"\n");
    if !files.iter().any(|(path, _)| *path == "src/main.zap") {
        base = base.file("src/main.zap", MAIN);
    }
    for (path, bytes) in files {
        base = base.file(*path, *bytes);
    }
    let world = ProjectWorld::new(base.build().unwrap(), stdlib::embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    Build::new(Arc::new(world), root, BuildOptions::default())
}

/// The findings about imports and shapes, as `code: message`.
fn said(build: &Build) -> Vec<String> {
    let ours = |d: &&Diagnostic| {
        let code = d.code.as_str();
        d.is_error() || code.starts_with("import.") || code.starts_with("geom.")
    };
    let found = &build.analysis(Checks::Program).diagnostics;
    found
        .iter()
        .filter(ours)
        .map(|d| format!("{}: {}", d.code.as_str(), d.message))
        .collect()
}

fn mm(x: f64, y: f64) -> Point2 {
    Point2::new(Nm((x * 1e6).round() as i64), Nm((y * 1e6).round() as i64))
}

/// The size of a shape in millimetres: left, bottom, right, top.
fn extent(shape: &Shape) -> [f64; 4] {
    let b = shape.bbox().expect("an area");
    [b.min.x, b.min.y, b.max.x, b.max.y].map(|v| v.0 as f64 / 1e6)
}

fn close(a: [f64; 4], b: [f64; 4]) {
    assert!(
        a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 0.002),
        "{a:?} is not {b:?}"
    );
}

#[test]
fn a_dxf_outline_and_an_svg_logo_are_on_the_board() {
    let layout = b"let edge = import_shape(\"../mech/enclosure.dxf\", layer: \"BOARD\")
let logo = import_shape(\"/assets/logo.svg\", fit: (12mm, 6mm))
board_outline(edge.closed())
place(t, at: (52mm, 8mm))
zone(gnd, on: bottom)
let front = marking(on: silk(top), shape: logo.painted().translate(by: (26mm, 31mm)))
let back = marking(on: silk(bottom), shape: import_shape(\"/assets/logo.svg\", layer: \"Badge\").painted().mirror(axis: y).translate(by: (60mm, 0mm)))
let bare = marking(on: top, shape: import_shape(\"/assets/logo.svg\", layer: \"badge\", unit: 0.05mm).painted().translate(by: (4mm, 25mm)))
copper(gnd, on: bottom, shape: import_shape(\"/mech/enclosure.dxf\", layer: \"KEEPOUT\").closed().translate(by: (5mm, 5mm)))
";
    let build = build(&[
        ("src/main.pcb.zap", layout),
        ("mech/enclosure.dxf", &fixture("enclosure.dxf")),
        ("assets/logo.svg", &fixture("logo.svg")),
    ]);
    // The logo has a line under a transform that is not uniform, and is imported four times.
    let found = said(&build);
    assert!(
        found.iter().all(|m| m.starts_with("import.incomplete: ")),
        "{found:#?}"
    );
    assert_eq!(found.len(), 3);

    let board = &build.layout().board;
    let outer = Shape::polygon(&board.outline.outer).unwrap();
    close(extent(&outer), [0.0, 0.0, 60.0, 40.0]);
    for corner in [mm(25.0, 5.0), mm(40.0, 5.0), mm(60.0, 3.0), mm(57.0, 40.0)] {
        assert!(board.outline.outer.contains(&corner), "{corner:?}");
    }
    assert_eq!(board.outline.holes.len(), 9);

    let [back, silk] = &board.markings[..] else {
        panic!("{:?}", board.markings);
    };
    assert_eq!(
        (silk.kind, silk.side, back.side),
        (SideKind::Silk, Side::Top, Side::Bottom)
    );
    // 192 by 96 units with a frame around: twelve millimetres wide, less the half width of the frame's line on each side
    // of the box that `fit` measures.
    let [left, bottom, right, top] = extent(&silk.shape);
    let scale = 12.0 / 188.0;
    close(
        [left, bottom, right, top],
        [
            26.0 - scale,
            31.0 - scale,
            38.0 + scale,
            31.0 + 92.0 * scale + scale,
        ],
    );
    assert_eq!(extent(&back.shape).map(f64::round), [39.0, 3.0, 57.0, 21.0]);

    let areas: Vec<_> = board
        .copper
        .iter()
        .filter(|c| matches!(c.geometry, CopperGeometry::Area(_)))
        .collect();
    let nets: Vec<Option<&str>> = areas.iter().map(|c| c.net.as_deref()).collect();
    assert_eq!(nets, [None, Some("gnd"), Some("gnd")], "two shapes and the zone");

    let fab = build.fab(&zap_io::gerber::Options::default()).unwrap();
    let names: Vec<&str> = fab.files.iter().map(|f| f.name.as_str()).collect();
    let front = silk;
    let silk = fab
        .files
        .iter()
        .find(|f| f.name == "case-F_Silkscreen.gbr")
        .unwrap_or_else(|| panic!("{names:?}"));
    let image = read_gerber(std::str::from_utf8(&silk.bytes).unwrap()).unwrap();
    let drawn = image.objects.iter().filter_map(|o| match &o.geometry {
        Geometry::Area(shape) => Some(shape.clone()),
        _ => None,
    });
    let drawn = Shape::union_all(&drawn.collect::<Vec<_>>());
    assert_eq!(
        drawn.area(),
        front.shape.area(),
        "the file for the fab shows the logo as it is"
    );

    // KiCad gets the same shapes, each piece with its holes cut open.
    let text = build.kicad_board();
    let file = zap_io::kicad::sexpr::parse(&text).unwrap();
    let on = |layer: &str| -> (Shape, Option<&str>) {
        let of: Vec<_> = file
            .children("gr_poly")
            .filter(|p| p.value("layer") == Some(layer))
            .collect();
        let pieces: Vec<Shape> = of
            .iter()
            .map(|p| {
                let points = p.child("pts").unwrap().children("xy");
                let points = points.map(|q| Point2::new(q.mm(0).unwrap(), Nm(-q.mm(1).unwrap().0)));
                Shape::polygon(&points.collect::<Vec<_>>()).unwrap()
            })
            .collect();
        (Shape::union_all(&pieces), of[0].value("net"))
    };
    // A cut ends on a whole nanometre, a sliver beside the edge it meets.
    let same = |a: &Shape, b: &Shape| {
        assert!(
            a.area() > 0 && (a.area() - b.area()).abs() < 1_000_000_000,
            "{} {}",
            a.area(),
            b.area()
        );
    };
    same(&on("F.SilkS").0, &front.shape);
    same(&on("B.SilkS").0, &back.shape);
    let gnd = file
        .children("net")
        .find(|n| n.arg(1) == Some("gnd"))
        .and_then(|n| n.arg(0));
    for (item, layer) in areas.iter().zip(["F.Cu", "B.Cu"]) {
        let CopperGeometry::Area(stated) = &item.geometry else {
            unreachable!()
        };
        let (drawn, net) = on(layer);
        same(&drawn, stated);
        assert_eq!(net, item.net.as_ref().and(gnd));
    }
    let cuts = file
        .children("gr_line")
        .filter(|l| l.value("layer") == Some("Edge.Cuts"));
    let holes = board.outline.holes.iter().map(Vec::len).sum::<usize>();
    assert_eq!(cuts.count(), board.outline.outer.len() + holes);
}

#[test]
fn what_is_wrong_with_a_file_is_said_at_the_argument() {
    let bare =
        b"0\nSECTION\n2\nENTITIES\n0\nLINE\n8\nA\n10\n0\n20\n0\n11\n5\n21\n0\n0\nENDSEC\n0\nEOF\n".to_vec();
    let of = |call: &str| {
        let layout = format!("let shape = {call}\nkeepout(shape)\n");
        let build = build(&[
            ("src/main.pcb.zap", layout.as_bytes()),
            ("enclosure.dxf", &fixture("enclosure.dxf")),
            ("bare.dxf", &bare),
            ("photo.png", b"\x89PNG\r\n"),
            ("logo.png", &fixture("logo.png")),
        ]);
        let found = build.analysis(Checks::Program).diagnostics.clone();
        let first = found
            .iter()
            .find(|d| d.code.as_str().starts_with("import.") || d.is_error());
        let first = first.unwrap_or_else(|| panic!("{call}: nothing found"));
        let at = &layout[first.span.start as usize..first.span.end as usize];
        format!("{} at {at}: {}", first.code.as_str(), first.message)
    };
    for (call, want) in [
        (
            "import_shape(\"/none.dxf\").closed()",
            "import.missing at \"/none.dxf\": there is no file `none.dxf`",
        ),
        (
            "import_shape(\"/bare.dxf\", layer: \"BOARD\").closed()",
            "import.missing at \"BOARD\": the drawing has no layer `BOARD`; it has `A`",
        ),
        (
            "import_shape(\"/bare.dxf\", block: \"LOGO\").closed()",
            "import.missing at \"LOGO\": the drawing has no block `LOGO`; it has none",
        ),
        (
            "import_shape(\"/photo.png\").closed()",
            "import.unreadable at \"/photo.png\": this is a picture of pixels; `import_raster` traces it",
        ),
        (
            "import_raster(\"/photo.png\", width: 1mm).closed()",
            "import.unreadable at \"/photo.png\": the picture cannot be read",
        ),
        (
            "import_raster(\"/enclosure.dxf\", width: 1mm).closed()",
            "import.unreadable at \"/enclosure.dxf\": this is neither a PNG nor a JPEG file",
        ),
        (
            "import_raster(\"/logo.png\", width: 0mm).closed()",
            "geom.invalid at import_raster(\"/logo.png\", width: 0mm): this size has to be larger than zero",
        ),
        (
            "import_raster(\"/logo.png\", width: 9mm, threshold: 0%).closed()",
            "geom.invalid at import_raster(\"/logo.png\", width: 9mm, threshold: 0%): nothing in the picture is darker",
        ),
        (
            "import_raster(\"/logo.png\", width: 9mm, trace: halftone(pitch: 0.1mm)).closed()",
            "geom.invalid at import_raster(\"/logo.png\", width: 9mm, trace: halftone(pitch: 0.1mm)): a cell of the",
        ),
        (
            "import_shape(\"/bare.dxf\", unit: 1mm, fit: (1mm, 1mm)).closed()",
            "geom.invalid at (1mm, 1mm): a drawing has the size of its unit or that of a box, one of the two",
        ),
        (
            "import_shape(\"/bare.dxf\", unit: 1mm).closed()",
            "geom.invalid at import_shape(\"/bare.dxf\", unit: 1mm).closed(): an outline has a gap between (0, 0) and (5, 0) mm",
        ),
        (
            "import_shape(\"/bare.dxf\", unit: 1mm).painted()",
            "geom.invalid at import_shape(\"/bare.dxf\", unit: 1mm).painted(): the drawing has lines only, nothing in it is filled or has a width",
        ),
        (
            "import_shape(\"/enclosure.dxf\").boundary()",
            "geom.invalid at import_shape(\"/enclosure.dxf\"): this is no area",
        ),
        (
            "rect(import_shape(\"/enclosure.dxf\", layer: \"BOARD\").length(), 1mm)",
            "geom.invalid at import_shape(\"/enclosure.dxf\", layer: \"BOARD\"): this needs one curve, the drawing has 10; choose a layer with one",
        ),
    ] {
        let got = of(call);
        assert!(got.starts_with(want), "{call}\n got {got}\nwant {want}");
    }
    // Without a stated unit the import says that it guessed.
    let got = of("rect(import_shape(\"/bare.dxf\").length(), 1mm)");
    assert!(
        got.starts_with("import.incomplete at import_shape(\"/bare.dxf\"): "),
        "{got}"
    );
    assert!(got.contains("millimetres"), "{got}");
}

/// What the design rules say of the board.
fn drc(build: &Build) -> Vec<(String, String)> {
    let all = build.analysis(Checks::All).diagnostics.clone();
    let drc = all.iter().filter(|d| d.code.as_str().starts_with("drc."));
    drc.map(|d| (d.code.as_str().to_owned(), d.message.clone()))
        .collect()
}

#[test]
fn a_picture_goes_wherever_a_drawing_does() {
    let logo = fixture("logo.png");
    let strokes = fixture("strokes.png");
    let photo = fixture("photo.png");
    let layout = b"board_outline(import_raster(\"/shape.png\", width: 60mm).closed())
place(t, at: (52mm, 8mm))
let front = marking(on: silk(top), shape: import_raster(\"/logo.png\", width: 20mm, min_area: 0.01mm2).painted().translate(by: (5mm, 5mm)))
let drawn = marking(on: silk(top), shape: import_raster(\"/strokes.png\", width: 20mm, trace: centerline).painted().translate(by: (30mm, 15mm)))
let lines = line(on: silk(bottom), shape: import_raster(\"/strokes.png\", width: 20mm, trace: centerline).translate(by: (30mm, 15mm)), width: 0.2mm)
let dots = marking(on: silk(bottom), shape: import_raster(\"/photo.png\", width: 20mm, trace: halftone(pitch: 0.6mm)).painted().translate(by: (5mm, 5mm)))
copper(gnd, on: bottom, shape: import_raster(\"/logo.png\", width: 12mm).painted().translate(by: (5mm, 17mm)))
";
    let main = format!(
        "use std::fab::*\n{MAIN}context Default {{\n  root: Main()\n  target: JlcpcbStandard2L\n}}\n"
    );
    let build = build(&[
        ("src/main.zap", main.as_bytes()),
        ("src/main.pcb.zap", layout),
        ("shape.png", &fixture("shape.png")),
        ("logo.png", &logo),
        ("strokes.png", &strokes),
        ("photo.png", &photo),
    ]);
    assert_eq!(said(&build), Vec::<String>::new());
    let board = &build.layout().board;
    let outer = Shape::polygon(&board.outline.outer).unwrap();
    close(extent(&outer), [0.0, 0.0, 60.0, 30.0]);
    assert_eq!(board.outline.holes.len(), 1);
    // The ring of the logo is 140 pixels of a twentieth of a millimetre, 20 from the left.
    let front = board
        .markings
        .iter()
        .find(|m| m.side == Side::Top && extent(&m.shape)[0] < 20.0);
    let [left, bottom, ..] = extent(&front.unwrap().shape);
    assert!(
        (left - 6.0).abs() < 0.05 && (bottom - 6.4).abs() < 0.2,
        "{left} {bottom}"
    );
    // The thinnest bar of the logo is 0.1 mm wide on silkscreen and 0.06 mm in copper: too thin for this fab. The halftone
    // has nothing that is too small.
    let found = drc(&build);
    let of = |code: &str| found.iter().filter(|(c, _)| c == code).count();
    assert_eq!(
        (of("drc.silk_width"), of("drc.track_width")),
        (1, 1),
        "{found:#?}"
    );
}

#[test]
fn a_changed_file_changes_the_design() {
    let width = |bytes: &[u8]| {
        let build = build(&[
            (
                "src/main.pcb.zap",
                b"board_outline(import_shape(\"/edge.dxf\").closed())",
            ),
            ("edge.dxf", bytes),
        ]);
        extent(&Shape::polygon(&build.layout().board.outline.outer).unwrap())
    };
    let inches = String::from_utf8(fixture("inches.dxf")).unwrap();
    // The same drawing in another unit.
    let units = |n: u32| inches.replace("$INSUNITS\n 70\n1\n", &format!("$INSUNITS\n 70\n{n}\n"));
    assert_ne!(units(4), inches);
    close(width(inches.as_bytes()), [0.0, 0.0, 63.5, 25.4]);
    close(width(units(4).as_bytes()), [0.0, 0.0, 2.5, 1.0]);
    close(width(inches.as_bytes()), [0.0, 0.0, 63.5, 25.4]);
}

#[test]
fn a_symbol_draws_every_curve_of_a_drawing() {
    let main = b"use std::units::*
use std::electrical::Net
use std::geometry::*
use std::symbol::*

symbol Wave() -> [schematic] {
  stroke(import_shape(\"/logo.svg\", layer: \"waves\", fit: (10mm, 5mm)), width: 0.2mm)
  pin_anchor(\"a\", at: (-5mm, 0mm), edge: left)
}
component Source(symbol: Symbol = Custom(Wave())) {
  port a: Net
}
board Main() {
  net out
  let s = Source() { a: out }
}
";
    let build = build(&[("src/main.zap", main), ("logo.svg", &fixture("logo.svg"))]);
    let checked = zap_lang::check(build.world(), build.root(), &Default::default());
    let values = values::World::new(&checked).with_outside(build.outside());
    let design = design::build(&values).unwrap_or_else(|| panic!("{:#?}", said(&build)));
    let symbols = zap_lang::symbols::build(&values, &design);
    let [part] = &symbols.parts.values().collect::<Vec<_>>()[..] else {
        panic!("{:#?}", symbols.findings);
    };
    assert_eq!(part.drawing.strokes.len(), 3);
    assert!(part.pins.iter().all(|(_, seat)| seat.is_some()));
}

#[test]
fn the_lines_of_a_drawing_are_drawn_with_a_width() {
    let layout = b"board_outline(rect(20mm, 20mm))
let frame = line(on: silk(top), shape: import_shape(\"/mech/enclosure.dxf\", layer: \"BOARD\", fit: (6mm, 4mm)), width: 0.2mm)
";
    let build = build(&[
        ("src/main.pcb.zap", layout),
        ("mech/enclosure.dxf", &fixture("enclosure.dxf")),
    ]);
    assert_eq!(said(&build), Vec::<String>::new());
    let [silk] = &build.layout().board.markings[..] else {
        panic!("{:?}", build.layout().board.markings);
    };
    // Sixty by forty millimetres in a tenth of the size, and half the width of the line on each side.
    close(extent(&silk.shape), [-0.1, -0.1, 6.1, 4.1]);
    let filled = 6.2 * 4.2 * 1e12;
    let area = silk.shape.area() as f64;
    assert!(
        area > 0.0 && area < filled / 2.0,
        "{area}: lines, not what they enclose"
    );
}
