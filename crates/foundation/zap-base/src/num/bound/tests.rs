use super::*;

fn exact(n: i128, d: i128) -> Bound {
    Bound::Exact(Rational::new(n, d).unwrap())
}

#[test]
fn exact_operations_stay_exact() {
    let third = Bound::ONE.div(&Bound::from(3i64));
    assert_eq!(third, exact(1, 3));
    assert_eq!(third.mul(&Bound::from(3i64)), Bound::ONE);
    assert_eq!(exact(1, 10).add(&exact(1, 5)), exact(3, 10));
    assert_eq!(exact(2, 3).powi(-3), exact(27, 8));
    assert_eq!(exact(1, 2).neg(), exact(-1, 2));
}

#[test]
fn an_overflow_falls_back_to_an_enclosure() {
    let big = exact(i128::MAX, 3);
    let square = big.mul(&big);
    assert!(!square.is_exact());
    let iv = square.enclosure();
    let expected = big.to_f64() * big.to_f64();
    assert!(iv.contains(expected) && iv.width() <= expected * 1e-15);
}

#[test]
fn a_divisor_that_may_be_zero_leaves_nothing_known() {
    assert_eq!(Bound::ONE.div(&Bound::ZERO), Bound::UNKNOWN);
    assert_eq!(Bound::ZERO.powi(-1), Bound::UNKNOWN);
}

#[test]
fn an_enclosure_without_width_is_the_number() {
    assert_eq!(Bound::approx(Interval::point(4.0).sqrt()), Bound::from(2i64));
    assert!(!Bound::approx(Interval::point(2.0).sqrt()).is_exact());
    assert_eq!(Bound::from(0.5), exact(1, 2));
    assert_eq!(Bound::from(f64::NAN), Bound::UNKNOWN);
}

#[test]
fn approximate_numbers_round_when_they_name_one_coordinate() {
    let diagonal = Bound::approx(Interval::point(2.0).sqrt());
    assert_eq!(diagonal.round_scaled(1_000_000_000), Some((1_414_213_562, false)));
    assert_eq!(Bound::Approx(Interval::new(1.0, 2.0)).round_scaled(1000), None);
    assert_eq!(Bound::UNKNOWN.round_scaled(1), None);
}
