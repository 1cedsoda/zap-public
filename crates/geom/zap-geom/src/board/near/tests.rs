use proptest::prelude::*;

use super::*;
use crate::poly::stroke_track;

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn areas() -> impl Strategy<Value = Vec<Area>> {
    let area = (-50_i64..50, -50_i64..50, 0_i64..60, 0_i64..12);
    let area = area.prop_map(|(x, y, w, h)| {
        let mm = 700_001;
        (x * mm, y * mm, (x + w) * mm, (y + h) * mm)
    });
    prop::collection::vec(area, 0..40)
}

proptest! {
    #[test]
    fn a_grid_finds_what_a_scan_finds(areas in areas(), asked in areas()) {
        let near = Near::of(areas.iter().copied());
        for q in asked {
            let scan: Vec<usize> = (0..areas.len()).filter(|i| meets(areas[*i], q)).collect();
            prop_assert_eq!(near.all(q), scan);
            let shares = |a: &Area| a.0 < q.2 && q.0 < a.2 && a.1 < q.3 && q.1 < a.3;
            prop_assert_eq!(near.overlaps(q), areas.iter().any(shares));
        }
    }

    /// A plane with holes against small pieces of track, in and out of the holes and across their edges.
    #[test]
    fn rings_answer_like_the_whole_shape(
        holes in prop::collection::vec((-40_i64..40, -40_i64..40, 1_i64..9), 0..30),
        small in prop::collection::vec((-45_i64..45, -45_i64..45, -5_i64..5, -5_i64..5), 1..12),
    ) {
        let unit = 333_337;
        let disk = |&(x, y, r): &(i64, i64, i64)| Shape::circle(pt(x * unit, y * unit), Nm(r * unit / 2), Nm(5_000)).unwrap();
        let holes: Vec<Shape> = holes.iter().map(disk).collect();
        let plane = Shape::rect(pt(-42 * unit, -42 * unit), pt(42 * unit, 42 * unit)).unwrap();
        let plane = plane.difference(&Shape::union_all(&holes));
        let rings = Rings::of(&plane);
        for (x, y, dx, dy) in small {
            let (a, b) = (pt(x * unit, y * unit), pt((x + dx) * unit, (y + dy) * unit + 1));
            let track = stroke_track(&[a, b], Nm(250_000), Nm(5_000)).unwrap();
            prop_assert_eq!(rings.intersection(&track), track.intersection(&plane));
            prop_assert_eq!(rings.overlaps(&track), track.overlaps(&plane));
            prop_assert_eq!(rings.contains(a), plane.contains(a));
        }
    }
}
