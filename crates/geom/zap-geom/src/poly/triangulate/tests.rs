use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::simplify::Simplify;
use i_triangle::int::triangulatable::IntTriangulatable;
use i_triangle::int::unchecked::IntUncheckedTriangulatable;
use proptest::prelude::*;
use std::collections::BTreeMap;
use zap_base::num::{Nm, Point2};

use crate::poly::{Join, Location, Shape, Triangulation, stroke_track};

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn ccw(t: &Triangulation) -> bool {
    t.triangles.iter().all(|tri| {
        let [a, b, c] = tri.map(|i| t.points[i as usize]);
        Point2::orientation(a, b, c) == std::cmp::Ordering::Greater
    })
}

/// Whether the triangles cover `shape` exactly once and nothing else. They do if all turn left and their sides cancel
/// out but for the outline: then they wind once around each point inside and around none outside. A side counts by the
/// stretches between the corners on it, for a corner of one ring may lie on an edge of another, and a triangle beside it
/// may end there or not.
fn covers(t: &Triangulation, shape: &Shape) -> bool {
    let corners: Vec<Point2> = shape.rings().flat_map(|r| r.points()).copied().collect();
    let mut sides: BTreeMap<(Point2, Point2), i32> = BTreeMap::new();
    let mut add = |a: Point2, b: Point2, times: i32| {
        let (low, high) = (a.min(b), a.max(b));
        let is_on = |c: &Point2| {
            (low..=high).contains(c) && Point2::orientation(a, b, *c) == std::cmp::Ordering::Equal
        };
        let mut stops: Vec<Point2> = corners.iter().copied().filter(is_on).chain([a, b]).collect();
        stops.sort();
        stops.dedup();
        for stretch in stops.windows(2) {
            *sides.entry((stretch[0], stretch[1])).or_default() += if a < b { times } else { -times };
        }
    };
    for tri in &t.triangles {
        let [a, b, c] = tri.map(|i| t.points[i as usize]);
        for (a, b) in [(a, b), (b, c), (c, a)] {
            add(a, b, 1);
        }
    }
    for ring in shape.rings().map(|r| r.points()) {
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            add(*a, *b, -1);
        }
    }
    ccw(t) && sides.values().all(|times| *times == 0)
}

#[test]
fn a_gap_an_overlap_and_a_turned_triangle_are_no_cover() {
    let outer = Shape::rect(p(0, 0), p(1_000, 1_000)).unwrap();
    let shape = outer.difference(&Shape::rect(p(300, 300), p(600, 600)).unwrap());
    let good = shape.triangulate();
    assert!(covers(&good, &shape));
    assert!(!covers(&good, &outer));
    let mut gap = good.clone();
    let taken = gap.triangles.pop().unwrap();
    assert!(!covers(&gap, &shape));
    let mut overlap = good.clone();
    overlap.triangles.push(taken);
    assert!(!covers(&overlap, &shape));
    let mut turned = good;
    turned.triangles[0].swap(0, 1);
    assert!(!covers(&turned, &shape));
}

#[test]
fn square_is_two_triangles() {
    let s = Shape::rect(p(0, 0), p(10, 10)).unwrap();
    let t = s.triangulate();
    assert_eq!(t.points.len(), 4);
    assert_eq!(t.triangles.len(), 2);
    assert_eq!(t.double_area(), s.double_area());
    assert!(ccw(&t));
}

#[test]
fn holes_and_pieces_are_covered_exactly() {
    let outer = Shape::rect(p(0, 0), p(1_000, 1_000)).unwrap();
    let hole = Shape::circle(p(400, 500), Nm(200), Nm(5)).unwrap();
    let other = Shape::rect(p(2_000, 0), p(2_500, 300)).unwrap();
    let s = outer.difference(&hole).union(&other);
    let t = s.triangulate();
    assert_eq!(t.double_area(), s.double_area());
    assert!(ccw(&t));
    // Only the shape's own vertices.
    let vertices: usize = s.rings().map(|r| r.points().len()).sum();
    assert_eq!(t.points.len(), vertices);
    // No triangle centroid falls into the hole.
    for tri in &t.triangles {
        let [a, b, c] = tri.map(|i| t.points[i as usize]);
        let m = p((a.x.0 + b.x.0 + c.x.0) / 3, (a.y.0 + b.y.0 + c.y.0) / 3);
        assert_ne!(hole.locate(m), Location::Inside);
    }
}

#[test]
fn deterministic_and_empty() {
    let s = Shape::circle(p(-5_000, 7_000), Nm(3_000), Nm(10)).unwrap();
    assert_eq!(s.triangulate(), s.clone().triangulate());
    assert!(Shape::empty().triangulate().triangles.is_empty());
}

/// Boxes, discs and strokes put on and cut out one after another, some of it grown or shrunk: every way shapes are made.
fn wild() -> impl Strategy<Value = Shape> {
    let at = || (0_i64..60, 0_i64..60).prop_map(|(x, y)| p(x * 100_003, y * 100_019));
    let piece = prop_oneof![
        (at(), at()).prop_map(|(a, b)| Shape::rect(a, b).unwrap()),
        (at(), 1_i64..9).prop_map(|(a, r)| Shape::circle(a, Nm(r * 90_001), Nm(5_000)).unwrap()),
        prop::collection::vec(at(), 2..6).prop_map(|way| stroke_track(&way, Nm(250_000), Nm(5_000)).unwrap()),
    ];
    let step = (piece, any::<bool>(), 0..5_u8);
    prop::collection::vec(step, 1..14).prop_map(|steps| {
        steps
            .into_iter()
            .fold(Shape::empty(), |shape, (piece, cut, then)| {
                let shape = if cut {
                    shape.difference(&piece)
                } else {
                    shape.union(&piece)
                };
                match then {
                    0 => shape.offset(Nm(70_001), Join::Round, Nm(5_000)).unwrap(),
                    1 => shape.offset(Nm(-70_001), Join::Round, Nm(5_000)).unwrap(),
                    _ => shape,
                }
            })
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]
    /// Cleaning a shape up changes nothing, and its triangles cover it exactly. They need not be those the engine makes
    /// after cleaning: it splits a triangle where the corner of another ring touches its side.
    #[test]
    fn a_shape_is_what_the_engine_makes_of_it(shape in wild()) {
        let int = shape.to_int();
        if let Some(as_it_has) = shape.as_the_engine_has_it() {
            prop_assert_eq!(int.simplify(FillRule::NonZero, Default::default()), as_it_has.clone());
            prop_assert!(int.triangulate().points() == as_it_has.uncheck_triangulate().points());
        }
        prop_assert!(covers(&shape.triangulate(), &shape));
        prop_assert_eq!(shape.union(&Shape::empty()), Shape::union_all([&shape]));
    }
}
