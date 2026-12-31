use crate::poly::{Shape, clearance_violation};
use zap_base::num::{Nm, Point2};

use super::{Prepared, apart};

fn ring(points: &[(i64, i64)]) -> Shape {
    let pts: Vec<Point2> = points.iter().map(|&(x, y)| Point2::new(Nm(x), Nm(y))).collect();
    Shape::from_contours(&[pts]).expect("shape")
}

/// A fixed-seed generator.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        i64::try_from(self.0 % 4_000_000).unwrap_or(0)
    }
}

#[test]
fn apart_agrees_with_the_booleans() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let tolerance = Nm(5_000);
    let mut both = (0, 0);
    for _ in 0..400 {
        let (x, y, w, h) = (
            rng.next(),
            rng.next(),
            rng.next() / 4 + 10_000,
            rng.next() / 4 + 10_000,
        );
        let a = ring(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
        let (u, v, s) = (rng.next(), rng.next(), rng.next() / 3 + 10_000);
        let b = ring(&[(u, v), (u + s, v + s / 3), (u + s / 2, v + s)]);
        let gap = Nm(rng.next() / 8);
        let fast = apart(&a, &b, gap);
        let violation = clearance_violation(&a, &b, gap, tolerance).expect("offset");
        let overlap = a.intersection(&b);
        // A proper crossing means overlapping interiors.
        if Prepared::new(&a).crosses(&Prepared::new(&b)) {
            assert!(!overlap.is_empty(), "{a:?} {b:?}");
        }
        if let Some(touching) = Prepared::new(&a).touching(&Prepared::new(&b)) {
            assert_eq!(touching, !overlap.is_empty(), "{a:?} {b:?}");
        }
        if fast {
            // Sound: whatever `apart` lets through has neither a violation nor an overlap.
            assert!(violation.is_empty() && overlap.is_empty(), "{a:?} {b:?} {gap:?}");
            both.0 += 1;
        } else {
            both.1 += 1;
        }
    }
    // Both answers occur.
    assert!(both.0 > 20 && both.1 > 20, "{both:?}");
}

#[test]
fn a_shape_inside_another_touches_it_and_one_in_its_hole_does_not() {
    let square = |lo: i64, hi: i64| [(lo, lo), (hi, lo), (hi, hi), (lo, hi)];
    let frame = ring(&square(0, 9_000_000)).difference(&ring(&square(3_000_000, 6_000_000)));
    let touching = |b: &Shape| Prepared::new(b).touching(&Prepared::new(&frame));
    assert_eq!(touching(&ring(&square(1_000_000, 2_000_000))), Some(true));
    assert_eq!(touching(&ring(&square(4_000_000, 5_000_000))), Some(false));
    // Edge on edge is left to the booleans.
    assert_eq!(touching(&ring(&square(4_000_000, 6_000_000))), None);
}

#[test]
fn containment_and_holes_are_seen() {
    let outer = ring(&[(0, 0), (10_000_000, 0), (10_000_000, 10_000_000), (0, 10_000_000)]);
    let small = ring(&[
        (4_000_000, 4_000_000),
        (5_000_000, 4_000_000),
        (5_000_000, 5_000_000),
        (4_000_000, 5_000_000),
    ]);
    // Inside the copper: not apart.
    assert!(!apart(&outer, &small, Nm(100)));
    assert!(!apart(&small, &outer, Nm(100)));
    // In a hole with room around it: apart; too close to the hole's edge: not.
    let hole: Vec<Point2> = [
        (3_000_000, 3_000_000),
        (3_000_000, 6_000_000),
        (6_000_000, 6_000_000),
        (6_000_000, 3_000_000),
    ]
    .iter()
    .map(|&(x, y)| Point2::new(Nm(x), Nm(y)))
    .collect();
    let outer_ring: Vec<Point2> = [(0, 0), (10_000_000, 0), (10_000_000, 10_000_000), (0, 10_000_000)]
        .iter()
        .map(|&(x, y)| Point2::new(Nm(x), Nm(y)))
        .collect();
    let holed = Shape::from_contours(&[outer_ring, hole]).expect("holed");
    assert!(apart(&holed, &small, Nm(900_000)));
    assert!(!apart(&holed, &small, Nm(1_100_000)));
    // Prepared once, asked twice.
    let p = Prepared::new(&holed);
    assert!(p.apart(&Prepared::new(&small), Nm(500_000)));
}
