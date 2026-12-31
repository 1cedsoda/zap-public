use zap_base::num::{Nm, Point2};
use zap_geom::poly::{Shape, width_issues};

use super::{Boundary, Through, around_a_disc, may_be_narrow};

const LIMIT: Nm = Nm(100_000);
const TOLERANCE: Nm = Nm(5_000);

fn polygon(points: &[(i64, i64)]) -> Shape {
    let points: Vec<Point2> = points
        .iter()
        .map(|(x, y)| Point2::new(Nm(x * 1_000), Nm(y * 1_000)))
        .collect();
    Shape::polygon(&points).unwrap()
}

fn count(shape: &Shape, through: Through) -> usize {
    let boundary = Boundary::of(shape.rings());
    boundary.narrow(LIMIT, around_a_disc(LIMIT), 1e6, through).len()
}

#[test]
fn a_neck_is_through_the_shape_and_a_slot_outside_of_it() {
    let neck = polygon(&[
        (0, 0),
        (1_000, 0),
        (1_000, 480),
        (2_000, 480),
        (2_000, 0),
        (3_000, 0),
        (3_000, 1_000),
        (2_000, 1_000),
        (2_000, 560),
        (1_000, 560),
        (1_000, 1_000),
        (0, 1_000),
    ]);
    assert!(count(&neck, Through::Shape) > 0);
    assert_eq!(count(&neck, Through::Outside), 0);
    let slot = polygon(&[
        (0, 0),
        (3_000, 0),
        (3_000, 2_000),
        (1_540, 2_000),
        (1_540, 500),
        (1_460, 500),
        (1_460, 2_000),
        (0, 2_000),
    ]);
    assert!(count(&slot, Through::Outside) > 0);
    assert_eq!(count(&slot, Through::Shape), 0);
}

/// Two long edges that nearly meet are close there, and close as well far from the corner.
#[test]
fn a_wedge_counts_where_its_sides_are_far_apart_along_the_boundary() {
    let blunt = |wide: i64| polygon(&[(0, 0), (20, 0), (wide, 2_000), (0, 2_000)]);
    assert!(count(&blunt(60), Through::Shape) > 0);
    // At the corner of 45° is only a spur.
    assert_eq!(count(&blunt(2_000), Through::Shape), 0);
}

struct Rng(u64);

impl Rng {
    fn up_to(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as i64
    }
}

/// What is not doubted has to be wide enough by the shrink that decides it.
#[test]
fn nothing_that_shrinks_apart_is_passed_over() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut narrow, mut passed) = (0, 0);
    for _ in 0..3_000 {
        let pieces: Vec<Shape> = (0..2 + rng.up_to(4))
            .map(|_| {
                let (x, y) = (rng.up_to(3_000), rng.up_to(3_000));
                let mut at = || (x + rng.up_to(3_000), y + rng.up_to(3_000));
                let corners = [at(), at(), at(), at()];
                polygon(&corners)
            })
            .collect();
        for piece in Shape::union_all(&pieces).polygons() {
            let issues = width_issues(&Shape::from_polygon(piece.clone()), LIMIT, TOLERANCE).unwrap();
            let doubted = may_be_narrow(piece, LIMIT);
            assert!(doubted || issues.is_empty(), "{piece:?}: {issues:?}");
            narrow += usize::from(!issues.is_empty());
            passed += usize::from(!doubted);
        }
    }
    assert!(narrow > 500 && passed > 100, "{narrow} narrow, {passed} passed");
}
