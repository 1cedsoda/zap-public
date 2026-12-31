use proptest::prelude::*;

use super::{Angle, Nm, Point2, Vec2};
use crate::num::Decimal;

fn d(text: &str) -> Decimal {
    Decimal::parse(text).unwrap()
}

fn v(x: i64, y: i64) -> Vec2 {
    Vec2::new(Nm(x), Nm(y))
}

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

#[test]
fn from_mm_is_exact() {
    assert_eq!(Nm::from_mm(d("0.1")), Some(Nm(100_000)));
    assert_eq!(Nm::from_mm(d("-2.54")), Some(Nm(-2_540_000)));
    assert_eq!(Nm::from_mm(d("0.000001")), Some(Nm(1)));
    assert_eq!(Nm::from_mm(d("0.0000010")), Some(Nm(1)));
    assert_eq!(Nm::from_mm(d("0.0000001")), None);
    assert_eq!(Nm::from_mm(d("1e3")), Some(Nm(1_000_000_000)));
    assert_eq!(Nm::from_mm(d("1e20")), None);
}

#[test]
fn to_mm_f64_converts() {
    assert_eq!(Nm(1_000_000).to_mm_f64().to_bits(), 1.0f64.to_bits());
    assert_eq!(Nm(-2_500_000).to_mm_f64().to_bits(), (-2.5f64).to_bits());
}

#[test]
fn nm_arithmetic_is_checked() {
    assert_eq!(Nm(2).checked_add(Nm(3)), Some(Nm(5)));
    assert_eq!(Nm(2).checked_sub(Nm(3)), Some(Nm(-1)));
    assert_eq!(Nm(2).checked_neg(), Some(Nm(-2)));
    assert_eq!(Nm(2).checked_mul_i64(-4), Some(Nm(-8)));
    assert_eq!(Nm(i64::MAX).checked_add(Nm(1)), None);
    assert_eq!(Nm(i64::MIN).checked_sub(Nm(1)), None);
    assert_eq!(Nm(i64::MIN).checked_neg(), None);
    assert_eq!(Nm(i64::MAX).checked_mul_i64(2), None);
}

#[test]
fn angles_normalize_and_convert() {
    assert_eq!(Angle(-90_000_000).normalized(), Angle(270_000_000));
    assert_eq!(Angle(720_000_001).normalized(), Angle(1));
    assert_eq!(Angle::FULL_TURN.normalized(), Angle::ZERO);
    assert_eq!(Angle::from_degrees_decimal(d("45.5")), Some(Angle(45_500_000)));
    assert_eq!(Angle::from_degrees_decimal(d("-90")), Some(Angle(-90_000_000)));
    assert_eq!(Angle::from_degrees_decimal(d("0.0000001")), None);
    assert!((Angle::RIGHT.to_radians_f64() - core::f64::consts::FRAC_PI_2).abs() < 1e-15);
    assert_eq!(Angle::RIGHT.checked_add(Angle::RIGHT), Some(Angle(180_000_000)));
    assert_eq!(Angle::ZERO.checked_sub(Angle::RIGHT), Some(Angle(-90_000_000)));
    assert_eq!(Angle(i64::MAX).checked_add(Angle(1)), None);
    assert_eq!(Angle(-90_000_000).quarter_turns(), Some(3));
    assert_eq!(Angle(450_000_000).quarter_turns(), Some(1));
    assert_eq!(Angle::ZERO.quarter_turns(), Some(0));
    assert_eq!(Angle(45_000_000).quarter_turns(), None);
}

#[test]
fn vector_products() {
    assert_eq!(v(1, 2).dot(v(3, 4)), 11);
    assert_eq!(v(1, 0).cross(v(0, 1)), 1);
    assert_eq!(v(0, 1).cross(v(1, 0)), -1);
    assert_eq!(v(3, 4).length_sq(), 25);
    assert!((v(3, 4).length_f64() - 5.0).abs() < 1e-12);
    assert_eq!(v(i64::MIN, i64::MIN).length_sq(), i128::MAX);
    let big = v(i64::MAX, i64::MIN);
    assert_eq!(
        big.cross(v(i64::MIN, i64::MAX)),
        i128::from(i64::MAX) * i128::from(i64::MAX) - (1i128 << 126)
    );
    assert_eq!(Vec2::ZERO.checked_add(v(1, -1)), Some(v(1, -1)));
    assert_eq!(v(1, 1).checked_sub(v(2, 2)), Some(v(-1, -1)));
    assert_eq!(v(1, i64::MIN).checked_neg(), None);
    assert_eq!(v(i64::MAX, 0).checked_add(v(1, 0)), None);
}

#[test]
fn quarter_rotations_are_exact() {
    assert_eq!(v(1, 2).rotate_quarter(0), v(1, 2));
    assert_eq!(v(1, 2).rotate_quarter(1), v(-2, 1));
    assert_eq!(v(1, 2).rotate_quarter(2), v(-1, -2));
    assert_eq!(v(1, 2).rotate_quarter(3), v(2, -1));
    assert_eq!(v(1, 2).rotate_quarter(5), v(-2, 1));
    assert_eq!(v(1, 2).rotate(Angle::RIGHT), Some(v(-2, 1)));
    assert_eq!(v(1, 2).rotate(Angle(-90_000_000)), Some(v(2, -1)));
    assert_eq!(v(i64::MIN, 0).rotate(Angle(180_000_000)), None);
    assert_eq!(v(i64::MIN, 0).rotate_quarter(2), v(i64::MAX, 0));
}

