use zap_base::num::{Angle, Nm, Point2};

use crate::sketch::anchor::AnchorFailure;
use crate::sketch::derived::{intersect, nearest, offset, project};
use crate::sketch::entity::{Arc, Circle, Ellipse, Entity, Point, Rect, RoundRect, Segment};
use crate::sketch::value::{Dir, Line};

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

fn deg(d: i64) -> Angle {
    Angle(d * 1_000_000)
}

fn seg(a: Point2, b: Point2) -> Entity {
    Entity::Segment(Segment::new(a, b))
}

fn circle(c: Point2, r: i64) -> Entity {
    Entity::Circle(Circle {
        center: c,
        radius: Nm(r),
    })
}

fn hline(y: i64) -> Entity {
    Entity::Line(Line {
        through: p(0, y),
        dir: Dir::EAST,
    })
}

#[test]
fn crossing_segments_meet_exactly() {
    let a = seg(p(0, 0), p(10, 10));
    let b = seg(p(0, 10), p(10, 0));
    assert_eq!(intersect(&a, &b), Ok(vec![p(5, 5)]));
    assert_eq!(intersect(&a, &seg(p(20, 0), p(30, 5))), Ok(vec![]));
    assert_eq!(
        intersect(&a, &seg(p(1, 1), p(9, 9))),
        Ok(vec![]),
        "collinear overlap is not a point"
    );
}

#[test]
fn rational_intersections_round_half_away_from_zero() {
    // x = 1/2 at y = 1/2: both round away from zero.
    let a = seg(p(0, 0), p(1, 1));
    let b = seg(p(0, 1), p(1, 0));
    assert_eq!(intersect(&a, &b), Ok(vec![p(1, 1)]));
}

#[test]
fn lines_and_circles() {
    let c = circle(p(0, 0), 5);
    assert_eq!(intersect(&hline(0), &c), Ok(vec![p(-5, 0), p(5, 0)]));
    assert_eq!(intersect(&hline(3), &c), Ok(vec![p(-4, 3), p(4, 3)]));
    assert_eq!(
        intersect(&hline(5), &c),
        Ok(vec![p(0, 5)]),
        "tangent, detected exactly"
    );
    assert_eq!(intersect(&hline(6), &c), Ok(vec![]));
    let quarter = Entity::Arc(Arc {
        center: p(0, 0),
        radius: Nm(5),
        start: deg(0),
        sweep: deg(90),
    });
    assert_eq!(intersect(&hline(3), &quarter), Ok(vec![p(4, 3)]));
}

#[test]
fn circles() {
    assert_eq!(
        intersect(&circle(p(0, 0), 3), &circle(p(5, 0), 2)),
        Ok(vec![p(3, 0)])
    );
    assert_eq!(
        intersect(&circle(p(0, 0), 5), &circle(p(8, 0), 5)),
        Ok(vec![p(4, -3), p(4, 3)])
    );
    assert_eq!(
        intersect(&circle(p(0, 0), 5), &circle(p(2, 0), 3)),
        Ok(vec![p(5, 0)]),
        "internally tangent"
    );
    assert_eq!(intersect(&circle(p(0, 0), 5), &circle(p(0, 0), 3)), Ok(vec![]));
}

#[test]
fn outlines_are_split_into_pieces() {
    let r = Entity::Rect(Rect::new(p(0, 0), Nm(10), Nm(4)));
    assert_eq!(
        intersect(&r, &seg(p(0, -10), p(0, 10))),
        Ok(vec![p(0, -2), p(0, 2)])
    );
    let rr = Entity::RoundRect(RoundRect {
        rect: Rect::new(p(0, 0), Nm(10), Nm(4)),
        radius: Nm(1),
    });
    assert_eq!(intersect(&rr, &hline(0)), Ok(vec![p(-5, 0), p(5, 0)]));
}

#[test]
fn points_intersect_what_they_lie_on() {
    let on = Entity::Point(Point { at: p(3, 3) });
    assert_eq!(intersect(&on, &seg(p(0, 0), p(10, 10))), Ok(vec![p(3, 3)]));
    assert_eq!(intersect(&seg(p(0, 0), p(10, 0)), &on), Ok(vec![]));
}

#[test]
fn ellipses_are_not_intersected() {
    let e = Entity::Ellipse(Ellipse {
        center: p(0, 0),
        rx: Nm(5),
        ry: Nm(3),
        rotation: deg(0),
    });
    assert_eq!(intersect(&e, &hline(0)), Err(AnchorFailure::Unsupported));
}

#[test]
fn projection_uses_the_carrier() {
    assert_eq!(project(p(3, 7), &hline(0)), Ok(p(3, 0)));
    assert_eq!(project(p(20, 5), &seg(p(0, 0), p(10, 0))), Ok(p(20, 0)));
    assert_eq!(project(p(1, 7), &seg(p(0, 0), p(4, 4))), Ok(p(4, 4)));
    assert_eq!(project(p(6, 8), &circle(p(0, 0), 5)), Ok(p(3, 4)));
    assert_eq!(
        project(p(0, 0), &circle(p(0, 0), 5)),
        Err(AnchorFailure::Degenerate)
    );
}

