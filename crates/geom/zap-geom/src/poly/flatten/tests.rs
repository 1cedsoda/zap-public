use core::f64::consts::PI;

use zap_base::num::{Angle, Nm, Point2, math};

use crate::poly::{ArcFit, Shape, arc_points, circle_points};

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn dist(a: Point2, x: f64, y: f64) -> f64 {
    math::hypot(a.x.0 as f64 - x, a.y.0 as f64 - y)
}

/// Largest deviation of the chords of a closed ring from a circle of `r` around `c`, sampled at the edge
/// midpoints (where a chord is farthest from the arc) and at the vertices.
fn deviations(points: &[Point2], c: Point2, r: f64) -> (f64, f64) {
    let (cx, cy) = (c.x.0 as f64, c.y.0 as f64);
    let (mut inside, mut outside) = (0.0f64, 0.0f64);
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        let mx = (a.x.0 as f64 + b.x.0 as f64) / 2.0;
        let my = (a.y.0 as f64 + b.y.0 as f64) / 2.0;
        for d in [dist(*a, cx, cy), math::hypot(mx - cx, my - cy)] {
            inside = inside.max(r - d);
            outside = outside.max(d - r);
        }
    }
    (inside, outside)
}

#[test]
fn inscribed_circle_within_tolerance() {
    let c = p(3_000_000, -2_000_000);
    let r = 1_000_000.0;
    for tol in [1, 10, 1_000, 50_000] {
        let ring = circle_points(c, Nm(1_000_000), Nm(tol), ArcFit::Inscribed).unwrap();
        let (inside, outside) = deviations(&ring, c, r);
        assert!(inside <= tol as f64 + 2.0, "tol {tol}: chords {inside} nm inside");
        assert!(outside <= 0.0, "tol {tol}: vertices {outside} nm outside");
    }
}

#[test]
fn covering_circle_contains_the_circle() {
    let c = p(0, 0);
    let tol = 2_000;
    let ring = circle_points(c, Nm(1_000_000), Nm(tol), ArcFit::Circumscribed).unwrap();
    let (inside, outside) = deviations(&ring, c, 1_000_000.0);
    assert!(inside <= 0.0, "edges {inside} nm inside the circle");
    assert!(outside <= 2.0 * tol as f64 + 2.0, "vertices {outside} nm outside");
}

#[test]
fn finer_tolerance_needs_more_segments() {
    let c = p(0, 0);
    let coarse = circle_points(c, Nm(1_000_000), Nm(10_000), ArcFit::Inscribed).unwrap();
    let fine = circle_points(c, Nm(1_000_000), Nm(100), ArcFit::Inscribed).unwrap();
    assert!(fine.len() > coarse.len());
    // A tolerance as large as the radius still gives at least an octagon.
    let tiny = circle_points(c, Nm(10), Nm(100), ArcFit::Inscribed).unwrap();
    assert!((8..=9).contains(&tiny.len()));
}

#[test]
fn circle_area_close_to_pi_r_squared() {
    let r = 1_000_000.0;
    let tol = 100.0;
    let disk = Shape::circle(p(0, 0), Nm(1_000_000), Nm(100)).unwrap();
    let area = disk.area() as f64;
    assert!(area <= PI * r * r);
    assert!(area >= PI * (r - tol - 1.0) * (r - tol - 1.0));
    let cover = Shape::circle_covering(p(0, 0), Nm(1_000_000), Nm(100)).unwrap();
    assert!(cover.area() as f64 >= PI * r * r);
}

#[test]
fn arc_endpoints_are_exact_and_direction_follows_the_sign() {
    let c = p(100, 200);
    let quarter = arc_points(c, Nm(1_000), Angle::ZERO, Angle::RIGHT, Nm(1)).unwrap();
    assert_eq!(quarter.first(), Some(&p(1_100, 200)));
    assert_eq!(quarter.last(), Some(&p(100, 1_200)));
    assert!(quarter.len() > 2);
    let clockwise = arc_points(c, Nm(1_000), Angle::ZERO, Angle(-Angle::RIGHT.0), Nm(1)).unwrap();
    assert_eq!(clockwise.last(), Some(&p(100, -800)));
    assert!(clockwise[1].y.0 < 200);
    let mut worst = 0.0f64;
    for w in quarter.windows(2) {
        let mx = (w[0].x.0 + w[1].x.0) as f64 / 2.0;
        let my = (w[0].y.0 + w[1].y.0) as f64 / 2.0;
        worst = worst.max(1_000.0 - math::hypot(mx - 100.0, my - 200.0));
    }
    assert!(worst <= 2.0);
}

#[test]
fn invalid_parameters_are_refused() {
    let c = p(0, 0);
    let e = circle_points(c, Nm(1_000), Nm(0), ArcFit::Inscribed).unwrap_err();
    assert_eq!(e.code(), "poly.invalid_tolerance");
    let e = circle_points(c, Nm(0), Nm(10), ArcFit::Inscribed).unwrap_err();
    assert_eq!(e.code(), "poly.invalid_radius");
    let e = circle_points(c, Nm(1_000_000_000_000), Nm(1), ArcFit::Inscribed).unwrap_err();
    assert_eq!(e.code(), "poly.too_many_segments");
    let e = arc_points(c, Nm(1_000), Angle::ZERO, Angle::ZERO, Nm(1)).unwrap_err();
    assert_eq!(e.code(), "poly.invalid_sweep");
    let e = arc_points(c, Nm(1_000), Angle::ZERO, Angle(Angle::FULL_TURN.0 + 1), Nm(1)).unwrap_err();
    assert_eq!(e.code(), "poly.invalid_sweep");
    let e = circle_points(p(crate::poly::MAX_COORD, 0), Nm(10), Nm(1), ArcFit::Inscribed).unwrap_err();
    assert_eq!(e.code(), "poly.coordinate_out_of_range");
}

#[test]
fn deterministic() {
    let a = circle_points(p(17, 23), Nm(1_234_567), Nm(37), ArcFit::Inscribed).unwrap();
    let b = circle_points(p(17, 23), Nm(1_234_567), Nm(37), ArcFit::Inscribed).unwrap();
    assert_eq!(a, b);
}

/// Pinned points, so a change of libm or of the subdivision rule shows here and in the wasm job alike.
#[test]
fn a_quarter_arc_flattens_to_pinned_points() {
    // Tolerance at least the radius: steps of at most 45°, so a quarter takes three steps of 30°.
    let points = arc_points(p(0, 0), Nm(1_000_000), Angle::ZERO, Angle::RIGHT, Nm(1_000_000)).unwrap();
    assert_eq!(
        points,
        vec![
            p(1_000_000, 0),
            p(866_025, 500_000),
            p(500_000, 866_025),
            p(0, 1_000_000),
        ]
    );
}

#[test]
fn bad_sweeps_are_refused() {
    for sweep in [0, Angle::FULL_TURN.0 + 1, -Angle::FULL_TURN.0 - 1] {
        let e = arc_points(p(0, 0), Nm(1_000_000), Angle::ZERO, Angle(sweep), Nm(100)).unwrap_err();
        assert_eq!(e.code(), "poly.invalid_sweep", "{sweep}");
    }
    // A full turn either way is fine.
    assert!(
        arc_points(
            p(0, 0),
            Nm(1_000_000),
            Angle::ZERO,
            Angle(-Angle::FULL_TURN.0),
            Nm(100)
        )
        .is_ok()
    );
}
