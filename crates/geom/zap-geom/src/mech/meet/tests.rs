use zap_base::num::{Angle, Nm, Point2};

use super::{Meeting, Shell, highest_over, meet};
use crate::cad::Pose;
use crate::footprint::{Body3d, Material, Solid};
use crate::poly::Shape;

const MM: i64 = 1_000_000;

fn um(v: [i64; 3]) -> [Nm; 3] {
    v.map(|v| Nm(v * 1_000))
}

/// A box between two corners in micrometres.
fn cuboid(min: [i64; 3], max: [i64; 3]) -> Shell {
    let mut body = Body3d::default();
    body.push(Material::Plastic, Solid::cuboid(um(min), um(max)));
    Shell::of(&body, &Pose::default())
}

/// A housing of 20 x 20 x 10 mm with walls of 1 mm, open at the top.
fn housing() -> Shell {
    let ring =
        |a: i64, b: i64| [(a, a), (b, a), (b, b), (a, b)].map(|(x, y)| Point2::new(Nm(x * MM), Nm(y * MM)));
    let mut body = Body3d::default();
    body.push(
        Material::Plastic,
        Solid::cuboid(um([0; 3]), um([20_000, 20_000, 1_000])),
    );
    let walls = Solid::Swept {
        outer: ring(0, 20).to_vec(),
        holes: vec![ring(1, 19).to_vec()],
        from: Nm(0),
        to: Nm(10 * MM),
        pose: Pose::default(),
    };
    body.push(Material::Plastic, walls);
    Shell::of(&body, &Pose::default())
}

fn overlap(a: &Shell, b: &Shell) -> bool {
    let (there, back) = (meet(a, b, Nm(0)), meet(b, a, Nm(0)));
    assert_eq!(there.is_some(), back.is_some(), "it depends on the order");
    matches!(there, Some(Meeting::Overlap { .. }))
}

#[test]
fn what_rests_on_or_beside_something_does_not_collide() {
    let base = cuboid([0; 3], [10_000, 10_000, 2_000]);
    for (min, max) in [
        ([2_000, 2_000, 2_000], [4_000, 4_000, 5_000]),
        // Flush with an edge, and taller than its neighbour.
        ([0, 0, 2_000], [10_000, 10_000, 3_000]),
        ([10_000, 0, 0], [12_000, 10_000, 9_000]),
        // Pressed in by less than a chord of an imported model may be off.
        ([2_000, 2_000, 1_970], [4_000, 4_000, 5_000]),
    ] {
        assert!(!overlap(&base, &cuboid(min, max)), "{min:?} {max:?}");
    }
}

#[test]
fn overlaps_are_found_whatever_way_the_bodies_lie() {
    let base = cuboid([0; 3], [10_000, 10_000, 2_000]);
    for (min, max) in [
        // Sunk in, through, inside, the same, and shifted along a common outline.
        ([2_000, 2_000, 1_500], [4_000, 4_000, 5_000]),
        ([2_000, 2_000, -3_000], [4_000, 4_000, 5_000]),
        ([2_000, 2_000, 500], [4_000, 4_000, 1_500]),
        ([0, 0, 0], [10_000, 10_000, 2_000]),
        ([0, 0, 1_000], [10_000, 10_000, 3_000]),
        ([9_500, 9_500, 1_500], [20_000, 20_000, 9_000]),
    ] {
        assert!(overlap(&base, &cuboid(min, max)), "{min:?} {max:?}");
    }
}

#[test]
fn a_part_in_a_housing_collides_with_its_walls_only() {
    let housing = housing();
    assert!(!overlap(
        &housing,
        &cuboid([5_000, 5_000, 1_000], [15_000, 15_000, 9_000])
    ));
    assert!(!overlap(
        &housing,
        &cuboid([1_000, 1_000, 1_000], [19_000, 19_000, 9_000])
    ));
    assert!(overlap(
        &housing,
        &cuboid([5_000, 5_000, 3_000], [19_500, 15_000, 9_000])
    ));
    // A plug through the wall.
    assert!(overlap(
        &housing,
        &cuboid([15_000, 5_000, 3_000], [30_000, 8_000, 6_000])
    ));
}

#[test]
fn the_gap_is_that_between_the_nearest_points() {
    let a = cuboid([0; 3], [1_000, 1_000, 1_000]);
    let b = cuboid([1_300, 1_400, 0], [2_000, 2_000, 1_000]);
    let Some(Meeting::Near { gap, .. }) = meet(&a, &b, Nm(MM)) else {
        panic!("0.5 mm apart");
    };
    assert_eq!(gap, Nm(500_000));
    assert_eq!(meet(&a, &b, Nm(499_000)), None);
    let turned = Pose {
        at: um([0, 0, 1_000]),
        rot: [Angle(45_000_000), Angle(0), Angle(0)],
    };
    let mut body = Body3d::default();
    body.push(
        Material::Metal,
        Solid::cuboid(um([0; 3]), um([1_000, 1_000, 1_000])),
    );
    // It stands on an edge that lies on the box.
    let edge = Shell::of(&body, &turned);
    assert!(matches!(
        meet(&a, &edge, Nm(100)),
        Some(Meeting::Near { gap: Nm(0..=1), .. })
    ));
}

#[test]
fn a_height_counts_where_the_body_is_over_the_area() {
    // A slope from 0 to 10 mm height over 10 mm.
    let profile = [(0, 0), (10, 0), (10, 10)].map(|(x, z)| Point2::new(Nm(x * MM), Nm(z * MM)));
    let mut body = Body3d::default();
    body.push(
        Material::Plastic,
        Solid::Prism {
            axis: crate::footprint::Axis::Y,
            profile: profile.to_vec(),
            from: Nm(0),
            to: Nm(5 * MM),
        },
    );
    let slope = Shell::of(&body, &Pose::default());
    let area =
        |x: i64| Shape::rect(Point2::new(Nm(-MM), Nm(-MM)), Point2::new(Nm(x * MM), Nm(9 * MM))).unwrap();
    assert_eq!(highest_over(&slope, &area(4)).unwrap().0, Nm(4 * MM));
    assert_eq!(highest_over(&slope, &area(20)).unwrap().0, Nm(10 * MM));
    let beside = Shape::rect(Point2::new(Nm(11 * MM), Nm(0)), Point2::new(Nm(12 * MM), Nm(MM)));
    assert_eq!(highest_over(&slope, &beside.unwrap()), None);
}
