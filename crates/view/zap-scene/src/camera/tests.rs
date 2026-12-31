use super::*;

#[test]
fn the_overview_frames_the_box_in_2d_and_3d() {
    let (a, b) = (
        Point2::new(Nm(0), Nm(0)),
        Point2::new(Nm(40_000_000), Nm(20_000_000)),
    );
    let Camera::Plan(plan) = Camera::overview(a, b, 400, 200, false) else {
        panic!("2D is a plan camera");
    };
    assert_eq!(plan.center, Point2::new(Nm(20_000_000), Nm(10_000_000)));
    // 44 mm (with 5 % on each side) across 400 px.
    assert_eq!(plan.nm_per_pixel, Nm(110_000));
    let Camera::Orbit(orbit) = Camera::overview(b, a, 400, 200, true) else {
        panic!("3D is an orbit camera");
    };
    assert_eq!(orbit.target, [Nm(20_000_000), Nm(10_000_000), Nm::ZERO]);
    assert!(orbit.distance > Nm(40_000_000));
    assert!(orbit.elevation > Angle::ZERO && orbit.elevation < Angle(90_000_000));
}
