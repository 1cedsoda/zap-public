use super::*;

fn mm(x: f64, y: f64) -> Point2 {
    let nm = |v: f64| round_nm(v * 1e6).unwrap();
    Point2::new(nm(x), nm(y))
}

#[test]
fn a_line_beside_another_keeps_its_distance_around_corners() {
    let line = [mm(0.0, 0.0), mm(10.0, 0.0), mm(10.0, 10.0)];
    let left = shifted(&line, 2e6, true).unwrap();
    assert_eq!(left, [mm(0.0, 2.0), mm(8.0, 2.0), mm(8.0, 10.0)]);
    let right = shifted(&line, -2e6, true).unwrap();
    assert_eq!(right, [mm(0.0, -2.0), mm(12.0, -2.0), mm(12.0, 10.0)]);
}

#[test]
fn a_leg_too_short_for_the_inside_of_a_corner_is_left_out_or_there_is_no_line() {
    let line = [mm(0.0, 0.0), mm(10.0, 0.0), mm(10.5, 0.5), mm(10.5, 10.0)];
    assert_eq!(shifted(&line, 2e6, true), None);
    let left = shifted(&line, 2e6, false).unwrap();
    assert_eq!(left, [mm(0.0, 2.0), mm(8.5, 2.0), mm(8.5, 10.0)]);
}

#[test]
fn a_way_on_the_grid_is_moved_onto_the_exact_lines_of_its_ends() {
    let (s, e) = (mm(0.03, 0.04), mm(20.03, 0.04));
    let east = (1.0, 0.0);
    let grid = [
        mm(2.53, 0.04),
        mm(2.5, 0.0),
        mm(5.0, 0.0),
        mm(8.0, 3.0),
        mm(12.0, 3.0),
        mm(15.0, 0.0),
        mm(17.5, 0.0),
        mm(17.53, 0.04),
    ];
    let line = squared(&grid, (s, east), (e, east)).unwrap();
    let expected = [s, mm(5.04, 0.04), mm(8.0, 3.0), mm(12.0, 3.0), mm(14.96, 0.04), e];
    assert_eq!(line, expected);
}

#[test]
fn a_straight_way_between_ends_beside_each_other_steps_aside_in_its_middle() {
    let (s, e) = (mm(0.0, 0.0), mm(10.0, 1.0));
    let east = (1.0, 0.0);
    let line = squared(&[mm(2.0, 0.0), mm(8.0, 0.0)], (s, east), (e, east)).unwrap();
    assert_eq!(line, [s, mm(4.5, 0.0), mm(5.5, 1.0), e]);
    // It may not come back the way it left.
    assert_eq!(
        squared(&[mm(2.0, 0.0), mm(1.0, 0.0), mm(1.0, 5.0)], (s, east), (e, east)),
        None
    );
}
