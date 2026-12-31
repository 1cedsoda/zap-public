use core::cmp::Ordering;

use proptest::prelude::*;

use super::*;
use crate::num::testing::{Exact, encloses, finite, rational as oracle_f64};

fn r(n: i128, d: i128) -> Rational {
    Rational::new(n, d).unwrap()
}

fn oracle(x: &Rational) -> Exact {
    Exact::int(x.numerator()).div(&Exact::int(x.denominator()))
}

/// Parts of every size: small ones, 64-bit ones and ones that overflow in a product.
fn part() -> impl Strategy<Value = i128> {
    prop_oneof![
        -100i128..100,
        any::<i64>().prop_map(i128::from),
        any::<i128>().prop_filter("min", |n| *n != i128::MIN),
    ]
}

fn any_rational() -> impl Strategy<Value = Rational> {
    (part(), part()).prop_filter_map("zero denominator", |(n, d)| Rational::new(n, d))
}

#[test]
fn lowest_terms_and_a_positive_denominator() {
    assert_eq!(r(6, -4), r(-3, 2));
    assert_eq!((r(6, -4).numerator(), r(6, -4).denominator()), (-3, 2));
    assert_eq!(r(0, -7), Rational::ZERO);
    assert_eq!(Rational::new(1, 0), None);
    assert_eq!(Rational::new(i128::MIN, 1), None);
    assert_eq!(r(1, 3).to_string(), "1/3");
}

#[test]
fn a_third_times_three_is_one() {
    let third = Rational::ONE.checked_div(Rational::int(3)).unwrap();
    assert_eq!(third.checked_mul(Rational::int(3)), Some(Rational::ONE));
    assert_eq!(r(2, 3).checked_powi(-2), Some(r(9, 4)));
    assert_eq!(Rational::ZERO.checked_recip(), None);
}

#[test]
fn overflow_is_none() {
    let huge = r(i128::MAX, 1);
    assert_eq!(huge.checked_add(Rational::ONE), None);
    assert_eq!(huge.checked_mul(Rational::int(2)), None);
    assert_eq!(r(1, i128::MAX).checked_mul(r(1, 2)), None);
    assert_eq!(Rational::pow10(39), None);
    assert_eq!(Rational::pow10(-38).unwrap().denominator(), 10i128.pow(38));
}

#[test]
fn coordinates_round_to_nearest_ties_to_even() {
    assert_eq!(r(1, 2).round_scaled(1), Some((0, false)));
    assert_eq!(r(3, 2).round_scaled(1), Some((2, false)));
    assert_eq!(r(5, 2).round_scaled(1), Some((2, false)));
    assert_eq!(r(-5, 2).round_scaled(1), Some((-2, false)));
    assert_eq!(r(-7, 2).round_scaled(1), Some((-4, false)));
    assert_eq!(r(1, 3000).round_scaled(1_000_000_000), Some((333_333, false)));
    assert_eq!(
        r(127, 10_000_000).round_scaled(1_000_000_000),
        Some((12_700, true))
    );
    // The denominator alone leaves no room for a product in 128 bits.
    assert_eq!(
        r(i128::MAX - 1, i128::MAX).round_scaled(1_000_000_000),
        Some((1_000_000_000, false))
    );
    assert_eq!(r(i128::MAX, 1).round_scaled(1_000_000_000), None);
}

proptest! {
    #[test]
    fn arithmetic_agrees_with_the_oracle(a in any_rational(), b in any_rational()) {
        let (x, y) = (oracle(&a), oracle(&b));
        if let Some(sum) = a.checked_add(b) {
            prop_assert_eq!(oracle(&sum), x.add(&y));
        }
        if let Some(product) = a.checked_mul(b) {
            prop_assert_eq!(oracle(&product), x.mul(&y));
        }
        if let Some(quotient) = a.checked_div(b) {
            prop_assert_eq!(oracle(&quotient), x.div(&y));
        }
        prop_assert_eq!(a.checked_add(b), b.checked_add(a));
        prop_assert_eq!(a.checked_mul(b), b.checked_mul(a));
    }

    #[test]
    fn results_are_normalized(a in any_rational(), b in any_rational()) {
        for x in [a.checked_add(b), a.checked_mul(b), a.checked_div(b)].into_iter().flatten() {
            prop_assert_eq!(Rational::new(x.numerator(), x.denominator()), Some(x));
        }
    }

    #[test]
    fn small_operations_never_overflow(a in -1_000_000_000i128..1_000_000_000, b in 1i128..1_000_000_000,
                                       c in -1_000_000_000i128..1_000_000_000, d in 1i128..1_000_000_000) {
        let (x, y) = (r(a, b), r(c, d));
        prop_assert!(x.checked_add(y).is_some() && x.checked_mul(y).is_some());
        prop_assert_eq!(x.checked_add(y).unwrap().checked_sub(y), Some(x));
    }

    #[test]
    fn order_is_exact(a in any_rational(), b in any_rational()) {
        prop_assert_eq!(a.cmp(&b), oracle(&a).cmp(&oracle(&b)));
    }

    #[test]
    fn order_against_floats_is_exact(a in any_rational(), x in finite()) {
        prop_assert_eq!(a.cmp_f64(x), oracle(&a).cmp(&oracle_f64(x)));
        prop_assert_eq!(a.cmp_f64(f64::INFINITY), Ordering::Less);
        prop_assert_eq!(a.cmp_f64(f64::NEG_INFINITY), Ordering::Greater);
    }

    #[test]
    fn floats_convert_exactly_or_not_at_all(x in finite()) {
        if let Some(exact) = Rational::from_f64(x) {
            prop_assert_eq!(oracle(&exact), oracle_f64(x));
            prop_assert_eq!(exact.to_f64().to_bits(), (x + 0.0).to_bits());
        }
    }

    #[test]
    fn the_enclosure_is_the_tightest(a in any_rational()) {
        let iv = a.enclosure();
        prop_assert!(encloses(&iv, &oracle(&a)));
        prop_assert!(iv.single_point().is_some() || iv.lo().next_up().to_bits() == iv.hi().to_bits());
        let nearest = a.to_f64();
        prop_assert!(iv.contains(nearest));
    }

    #[test]
    fn rounding_is_within_half_a_unit(a in any_rational(), scale in 1u64..1_000_000_000_000) {
        if let Some((n, exact)) = a.round_scaled(scale) {
            let scaled = oracle(&a).mul(&Exact::int(i128::from(scale)));
            let error = scaled.sub(&Exact::int(i128::from(n)));
            let half = Exact::int(1).div(&Exact::int(2));
            prop_assert!(error.cmp(&half).is_le() && error.cmp(&half.neg()).is_ge());
            prop_assert_eq!(exact, error.is_zero());
        }
    }
}
