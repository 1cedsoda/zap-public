use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};

use crate::poly::{Base, Construction, SPLIT, Shape, Step, StrokeStyle, stroke_track};

const MM: i64 = 1_000_000;
const TOL: Nm = Nm(100);

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn track() -> Base {
    Base::Stroke {
        path: vec![p(0, 0), p(4 * MM, 2 * MM), p(10 * MM, 2 * MM)],
        style: StrokeStyle::track(Nm(800_000)),
        tolerance: TOL,
    }
}

#[test]
fn chain_matches_direct_operations() {
    let pour = Base::Rect {
        a: p(8 * MM, 0),
        b: p(12 * MM, 4 * MM),
    };
    let hole = Base::Circle {
        center: p(10 * MM, 2 * MM),
        radius: Nm(600_000),
        tolerance: TOL,
    };
    let copper = Construction::new(track()).union(pour.clone()).cut(hole.clone());
    assert_eq!(copper.steps().len(), 2);
    let direct = stroke_track(
        &[p(0, 0), p(4 * MM, 2 * MM), p(10 * MM, 2 * MM)],
        Nm(800_000),
        TOL,
    )
    .unwrap()
    .union(&pour.build().unwrap())
    .difference(&hole.build().unwrap());
    let built = copper.build().unwrap();
    assert_eq!(built, direct);
    assert_eq!(built.polygons()[0].holes().len(), 1);
}

#[test]
fn rebuild_is_deterministic_and_the_chain_is_data() {
    let copper = Construction::new(track())
        .offset(Nm(50_000), crate::poly::Join::Round, TOL)
        .intersect(Shape::rect(p(0, -MM), p(6 * MM, 3 * MM)).unwrap());
    let again = copper.clone();
    assert_eq!(copper, again);
    assert_eq!(copper.build().unwrap(), again.build().unwrap());
    assert!(matches!(copper.steps()[0], Step::Offset { .. }));
}

#[test]
fn a_cut_that_separates_copper_is_a_finding() {
    let bar = Base::Rect {
        a: p(0, 0),
        b: p(10 * MM, 2 * MM),
    };
    let slot = Base::Stroke {
        path: vec![p(5 * MM, -MM), p(5 * MM, 3 * MM)],
        style: StrokeStyle::track(Nm(300_000)),
        tolerance: TOL,
    };
    let (shape, findings) = Construction::new(bar.clone())
        .cut(slot)
        .build_checked(Span::DETACHED)
        .unwrap();
    assert_eq!(shape.polygons().len(), 2);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, SPLIT);

    let notch = Base::Circle {
        center: p(5 * MM, 0),
        radius: Nm(500_000),
        tolerance: TOL,
    };
    let (shape, findings) = Construction::new(bar)
        .cut(notch)
        .build_checked(Span::DETACHED)
        .unwrap();
    assert_eq!(shape.polygons().len(), 1);
    assert!(findings.is_empty());
}

#[test]
fn nested_operands_are_rebuilt() {
    let inner = Construction::new(Base::Rect {
        a: p(0, 0),
        b: p(4 * MM, 4 * MM),
    })
    .cut(Base::Rect {
        a: p(MM, MM),
        b: p(3 * MM, 3 * MM),
    });
    let outer = Construction::new(Base::Rect {
        a: p(2 * MM, 0),
        b: p(6 * MM, 4 * MM),
    })
    .union(inner);
    assert_eq!(
        outer.build().unwrap().area(),
        24 * i128::from(MM) * i128::from(MM) - 2 * i128::from(MM) * i128::from(MM)
    );
}

#[test]
fn a_cut_that_removes_one_piece_and_splits_another_is_a_finding() {
    // Two bars; the cutter takes the left bar whole and slices the right one: the count stays at two.
    let bars = Shape::rect(p(0, 0), p(2 * MM, 10 * MM))
        .unwrap()
        .union(&Shape::rect(p(5 * MM, 0), p(7 * MM, 10 * MM)).unwrap());
    let cutter = Shape::rect(p(-MM, -MM), p(3 * MM, 11 * MM))
        .unwrap()
        .union(&Shape::rect(p(4 * MM, 4 * MM), p(8 * MM, 5 * MM)).unwrap());
    let (shape, findings) = Construction::new(Base::Shape(bars))
        .cut(Base::Shape(cutter))
        .build_checked(Span::DETACHED)
        .unwrap();
    assert_eq!(shape.polygons().len(), 2);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].code, SPLIT);
}

#[test]
fn every_split_piece_is_reported_once() {
    // Both bars sliced in one cut: two findings, one per bar.
    let bars = Shape::rect(p(0, 0), p(2 * MM, 10 * MM))
        .unwrap()
        .union(&Shape::rect(p(5 * MM, 0), p(7 * MM, 10 * MM)).unwrap());
    let slit = Shape::rect(p(-MM, 4 * MM), p(8 * MM, 5 * MM)).unwrap();
    let (shape, findings) = Construction::new(Base::Shape(bars))
        .cut(Base::Shape(slit))
        .build_checked(Span::DETACHED)
        .unwrap();
    assert_eq!(shape.polygons().len(), 4);
    assert_eq!(findings.len(), 2, "{findings:?}");
}
