use core::f64::consts::PI;

use zap_base::num::{Angle, Nm, Point2};

use crate::poly::{Cap, Join, MAX_COORD, Shape, StrokeStyle, stroke, stroke_closed, stroke_track};

const MM: i64 = 1_000_000;
const TOL: Nm = Nm(100);

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

/// Area in mm².
fn mm2(shape: &Shape) -> f64 {
    shape.area() as f64 / 1e12
}

fn close(actual: f64, expected: f64, slack: f64) {
    assert!(
        (actual - expected).abs() <= slack,
        "area {actual} mm², expected {expected} mm² ± {slack}"
    );
}

fn square_10mm() -> Shape {
    Shape::rect(p(0, 0), p(10 * MM, 10 * MM)).unwrap()
}

#[test]
fn grow_square_with_each_join() {
    let sq = square_10mm();
    let miter = sq
        .offset(
            Nm(MM),
            Join::Miter {
                min_angle: Angle::RIGHT,
            },
            TOL,
        )
        .unwrap();
    close(mm2(&miter), 144.0, 1e-4);
    assert_eq!(miter.polygons()[0].outer().points().len(), 4);
    let bevel = sq.offset(Nm(MM), Join::Bevel, TOL).unwrap();
    close(mm2(&bevel), 142.0, 1e-4);
    let round = sq.offset(Nm(MM), Join::Round, TOL).unwrap();
    let exact = 140.0 + PI;
    // Inscribed arcs: never larger than the exact offset, at most the tolerance band smaller.
    assert!(mm2(&round) <= exact + 1e-6);
    close(mm2(&round), exact, 2.0 * PI * 1e-4);
}

#[test]
fn shrink_square_and_vanish() {
    let sq = square_10mm();
    for join in [Join::Round, Join::Bevel] {
        let inner = sq.offset(Nm(-MM), join, TOL).unwrap();
        close(mm2(&inner), 64.0, 1e-5);
        assert_eq!(inner.polygons().len(), 1);
    }
    assert!(sq.shrink(Nm(6 * MM), TOL).unwrap().is_empty());
    assert_eq!(sq.offset(Nm(0), Join::Round, TOL).unwrap(), sq);
}

#[test]
fn growing_shrinks_holes() {
    let ring = square_10mm().difference(&Shape::rect(p(3 * MM, 3 * MM), p(7 * MM, 7 * MM)).unwrap());
    let grown = ring
        .offset(
            Nm(MM),
            Join::Miter {
                min_angle: Angle::RIGHT,
            },
            TOL,
        )
        .unwrap();
    close(mm2(&grown), 144.0 - 4.0, 1e-4);
    assert_eq!(grown.polygons()[0].holes().len(), 1);
    let closed = ring
        .offset(
            Nm(3 * MM),
            Join::Miter {
                min_angle: Angle::RIGHT,
            },
            TOL,
        )
        .unwrap();
    assert!(closed.polygons()[0].holes().is_empty());
}

#[test]
fn grow_circle() {
    let disk = Shape::circle(p(0, 0), Nm(MM), Nm(10)).unwrap();
    let grown = disk.grow(Nm(MM / 2), Nm(10)).unwrap();
    close(mm2(&grown), PI * 1.5 * 1.5, 2.0 * PI * 1.5 * 25e-6);
    let shrunk = disk.shrink(Nm(MM / 2), Nm(10)).unwrap();
    close(mm2(&shrunk), PI * 0.25, 2.0 * PI * 25e-6);
}

#[test]
fn stroke_straight_track() {
    let track = stroke_track(&[p(0, 0), p(10 * MM, 0)], Nm(MM), TOL).unwrap();
    let exact = 10.0 + PI * 0.25;
    assert!(mm2(&track) <= exact + 1e-6);
    close(mm2(&track), exact, PI * 1e-4);
    assert!(track.contains(p(-MM / 2 + 1_000, 0)));
    assert!(!track.contains(p(-MM / 2 - 1_000, 0)));
    let bbox = track.bbox().unwrap();
    assert_eq!(bbox.min.y, Nm(-MM / 2));
    let tip = 10 * MM + MM / 2;
    assert!((tip - 101..=tip + 1).contains(&bbox.max.x.0));
}

