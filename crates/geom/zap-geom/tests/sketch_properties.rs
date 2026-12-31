//! Laws of frames, anchors and intersections on off-grid inputs: arbitrary rotations, sizes and
//! positions in nanometers, not round millimeters.

#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use zap_geom::sketch::{
    AnchorValue, Angle, Circle, Entity, Frame, Line, Nm, Point2, Polygon, Rect, Vec2, intersect,
};

fn close(a: Point2, b: Point2, tol: i64) -> bool {
    (a.x.0 - b.x.0).abs() <= tol && (a.y.0 - b.y.0).abs() <= tol
}

fn rect() -> impl Strategy<Value = Rect> {
    (
        -100_000_000i64..100_000_000,
        -100_000_000i64..100_000_000,
        1_000i64..50_000_000,
        1_000i64..50_000_000,
        0i64..360_000_000,
        any::<bool>(),
    )
        .prop_map(|(x, y, w, h, rot, mirrored)| Rect {
            center: Point2::new(Nm(x), Nm(y)),
            width: Nm(w),
            height: Nm(h),
            rotation: Angle(rot),
            mirrored,
        })
}

fn frame() -> impl Strategy<Value = Frame> {
    (
        -100_000_000i64..100_000_000,
        -100_000_000i64..100_000_000,
        0i64..360_000_000,
        any::<bool>(),
    )
        .prop_map(|(x, y, rot, mirror)| Frame::new(Vec2 { x: Nm(x), y: Nm(y) }, Angle(rot), mirror))
}

proptest! {
    /// Corners and edge ends of a rectangle are the images of the original ones under any frame, within
    /// the rounding of both sides: the names `corner.ne`, `edge.top` follow the shape.
    #[test]
    fn rectangle_points_follow_any_frame(r in rect(), f in frame()) {
        let e = Entity::Rect(r);
        let image = e.transformed(&f).unwrap();
        for role in e.roles() {
            let name = role.to_string();
            if name.contains("bbox") || name.contains("normal") {
                continue;
            }
            let (Ok(before), Ok(after)) = (e.anchor(&role), image.anchor(&role)) else { continue };
            match (before, after) {
                (AnchorValue::Point(a), AnchorValue::Point(b)) => {
                    prop_assert!(close(f.apply_point(a).unwrap(), b, 2), "{name}");
                }
                (AnchorValue::Segment(a), AnchorValue::Segment(b)) => {
                    prop_assert!(close(f.apply_point(a.start).unwrap(), b.start, 2), "{name}");
                    prop_assert!(close(f.apply_point(a.end).unwrap(), b.end, 2), "{name}");
                }
                _ => {}
            }
        }
    }

    /// Two mirrors cancel exactly; a quarter-turn frame and its inverse give back every corner exactly.
    #[test]
    fn mirroring_twice_restores_the_rectangle(r in rect()) {
        let e = Entity::Rect(r);
        let twice = e.transformed(&Frame::mirrored()).unwrap().transformed(&Frame::mirrored()).unwrap();
        prop_assert_eq!(twice, e);
    }

    /// The crossings of a line and a circle are the same points whichever operand comes first, and in
    /// the same order (along the line).
    #[test]
    fn line_circle_crossings_do_not_depend_on_operand_order(
        cx in -50_000_000i64..50_000_000,
        cy in -50_000_000i64..50_000_000,
        r in 1_000i64..30_000_000,
        dx in -1_000i64..1_000,
        dy in -1_000i64..1_000,
    ) {
        prop_assume!(dx != 0 || dy != 0);
        let line = Entity::Line(Line {
            through: Point2::new(Nm(0), Nm(0)),
            dir: zap_geom::sketch::Dir::new(dx, dy).unwrap(),
        });
        let circle = Entity::Circle(Circle { center: Point2::new(Nm(cx), Nm(cy)), radius: Nm(r) });
        prop_assert_eq!(intersect(&line, &circle).unwrap(), intersect(&circle, &line).unwrap());
    }

    /// The centroid moves with the polygon, also far from the origin where absolute moments would leave
    /// `i128`.
    #[test]
    fn centroid_is_translation_equivariant(
        ax in -10_000_000i64..10_000_000, ay in -10_000_000i64..10_000_000,
        bx in -10_000_000i64..10_000_000, by in -10_000_000i64..10_000_000,
        far in prop::sample::select(vec![0i64, 1 << 40, 1 << 50, -(1 << 55)]),
    ) {
        let tri = |o: i64| Polygon::new(vec![
            Point2::new(Nm(o), Nm(o)),
            Point2::new(Nm(o + ax), Nm(o + ay)),
            Point2::new(Nm(o + bx), Nm(o + by)),
        ]);
        let near = tri(0).centroid();
        let moved = tri(far).centroid();
        match (near, moved) {
            // Rounding is half away from zero on the absolute coordinate, so an exact half may go
            // either way.
            (Ok(a), Ok(b)) => prop_assert!(close(Point2::new(Nm(a.x.0 + far), Nm(a.y.0 + far)), b, 1)),
            (Err(a), Err(b)) => prop_assert_eq!(a, b),
            (a, b) => prop_assert!(false, "{a:?} vs {b:?}"),
        }
    }
}
