use zap_base::num::{Nm, Point2, Vec2};

use super::{Location, MAX_COORD, Shape};

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

#[test]
fn rect_area_and_bbox() {
    let r = Shape::rect(p(20, 10), p(0, 0)).unwrap();
    assert_eq!(r.area(), 200);
    assert_eq!(r.double_area(), 400);
    let bbox = r.bbox().unwrap();
    assert_eq!((bbox.min, bbox.max), (p(0, 0), p(20, 10)));
    assert_eq!(r.polygons().len(), 1);
    assert_eq!(r.polygons()[0].outer().points()[0], p(0, 0));
}

#[test]
fn orientation_is_normalized() {
    let clockwise = Shape::polygon(&[p(0, 0), p(0, 10), p(10, 10), p(10, 0)]).unwrap();
    let counter = Shape::polygon(&[p(10, 10), p(0, 10), p(0, 0), p(10, 0)]).unwrap();
    assert_eq!(clockwise, counter);
    assert!(clockwise.polygons()[0].outer().double_area() > 0);
}

#[test]
fn holes_by_nesting() {
    let outer = vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
    // Same orientation as the outer ring: even-odd nesting still makes it a hole.
    let hole = vec![p(2, 2), p(4, 2), p(4, 4), p(2, 4)];
    let shape = Shape::from_contours(&[outer, hole]).unwrap();
    assert_eq!(shape.area(), 96);
    let polygon = &shape.polygons()[0];
    assert_eq!(polygon.holes().len(), 1);
    assert!(polygon.holes()[0].double_area() < 0);
    assert_eq!(polygon.double_area(), 192);
}

#[test]
fn point_location() {
    let outer = vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
    let hole = vec![p(2, 2), p(4, 2), p(4, 4), p(2, 4)];
    let shape = Shape::from_contours(&[outer, hole]).unwrap();
    assert_eq!(shape.locate(p(5, 5)), Location::Inside);
    assert_eq!(shape.locate(p(3, 3)), Location::Outside);
    assert_eq!(shape.locate(p(10, 5)), Location::Boundary);
    assert_eq!(shape.locate(p(2, 3)), Location::Boundary);
    assert_eq!(shape.locate(p(11, 5)), Location::Outside);
    assert_eq!(shape.locate(p(i64::MAX, i64::MIN)), Location::Outside);
    assert!(shape.contains(p(0, 0)));
}

#[test]
fn out_of_range_is_refused() {
    let edge = MAX_COORD;
    assert!(Shape::rect(p(edge - 10, edge - 10), p(edge, edge)).is_ok());
    let error = Shape::rect(p(0, 0), p(edge + 1, 5)).unwrap_err();
    assert_eq!(error.code(), "poly.coordinate_out_of_range");
    let error = Shape::polygon(&[p(i64::MIN, 0), p(0, 1), p(1, 0)]).unwrap_err();
    assert_eq!(error.code(), "poly.coordinate_out_of_range");
    let near = Shape::rect(p(edge - 10, 0), p(edge, 10)).unwrap();
    let error = near.translate(Vec2::new(Nm(11), Nm(0))).unwrap_err();
    assert_eq!(error.code(), "poly.coordinate_out_of_range");
}

#[test]
fn translate_keeps_area() {
    let r = Shape::rect(p(0, 0), p(10, 5)).unwrap();
    let moved = r.translate(Vec2::new(Nm(-100), Nm(7))).unwrap();
    assert_eq!(moved.area(), 50);
    assert_eq!(moved, Shape::rect(p(-100, 7), p(-90, 12)).unwrap());
}

#[test]
fn large_coordinates_area_is_exact() {
    let edge = MAX_COORD;
    let r = Shape::rect(p(-edge, -edge), p(edge, edge)).unwrap();
    assert_eq!(r.area(), 4 * i128::from(edge) * i128::from(edge));
}
