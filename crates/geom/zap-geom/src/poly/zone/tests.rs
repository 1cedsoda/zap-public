use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};

use crate::poly::{Shape, ZONE_ISLAND, clearance_violation, fill_zone};

const MM: i64 = 1_000_000;
const TOL: Nm = Nm(100);

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Shape {
    Shape::rect(p(x0, y0), p(x1, y1)).unwrap()
}

#[test]
fn fill_keeps_clearance_around_obstacles() {
    let outline = rect(0, 0, 20 * MM, 20 * MM);
    let pad = rect(9 * MM, 9 * MM, 11 * MM, 11 * MM);
    let trace = rect(0, 2 * MM, 20 * MM, 2_400_000);
    let fill = fill_zone(&outline, &[pad.clone(), trace.clone()], Nm(MM / 2), &[], TOL).unwrap();
    assert!(fill.islands.is_empty());
    for obstacle in [&pad, &trace] {
        assert!(
            clearance_violation(obstacle, &fill.copper, Nm(MM / 2), TOL)
                .unwrap()
                .is_empty()
        );
        assert!(!fill.copper.overlaps(obstacle));
    }
    assert!(fill.copper.contains(p(MM, 10 * MM)));
    assert!(!fill.copper.contains(p(10 * MM, 10 * MM)));
    // The trace splits the zone into a strip below it and the rest above.
    assert_eq!(fill.copper.polygons().len(), 2);
}

#[test]
fn unconnected_pieces_become_islands() {
    let outline = rect(0, 0, 20 * MM, 20 * MM);
    let wall = rect(9 * MM, -MM, 11 * MM, 21 * MM);
    let anchor = p(2 * MM, 2 * MM);
    let fill = fill_zone(&outline, &[wall], Nm(MM / 4), &[anchor], TOL).unwrap();
    assert_eq!(fill.copper.polygons().len(), 1);
    assert!(fill.copper.contains(anchor));
    assert_eq!(fill.islands.polygons().len(), 1);
    assert!(fill.islands.contains(p(15 * MM, 10 * MM)));
    let findings = fill.findings(Span::DETACHED);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, ZONE_ISLAND);
}

#[test]
fn fill_is_deterministic() {
    let outline = rect(0, 0, 20 * MM, 20 * MM);
    let obstacles = [
        Shape::circle(p(5 * MM, 5 * MM), Nm(MM), TOL).unwrap(),
        rect(12 * MM, 3 * MM, 15 * MM, 17 * MM),
    ];
    let a = fill_zone(&outline, &obstacles, Nm(300_000), &[], TOL).unwrap();
    let reversed: Vec<Shape> = obstacles.iter().rev().cloned().collect();
    let b = fill_zone(&outline, &reversed, Nm(300_000), &[], TOL).unwrap();
    assert_eq!(a, b);
}

/// `|p − segment(a, b)|² ≥ c²`, decided exactly in integers.
fn at_least(p: Point2, a: Point2, b: Point2, c: i128) -> bool {
    let (px, py) = (i128::from(p.x.0), i128::from(p.y.0));
    let (ax, ay) = (i128::from(a.x.0), i128::from(a.y.0));
    let (bx, by) = (i128::from(b.x.0), i128::from(b.y.0));
    let (dx, dy) = (bx - ax, by - ay);
    let (wx, wy) = (px - ax, py - ay);
    let dd = dx * dx + dy * dy;
    let t = wx * dx + wy * dy;
    if dd == 0 || t <= 0 {
        return wx * wx + wy * wy >= c * c;
    }
    if t >= dd {
        let (vx, vy) = (px - bx, py - by);
        return vx * vx + vy * vy >= c * c;
    }
    // Squared distance to the carrier line, times `dd`.
    let cross = wx * dy - wy * dx;
    cross * cross >= c * c * dd
}

fn rings(shape: &Shape) -> Vec<Vec<Point2>> {
    shape
        .polygons()
        .iter()
        .flat_map(|p| std::iter::once(p.outer()).chain(p.holes()))
        .map(|c| c.points().to_vec())
        .collect()
}

/// Every vertex of one shape against every edge of the other.
fn gap_at_least(a: &Shape, b: &Shape, c: i64) -> bool {
    let c = i128::from(c);
    let (ra, rb) = (rings(a), rings(b));
    let check = |from: &[Vec<Point2>], to: &[Vec<Point2>]| {
        from.iter().flatten().all(|&v| {
            to.iter()
                .all(|ring| (0..ring.len()).all(|i| at_least(v, ring[i], ring[(i + 1) % ring.len()], c)))
        })
    };
    check(&ra, &rb) && check(&rb, &ra)
}

/// The oracle measures exact distances, so it does not share the inscribed arcs of the fill: without the
/// fill's extra margin of `tolerance + 1 nm` around a round obstacle, this fails.
#[test]
fn the_fill_keeps_the_exact_clearance_around_a_round_obstacle() {
    let outline = rect(0, 0, 20 * MM, 20 * MM);
    let tol = Nm(50_000);
    let via = Shape::circle(p(10 * MM, 10 * MM), Nm(MM), tol).unwrap();
    let clearance = 300_000;
    let fill = fill_zone(&outline, std::slice::from_ref(&via), Nm(clearance), &[], tol).unwrap();
    assert!(!fill.copper.is_empty());
    assert!(gap_at_least(&via, &fill.copper, clearance));
}
