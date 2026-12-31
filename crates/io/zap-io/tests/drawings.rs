// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Files written by another program against points computed by other libraries (`fixtures/drawings/make.py`): our curves
//! run through every reference point, and nowhere else.

use std::path::Path;

use zap_base::num::{Nm, Point2};
use zap_geom::drawing::{Drawing, Pick, Size};
use zap_geom::value::{Curve, Drawn};
use zap_io::drawing::read;

type P = (f64, f64);

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/drawings")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn drawing(name: &str) -> Drawing {
    read(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {}", e.message()))
}

/// The reference curves of a layer, in nanometres.
fn reference(name: &str, layer: &str) -> Vec<Vec<P>> {
    let text = String::from_utf8(fixture(name)).unwrap();
    let mut curves: Vec<Vec<P>> = Vec::new();
    let mut fresh = true;
    for line in text.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let [on, x, y] = words[..] else {
            fresh = true;
            continue;
        };
        if on != layer && !layer.is_empty() {
            continue;
        }
        if std::mem::take(&mut fresh) || curves.is_empty() {
            curves.push(Vec::new());
        }
        let nm = |s: &str| s.parse::<f64>().unwrap() * 1e6;
        curves.last_mut().unwrap().push((nm(x), nm(y)));
    }
    assert!(!curves.is_empty(), "{name} has no layer {layer}");
    curves
}

fn chords(curves: &[Curve]) -> Vec<Vec<P>> {
    let p = |p: &Point2| (p.x.0 as f64, p.y.0 as f64);
    curves
        .iter()
        .map(|c| c.flatten().unwrap().iter().map(p).collect())
        .collect()
}

/// The largest distance from a point of `a` to the lines of `b`, and that point.
fn deviation(a: &[Vec<P>], b: &[Vec<P>]) -> (f64, P) {
    let gap = |p: P, (q, r): (P, P)| {
        let (dx, dy) = (r.0 - q.0, r.1 - q.1);
        let square = dx * dx + dy * dy;
        let t = if square > 0.0 {
            (((p.0 - q.0) * dx + (p.1 - q.1) * dy) / square).clamp(0.0, 1.0)
        } else {
            0.0
        };
        (p.0 - q.0 - dx * t).hypot(p.1 - q.1 - dy * t)
    };
    let to_all = |p: &P| {
        let pairs = b.iter().flat_map(|c| c.windows(2));
        pairs.map(|w| gap(*p, (w[0], w[1]))).fold(f64::INFINITY, f64::min)
    };
    let all = a.iter().flatten().map(|p| (to_all(p), *p));
    all.fold((0.0, (0.0, 0.0)), |a, b| if b.0 > a.0 { b } else { a })
}

/// Our chords are 1 µm from the curve at most and rounded to a nanometre; the reference has `chord` of its own.
fn same_curves(ours: &Drawn, reference: &[Vec<P>], chord: f64) {
    let ours = chords(ours.curves());
    let (missing, at) = deviation(reference, &ours);
    assert!(
        missing <= 1_004.0,
        "the reference point {at:?} is {missing} nm away from our curves"
    );
    let (extra, at) = deviation(&ours, reference);
    assert!(
        extra <= chord,
        "our point {at:?} is {extra} nm away from the reference"
    );
}

fn notes(drawing: &Drawing) -> Vec<&str> {
    drawing.notes.iter().map(|n| n.text.as_str()).collect()
}
fn layer<'p>(name: &'p str) -> Pick<'p> {
    Pick {
        layer: Some(name),
        ..Pick::default()
    }
}

