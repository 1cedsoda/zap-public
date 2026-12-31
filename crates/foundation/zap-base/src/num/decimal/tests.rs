use core::cmp::Ordering;

use proptest::prelude::*;

use super::{Decimal, DecimalError};
use crate::num::Interval;
use crate::num::testing::{Exact, decimal_rational, encloses, rational, same_float};

const MAX: i128 = Decimal::MAX_MANTISSA;

fn d(text: &str) -> Decimal {
    Decimal::parse(text).unwrap()
}

fn error_code(result: Result<Decimal, DecimalError>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(e) => e.code(),
    }
}

#[test]
fn constructors_check_the_range() {
    assert_eq!(Decimal::try_new(MAX, 28), Some(Decimal::new(MAX, 28)));
    assert_eq!(Decimal::try_new(-MAX, 0).map(|v| v.mantissa()), Some(-MAX));
    assert_eq!(Decimal::try_new(MAX + 1, 0), None);
    assert_eq!(Decimal::try_new(-MAX - 1, 0), None);
    assert_eq!(Decimal::try_new(1, 29), None);
    assert_eq!(Decimal::try_new(i128::MIN, 0), None);
    const HALF: Decimal = Decimal::new(5, 1);
    assert_eq!(HALF.to_string(), "0.5");
}

#[test]
fn parse_keeps_the_written_scale() {
    assert_eq!(d("1.50"), Decimal::new(150, 2));
    assert_eq!(d("1.50").to_string(), "1.50");
    assert_eq!(d("0.001"), Decimal::new(1, 3));
    assert_eq!(d("-0.25"), Decimal::new(-25, 2));
    assert_eq!(d("-0.25").to_string(), "-0.25");
    assert_eq!(d("42"), Decimal::new(42, 0));
    assert_eq!(d("0").to_string(), "0");
    assert_eq!(d("0.000").to_string(), "0.000");
    assert_eq!(d("-0").to_string(), "0");
    assert_ne!(d("1.5"), d("1.50"));
}

#[test]
fn parse_folds_the_exponent_into_the_scale() {
    assert_eq!(d("1.5e3"), Decimal::new(1500, 0));
    assert_eq!(d("1.5e3").to_string(), "1500");
    assert_eq!(d("2e-3"), Decimal::new(2, 3));
    assert_eq!(d("2e-3").to_string(), "0.002");
    assert_eq!(d("4.7E-6"), Decimal::new(47, 7));
    assert_eq!(d("1.25e+1"), Decimal::new(125, 1));
    assert_eq!(d("1.25e1").to_string(), "12.5");
    assert_eq!(d("0e99"), Decimal::new(0, 0));
    assert_eq!(d("0e-99"), Decimal::new(0, 28));
}

#[test]
fn parse_rejects_malformed_text() {
    for text in [
        "", "-", ".5", "5.", "1e", "1e+", "1.2.3", "+1", "1 ", " 1", "abc", "1_000", "1e5.0", "--1", "1µ",
    ] {
        assert_eq!(error_code(Decimal::parse(text)), "num.decimal_syntax", "{text:?}");
    }
}

#[test]
fn parse_reports_overflow() {
    assert_eq!(error_code(Decimal::parse("1e29")), "num.decimal_overflow");
    assert_eq!(
        error_code(Decimal::parse("79228162514264337593543950336")),
        "num.decimal_overflow"
    );
    assert_eq!(d("79228162514264337593543950335"), Decimal::new(MAX, 0));
    assert_eq!(d("-79228162514264337593543950335"), Decimal::new(-MAX, 0));
    assert_eq!(d("0.0000000000000000000000000001"), Decimal::new(1, 28));
    assert_eq!(
        error_code(Decimal::parse("0.00000000000000000000000000001")),
        "num.decimal_precision"
    );
    assert_eq!(error_code(Decimal::parse("1e-29")), "num.decimal_precision");
    // Trailing fraction zeros beyond the supported scale carry no value and are dropped.
    assert_eq!(
        d("1.00000000000000000000000000000").cmp_value(&Decimal::ONE),
        Ordering::Equal
    );
    assert_eq!(error_code(Decimal::parse("1.5e-28")), "num.decimal_precision");
    assert_eq!(
        error_code(Decimal::parse("1e99999999999")),
        "num.decimal_overflow"
    );
    assert_eq!(
        error_code(Decimal::parse("1000000000000000000000000000000000000000000")),
        "num.decimal_overflow"
    );
}

