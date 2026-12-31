use proptest::prelude::*;

use super::{div_round_half_away, round_f64_to_i64};

#[test]
fn halves_round_away_from_zero() {
    assert_eq!(div_round_half_away(5, 2), Some(3));
    assert_eq!(div_round_half_away(-5, 2), Some(-3));
    assert_eq!(div_round_half_away(5, -2), Some(-3));
    assert_eq!(div_round_half_away(-5, -2), Some(3));
    assert_eq!(div_round_half_away(7, 3), Some(2));
    assert_eq!(div_round_half_away(8, 3), Some(3));
    assert_eq!(div_round_half_away(-8, 3), Some(-3));
    assert_eq!(div_round_half_away(6, 3), Some(2));
    assert_eq!(div_round_half_away(1, 0), None);
    assert_eq!(div_round_half_away(i128::MIN, -1), None);
    assert_eq!(div_round_half_away(i128::MAX, i128::MIN), Some(-1));
    assert_eq!(div_round_half_away(i128::MIN, i128::MIN), Some(1));
}

#[test]
fn floats_round_half_away() {
    assert_eq!(round_f64_to_i64(0.5), Some(1));
    assert_eq!(round_f64_to_i64(-0.5), Some(-1));
    assert_eq!(round_f64_to_i64(2.4999), Some(2));
    assert_eq!(round_f64_to_i64(-2.5), Some(-3));
    assert_eq!(round_f64_to_i64(f64::NAN), None);
    assert_eq!(round_f64_to_i64(f64::INFINITY), None);
    assert_eq!(round_f64_to_i64(9.223_372_036_854_776e18), None);
    assert_eq!(round_f64_to_i64(-9.223_372_036_854_776e18), Some(i64::MIN));
}

proptest! {
    #[test]
    fn rounded_quotient_is_nearest(n in any::<i64>(), d in any::<i64>()) {
        prop_assume!(d != 0);
        let (n, d) = (i128::from(n), i128::from(d));
        let q = div_round_half_away(n, d).unwrap();
        // |n - q d| <= |d| / 2, i.e. |2 (n - q d)| <= |d|.
        prop_assert!((2 * (n - q * d)).abs() <= d.abs());
    }
}

#[test]
fn integer_helpers() {
    use super::{div_round_half_away_i64, gcd_u128, isqrt_exact, isqrt_u128, midpoint_i64};
    assert_eq!(div_round_half_away_i64(5, 2), Some(3));
    assert_eq!(div_round_half_away_i64(i128::from(i64::MAX) * 4, 2), None);
    assert_eq!(midpoint_i64(1, 2), 2);
    assert_eq!(midpoint_i64(-1, -2), -2);
    assert_eq!(midpoint_i64(i64::MAX, i64::MAX), i64::MAX);
    assert_eq!(midpoint_i64(i64::MIN, i64::MAX), -1);
    assert_eq!(midpoint_i64(i64::MIN, i64::MIN), i64::MIN);
    assert_eq!(isqrt_u128(u128::MAX), u128::from(u64::MAX));
    assert_eq!(isqrt_exact(49), Some(7));
    assert_eq!(isqrt_exact(50), None);
    assert_eq!(isqrt_exact(-4), None);
    // Above 2^106 a float root is off by more than one; the integer root is exact.
    let big = (1i128 << 62) + 12_345;
    assert_eq!(isqrt_exact(big * big), Some(big));
    assert_eq!(isqrt_exact(big * big + 1), None);
    assert_eq!(gcd_u128(12, 18), 6);
    assert_eq!(gcd_u128(0, 7), 7);
    assert_eq!(gcd_u128(0, 0), 0);
}

#[test]
fn zero_is_a_perfect_square() {
    assert_eq!(super::isqrt_exact(0), Some(0));
    assert_eq!(super::isqrt_exact(49), Some(7));
    assert_eq!(super::isqrt_exact(-4), None);
}