#[test]
fn nearest_clamps_to_the_outline() {
    assert_eq!(nearest(p(20, 5), &seg(p(0, 0), p(10, 0))), Ok(p(10, 0)));
    assert_eq!(nearest(p(10, 0), &circle(p(0, 0), 5)), Ok(p(5, 0)));
    let quarter = Entity::Arc(Arc {
        center: p(0, 0),
        radius: Nm(5),
        start: deg(0),
        sweep: deg(90),
    });
    assert_eq!(nearest(p(-10, -1), &quarter), Ok(p(0, 5)));
    let r = Entity::Rect(Rect::new(p(0, 0), Nm(10), Nm(4)));
    assert_eq!(
        nearest(p(1, 0), &r),
        Ok(p(1, -2)),
        "equally near edges: the smaller point by (x, y)"
    );
}

#[test]
fn offsets() {
    assert_eq!(offset(&seg(p(0, 0), p(10, 0)), Nm(2)), Ok(seg(p(0, 2), p(10, 2))));
    assert_eq!(
        offset(&seg(p(0, 0), p(10, 0)), Nm(-2)),
        Ok(seg(p(0, -2), p(10, -2)))
    );
    let r = Entity::Rect(Rect::new(p(0, 0), Nm(10), Nm(4)));
    assert_eq!(
        offset(&r, Nm(1)),
        Ok(Entity::RoundRect(RoundRect {
            rect: Rect::new(p(0, 0), Nm(12), Nm(6)),
            radius: Nm(1)
        }))
    );
    assert_eq!(
        offset(&r, Nm(-1)),
        Ok(Entity::Rect(Rect::new(p(0, 0), Nm(8), Nm(2))))
    );
    assert_eq!(offset(&r, Nm(-2)), Err(AnchorFailure::Degenerate));
    assert_eq!(offset(&circle(p(0, 0), 5), Nm(3)), Ok(circle(p(0, 0), 8)));
    assert_eq!(
        offset(&Entity::Point(Point { at: p(1, 1) }), Nm(2)),
        Ok(circle(p(1, 1), 2))
    );
    let e = Entity::Ellipse(Ellipse {
        center: p(0, 0),
        rx: Nm(5),
        ry: Nm(3),
        rotation: deg(0),
    });
    assert_eq!(offset(&e, Nm(1)), Err(AnchorFailure::Unsupported));
}

mod stable_order {
    use super::*;

    /// Index 0 is the first crossing along the line, whichever way the line leans.
    #[test]
    fn a_line_through_a_circle_keeps_its_first_crossing() {
        let c = circle(p(0, 0), 5_000_000);
        for dx in [-1, 1] {
            let l = Entity::Line(Line {
                through: p(0, 0),
                dir: Dir::new(dx, 100).unwrap(),
            });
            let pts = intersect(&l, &c).unwrap();
            assert_eq!(pts.len(), 2);
            assert!(pts[0].y.0 < 0 && pts[1].y.0 > 0, "{dx}: {pts:?}");
            // The same with the operands swapped.
            assert_eq!(intersect(&c, &l).unwrap(), pts);
        }
    }

    /// Index 0 is right of the line between the centers, wherever the second circle moves.
    #[test]
    fn two_circles_keep_their_right_hand_crossing_first() {
        let a = circle(p(0, 0), 5_000_000);
        for dy in [-1_000_000, 0, 1_000_000] {
            let b = circle(p(6_000_000, dy), 5_000_000);
            let pts = intersect(&a, &b).unwrap();
            assert_eq!(pts.len(), 2);
            let w = (6_000_000i128, i128::from(dy));
            let side = |q: Point2| w.0 * i128::from(q.y.0) - w.1 * i128::from(q.x.0);
            assert!(side(pts[0]) < 0 && side(pts[1]) > 0, "{dy}: {pts:?}");
        }
    }

    /// Golden values of two irrational intersections, pinning the float branch.
    #[test]
    fn irrational_crossings_round_to_pinned_points() {
        // y = 1 mm with r = 7 mm: x = ±√48 mm = ±6.928203230… mm.
        let pts = intersect(&hline(1_000_000), &circle(p(0, 0), 7_000_000)).unwrap();
        assert_eq!(pts, vec![p(-6_928_203, 1_000_000), p(6_928_203, 1_000_000)]);
        // r = 5 and 6 at distance 9: x = (81 + 25 − 36) / 18 = 3.888… , y = ±√(25 − x²) = ±3.1426968…
        let pts = intersect(&circle(p(0, 0), 5_000_000), &circle(p(9_000_000, 0), 6_000_000)).unwrap();
        assert_eq!(pts, vec![p(3_888_889, -3_142_697), p(3_888_889, 3_142_697)]);
    }
}
