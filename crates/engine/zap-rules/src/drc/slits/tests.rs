use zap_base::num::{Nm, Point2};
use zap_geom::poly::{Shape, StrokeStyle, stroke};

use super::{FINE, joined, slits, width};

const LIMIT: Nm = Nm(100_000);

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000), Nm(y * 1_000))
}

/// A rectangle in micrometres.
fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Shape {
    Shape::rect(at(x0, y0), at(x1, y1)).unwrap()
}

fn line(points: &[Point2], width: i64) -> Shape {
    stroke(points, StrokeStyle::track(Nm(width * 1_000)), FINE).unwrap()
}

fn count(shapes: &[Shape]) -> usize {
    slits(&Shape::union_all(shapes), LIMIT, LIMIT).len()
}

#[test]
fn a_gap_between_two_pieces_is_found_below_the_limit() {
    let pair = |gap: i64| [rect(0, 0, 1_000, 1_000), rect(1_000 + gap, 0, 2_000 + gap, 1_000)];
    assert_eq!(count(&pair(98)), 1);
    assert_eq!(count(&pair(30)), 1);
    assert_eq!(count(&pair(100)), 0);
    assert_eq!(count(&pair(250)), 0);
    let whole = Shape::union_all(&pair(60));
    let found = slits(&whole, LIMIT, LIMIT);
    let size = width(&found[0], LIMIT).0;
    assert!((58_000..=60_000).contains(&size), "{size}");
}

#[test]
fn a_hole_is_found_and_a_hole_of_the_limit_is_not() {
    let ring = |d: i64| {
        rect(0, 0, 1_000, 1_000).difference(&Shape::circle(at(500, 500), Nm(d * 500), FINE).unwrap())
    };
    assert_eq!(count(&[ring(90)]), 1);
    assert_eq!(count(&[ring(110)]), 0);
}

#[test]
fn a_slot_that_ends_in_the_shape_counts_when_it_is_long() {
    let slot = |deep: i64| rect(0, 0, 3_000, 3_000).difference(&rect(1_500, 3_000 - deep, 1_550, 3_100));
    assert_eq!(count(&[slot(1_500)]), 1);
    assert_eq!(count(&[slot(400)]), 0);
}

#[test]
fn corners_and_wedges_are_no_gaps() {
    // Crossing lines, a bend, a line that leaves a pad at a small angle.
    assert_eq!(
        count(&[
            line(&[at(0, 0), at(3_000, 0)], 150),
            line(&[at(0, 0), at(3_000, 900)], 150)
        ]),
        0
    );
    assert_eq!(
        count(&[line(&[at(0, 0), at(2_000, 0), at(2_000, 2_000)], 150)]),
        0
    );
    assert_eq!(
        count(&[
            rect(0, 0, 1_000, 1_000),
            line(&[at(500, 500), at(3_000, 1_100)], 200)
        ]),
        0
    );
}

#[test]
fn a_shallow_bay_and_a_wedge_beside_a_gap_are_no_gaps() {
    let bay = Shape::polygon(&[
        at(0, 0),
        at(3_000, 0),
        at(3_000, 1_000),
        at(1_500, 980),
        at(0, 1_000),
    ]);
    assert_eq!(count(&[bay.unwrap()]), 0);
    // The gap is found alone, though lines cross at a small angle beside it.
    let beside = [
        rect(0, 0, 1_000, 1_000),
        rect(1_060, 0, 2_060, 1_000),
        line(&[at(1_000, 1_200), at(3_000, 1_200)], 100),
        line(&[at(1_000, 1_200), at(3_000, 1_700)], 100),
    ];
    assert_eq!(count(&beside), 1);
}

#[test]
fn a_pointed_hole_is_found() {
    let hole = Shape::polygon(&[at(500, 500), at(900, 500), at(900, 580)]).unwrap();
    assert_eq!(count(&[rect(0, 0, 1_500, 1_000).difference(&hole)]), 1);
}

#[test]
fn the_spokes_of_a_thermal_relief_leave_gaps_that_stay() {
    let pour = rect(-3_000, -3_000, 3_000, 3_000).difference(&rect(-750, -750, 750, 750));
    let relief = [
        pour,
        rect(-500, -500, 500, 500),
        rect(-800, -125, 800, 125),
        rect(-125, -800, 125, 800),
    ];
    assert_eq!(count(&relief), 0);
}

#[test]
fn sides_that_are_joined_beside_a_gap_are_one_piece() {
    // Two pads 60 um apart that a track around the gap joins, near to it and far from it.
    let pads = |around: i64| {
        Shape::union_all(&[
            rect(0, 0, 1_000, 700),
            rect(1_060, 0, 2_060, 700),
            line(
                &[
                    at(800, 600),
                    at(800, 700 + around),
                    at(1_300, 700 + around),
                    at(1_300, 600),
                ],
                150,
            ),
        ])
    };
    let is_joined = |whole: &Shape| {
        let found = slits(whole, LIMIT, Nm(500_000));
        assert_eq!(found.len(), 1);
        joined(whole, &found[0])
    };
    assert!(is_joined(&pads(300)));
    assert!(!is_joined(&pads(900)));
}
