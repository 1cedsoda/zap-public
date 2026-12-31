use super::*;

fn mm(x: f64, y: f64) -> Point2 {
    let nm = |v: f64| Nm(round_f64_to_i64(v * 1e6).unwrap());
    Point2::new(nm(x), nm(y))
}

fn spec(curved: bool) -> TeardropSpec {
    TeardropSpec {
        nets: None,
        curved,
        length: Nm(1_000_000),
        width: Nm(2_000_000),
    }
}

fn land() -> Vec<Point2> {
    vec![mm(-0.5, -0.4), mm(0.5, -0.4), mm(0.5, 0.4), mm(-0.5, 0.4)]
}

fn leg(to: Point2) -> Leg {
    Leg {
        from: mm(0.0, 0.0),
        to,
        width: Nm(200_000),
        is_shared: false,
    }
}

#[test]
fn points_on_a_closed_line_are_even_and_no_farther_apart_than_asked() {
    let ring = [mm(0.0, 0.0), mm(4.0, 0.0), mm(4.0, 3.0), mm(0.0, 3.0)];
    let points = spaced(&ring, Nm(1_500_000));
    assert_eq!(points.len(), 10);
    assert_eq!(
        points[..4],
        [mm(0.0, 0.0), mm(1.4, 0.0), mm(2.8, 0.0), mm(4.0, 0.2)]
    );
}

#[test]
fn a_teardrop_is_as_wide_as_the_land_and_half_as_long() {
    let (land, leg) = (land(), leg(mm(5.0, 0.0)));
    let long = leg.length(&spec(false), &land).unwrap();
    assert_eq!(long, 400_000.0);
    let ring = leg.outline(&spec(false), &land, long).unwrap();
    assert_eq!(ring, [mm(0.0, -0.4), mm(0.9, -0.1), mm(0.9, 0.1), mm(0.0, 0.4)]);
    let hollow = leg.outline(&spec(true), &land, long).unwrap();
    assert_eq!(hollow.len(), 2 * (HOLLOW + 1));
    let (straight, hollow) = (Shape::polygon(&ring).unwrap(), Shape::polygon(&hollow).unwrap());
    assert!(hollow.difference(&straight).area() <= 1_000_000);
}

#[test]
fn a_teardrop_ends_where_the_leg_does_and_a_wide_track_has_none() {
    let land = land();
    let mut short = leg(mm(0.7, 0.0));
    assert_eq!(short.length(&spec(false), &land), Some(200_000.0));
    short.is_shared = true;
    assert_eq!(short.length(&spec(false), &land), Some(100_000.0));
    let mut wide = leg(mm(5.0, 0.0));
    wide.width = Nm(800_000);
    assert_eq!(wide.length(&spec(false), &land), None);
}

#[test]
fn a_course_leaves_a_land_with_the_piece_that_crosses_its_edge() {
    let course = [mm(0.0, 0.0), mm(0.2, 0.0), mm(3.0, 0.0), mm(4.0, 1.0)];
    assert_eq!(leaving(&course, &land()), Some((mm(0.2, 0.0), mm(3.0, 0.0))));
    assert_eq!(leaving(&course[2..], &land()), None);
}
