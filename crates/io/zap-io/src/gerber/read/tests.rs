use zap_base::num::{Nm, Point2};
use zap_geom::poly::Shape;

use super::{Geometry, Image, ReadError, TOLERANCE, read_drill, read_gerber};

fn mm(v: f64) -> Nm {
    Nm((v * 1e6).round() as i64)
}

fn at(x: f64, y: f64) -> Point2 {
    Point2::new(mm(x), mm(y))
}

fn gerber(body: &str) -> Image {
    read_gerber(&format!("%FSLAX26Y26*%\n%MOMM*%\n{body}\nM02*\n")).unwrap()
}

/// Everything drawn, as one area in mm².
fn area(image: &Image) -> f64 {
    let shapes: Vec<Shape> = image.objects.iter().filter_map(|o| o.geometry.shape()).collect();
    Shape::union_all(&shapes).area() as f64 / 1e12
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.01, "{a} is not {b}");
}

/// `a` is the area `b` up to what chords within the tolerance leave out along `curve` mm of arcs.
fn near_curved(a: f64, b: f64, curve: f64) {
    let lost = TOLERANCE.0 as f64 / 1e6 * curve;
    assert!((a - b).abs() <= lost, "{a} is not {b} within {lost}");
}
#[test]
fn flashes_lines_and_attributes() {
    let image = gerber(
        "%TF.FileFunction,Copper,L1,Top*%\n%TA.AperFunction,SMDPad,CuDef*%\n%ADD10R,2X1*%\n%TD.AperFunction*%\n\
         %ADD11C,0.2*%\nD10*\n%TO.P,R1,2*%\n%TO.N,vin*%\nX1000000Y2000000D03*\n%TD*%\nD11*\nX0Y0D02*\nX5000000D01*\nY5000000D01*",
    );
    assert_eq!(image.function.as_deref(), Some("Copper,L1,Top"));
    assert_eq!(image.objects.len(), 2);
    let pad = &image.objects[0];
    assert_eq!(pad.geometry.bounds(), Some((at(0.0, 1.5), at(2.0, 2.5))));
    assert_eq!(pad.attrs.component.as_deref(), Some("R1"));
    assert_eq!(pad.attrs.pad.as_deref(), Some("2"));
    assert_eq!(pad.attrs.net.as_deref(), Some("vin"));
    assert_eq!(pad.attrs.function.as_deref(), Some("SMDPad,CuDef"));
    assert_eq!(
        image.objects[1].geometry,
        Geometry::Line {
            points: vec![at(0.0, 0.0), at(5.0, 0.0), at(5.0, 5.0)],
            width: mm(0.2)
        }
    );
    assert_eq!(image.objects[1].attrs.net, None);
}

#[test]
fn clear_polarity_cuts_only_what_is_below() {
    let square = |x0: i64, x1: i64| {
        format!("G36*\nX{x0}Y{x0}D02*\nX{x1}D01*\nY{x1}D01*\nX{x0}D01*\nY{x0}D01*\nG37*\n")
    };
    let image = gerber(&format!(
        "G01*\n{}%LPC*%\n{}%LPD*%\n{}",
        square(0, 10_000_000),
        square(2_000_000, 8_000_000),
        square(4_000_000, 6_000_000),
    ));
    assert_eq!(image.objects.len(), 2);
    near(area(&image), 100.0 - 36.0 + 4.0);
}

#[test]
fn arcs_in_both_quadrant_modes_and_as_full_circles() {
    // A half disk of radius 5 from (5, 0) over the top to (-5, 0).
    let half =
        gerber("G75*\nG36*\nX5000000Y0D02*\nG03*\nX-5000000Y0I-5000000J0D01*\nG01*\nX5000000D01*\nG37*");
    near_curved(
        area(&half),
        std::f64::consts::PI * 12.5,
        std::f64::consts::PI * 5.0,
    );
    let quarter = gerber(
        "G74*\nG36*\nX0Y0D02*\nG01*\nX5000000D01*\nG03*\nX0Y5000000I5000000J0D01*\nG01*\nY0D01*\nG37*",
    );
    near_curved(
        area(&quarter),
        std::f64::consts::PI * 25.0 / 4.0,
        std::f64::consts::PI * 2.5,
    );
    let ring = gerber("%ADD10C,1*%\nD10*\nG75*\nX5000000Y0D02*\nG02*\nX5000000Y0I-5000000J0D01*");
    // Both edges of the ring, and the center line they are offset from.
    near_curved(
        area(&ring),
        std::f64::consts::PI * (5.5f64.powi(2) - 4.5f64.powi(2)),
        std::f64::consts::PI * 30.0,
    );
}

#[test]
fn macros_compute_and_clear() {
    // A square with a round hole, both sized from one parameter, turned by 45 degrees.
    let image = gerber(
        "%AMHOLED*\n0 a comment*\n$2=$1/2*\n21,1,$1,$1,0,0,45*\n1,0,$2,0,0*%\n%ADD10HOLED,4*%\nD10*\nX0Y0D03*",
    );
    near(area(&image), 16.0 - std::f64::consts::PI);
    let (min, max) = image.bounds().unwrap();
    near(
        max.x.0 as f64 / 1e6 - min.x.0 as f64 / 1e6,
        4.0 * std::f64::consts::SQRT_2,
    );
}