#[test]
fn stroke_polyline_with_butt_caps_and_miter() {
    let style = StrokeStyle {
        width: Nm(MM),
        cap: Cap::Butt,
        join: Join::Miter {
            min_angle: Angle::RIGHT,
        },
    };
    let path = [p(0, 0), p(10 * MM, 0), p(10 * MM, 10 * MM)];
    let l = stroke(&path, style, TOL).unwrap();
    // Horizontal arm 10.5 mm × 1 mm plus vertical arm 1 mm × 9.5 mm.
    close(mm2(&l), 20.0, 1e-4);
    assert_eq!(l.polygons().len(), 1);
    let square_caps = stroke(
        &path,
        StrokeStyle {
            cap: Cap::Square,
            ..style
        },
        TOL,
    )
    .unwrap();
    close(mm2(&square_caps), 21.0, 1e-4);
}

#[test]
fn stroke_closed_ring() {
    let ring = [
        p(0, 0),
        p(10 * MM, 0),
        p(10 * MM, 10 * MM),
        p(0, 10 * MM),
        p(0, 0),
    ];
    let style = StrokeStyle {
        width: Nm(2 * MM),
        cap: Cap::Butt,
        join: Join::Miter {
            min_angle: Angle::RIGHT,
        },
    };
    let frame = stroke_closed(&ring, style, TOL).unwrap();
    close(mm2(&frame), 144.0 - 64.0, 1e-4);
    assert_eq!(frame.polygons()[0].holes().len(), 1);
}

#[test]
fn stroke_degenerate_paths() {
    let dot = stroke_track(&[p(5, 5), p(5, 5)], Nm(MM), TOL).unwrap();
    close(mm2(&dot), PI * 0.25, PI * 1e-4);
    let butt = StrokeStyle {
        width: Nm(MM),
        cap: Cap::Butt,
        join: Join::Round,
    };
    assert!(stroke(&[p(5, 5)], butt, TOL).unwrap().is_empty());
    assert_eq!(
        stroke_track(&[], Nm(MM), TOL).unwrap_err().code(),
        "poly.empty_path"
    );
    assert_eq!(
        stroke_track(&[p(0, 0), p(1, 0)], Nm(0), TOL).unwrap_err().code(),
        "poly.invalid_width"
    );
    assert_eq!(
        stroke_track(&[p(0, 0), p(MM, 0)], Nm(MM), Nm(0))
            .unwrap_err()
            .code(),
        "poly.invalid_tolerance"
    );
}

#[test]
fn out_of_range_offsets_are_refused() {
    let edge = Shape::rect(p(MAX_COORD - 10, 0), p(MAX_COORD, 10)).unwrap();
    let e = edge
        .offset(
            Nm(100),
            Join::Miter {
                min_angle: Angle::RIGHT,
            },
            TOL,
        )
        .unwrap_err();
    assert_eq!(e.code(), "poly.coordinate_out_of_range");
    let e = square_10mm()
        .offset(Nm(MAX_COORD + 1), Join::Round, TOL)
        .unwrap_err();
    assert_eq!(e.code(), "poly.offset_out_of_range");
    let e = stroke_track(&[p(MAX_COORD - 10, 0), p(MAX_COORD, 0)], Nm(MM), TOL).unwrap_err();
    assert_eq!(e.code(), "poly.coordinate_out_of_range");
}

#[test]
fn deterministic() {
    let path = [
        p(0, 0),
        p(3 * MM, 1_234_567),
        p(7 * MM, -2 * MM),
        p(9 * MM, 5 * MM),
    ];
    let a = stroke_track(&path, Nm(333_333), Nm(17)).unwrap();
    let b = stroke_track(&path, Nm(333_333), Nm(17)).unwrap();
    assert_eq!(a, b);
    let ga = a.grow(Nm(77_777), Nm(17)).unwrap();
    let gb = b.grow(Nm(77_777), Nm(17)).unwrap();
    assert_eq!(ga, gb);
}

#[test]
fn a_square_capped_point_at_the_edge_of_i64_is_refused_not_wrapped() {
    let square = StrokeStyle {
        width: Nm(MM),
        cap: Cap::Square,
        join: Join::Round,
    };
    for at in [p(i64::MIN, 0), p(0, i64::MAX), p(MAX_COORD, 0)] {
        let e = stroke(&[at], square, TOL).unwrap_err();
        assert_eq!(e.code(), "poly.coordinate_out_of_range", "{at:?}");
    }
    let ok = stroke(&[p(0, 0)], square, TOL).unwrap();
    assert_eq!(ok.area(), i128::from(MM * MM));
}