#[test]
fn other_rotations_round_to_whole_nanometers() {
    assert_eq!(
        v(1_000_000, 0).rotate(Angle(45_000_000)),
        Some(v(707_107, 707_107))
    );
    assert_eq!(
        v(1_000_000, 0).rotate(Angle(30_000_000)),
        Some(v(866_025, 500_000))
    );
    assert_eq!(v(i64::MAX, i64::MAX).rotate(Angle(45_000_000)), None);
}

#[test]
fn scaling_rounds_half_away() {
    assert_eq!(v(3, -3).checked_scale(1, 2), Some(v(2, -2)));
    assert_eq!(v(10, 20).checked_scale(3, 1), Some(v(30, 60)));
    assert_eq!(v(10, 20).checked_scale(1, 0), None);
    assert_eq!(v(i64::MAX, 0).checked_scale(2, 1), None);
    assert_eq!(v(i64::MAX, 0).checked_scale(-1, 1), Some(v(-i64::MAX, 0)));
}

#[test]
fn points() {
    assert_eq!(Point2::ORIGIN.checked_add(v(1, 2)), Some(p(1, 2)));
    assert_eq!(p(5, 5).checked_sub(p(2, 7)), Some(v(3, -2)));
    assert_eq!(p(i64::MAX, 0).checked_add(v(1, 0)), None);
    assert_eq!(p(0, 0).midpoint(p(3, -3)), p(2, -2));
    assert_eq!(
        p(i64::MAX, i64::MIN).midpoint(p(i64::MAX, i64::MIN)),
        p(i64::MAX, i64::MIN)
    );
    assert_eq!(p(i64::MAX, i64::MIN).midpoint(p(i64::MIN, i64::MAX)), p(-1, -1));
}

fn small() -> impl Strategy<Value = i64> {
    -(1i64 << 40)..(1i64 << 40)
}

fn quarter() -> impl Strategy<Value = Angle> {
    (-8i64..8).prop_map(|k| Angle(k * Angle::RIGHT.0))
}

proptest! {
    #[test]
    fn from_mm_round_trips_whole_nanometers(nm in any::<i64>(), extra in 0u32..10) {
        let scaled = i128::from(nm) * 10i128.pow(extra);
        prop_assert_eq!(Nm::from_mm(Decimal::new(scaled, 6 + extra)), Some(Nm(nm)));
    }

    #[test]
    fn from_mm_rejects_fractions_of_a_nanometer(nm in any::<i64>(), digit in 1i128..10) {
        let value = i128::from(nm) * 10 + if nm < 0 { -digit } else { digit };
        prop_assert_eq!(Nm::from_mm(Decimal::new(value, 7)), None);
    }

    #[test]
    fn from_mm_matches_parsed_text(nm in any::<i64>()) {
        let text = format!("{nm}e-6");
        prop_assert_eq!(Nm::from_mm(d(&text)), Some(Nm(nm)));
    }

    #[test]
    fn normalized_is_in_range_and_same_direction(a in any::<i64>()) {
        let n = Angle(a).normalized();
        prop_assert!((0..Angle::FULL_TURN.0).contains(&n.0));
        prop_assert_eq!((i128::from(a) - i128::from(n.0)) % i128::from(Angle::FULL_TURN.0), 0);
    }

    #[test]
    fn four_quarter_turns_are_the_identity(x in any::<i64>(), y in any::<i64>()) {
        prop_assume!(x != i64::MIN && y != i64::MIN);
        let w = v(x, y);
        prop_assert_eq!(w.rotate_quarter(1).rotate_quarter(1).rotate_quarter(1).rotate_quarter(1), w);
        prop_assert_eq!(w.rotate_quarter(1).rotate_quarter(3), w);
        prop_assert_eq!(w.rotate_quarter(2), w.checked_neg().unwrap());
    }

    #[test]
    fn quarter_rotations_compose(x in small(), y in small(), a in quarter(), b in quarter()) {
        let w = v(x, y);
        let both = w.rotate(a).and_then(|r| r.rotate(b));
        prop_assert_eq!(both, w.rotate(a.checked_add(b).unwrap()));
        prop_assert_eq!(w.rotate(a), Some(w.rotate_quarter(a.quarter_turns().unwrap())));
    }

    #[test]
    fn rotation_keeps_length_and_cross_dot(x in small(), y in small(), a in quarter()) {
        let w = v(x, y);
        let r = w.rotate(a).unwrap();
        prop_assert_eq!(r.length_sq(), w.length_sq());
        let u = v(y, -x);
        let ur = u.rotate(a).unwrap();
        prop_assert_eq!(r.dot(ur), w.dot(u));
        prop_assert_eq!(r.cross(ur), w.cross(u));
    }

    #[test]
    fn any_rotation_is_within_a_nanometer_of_the_circle(x in small(), y in small(), deg in 0i64..360_000_000) {
        let w = v(x, y);
        let r = w.rotate(Angle(deg)).unwrap();
        // Rounding moves each coordinate by at most half a nanometer plus float error.
        prop_assert!((r.length_f64() - w.length_f64()).abs() <= 1.0 + w.length_f64() * 1e-12);
    }

    #[test]
    fn point_vector_round_trip(ax in small(), ay in small(), bx in small(), by in small()) {
        let (a, b) = (p(ax, ay), p(bx, by));
        let delta = b.checked_sub(a).unwrap();
        prop_assert_eq!(a.checked_add(delta), Some(b));
        let m = a.midpoint(b);
        prop_assert_eq!(m, b.midpoint(a));
        prop_assert!((2 * (m.x.0 - ax) - (bx - ax)).abs() <= 1);
    }
}

