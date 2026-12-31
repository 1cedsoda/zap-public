use core::cmp::Ordering;

use proptest::prelude::*;

use super::Sci;

fn s(x: f64) -> String {
    Sci::from_f64(x).map(|v| v.to_string()).unwrap_or_default()
}

#[test]
fn normalizes_trailing_zeros() {
    assert_eq!(Sci::new(4700, 0), Sci::new(47, 2));
    assert_eq!(Sci::new(0, 9), Sci::ZERO);
    assert_eq!(Sci::new(4700, 0).digits(), 2);
    assert_eq!(Sci::new(47, 2).leading_exponent(), 3);
    assert_eq!(Sci::new(47, -3).leading_exponent(), -2);
}

#[test]
fn shortest_round_trip() {
    assert_eq!(s(0.1), "0.1");
    assert_eq!(s(3.3), "3.3");
    assert_eq!(s(-2.5), "-2.5");
    assert_eq!(s(0.0), "0");
    assert_eq!(s(-0.0), "0");
    assert_eq!(s(4700.0), "4700");
    assert_eq!(s(4.7e-9), "4.7e-9");
    assert_eq!(s(1e12), "1e12");
    assert_eq!(s(1234567.0), "1234567");
    assert_eq!(s(12345678.0), "1.2345678e7");
    assert_eq!(s(0.00001), "0.00001");
    assert_eq!(s(f64::MAX), "1.7976931348623157e308");
    assert!(Sci::from_f64(f64::INFINITY).is_none());
    assert!(Sci::from_f64(f64::NAN).is_none());
}

#[test]
fn snap_removes_float_noise() {
    let snap = |x: f64| Sci::snap(x, 64).map(|v| v.to_string()).unwrap_or_default();
    assert_eq!(snap(9899.999999999998), "9900");
    assert_eq!(snap(10100.000000000002), "10100");
    assert_eq!(snap(0.30000000000000004), "0.3");
    assert_eq!(snap(0.09999999999999999), "0.1");
    assert!(Sci::snap(1.0 / 3.0, 64).is_some_and(|v| v.digits() >= 14));
    assert_eq!(snap(-4.999999999999999), "-5");
    assert_eq!(snap(0.0), "0");
}

#[test]
fn shortest_in_prefers_few_digits() {
    let sh = |lo: f64, hi: f64| {
        Sci::shortest_in(lo, hi)
            .map(|v| v.to_string())
            .unwrap_or_default()
    };
    assert_eq!(sh(9.9, 10.1), "10");
    assert_eq!(sh(9.0, 10.5), "10");
    assert_eq!(sh(4.5, 5.5), "5");
    assert_eq!(sh(-1.0, 2.0), "0");
    assert_eq!(sh(0.48, 0.52), "0.5");
    assert_eq!(sh(1.24, 1.26), "1.25");
    assert!(Sci::shortest_in(2.0, 1.0).is_none());
    assert!(Sci::shortest_in(1.0, f64::INFINITY).is_none());
}

#[test]
fn rounding_to_digits() {
    assert_eq!(Sci::new(33333, -5).round_to_digits(4), Sci::new(3333, -4));
    assert_eq!(Sci::new(66666, -5).round_to_digits(4), Sci::new(6667, -4));
    assert_eq!(Sci::new(99995, 0).round_to_digits(4), Sci::new(1, 5));
    assert_eq!(Sci::new(-125, -2).round_to_digits(2), Sci::new(-13, -1));
    assert_eq!(Sci::new(12, 0).round_to_digits(0), Sci::new(1, 1));
}

#[test]
fn exact_arithmetic() {
    let a = Sci::new(99, 2);
    let b = Sci::new(101, 2);
    assert_eq!(a.checked_add(b), Some(Sci::new(2, 4)));
    assert_eq!(b.checked_sub(Sci::new(1, 4)), Some(Sci::new(1, 2)));
    assert_eq!(
        Sci::new(15, -1).checked_mul(Sci::new(2, -1)),
        Some(Sci::new(3, -1))
    );
    assert_eq!(
        Sci::new(1, 0).checked_div_within(Sci::new(4, 0), 4),
        Some(Sci::new(25, -2))
    );
    assert_eq!(Sci::new(1, 0).checked_div_within(Sci::new(3, 0), 4), None);
    assert_eq!(Sci::new(1, 0).checked_div_within(Sci::new(8, 0), 2), None);
    assert_eq!(Sci::new(1, 0).checked_div_within(Sci::ZERO, 2), None);
    assert_eq!(Sci::new(1, 300).checked_add(Sci::new(1, -300)), None);
}

#[test]
fn compares_values() {
    assert_eq!(Sci::new(99, 2).cmp_value(&Sci::new(1, 4)), Ordering::Less);
    assert_eq!(Sci::new(-99, 2).cmp_value(&Sci::new(-1, 4)), Ordering::Greater);
    assert_eq!(Sci::new(25, -1).cmp_value(&Sci::new(2, 0)), Ordering::Greater);
    assert_eq!(Sci::new(2, 0).cmp_value(&Sci::new(25, -1)), Ordering::Less);
    assert_eq!(Sci::ZERO.cmp_value(&Sci::new(-1, -9)), Ordering::Greater);
    assert_eq!(Sci::new(5, 0).cmp_value(&Sci::new(5, 0)), Ordering::Equal);
}

proptest! {
    #[test]
    fn round_trips_through_f64(x in proptest::num::f64::NORMAL | proptest::num::f64::SUBNORMAL) {
        let v = Sci::from_f64(x);
        prop_assert!(v.is_some());
        if let Some(v) = v {
            prop_assert_eq!(v.to_f64().to_bits(), x.to_bits());
        }
    }

    #[test]
    fn snap_stays_near(x in -1e30f64..1e30) {
        if let Some(v) = Sci::snap(x, 8) {
            let y = v.to_f64();
            prop_assert!((y - x).abs() <= x.abs() * 1e-14 + f64::MIN_POSITIVE);
        }
    }
}

#[test]
fn accessors_and_sign() {
    let x = Sci::new(-4700, -5);
    assert_eq!((x.mantissa(), x.exponent()), (-47, -3));
    assert!(x.is_negative());
    assert!(!Sci::ZERO.is_negative());
    assert!(!Sci::new(3, 2).is_negative());
}
