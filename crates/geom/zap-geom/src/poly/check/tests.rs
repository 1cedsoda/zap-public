use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};

use crate::poly::{
    CLEARANCE, MIN_WIDTH, Shape, WidthIssueKind, check_clearance, check_min_width, clearance_violation,
    width_issues,
};

const MM: i64 = 1_000_000;
const TOL: Nm = Nm(100);

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Shape {
    Shape::rect(p(x0, y0), p(x1, y1)).unwrap()
}

/// Two 10 mm pads joined by a 0.2 mm wide, 2 mm long bridge.
fn dumbbell() -> Shape {
    rect(0, 0, 10 * MM, 10 * MM)
        .union(&rect(12 * MM, 0, 22 * MM, 10 * MM))
        .union(&rect(10 * MM, 4_900_000, 12 * MM, 5_100_000))
}

#[test]
fn neck_is_found() {
    let shape = dumbbell();
    assert_eq!(shape.polygons().len(), 1);
    let issues = width_issues(&shape, Nm(MM / 2), TOL).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].kind, WidthIssueKind::Neck { parts: 2 });
    assert!(width_issues(&shape, Nm(MM / 10), TOL).unwrap().is_empty());
    // A width just below the bridge passes.
    assert!(width_issues(&shape, Nm(190_000), TOL).unwrap().is_empty());
}

/// A part that is hardly wider than the limit is one all the same, however coarse the arcs.
#[test]
fn a_neck_to_a_strip_of_the_least_width_is_found() {
    let shape = rect(0, 0, 10 * MM, 10 * MM)
        .union(&rect(10 * MM, 5_000_000, 11 * MM, 5_150_000))
        .union(&rect(11 * MM, 5_000_000, 16 * MM, 5_200_000));
    let issues = width_issues(&shape, Nm(MM / 5), Nm(5_000)).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].kind, WidthIssueKind::Neck { parts: 2 });
}

#[test]
fn thin_piece_is_found() {
    let shape = rect(0, 0, 10 * MM, 200_000).union(&rect(0, 5 * MM, 10 * MM, 7 * MM));
    let issues = width_issues(&shape, Nm(MM / 2), TOL).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].kind, WidthIssueKind::TooThin);
    assert_eq!(issues[0].bbox.max.y, Nm(200_000));
    let findings = check_min_width(&shape, Nm(MM / 2), TOL, Span::DETACHED).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, MIN_WIDTH);
    assert!(findings[0].is_error());
}

#[test]
fn clearance_between_squares() {
    let a = rect(0, 0, 10 * MM, 10 * MM);
    let b = rect(11 * MM, 0, 21 * MM, 10 * MM);
    assert!(clearance_violation(&a, &b, Nm(MM / 2), TOL).unwrap().is_empty());
    // Exactly the gap: touching the grown boundary is no violation.
    assert!(clearance_violation(&a, &b, Nm(MM), TOL).unwrap().is_empty());
    let violation = clearance_violation(&a, &b, Nm(2 * MM), TOL).unwrap();
    assert_eq!(violation.area(), i128::from(MM) * i128::from(10 * MM));
    let findings = check_clearance(&a, &b, Nm(2 * MM), TOL, Span::DETACHED).unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code, CLEARANCE);
}

#[test]
fn overlap_violates_any_clearance() {
    let a = rect(0, 0, 10 * MM, 10 * MM);
    let b = rect(5 * MM, 5 * MM, 15 * MM, 15 * MM);
    assert!(!clearance_violation(&a, &b, Nm(0), TOL).unwrap().is_empty());
}