#[test]
fn review_helpers() {
    use core::cmp::Ordering;
    let p = |x: i64, y: i64| Point2::new(Nm(x), Nm(y));
    assert_eq!(Nm(1).midpoint(Nm(2)), Nm(2));
    assert_eq!(Nm(-1).midpoint(Nm(-2)), Nm(-2));
    assert_eq!(Nm(3).midpoint(Nm(4)), p(3, 0).midpoint(p(4, 0)).x);
    assert_eq!(Nm::from_nm(7).get(), 7);

    assert_eq!(p(0, 0).lerp(p(10, -10), 1, 2), Some(p(5, -5)));
    assert_eq!(p(0, 0).lerp(p(3, 3), 1, 2), Some(p(2, 2)));
    assert_eq!(p(0, 0).lerp(p(1, 1), 1, 0), None);

    assert_eq!(Point2::orient(p(0, 0), p(1, 0), p(0, 1)), Some(1));
    assert_eq!(Point2::orient(p(0, 0), p(0, 1), p(1, 0)), Some(-1));
    assert_eq!(Point2::orientation(p(0, 0), p(1, 0), p(0, 1)), Ordering::Greater);
    assert_eq!(Point2::orientation(p(0, 0), p(2, 2), p(4, 4)), Ordering::Equal);
    let (lo, hi) = (i64::MIN, i64::MAX);
    assert_eq!(Point2::orient(p(lo, lo), p(hi, lo), p(lo, hi)), None);
    assert_eq!(
        Point2::orientation(p(lo, lo), p(hi, lo), p(lo, hi)),
        Ordering::Greater
    );
    assert_eq!(
        Point2::orientation(p(lo, lo), p(lo, hi), p(hi, lo)),
        Ordering::Less
    );

    let square = [p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
    assert_eq!(Point2::ring_area2(&square), Some(200));
    let mut cw = square;
    cw.reverse();
    assert_eq!(Point2::ring_area2(&cw), Some(-200));
    assert_eq!(Point2::ring_area2(&[]), Some(0));

    assert_eq!(
        Angle::from_radians_f64(core::f64::consts::FRAC_PI_2),
        Some(Angle::RIGHT)
    );
    assert_eq!(
        Angle::from_radians_f64(-core::f64::consts::FRAC_PI_2),
        Some(Angle(270_000_000))
    );
    assert_eq!(Angle::from_radians_f64(f64::NAN), None);
    let a = Angle(12_345_678);
    assert_eq!(Angle::from_radians_f64(a.to_radians_f64()), Some(a));
}

#[test]
fn from_radians_reduces_huge_angles() {
    assert!(Angle::from_radians_f64(1e20).is_some());
    assert!(Angle::from_radians_f64(-1e20).is_some());
}

#[test]
fn lerp_and_orient_away_from_the_origin() {
    assert_eq!(p(10, 10).lerp(p(20, 30), 1, 2), Some(p(15, 20)));
    assert_eq!(Point2::orient(p(1, 2), p(4, 3), p(2, 6)), Some(11));
    assert_eq!(Point2::orient(p(1, 2), p(2, 6), p(4, 3)), Some(-11));
}

proptest! {
    #[test]
    fn orientation_is_the_sign_of_orient(
        a in any::<(i32, i32)>(),
        b in any::<(i32, i32)>(),
        c in any::<(i32, i32)>(),
    ) {
        let pt = |(x, y): (i32, i32)| p(i64::from(x), i64::from(y));
        let (a, b, c) = (pt(a), pt(b), pt(c));
        let orient = Point2::orient(a, b, c).unwrap();
        prop_assert_eq!(Point2::orientation(a, b, c), orient.cmp(&0));
    }

    #[test]
    fn orientation_of_collinear_points_is_equal(x in any::<i32>(), y in any::<i32>(), k in -4i64..4) {
        let a = p(0, 0);
        let b = p(i64::from(x), i64::from(y));
        let c = p(i64::from(x) * k, i64::from(y) * k);
        prop_assert_eq!(Point2::orientation(a, b, c), core::cmp::Ordering::Equal);
    }
}
