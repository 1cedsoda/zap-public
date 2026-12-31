use proptest::prelude::*;

use super::*;
use crate::num::Decimal;
use crate::num::testing::{Exact, above, below, interval, interval_with_point, rational};

/// Whether the true number `x` lies in `set`, decided without any rounding.
fn holds(set: &Limits, x: &Exact) -> bool {
    let exact = |r: Rational| Exact::int(r.numerator()).div(&Exact::int(r.denominator()));
    let from_below = match set.lower() {
        None => true,
        Some(Bound::Exact(r)) => exact(r).cmp(x).is_le(),
        Some(Bound::Approx(iv)) => below(iv.lo(), x),
    };
    let from_above = match set.upper() {
        None => true,
        Some(Bound::Exact(r)) => x.cmp(&exact(r)).is_le(),
        Some(Bound::Approx(iv)) => above(iv.hi(), x),
    };
    !set.is_empty() && from_below && from_above
}

fn d(text: &str) -> Bound {
    Decimal::parse(text).unwrap().into()
}

/// `5V ± 5%` lies in `<= 5.25V` without rounding: the acceptance test of exact numbers.
#[test]
fn a_tolerance_ends_where_it_says() {
    let nominal = Limits::point(d("5"));
    let side = nominal.mul(&Limits::point(d("0.05")));
    let band = nominal.sub(&side).hull(&nominal.add(&side));
    assert_eq!(band, Limits::new(d("4.75"), d("5.25")));
    assert!(Limits::at_most(d("5.25")).contains_limits(&band));
    assert!(!Limits::at_most(d("5.2499999999999999999999")).contains_limits(&band));
    assert!(band.all_le(&Limits::point(d("5.25"))));
    assert!(!band.all_lt(&Limits::point(d("5.25"))));
}

#[test]
fn missing_bounds_and_the_empty_set_are_canonical() {
    assert_eq!(Limits::from(Interval::ENTIRE), Limits::ENTIRE);
    assert_eq!(Limits::from(Interval::EMPTY), Limits::EMPTY);
    assert_eq!(Limits::new(2i64, 1i64), Limits::EMPTY);
    assert!(Limits::ENTIRE.is_entire() && !Limits::EMPTY.is_entire());
    assert_eq!(Limits::at_least(1i64).upper(), None);
    assert_eq!(Limits::EMPTY.lower(), None);
    assert!(Limits::ENTIRE.contains_limits(&Limits::EMPTY));
    assert!(!Limits::EMPTY.contains(0i64));
}

#[test]
fn unbounded_products_and_quotients() {
    let ge1 = Limits::at_least(1i64);
    assert_eq!(ge1.mul(&Limits::new(-2i64, 3i64)), Limits::ENTIRE);
    assert_eq!(ge1.mul(&Limits::point(0i64)), Limits::point(0i64));
    assert_eq!(ge1.mul(&ge1), ge1);
    assert_eq!(ge1.mul(&ge1.neg()), Limits::at_most(-1i64));
    assert_eq!(ge1.div(&ge1), Limits::at_least(0i64));
    assert_eq!(Limits::point(1i64).div(&ge1), Limits::new(0i64, 1i64));
    assert_eq!(ge1.div(&Limits::new(-1i64, 1i64)), Limits::ENTIRE);
}

#[test]
fn a_point_stays_a_point() {
    let root = Limits::point(2i64).sqrt();
    assert!(root.point_value().is_some_and(|b| !b.is_exact()));
    assert!(root.mul(&Limits::point(3i64)).add(&root).point_value().is_some());
    assert_eq!(Limits::point(9i64).sqrt(), Limits::point(3i64));
    // A range of floats is no point, however narrow.
    assert!(Limits::new(1.0, 1.0f64.next_up()).point_value().is_none());
}

#[test]
fn powers_and_magnitudes() {
    let r = Limits::new(-2i64, 3i64);
    assert_eq!(r.powi(2), Limits::new(0i64, 9i64));
    assert_eq!(r.powi(3), Limits::new(-8i64, 27i64));
    assert_eq!(r.powi(0), Limits::point(1i64));
    assert_eq!(r.powi(-1), Limits::ENTIRE);
    assert_eq!(
        Limits::new(2i64, 4i64).powi(-2),
        Limits::new(d("0.0625"), d("0.25"))
    );
    assert_eq!(r.abs(), Limits::new(0i64, 3i64));
    assert_eq!(Limits::at_most(-1i64).abs(), Limits::at_least(1i64));
    assert_eq!(Limits::new(-4i64, 9i64).sqrt(), Limits::new(0i64, 3i64));
    assert_eq!(Limits::at_most(-1i64).sqrt(), Limits::EMPTY);
    assert_eq!(Limits::new(0i64, 1i64).ln().lower(), None);
}

