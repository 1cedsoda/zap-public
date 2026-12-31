use zap_base::num::{Nm, Point2};

use crate::poly::{BoolOp, Shape};

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn square(x: i64, y: i64, size: i64) -> Shape {
    Shape::rect(p(x, y), p(x + size, y + size)).unwrap()
}

#[test]
fn areas_of_overlapping_squares() {
    let a = square(0, 0, 10);
    let b = square(5, 5, 10);
    assert_eq!(a.union(&b).area(), 175);
    assert_eq!(a.intersection(&b).area(), 25);
    assert_eq!(a.difference(&b).area(), 75);
    assert_eq!(b.difference(&a).area(), 75);
    assert_eq!(a.xor(&b).area(), 150);
    assert_eq!(a.boolean(&b, BoolOp::Xor), a.xor(&b));
}

#[test]
fn commutative_results_are_equal_values() {
    let a = square(0, 0, 10);
    let b = square(5, 5, 10);
    assert_eq!(a.union(&b), b.union(&a));
    assert_eq!(a.intersection(&b), b.intersection(&a));
    assert_eq!(a.xor(&b), b.xor(&a));
}

#[test]
fn disjoint_union_keeps_pieces_and_empty_intersection() {
    let a = square(0, 0, 10);
    let b = square(20, 0, 10);
    let u = a.union(&b);
    assert_eq!(u.polygons().len(), 2);
    assert_eq!(u.area(), 200);
    assert!(a.intersection(&b).is_empty());
    assert!(!a.overlaps(&b));
    // Sharing only an edge is no overlap.
    assert!(!a.overlaps(&square(10, 0, 10)));
}

#[test]
fn difference_makes_a_hole() {
    let outer = square(0, 0, 10);
    let inner = square(3, 3, 4);
    let ring = outer.difference(&inner);
    assert_eq!(ring.area(), 84);
    assert_eq!(ring.polygons().len(), 1);
    assert_eq!(ring.polygons()[0].holes().len(), 1);
    assert_eq!(ring.union(&inner), outer);
}

#[test]
fn union_all_is_order_independent() {
    let shapes = [
        square(0, 0, 10),
        square(5, 5, 10),
        square(30, 0, 3),
        square(8, -4, 6),
    ];
    let forward = Shape::union_all(&shapes);
    let reversed = Shape::union_all(shapes.iter().rev());
    let folded = shapes.iter().fold(Shape::empty(), |acc, s| acc.union(s));
    assert_eq!(forward, reversed);
    assert_eq!(forward, folded);
    assert!(Shape::union_all(&[] as &[Shape]).is_empty());
}

#[test]
fn deterministic() {
    let a = Shape::polygon(&[p(0, 0), p(1_000_003, 17), p(500_000, 900_001)]).unwrap();
    let b = Shape::polygon(&[p(250_000, -100), p(800_000, 400_000), p(100, 600_000)]).unwrap();
    let first = a.xor(&b);
    let second = a.xor(&b);
    assert_eq!(first, second);
    // Intersection vertices are rounded to whole nanometers, so inclusion-exclusion holds up to rounding
    // along the edges (about 1 nm times the edge length).
    let defect = a.union(&b).area() - (a.area() + b.area() - a.intersection(&b).area());
    assert!(defect.abs() < 4_000_000, "defect {defect}");
}
