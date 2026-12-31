use core::f64::consts::PI;

use zap_base::num::Nm;

use super::{Roll, Rolled, roll};
use crate::step::brep::tests::assert_closed;

const MM: i64 = 1_000_000;

/// A strip 12 mm wide that turns by `degrees` with its neutral fibre at 2.05 mm and 0.1 mm of thickness.
fn strip(degrees: f64, rings: Vec<Vec<[i64; 2]>>) -> Rolled {
    let angle = degrees * PI / 180.0;
    Rolled {
        rings,
        length: angle * 2_050_000.0,
        angle,
        inner: 2 * MM,
        outer: 2_100_000,
    }
}

fn whole(degrees: f64) -> Vec<[i64; 2]> {
    let end = (degrees * PI / 180.0 * 2_050_000.0).round() as i64;
    vec![[0, 0], [12 * MM, 0], [12 * MM, end], [0, end]]
}

fn volume(part: &zap_geom::cad::ModelPart) -> f64 {
    let at = |i: u32| part.positions[i as usize].map(|Nm(v)| v as f64 / 1e6);
    let of = |t: &[u32; 3]| {
        let [a, b, c] = [at(t[0]), at(t[1]), at(t[2])];
        a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0])
    };
    part.indices.as_chunks::<3>().0.iter().map(of).sum::<f64>() / 6.0
}

#[test]
fn a_strip_with_square_openings_is_exact_either_way_round() {
    for degrees in [30.0, 90.0, 180.0] {
        let opening = vec![
            [3 * MM, 200_000],
            [5 * MM, 200_000],
            [5 * MM, 700_000],
            [3 * MM, 700_000],
        ];
        let mut turned = whole(degrees);
        turned.reverse();
        for outer in [whole(degrees), turned] {
            let Some(Roll::Exact(brep)) = roll(&strip(degrees, vec![outer, opening.clone()])) else {
                panic!("not exact at {degrees}");
            };
            assert_closed(&brep);
            assert_eq!(brep.faces.len(), 10);
        }
    }
}

/// The volume is the flat area times the thickness: the neutral fibre keeps its length.
#[test]
fn a_strip_of_any_shape_closes_and_keeps_its_volume() {
    let end = whole(90.0)[2][1];
    let slanted = vec![[0, 0], [12 * MM, 0], [10 * MM, end], [2 * MM, end]];
    let opening: Vec<[i64; 2]> = vec![[5 * MM, MM], [6 * MM, 2 * MM], [7 * MM, MM], [6 * MM, 500_000]];
    let strip = strip(90.0, vec![slanted, opening]);
    let Some(Roll::Facets(part)) = roll(&strip) else {
        panic!("not faceted");
    };
    let shells = crate::step::mesh::of_solid(std::slice::from_ref(&part));
    assert_eq!(shells.len(), 1);
    assert!(shells[0].closed);
    assert_closed(&shells[0].brep);
    let flat = 10.0 * end as f64 / 1e6 - 1.5;
    let got = volume(&part);
    assert!((got - flat * 0.1).abs() < 0.002 * flat * 0.1, "{got} {flat}");
}

#[test]
fn a_bend_without_an_inner_radius_is_a_wedge() {
    let mut strip = strip(90.0, vec![whole(90.0)]);
    (strip.inner, strip.outer, strip.length) = (0, 100_000, PI / 2.0 * 50_000.0);
    strip.rings = vec![vec![[0, 0], [MM, 0], [MM, 78_540], [0, 78_540]]];
    let Some(Roll::Facets(part)) = roll(&strip) else {
        panic!("not faceted");
    };
    let shells = crate::step::mesh::of_solid(std::slice::from_ref(&part));
    assert!(shells.len() == 1 && shells[0].closed);
}

#[test]
fn nothing_is_made_of_nothing() {
    assert!(roll(&strip(90.0, vec![vec![[0, 0], [MM, 0], [2 * MM, 0]]])).is_none());
    assert!(roll(&strip(0.0, vec![whole(90.0)])).is_none());
}