#[test]
fn cmp_value_ignores_the_scale() {
    assert_eq!(d("1.5").cmp_value(&d("1.50")), Ordering::Equal);
    assert_eq!(d("-1").cmp_value(&d("0.5")), Ordering::Less);
    assert_eq!(d("0.1").cmp_value(&d("0.09")), Ordering::Greater);
    assert_eq!(
        Decimal::new(1, 0).cmp_value(&Decimal::new(1, 28)),
        Ordering::Greater
    );
    assert_eq!(
        Decimal::new(-1, 0).cmp_value(&Decimal::new(-1, 28)),
        Ordering::Less
    );
    assert_eq!(
        Decimal::new(MAX, 0).cmp_value(&Decimal::new(MAX, 28)),
        Ordering::Greater
    );
    assert_eq!(Decimal::new(0, 3).cmp_value(&Decimal::ZERO), Ordering::Equal);
}

#[test]
fn checked_arithmetic_is_exact() {
    assert_eq!(d("1.5").checked_add(d("0.25")), Some(d("1.75")));
    assert_eq!(d("1.50").checked_add(d("1")), Some(d("2.50")));
    assert_eq!(d("1.5").checked_sub(d("2")), Some(d("-0.5")));
    assert_eq!(d("1.5").checked_mul(d("0.2")), Some(d("0.30")));
    assert_eq!(Decimal::new(MAX, 0).checked_add(Decimal::ONE), None);
    assert_eq!(Decimal::new(-MAX, 0).checked_neg(), Some(Decimal::new(MAX, 0)));
    assert_eq!(
        Decimal::ZERO.checked_add(Decimal::new(5, 28)),
        Some(Decimal::new(5, 28))
    );
    assert_eq!(Decimal::new(1, 20).checked_mul(Decimal::new(1, 20)), None);
}

#[test]
fn checked_shift_applies_prefixes_exactly() {
    assert_eq!(d("4.7").checked_shift(-6), Some(d("0.0000047")));
    assert_eq!(d("1.5").checked_shift(3), Some(d("1500")));
    assert_eq!(d("10").checked_shift(3), Some(d("10000")));
    assert_eq!(d("0.001").checked_shift(3), Some(d("1")));
    assert_eq!(d("100").checked_shift(-12), Some(d("0.000000000100")));
    assert_eq!(Decimal::new(MAX, 0).checked_shift(1), None);
    assert_eq!(Decimal::new(1, 28).checked_shift(-1), None);
    assert_eq!(Decimal::ONE.checked_shift(i32::MIN), None);
    assert_eq!(Decimal::ONE.checked_shift(i32::MAX), None);
}

#[test]
fn to_scaled_i128_requires_a_whole_result() {
    assert_eq!(d("1.5").to_scaled_i128(6), Some(1_500_000));
    assert_eq!(d("1.0000005").to_scaled_i128(6), None);
    assert_eq!(d("1.000000500").to_scaled_i128(7), Some(10_000_005));
    assert_eq!(Decimal::new(5, 28).to_scaled_i128(6), None);
    assert_eq!(Decimal::new(0, 28).to_scaled_i128(6), Some(0));
}

#[test]
fn to_interval_is_a_point_for_floats_and_one_ulp_otherwise() {
    assert!(d("0.5").to_interval().same(&Interval::point(0.5)));
    assert!(d("0").to_interval().same(&Interval::point(0.0)));
    assert!(d("-1024").to_interval().same(&Interval::point(-1024.0)));
    let tenth = d("0.1").to_interval();
    assert!(tenth.contains(0.1));
    assert!(same_float(tenth.lo().next_up(), tenth.hi()));
    let neg = d("-0.1").to_interval();
    assert!(neg.contains(-0.1));
    assert!(same_float(neg.lo().next_up(), neg.hi()));
    let tiny = Decimal::new(1, 28);
    assert!(encloses(&tiny.to_interval(), &decimal_rational(tiny)));
    let huge = Decimal::new(MAX, 0);
    assert!(encloses(&huge.to_interval(), &decimal_rational(huge)));
}