/// The sum of the bounds fits 128 bits, that of the members does not and is rounded outward past it. Both
/// contain the true sum, which is all that is promised.
#[test]
fn a_member_may_round_past_an_exact_bound() {
    let (x, y) = (0.0004747180488918209, -2.6342640830861454e31);
    let sum = Limits::new(0.0, 0.125).add(&Limits::at_most(y));
    let of_members = Limits::point(x).add(&Limits::point(y));
    assert!(sum.is_exact() && !of_members.is_exact());
    assert!(!sum.contains_limits(&of_members));
    let truth = rational(x).add(&rational(y));
    assert!(holds(&sum, &truth) && holds(&of_members, &truth));
}

/// Sets with exact, approximate and missing bounds.
fn set() -> impl Strategy<Value = Limits> {
    let bound = || {
        prop_oneof![
            4 => (-1000i64..1000, 1i64..50).prop_map(|(n, den)| {
                Some(Bound::from(n).div(&Bound::from(den)))
            }),
            2 => (0u32..1000).prop_map(|n| Some(Bound::approx(Interval::point(f64::from(n)).sqrt()))),
            1 => Just(None),
        ]
    };
    (bound(), bound()).prop_map(|(a, b)| Limits::between(a, b))
}

proptest! {
    #[test]
    fn meet_and_join_form_a_lattice(a in set(), b in set(), c in set()) {
        prop_assert_eq!(a.intersect(&b), b.intersect(&a));
        prop_assert_eq!(a.hull(&b), b.hull(&a));
        prop_assert_eq!(a.intersect(&b).intersect(&c), a.intersect(&b.intersect(&c)));
        prop_assert_eq!(a.hull(&b).hull(&c), a.hull(&b.hull(&c)));
        prop_assert_eq!(a.intersect(&a), a);
        prop_assert!(a.contains_limits(&a.intersect(&b)));
        prop_assert!(a.hull(&b).contains_limits(&a));
    }

    #[test]
    fn the_canonical_order_is_equal_only_for_equal_sets(a in set(), b in set()) {
        prop_assert_eq!(a.canonical_cmp(&b).is_eq(), a == b);
        prop_assert_eq!(a.canonical_cmp(&b), b.canonical_cmp(&a).reverse());
    }

    /// Exact arithmetic never gives more than interval arithmetic on floats.
    #[test]
    fn arithmetic_lies_within_that_of_the_enclosures(a in interval(), b in interval()) {
        let (x, y) = (Limits::from(a), Limits::from(b));
        prop_assert!(a.add(&b).contains_interval(&x.add(&y).enclosure()));
        prop_assert!(a.sub(&b).contains_interval(&x.sub(&y).enclosure()));
        prop_assert!(a.mul(&b).contains_interval(&x.mul(&y).enclosure()));
        prop_assert!(a.div(&b).contains_interval(&x.div(&y).enclosure()));
    }

    /// The true result for members of the operands, not the computed one: that may be rounded, see
    /// [`a_member_may_round_past_an_exact_bound`].
    #[test]
    fn arithmetic_contains_the_results_of_members((a, x) in interval_with_point(), (b, y) in interval_with_point()) {
        let (s, t) = (Limits::from(a), Limits::from(b));
        let (p, q) = (Limits::point(x), Limits::point(y));
        let (u, v) = (rational(x), rational(y));
        let (sum, difference, product) = (u.add(&v), u.sub(&v), u.mul(&v));
        prop_assert!(holds(&s.add(&t), &sum) && holds(&p.add(&q), &sum));
        prop_assert!(holds(&s.sub(&t), &difference) && holds(&p.sub(&q), &difference));
        prop_assert!(holds(&s.mul(&t), &product) && holds(&p.mul(&q), &product));
        if !v.is_zero() {
            let quotient = u.div(&v);
            prop_assert!(holds(&s.div(&t), &quotient) && holds(&p.div(&q), &quotient));
        }
        let square = u.mul(&u);
        prop_assert!(holds(&s.powi(2), &square) && holds(&p.powi(2), &square));
        prop_assert!(s.min(&t).contains_limits(&p.min(&q)) && s.max(&t).contains_limits(&p.max(&q)));
        prop_assert!(s.abs().contains_limits(&p.abs()));
    }
}