#[test]
fn a_dxf_outline_equals_the_reference() {
    for file in ["enclosure.dxf", "enclosure-binary.dxf"] {
        let drawing = drawing(file);
        assert_eq!(drawing.unit, Some(1e6));
        for name in ["BOARD", "KEEPOUT", "ART"] {
            let drawn = drawing.shape(&layer(name)).unwrap();
            same_curves(&drawn, &reference("enclosure.dxf.ref", name), 5_100.0);
        }
        // Outline, slot, ellipse, spline, four holes, a pair of them.
        let board = drawing.shape(&layer("board")).unwrap();
        assert_eq!(board.curves().len(), 10);
        assert_eq!(board.closed().unwrap().outlines().len(), 10);
        assert!(!board.is_painted());
        // The pieces of the outline are exact: 60 mm by 40 mm less the notch, corners with arcs of 3 mm.
        let mm = |x: i64, y: i64| Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000));
        let outline = board.closed().unwrap().outlines()[0].clone();
        let ends: Vec<Point2> = outline
            .segments()
            .iter()
            .map(zap_base::abi::Segment::end)
            .collect();
        for corner in [
            (57, 0),
            (60, 3),
            (60, 37),
            (57, 40),
            (3, 40),
            (0, 37),
            (0, 3),
            (3, 0),
            (25, 5),
            (40, 5),
        ] {
            assert!(
                ends.contains(&mm(corner.0, corner.1)),
                "{corner:?} is no corner of {ends:?}"
            );
        }
        assert_eq!(ends.len(), 12);
        // Hidden layers are read only by name, and texts are named as left out.
        assert!(drawing.shape(&layer("OFF")).is_ok());
        assert_eq!(drawing.shape(&Pick::default()).unwrap().curves().len(), 15);
        assert_eq!(notes(&drawing), ["texts are left out"]);
        assert_eq!(drawing.blocks.len(), 2);
    }
}

#[test]
fn the_unit_of_the_file_counts_unless_another_is_given() {
    let drawing = drawing("inches.dxf");
    assert_eq!(drawing.unit, Some(25.4e6));
    let drawn = drawing.shape(&Pick::default()).unwrap();
    same_curves(&drawn, &reference("inches.dxf.ref", ""), 5_100.0 * 25.4);
    let box_of = |size| {
        let pick = Pick {
            size,
            ..Pick::default()
        };
        drawing.shape(&pick).unwrap().closed().unwrap().bbox().unwrap()
    };
    let b = box_of(Size::Own);
    assert_eq!((b.min.x.0, b.max.x.0, b.max.y.0), (0, 63_500_000, 25_400_000));
    let b = box_of(Size::Unit(1e6));
    assert_eq!((b.max.x.0, b.max.y.0), (2_500_000, 1_000_000));
    // 2.5 by 1 into 10 mm by 10 mm: the width decides.
    let b = box_of(Size::Fit(Nm(10_000_000), Nm(10_000_000)));
    assert_eq!(
        (b.min.x.0, b.min.y.0, b.max.x.0, b.max.y.0),
        (0, 0, 10_000_000, 4_000_000)
    );
}

#[test]
fn an_svg_logo_equals_the_reference() {
    let drawing = drawing("logo.svg");
    // 192 units are 48 mm.
    assert_eq!(drawing.unit, Some(250_000.0));
    let drawn = drawing.shape(&Pick::default()).unwrap();
    same_curves(&drawn, &reference("logo.svg.ref", ""), 16_000.0);
    let mean = "lines under a transform that is not uniform have their mean width (3×)";
    assert_eq!(
        notes(&drawing),
        [mean, "texts are left out; turn them into paths"]
    );
    // A group by its id and by its label.
    let badge = drawing.shape(&layer("badge")).unwrap();
    assert_eq!(badge, drawing.shape(&layer("Badge")).unwrap());
    // The ring and the bolt, painted: a disk of 9 mm less one of 7.5 mm, and a polygon of 260 square units.
    let area = badge.painted().unwrap().area().unwrap().to_f64() / 1e12;
    let bolt = 0.0625
        * shoelace(&[
            (6., -24.),
            (-14., 4.),
            (-1., 4.),
            (-6., 24.),
            (14., -4.),
            (1., -4.),
        ]);
    let ring = std::f64::consts::PI * (81.0 - 56.25);
    assert!((area - ring - bolt).abs() < 0.03, "{area} is not {ring} + {bolt}");
    // Hidden things can be asked for by the name of what hides them.
    assert!(drawing.shape(&layer("hidden")).is_ok());
}

fn shoelace(points: &[P]) -> f64 {
    let next = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(next)
        .map(|(a, b)| a.0 * b.1 - a.1 * b.0)
        .sum::<f64>()
        .abs()
        / 2.0
}
