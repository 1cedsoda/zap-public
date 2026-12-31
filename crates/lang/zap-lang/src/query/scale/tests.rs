use zap_base::num::{Bound, Rational};

use super::{Scale, number};

fn ratio(n: i128, d: i128) -> Option<Bound> {
    Rational::new(n, d).map(Bound::Exact)
}

#[test]
fn literals_are_exact() {
    assert_eq!(Some(number("0.1")), ratio(1, 10));
    assert_eq!(Some(number("1_000.5e-3")), ratio(2001, 2000));
    assert_eq!(Some(number("1e3")), ratio(1000, 1));
}

#[test]
fn an_offset_is_no_part_of_a_difference() {
    let celsius = Scale::Linear {
        factor: Bound::ONE,
        offset: number("273.15"),
    };
    assert_eq!(
        celsius.apply(number("25"), Bound::ONE, false),
        Some(number("298.15"))
    );
    assert_eq!(celsius.apply(number("25"), Bound::ONE, true), Some(number("25")));
}

#[test]
fn a_logarithmic_unit_encloses_its_value() {
    let db = Scale::Log {
        per: number("10"),
        reference: Bound::ONE,
    };
    let value = db.apply(number("20"), Bound::ONE, false);
    assert!(value.is_some_and(|v| !v.is_exact() && v.enclosure().contains(100.0)));
}