fn any_decimal() -> impl Strategy<Value = Decimal> {
    (-MAX..=MAX, 0u32..=Decimal::MAX_SCALE).prop_map(|(m, s)| Decimal::new(m, s))
}

proptest! {
    #[test]
    fn display_then_parse_round_trips(value in any_decimal()) {
        prop_assert_eq!(Decimal::parse(&value.to_string()).unwrap(), value);
    }

    #[test]
    fn parse_then_display_prints_as_written(text in "-?(0|[1-9][0-9]{0,19})(\\.[0-9]{1,8})?") {
        let negative_zero = text.starts_with('-') && text.bytes().filter(u8::is_ascii_digit).all(|b| b == b'0');
        prop_assume!(!negative_zero);
        prop_assert_eq!(Decimal::parse(&text).unwrap().to_string(), text);
    }

    #[test]
    fn cmp_value_matches_the_rationals(a in any_decimal(), b in any_decimal()) {
        prop_assert_eq!(a.cmp_value(&b), decimal_rational(a).cmp(&decimal_rational(b)));
    }

    #[test]
    fn checked_ops_are_exact(a in any_decimal(), b in any_decimal()) {
        if let Some(sum) = a.checked_add(b) {
            prop_assert_eq!(decimal_rational(sum), decimal_rational(a).add(&decimal_rational(b)));
        }
        if let Some(difference) = a.checked_sub(b) {
            prop_assert_eq!(decimal_rational(difference), decimal_rational(a).sub(&decimal_rational(b)));
        }
        if let Some(product) = a.checked_mul(b) {
            prop_assert_eq!(decimal_rational(product), decimal_rational(a).mul(&decimal_rational(b)));
        }
    }

    #[test]
    fn checked_shift_is_exact(a in any_decimal(), exp in -40i32..40) {
        if let Some(shifted) = a.checked_shift(exp) {
            prop_assert_eq!(decimal_rational(shifted), decimal_rational(a).mul(&Exact::pow10(exp)));
        }
    }

    #[test]
    fn to_interval_is_the_tightest_enclosure(value in any_decimal()) {
        let iv = value.to_interval();
        let exact = decimal_rational(value);
        prop_assert!(encloses(&iv, &exact));
        if same_float(iv.lo(), iv.hi()) {
            prop_assert_eq!(rational(iv.lo()), exact);
        } else {
            prop_assert!(same_float(iv.lo().next_up(), iv.hi()));
        }
    }
}

#[test]
fn is_zero_and_equality_of_the_representation() {
    assert!(d("0.00").is_zero());
    assert!(!d("0.01").is_zero());
    assert!(!d("-3").is_zero());
    assert_ne!(Decimal::new(1, 1), Decimal::new(1, 2));
    assert_ne!(Decimal::new(10, 1), Decimal::new(1, 0));
    assert_eq!(Decimal::new(15, 1), d("1.5"));
}

#[test]
fn hash_follows_equality() {
    use core::hash::{Hash, Hasher};
    let hash = |x: Decimal| {
        let mut h = crate::num::hash::Fnv1a64::new();
        x.hash(&mut h);
        Hasher::finish(&h)
    };
    assert_eq!(hash(d("1.5")), hash(Decimal::new(15, 1)));
    assert_ne!(hash(d("1.5")), hash(d("1.50")));
    assert_ne!(hash(d("1.5")), hash(d("2.5")));
}

#[test]
fn cmp_value_scales_the_shorter_fraction() {
    assert_eq!(d("0.14").cmp_value(&d("0.149")), Ordering::Less);
    assert_eq!(d("0.149").cmp_value(&d("0.14")), Ordering::Greater);
    assert_eq!(d("-0.14").cmp_value(&d("-0.149")), Ordering::Greater);
}

#[test]
fn parse_limits_the_exponent() {
    assert_eq!(error_code(Decimal::parse("0e1000000")), "ok");
    assert_eq!(error_code(Decimal::parse("0e1000001")), "num.decimal_overflow");
    assert_eq!(
        error_code(Decimal::parse("1e99999999999999999999")),
        "num.decimal_overflow"
    );
}
