use zap_geom::board::relation::tracks::is_round;

use super::*;

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000), Nm(y * 1_000))
}

fn stops(points: &[(i64, i64)], seam: Option<usize>) -> Vec<Stop> {
    let stop = |(i, (x, y)): (usize, &(i64, i64))| Stop {
        at: at(*x, *y),
        seam: seam == Some(i),
    };
    points.iter().enumerate().map(stop).collect()
}

fn is_round_everywhere(course: &[Stop], radius: Nm) -> bool {
    course
        .windows(3)
        .all(|w| is_round([w[0].at, w[1].at, w[2].at], radius))
}

#[test]
fn a_corner_becomes_an_arc_of_the_radius_between_the_same_ends() {
    for (radius, last) in [
        (1_000, (10_000, 10_000)),
        (3_000, (15_000, 5_000)),
        (2_000, (4_000, -8_000)),
    ] {
        let radius = Nm(radius * 1_000);
        let old = stops(&[(0, 0), (10_000, 0), last], None);
        let new = rounded(&old, radius, |_, _| true).expect("there is room");
        assert_eq!((new.first(), new.last()), (old.first(), old.last()));
        assert!(!new.iter().any(|s| s.at == old[1].at), "the corner is gone");
        assert!(is_round_everywhere(&new, radius), "{radius:?} {last:?}");
        assert!(
            !is_round_everywhere(&new, Nm(radius.0 * 11 / 10)),
            "no larger than asked"
        );
        assert_eq!(rounded(&new, radius, |_, _| true), None, "it is round already");
    }
}

#[test]
fn a_node_at_a_corner_moves_to_the_middle_of_the_arc() {
    let new = rounded(
        &stops(&[(0, 0), (10_000, 0), (10_000, 10_000)], Some(1)),
        Nm(1_000_000),
        |_, _| true,
    );
    let new = new.expect("there is room");
    let seams: Vec<usize> = (0..new.len()).filter(|i| new[*i].seam).collect();
    assert_eq!(seams.len(), 1);
    let node = new[seams[0]].at;
    // On the diagonal of the corner.
    assert!((node.x.0 - 10_000_000 + node.y.0).abs() <= 2, "{node:?}");
}

#[test]
fn a_corner_without_room_stays() {
    let short = stops(&[(0, 0), (500, 0), (500, 10_000)], None);
    assert_eq!(rounded(&short, Nm(1_000_000), |_, _| true), None);
    let open = stops(&[(0, 0), (10_000, 0), (10_000, 10_000)], None);
    assert_eq!(rounded(&open, Nm(1_000_000), |_, _| false), None);
    // Back the way it came, and straight on.
    let back = stops(&[(0, 0), (10_000, 0), (0, 0)], None);
    assert_eq!(rounded(&back, Nm(1_000_000), |_, _| true), None);
    let on = stops(&[(0, 0), (10_000, 0), (20_000, 0)], None);
    assert_eq!(rounded(&on, Nm(1_000_000), |_, _| true), None);
}
