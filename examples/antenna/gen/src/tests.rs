use zap_guest::num::Point2;
use zap_guest::{Decode, Region, Segment};

use super::*;

fn mm(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
}

fn milli(value: i128) -> Quantity {
    Quantity::point(Bound::Exact(Rational::new(value, 1_000_000).unwrap()))
}

fn stackup() -> Stackup {
    let copper = || StackLayer::copper { weight: milli(35) };
    let sheet = |thickness| StackLayer::prepreg {
        name: "7628".to_owned(),
        thickness: milli(thickness),
        er: Quantity::point(Bound::Exact(Rational::new(44, 10).unwrap())),
    };
    Stackup {
        layers: vec![
            copper(),
            sheet(210),
            copper(),
            sheet(1065),
            copper(),
            sheet(210),
            copper(),
        ],
        finish: Finish::Enig,
        flex: false,
        build_up: 0,
    }
}

fn line(points: &[Point2]) -> Curve {
    Curve::polyline(points, false).unwrap()
}

fn antenna(f0: i64, path: Curve, pitch: i128) -> Result<Fragment, String> {
    MeanderAntenna(
        Quantity::point(f0),
        path,
        milli(500),
        milli(pitch),
        milli(8000),
        stackup(),
    )
}

fn out(fragment: &Fragment, name: &str) -> f64 {
    let quantity = Quantity::decode(&fragment.outs[name]).unwrap();
    quantity.value().unwrap().to_f64()
}

fn region(fragment: &Fragment, fact: usize, field: &str) -> Region {
    Region::decode(&fragment.facts[fact].fields[field]).unwrap()
}

fn area2(region: &Region) -> i128 {
    let ring: Vec<Point2> = region.0[0].segments.iter().map(Segment::end).collect();
    Point2::ring_area2(&ring).unwrap()
}

#[test]
fn the_estimate_meets_the_frequency() {
    for f0 in [2_450_000_000i64, 2_402_000_000, 1_800_000_000] {
        let antenna = antenna(f0, line(&[mm(0, 0), mm(14, 0)]), 1500).unwrap();
        let error = (out(&antenna, "f_est") / f0 as f64 - 1.0).abs();
        assert!(error < 0.02, "{f0}: {error}");
    }
}

#[test]
fn a_quarter_wave_of_path_needs_no_turns() {
    // 18.7 mm at 2.45 GHz with the mean permittivity of the half spaces.
    let antenna = antenna(2_450_000_000, line(&[mm(0, 0), mm(25, 0)]), 1500).unwrap();
    assert!(out(&antenna, "depth").abs() < 1e-12);
    // Too long is said, not hidden.
    assert!(out(&antenna, "f_est") < 2_000_000_000.0);
    assert_eq!(region(&antenna, 0, "shape").0[0].segments.len(), 4);
}

#[test]
fn copper_has_the_area_of_its_line() {
    let antenna = antenna(2_450_000_000, line(&[mm(0, 0), mm(12, 0)]), 1500).unwrap();
    let copper = region(&antenna, 0, "shape");
    // Every corner outside is one inside: the area is length times width, and positive, so counter-clockwise.
    let expected = out(&antenna, "length") * 1e9 * 500_000.0;
    let area = area2(&copper) as f64 / 2.0;
    assert!((area / expected - 1.0).abs() < 1e-6, "{area} {expected}");
    assert!(area2(&region(&antenna, 1, "area")) > 0);
    assert_eq!(
        Vec::<Layer>::decode(&antenna.facts[1].fields["on"]).unwrap(),
        [Layer::inner(1), Layer::inner(2), Layer::bottom]
    );
}

#[test]
fn the_meander_follows_a_bend() {
    let mut path = line(&[mm(0, 0), mm(4, 0)]);
    path.segments.push(Segment::Arc {
        end: mm(12, 8),
        center: mm(4, 8),
        ccw: true,
    });
    let antenna = antenna(2_450_000_000, path, 1500).unwrap();
    let ends: Vec<Point2> = region(&antenna, 0, "shape").0[0]
        .segments
        .iter()
        .map(Segment::end)
        .collect();
    assert!(
        ends.iter().any(|p| p.y > mm(0, 7).y),
        "reaches the end of the arc"
    );
}

#[test]
fn what_cannot_be_drawn_is_said() {
    let message = |path, pitch| antenna(2_450_000_000, path, pitch).unwrap_err();
    assert!(message(line(&[mm(0, 0), mm(14, 0)]), 900).contains("`pitch`"));
    assert!(message(line(&[mm(0, 0), mm(2, 0)]), 1500).contains("shorter"));
    let hairpin = line(&[mm(0, 0), mm(6, 0), mm(6, 1), mm(0, 1)]);
    assert!(message(hairpin, 1500).contains("crosses itself"));
    let mut closed = line(&[mm(0, 0), mm(14, 0), mm(0, 0)]);
    closed.closed = true;
    assert!(message(closed, 1500).contains("open"));
}
