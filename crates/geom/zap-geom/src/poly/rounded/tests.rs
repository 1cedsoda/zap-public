use zap_base::num::{Angle, Nm, Point2};

use super::rounded;
use crate::poly::{ArcFit, Join, Shape, arc_points, circle_points};

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

const MM: i64 = 1_000_000;

#[test]
fn the_corners_of_a_rounded_outline_are_arcs_again() {
    let sharp = Shape::rect(at(0, 0), at(20 * MM, 10 * MM)).unwrap();
    let round = |s: Shape, by: i64| s.offset(Nm(by), Join::Round, Nm(1_000)).unwrap();
    let shape = round(round(sharp, -2 * MM), 2 * MM);
    let sides = rounded(shape.polygons()[0].outer().points());
    let arcs: Vec<_> = sides.iter().filter_map(|s| s.arc).collect();
    assert_eq!((sides.len(), arcs.len()), (8, 4), "{sides:#?}");
    for arc in arcs {
        assert!(arc.counterclockwise);
        assert!((arc.radius.0 - 2 * MM).abs() < 100, "{arc:?}");
    }
}

#[test]
fn a_circle_is_four_quarters_and_its_reverse_turns_the_other_way() {
    let mut ring = circle_points(at(MM, MM), Nm(3 * MM), Nm(1_000), ArcFit::Inscribed).unwrap();
    let sides = rounded(&ring);
    assert!(sides.iter().all(|s| s.arc.is_some_and(|a| a.counterclockwise)));
    assert!((4..=5).contains(&sides.len()), "{sides:#?}");
    ring.reverse();
    let back = rounded(&ring);
    assert!(back.iter().all(|s| s.arc.is_some_and(|a| !a.counterclockwise)));
}

#[test]
fn polygons_stay_polygons() {
    let octagon: Vec<Point2> = [
        (3, 1),
        (1, 3),
        (-1, 3),
        (-3, 1),
        (-3, -1),
        (-1, -3),
        (1, -3),
        (3, -1),
    ]
    .map(|(x, y)| at(x * MM, y * MM))
    .into();
    assert!(rounded(&octagon).iter().all(|s| s.arc.is_none()));
    let square = [at(0, 0), at(MM, 0), at(MM, MM), at(0, MM)];
    assert_eq!(rounded(&square).len(), 4);
}

#[test]
fn a_notch_with_a_round_end_keeps_its_straight_sides() {
    let mut ring = vec![at(0, 0), at(10 * MM, 0), at(10 * MM, 8 * MM)];
    // Into the board and out again, clockwise around (5, 5).
    ring.push(at(6 * MM, 8 * MM));
    let end = arc_points(
        at(5 * MM, 5 * MM),
        Nm(MM),
        Angle::ZERO,
        Angle(-180_000_000),
        Nm(1_000),
    );
    ring.extend(end.unwrap());
    ring.extend([at(4 * MM, 8 * MM), at(0, 8 * MM)]);
    let sides = rounded(&ring);
    let arcs: Vec<_> = sides.iter().filter_map(|s| s.arc).collect();
    assert_eq!((sides.len(), arcs.len()), (9, 2), "{sides:#?}");
    for arc in arcs {
        assert!(!arc.counterclockwise);
        assert!((arc.center.x.0 - 5 * MM).abs() < 100 && (arc.center.y.0 - 5 * MM).abs() < 100);
    }
}