#[test]
fn standard_apertures_with_holes_and_square_strokes() {
    near(
        area(&gerber("%ADD10C,2X1*%\nD10*\nX0Y0D03*")),
        std::f64::consts::PI * 0.75,
    );
    near(
        area(&gerber("%ADD10O,3X1*%\nD10*\nX0Y0D03*")),
        2.0 + std::f64::consts::PI / 4.0,
    );
    near(area(&gerber("%ADD10P,2X4X45*%\nD10*\nX0Y0D03*")), 2.0);
    // A 1 mm square drawn over 3 mm diagonally covers its swept hexagon.
    near(
        area(&gerber("%ADD10R,1X1*%\nD10*\nX0Y0D02*\nX3000000Y3000000D01*")),
        7.0,
    );
}

#[test]
fn repeats_blocks_and_transforms() {
    let image = gerber("%ADD10R,1X1*%\nD10*\n%SRX3Y2I2J5*%\nX0Y0D03*\n%SR*%\nX0Y20000000D03*");
    assert_eq!(image.objects.len(), 7);
    assert_eq!(image.bounds(), Some((at(-0.5, -0.5), at(4.5, 20.5))));
    let image = gerber("%ADD10R,2X1*%\n%ABD12*%\nD10*\nX1000000Y0D03*\n%AB*%\nD12*\n%LR90*%\nX0Y0D03*");
    assert_eq!(image.bounds(), Some((at(-0.5, 0.0), at(0.5, 2.0))));
}

#[test]
fn inches_and_omitted_trailing_zeros() {
    let image = read_gerber("%FSTAX24Y24*%\n%MOIN*%\n%ADD10C,.01*%\nD10*\nX01Y0025D03*\nM02*\n").unwrap();
    assert_eq!(
        image.objects[0].geometry,
        Geometry::Disk {
            center: at(25.4, 6.35),
            diameter: mm(0.254)
        }
    );
}

#[test]
fn drill_files_of_every_dialect() {
    let ours = "M48\n; #@! TF.FileFunction,Plated,1,2,PTH\nFMAT,2\nMETRIC\n; #@! TA.AperFunction,Plated,PTH,ViaDrill\n\
                T1C0.3\nT2C1.0\nG90\n%\nG05\nT1\nX1.5Y2.0\nT2\nG00X3.0Y0.0\nM15\nG01X4.0Y0.0\nM16\nG05\nX9.0Y9.0\nM30\n";
    let image = read_drill(ours).unwrap();
    assert_eq!(image.function.as_deref(), Some("Plated,1,2,PTH"));
    assert_eq!(image.objects.len(), 3);
    assert_eq!(
        image.objects[0].attrs.function.as_deref(),
        Some("Plated,PTH,ViaDrill")
    );
    assert_eq!(
        image.objects[1].geometry,
        Geometry::Line {
            points: vec![at(3.0, 0.0), at(4.0, 0.0)],
            width: mm(1.0)
        }
    );
    // Inches without points: leading zeros kept, trailing ones left out; a canned slot and a repeat.
    let theirs = "M48\nINCH,LZ\nT01F200S100C0.0394\n%\nT01\nX01Y005\nX02Y00G85X025Y00\nR2X01\nM30\n";
    let image = read_drill(theirs).unwrap();
    let centers: Vec<Point2> = image
        .objects
        .iter()
        .filter_map(|o| match &o.geometry {
            Geometry::Disk { center, .. } => Some(*center),
            _ => None,
        })
        .collect();
    assert_eq!(centers, [at(25.4, 12.7), at(88.9, 0.0), at(114.3, 0.0)]);
}

fn code(result: Result<Image, ReadError>) -> &'static str {
    result.unwrap_err().code()
}

#[test]
fn what_is_no_fabrication_file_is_refused() {
    assert_eq!(code(read_gerber("hello*\n")), "gerber.syntax");
    assert_eq!(code(read_gerber("")), "gerber.not_gerber");
    assert_eq!(code(read_drill("G04 x*")), "gerber.not_drill");
    let bomb = "%FSLAX26Y26*%%MOMM*%%ADD10C,1*%D10*%SRX9000Y9000I1J1*%X0Y0D03*%SR*%M02*";
    assert_eq!(code(read_gerber(bomb)), "gerber.too_large");
}

/// The files of the reference board, as we wrote them: every layer reads completely, with its nets.
#[test]
fn the_fab_folder_of_a_board_reads_back() {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../spec/boards/sensor-node/fab"
    );
    let mut read = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        let image = match path.extension().and_then(|e| e.to_str()) {
            Some("gbr") => read_gerber(&std::fs::read_to_string(&path).unwrap()),
            Some("drl") => read_drill(&std::fs::read_to_string(&path).unwrap()),
            _ => continue,
        }
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        read += 1;
        assert!(image.skipped.is_empty(), "{name}: {:?}", image.skipped);
        assert!(image.function.is_some(), "{name}");
        if name.ends_with("F_Cu.gbr") {
            assert!(
                image
                    .objects
                    .iter()
                    .any(|o| o.attrs.net.as_deref() == Some("gnd"))
            );
            // Inside the 59 mm x 41 mm outline.
            let (min, max) = image.bounds().unwrap();
            assert!(
                max.x.0 - min.x.0 < 70_000_000 && max.y.0 - min.y.0 < 50_000_000,
                "{name}"
            );
        }
    }
    assert_eq!(read, 12);
}
