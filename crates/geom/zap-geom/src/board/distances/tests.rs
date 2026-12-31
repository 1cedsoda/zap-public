use std::collections::BTreeSet;

use zap_base::num::{Nm, Point2};
use zap_model::ApartSpec;

use super::{Apart, Distances, Place, Surface, over_edge};
use crate::board::apart::Prepared;
use crate::poly::Shape;

const MM: i64 = 1_000_000;

/// In tenths of a millimetre.
fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * MM / 10), Nm(y * MM / 10))
}

fn rect(a: (i64, i64), b: (i64, i64)) -> Shape {
    Shape::rect(at(a.0, a.1), at(b.0, b.1)).expect("rect")
}

/// A board of 30 mm by 20 mm with a slot of the width `w` in its middle, 10 mm long.
fn slotted(w: i64) -> Shape {
    rect((0, 0), (300, 200)).difference(&rect((150 - w / 2, 50), (150 + w - w / 2, 150)))
}

fn pads() -> (Prepared, Prepared) {
    let left = Prepared::new(&rect((110, 95), (130, 105)));
    let right = Prepared::new(&rect((170, 95), (190, 105)));
    (left, right)
}

fn names(of: &[&str]) -> BTreeSet<String> {
    of.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn a_path_goes_around_a_slot() {
    let (left, right) = pads();
    let surface = Surface::of(&slotted(10), Nm(MM));
    let way = surface.way(&left, &right, 20 * MM).expect("a path");
    // From (13, 10.5) to the corners (14.5, 15) and (15.5, 15) and down to (17, 10.5).
    let leg = 4_743_416;
    let expected = 2 * leg + MM;
    // The corners of a filled board are rounded by less than half the width of the least slot.
    assert!((expected - way.length.0).abs() < 1_000_000, "{way:?}");
    assert!(way.length.0 <= expected + 10, "{way:?}");
    assert!(way.points.len() >= 4, "{way:?}");
    // The gap is 4 mm; a path is not found where it is not shorter than asked.
    assert_eq!(surface.way(&left, &right, 8 * MM), None);
    let back = surface.way(&right, &left, 20 * MM).expect("a path");
    assert!((back.length.0 - way.length.0).abs() <= 10, "{back:?}");
}

#[test]
fn a_slot_narrower_than_the_groove_does_not_count() {
    let (left, right) = pads();
    let narrow = Surface::of(&slotted(8), Nm(MM));
    let way = narrow.way(&left, &right, 20 * MM).expect("a path");
    assert_eq!(way.length, Nm(4 * MM));
    // One of exactly the width does.
    let just = Surface::of(&slotted(10), Nm(MM));
    assert!(just.way(&left, &right, 8 * MM).is_none());
}

#[test]
fn a_path_does_not_leave_the_board_at_a_notch() {
    // Open to the edge above, so the only way is around its lower end.
    let body = rect((0, 0), (300, 200)).difference(&rect((145, 50), (155, 200)));
    let (left, right) = pads();
    let surface = Surface::of(&body, Nm(MM));
    let way = surface.way(&left, &right, 30 * MM).expect("a path");
    assert!(way.points.iter().all(|p| p.y.0 <= 105 * MM / 10), "{way:?}");
    assert!(way.length > Nm(9 * MM), "{way:?}");
}

#[test]
fn reach_of_a_point_is_the_way_to_it() {
    let (left, _) = pads();
    let surface = Surface::of(&slotted(10), Nm(MM));
    let reach = surface.reach(&left, 9 * MM);
    // Beside the pad, and behind the slot though only 3 mm away.
    assert!(reach.is_within(at(140, 100), 2 * MM));
    assert!(!reach.is_within(at(140, 100), MM));
    assert!(!reach.is_within(at(160, 100), 9 * MM));
    assert!(reach.is_within(at(160, 155), 9 * MM));
}

#[test]
fn over_the_edge_the_height_of_the_board_counts() {
    let body = Prepared::new(&rect((0, 0), (300, 200)));
    let top = Prepared::new(&rect((280, 90), (290, 110)));
    let bottom = Prepared::new(&rect((270, 90), (280, 110)));
    let way = over_edge(&body, Nm(1_600_000), &top, &bottom, 10 * MM).expect("a path");
    assert_eq!(way.length, Nm(4_600_000));
    assert_eq!(over_edge(&body, Nm(1_600_000), &top, &bottom, 4_600_000), None);
}

#[test]
fn needs_hold_between_the_nets_they_name() {
    let barrier = ApartSpec {
        a: names(&["line", "neutral"]),
        b: None,
        inner: Nm(3 * MM),
        covered: Nm(3 * MM),
        bare: Nm(3 * MM),
        lead: Nm(3 * MM),
        creepage: Nm(5 * MM),
        groove: Nm(MM),
        ..ApartSpec::default()
    };
    let within = ApartSpec {
        a: names(&["line", "neutral"]),
        b: Some(names(&["line", "neutral"])),
        bare: Nm(MM),
        covered: Nm(MM / 2),
        lead: Nm(2 * MM),
        ..ApartSpec::default()
    };
    let d = Distances::flat(&[barrier, within], vec![0, 2, 4, 6]).expect("needs");
    let (line, neutral, other) = (
        d.group(Some("line")),
        d.group(Some("neutral")),
        d.group(Some("gnd")),
    );
    assert_eq!((line, other), (neutral, 0));
    assert_eq!(d.between(line, neutral), [1]);
    assert_eq!(d.between(line, other), [0]);
    assert_eq!(d.between(other, line), [0]);
    assert_eq!(d.between(other, other), [0usize; 0]);
    assert_eq!(d.widest(), Nm(5 * MM));
    // The larger one of the two pieces counts.
    assert_eq!(d.asked(1, Place::Covered, Place::Covered).straight, Nm(MM / 2));
    assert_eq!(d.asked(1, Place::Covered, Place::Pad).straight, Nm(2 * MM));
    let across = d.from_track(line, other, false, false);
    let expected = Apart {
        straight: Nm(3 * MM),
        surface: Nm(5 * MM),
        groove: Nm(MM),
    };
    assert_eq!(across, expected);
    // Inside there is no surface.
    assert_eq!(d.from_track(line, other, true, false).widest(), Nm(3 * MM));
    assert!(d.is_inside(2) && !d.is_inside(0) && !d.is_inside(6));
}
