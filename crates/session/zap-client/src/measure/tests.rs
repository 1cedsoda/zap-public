use zap_scene::{Cap, Circle, PickId, Polyline};

use super::*;

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
}

fn mm(v: i64) -> Nm {
    Nm(v * 1_000_000)
}

fn hole(x: i64, y: i64, radius: i64) -> Feature {
    Feature::Round {
        center: at(x, y),
        radius: mm(radius),
    }
}

#[test]
fn two_holes_are_apart_by_their_middles_and_their_edges() {
    let of = between(hole(0, 0, 1), hole(3, 4, 2)).measured;
    assert_eq!(of.distance, Some(mm(5)));
    assert_eq!(of.step, Some((mm(3), mm(4))));
    assert_eq!(of.gap, Some(mm(2)));
    assert_eq!(between(hole(0, 0, 1), hole(2, 0, 2)).measured.gap, Some(mm(-1)));
}

#[test]
fn edges_have_a_distance_or_an_angle() {
    let floor = Feature::Edge(at(0, 0), at(10, 0));
    let parallel = between(floor, Feature::Edge(at(2, 3), at(5, 3))).measured;
    assert_eq!((parallel.distance, parallel.angle), (Some(mm(3)), None));
    let slope = between(floor, Feature::Edge(at(0, 1), at(4, 5))).measured;
    assert_eq!((slope.distance, slope.angle), (Some(mm(1)), Some(45_000_000)));
    let across = between(floor, Feature::Edge(at(5, -5), at(5, 5))).measured;
    assert_eq!((across.distance, across.angle), (Some(Nm(0)), Some(90_000_000)));
    // To the side of an edge the way goes straight to it, past its end to the end.
    let beside = |p| between(Feature::Point(p), floor);
    assert_eq!(beside(at(4, 2)).line, (at(4, 2), at(4, 0)));
    assert_eq!(beside(at(13, 4)).measured.distance, Some(mm(5)));
}

#[test]
fn a_feature_alone_says_its_own_size() {
    assert_eq!(alone(Feature::Point(at(1, 1))), None);
    let circle = alone(hole(5, 5, 2)).map(|m| (m.measured.radius, m.line));
    assert_eq!(circle, Some((Some(mm(2)), (at(3, 5), at(7, 5)))));
    let edge = alone(Feature::Edge(at(0, 0), at(0, 7))).and_then(|m| m.measured.length);
    assert_eq!(edge, Some(mm(7)));
}

#[test]
fn a_click_takes_a_feature_and_the_next_one_pins_the_measurement() {
    let (view, other) = (ViewKey::Board, ViewKey::root_sheet());
    let mut of = Measuring::default();
    of.point(&view, Some(hole(0, 0, 1)));
    assert_eq!(of.live(&view).and_then(|m| m.measured.radius), Some(mm(1)));
    of.click(&view, hole(0, 0, 1));
    assert!(of.pinned(&view).is_empty());
    of.point(&view, Some(Feature::Point(at(9, 0))));
    assert_eq!(of.live(&view).and_then(|m| m.measured.distance), Some(mm(9)));
    assert_eq!(of.live(&other), None);
    of.click(&view, Feature::Point(at(9, 0)));
    of.click(&view, hole(4, 4, 1));
    of.click(&view, hole(4, 4, 1));
    let pinned = of
        .pinned(&view)
        .iter()
        .map(|m| (m.measured.distance, m.measured.radius));
    assert_eq!(
        pinned.collect::<Vec<_>>(),
        [(Some(mm(9)), None), (None, Some(mm(1)))]
    );
    // Escape first lets go of what was clicked, then of what is pinned.
    of.click(&view, hole(4, 4, 1));
    assert!(of.cancel());
    assert_eq!(of.pinned(&view).len(), 2);
    assert!(of.cancel());
    assert!(!of.cancel());
}

#[test]
fn corners_go_before_edges_and_edges_before_what_they_are_part_of() {
    let track = Item::new(Polyline {
        points: vec![at(0, 0), at(10, 0), at(10, 5)],
        width: mm(1),
        cap: Cap::Round,
        closed: false,
    })
    .with_pick(PickId(1));
    let near = Nm(300_000);
    let found = |x: i64, y: i64| feature_of(&track, Point2::new(Nm(x), Nm(y)), near);
    assert_eq!(found(9_900_000, 100_000), Some(Feature::Point(at(10, 0))));
    assert_eq!(
        found(5_000_000, 200_000),
        Some(Feature::Edge(at(0, 0), at(10, 0)))
    );
    let pad = Item::new(Circle {
        center: at(2, 2),
        radius: mm(1),
    });
    assert_eq!(feature_of(&pad, at(2, 2), near), Some(hole(2, 2, 1)));
}
