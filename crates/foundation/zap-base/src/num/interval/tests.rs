use core::cmp::Ordering;

use proptest::prelude::*;

use super::Interval;
use crate::num::testing::{
    Exact, above, below, encloses, interval, interval_with_point, rational, same_float,
};

fn iv(lo: f64, hi: f64) -> Interval {
    Interval::new(lo, hi)
}

fn same(a: Interval, b: Interval) -> bool {
    a.same(&b)
}

#[test]
fn construction() {
    assert!(Interval::new(2.0, 1.0).is_empty());
    assert!(Interval::new(f64::NAN, 1.0).is_empty());
    assert!(Interval::new(0.0, f64::NAN).is_empty());
    assert!(Interval::point(f64::INFINITY).is_empty());
    assert!(Interval::point(f64::NEG_INFINITY).is_empty());
    assert!(Interval::EMPTY.is_empty());
    assert!(!Interval::ENTIRE.is_empty());
    assert!(Interval::ENTIRE.is_entire());
    assert!(same(Interval::new(-0.0, 0.0), Interval::point(0.0)));
    assert!(same(Interval::at_least(1.0), iv(1.0, f64::INFINITY)));
    assert!(same(Interval::at_most(1.0), iv(f64::NEG_INFINITY, 1.0)));
    assert!(iv(1.0, 2.0).contains(1.0) && iv(1.0, 2.0).contains(2.0) && !iv(1.0, 2.0).contains(2.5));
    assert!(!Interval::EMPTY.contains(0.0));
    assert!(!Interval::ENTIRE.contains(f64::NAN));
}

#[test]
fn set_operations() {
    let a = iv(1.0, 3.0);
    let b = iv(2.0, 5.0);
    assert!(same(a.intersect(&b), iv(2.0, 3.0)));
    assert!(same(a.hull(&b), iv(1.0, 5.0)));
    assert!(a.intersect(&iv(4.0, 5.0)).is_empty());
    assert!(same(a.hull(&Interval::EMPTY), a));
    assert!(same(Interval::EMPTY.hull(&a), a));
    assert!(a.contains_interval(&iv(1.5, 2.0)));
    assert!(a.contains_interval(&Interval::EMPTY));
    assert!(!Interval::EMPTY.contains_interval(&a));
    assert!(!a.contains_interval(&b));
    assert_eq!(a.width().to_bits(), 2.0f64.to_bits());
    assert_eq!(Interval::EMPTY.width().to_bits(), 0.0f64.to_bits());
    assert!(Interval::at_least(0.0).width().is_infinite());
}

#[test]
fn exact_results_stay_points() {
    assert!(same(iv(1.0, 2.0).add(&iv(3.0, 4.0)), iv(4.0, 6.0)));
    assert!(same(iv(1.0, 2.0).sub(&iv(3.0, 4.0)), iv(-3.0, -1.0)));
    assert!(same(iv(4.0, 4.0).sqrt(), iv(2.0, 2.0)));
    assert!(same(iv(1.0, 2.0).div(&iv(4.0, 8.0)), iv(0.125, 0.5)));
}

#[test]
fn inexact_results_round_outward() {
    let sum = Interval::point(0.1).add(&Interval::point(0.2));
    assert!(sum.lo() < sum.hi());
    assert!(same_float(sum.lo().next_up(), sum.hi()));
    assert!(encloses(&sum, &rational(0.1).add(&rational(0.2))));
    let third = Interval::point(1.0).div(&Interval::point(3.0));
    assert!(same_float(third.lo().next_up(), third.hi()));
    let root = Interval::point(2.0).sqrt();
    assert!(root.lo() * root.lo() < 2.0 && root.hi() * root.hi() > 2.0);
    let huge = Interval::point(f64::MAX).add(&Interval::point(f64::MAX));
    assert!(same(huge, iv(f64::MAX, f64::INFINITY)));
}

#[test]
fn multiplication_sign_cases() {
    assert!(same(iv(2.0, 3.0).mul(&iv(4.0, 5.0)), iv(8.0, 15.0)));
    assert!(same(iv(-3.0, -2.0).mul(&iv(4.0, 5.0)), iv(-15.0, -8.0)));
    assert!(same(iv(-3.0, -2.0).mul(&iv(-5.0, -4.0)), iv(8.0, 15.0)));
    assert!(same(iv(-2.0, 3.0).mul(&iv(4.0, 5.0)), iv(-10.0, 15.0)));
    assert!(same(iv(-2.0, 3.0).mul(&iv(-5.0, 4.0)), iv(-15.0, 12.0)));
    assert!(same(iv(-2.0, 3.0).mul(&iv(-5.0, -4.0)), iv(-15.0, 10.0)));
    assert!(same(iv(0.0, 0.0).mul(&Interval::ENTIRE), iv(0.0, 0.0)));
    assert!(same(
        iv(1.0, 2.0).mul(&Interval::at_least(3.0)),
        Interval::at_least(3.0)
    ));
    assert!(iv(0.0, 1.0).mul(&Interval::EMPTY).is_empty());
}

#[test]
fn division_cases() {
    assert!(Interval::point(1.0).div(&iv(-1.0, 1.0)).is_entire());
    assert!(Interval::point(1.0).div(&iv(0.0, 1.0)).is_entire());
    assert!(Interval::point(1.0).div(&Interval::point(0.0)).is_entire());
    assert!(Interval::EMPTY.div(&iv(-1.0, 1.0)).is_empty());
    assert!(iv(1.0, 2.0).div(&Interval::EMPTY).is_empty());
    assert!(same(iv(-4.0, 8.0).div(&iv(2.0, 4.0)), iv(-2.0, 4.0)));
    assert!(same(iv(-4.0, 8.0).div(&iv(-4.0, -2.0)), iv(-4.0, 2.0)));
    assert!(same(iv(1.0, 2.0).div(&Interval::at_least(1.0)), iv(0.0, 2.0)));
}

#[test]
fn sqrt_and_powers() {
    assert!(same(iv(-4.0, 9.0).sqrt(), iv(0.0, 3.0)));
    assert!(iv(-4.0, -1.0).sqrt().is_empty());
    assert!(same(Interval::at_least(4.0).sqrt(), Interval::at_least(2.0)));
    assert!(same(iv(-2.0, 3.0).powi(2), iv(0.0, 9.0)));
    assert!(same(iv(-3.0, -2.0).powi(2), iv(4.0, 9.0)));
    assert!(same(iv(-2.0, 3.0).powi(3), iv(-8.0, 27.0)));
    assert!(same(iv(-2.0, 3.0).powi(0), Interval::point(1.0)));
    assert!(same(iv(2.0, 4.0).powi(-1), iv(0.25, 0.5)));
    assert!(iv(-1.0, 1.0).powi(-2).is_entire());
    assert!(Interval::EMPTY.powi(2).is_empty());
    assert!(same(iv(10.0, 10.0).powi(400), iv(f64::MAX, f64::INFINITY)));
}

#[test]
fn neg_and_mid() {
    assert!(same(iv(1.0, 2.0).neg(), iv(-2.0, -1.0)));
    assert!(Interval::EMPTY.neg().is_empty());
    assert_eq!(iv(1.0, 3.0).mid().map(f64::to_bits), Some(2.0f64.to_bits()));
    assert_eq!(Interval::ENTIRE.mid().map(f64::to_bits), Some(0.0f64.to_bits()));
    assert!(Interval::EMPTY.mid().is_none());
}

/// `x^n` exactly, `n` may be negative for non-zero `x`.
fn exact_pow(x: &Exact, n: i32) -> Exact {
    let mut acc = Exact::int(1);
    for _ in 0..n.unsigned_abs() {
        acc = acc.mul(x);
    }
    if n < 0 { Exact::int(1).div(&acc) } else { acc }
}

proptest! {
    #[test]
    fn add_sub_mul_contain_the_exact_result((a, x) in interval_with_point(), (b, y) in interval_with_point()) {
        let (ex, ey) = (rational(x), rational(y));
        prop_assert!(encloses(&a.add(&b), &ex.add(&ey)));
        prop_assert!(encloses(&a.sub(&b), &ex.sub(&ey)));
        prop_assert!(encloses(&a.mul(&b), &ex.mul(&ey)));
        prop_assert!(encloses(&a.neg(), &ex.neg()));
    }

    #[test]
    fn div_contains_the_exact_result((a, x) in interval_with_point(), (b, y) in interval_with_point()) {
        prop_assume!(!rational(y).is_zero());
        prop_assert!(encloses(&a.div(&b), &rational(x).div(&rational(y))));
    }

    #[test]
    fn sqrt_contains_the_exact_result((a, x) in interval_with_point()) {
        let r = a.sqrt();
        if x < 0.0 {
            prop_assert!(r.contains_interval(&a.intersect(&Interval::at_least(0.0)).sqrt()));
        } else {
            prop_assert!(!r.is_empty());
            let ex = rational(x);
            // lo <= sqrt(x) <=> lo <= 0 or lo^2 <= x; sqrt(x) <= hi <=> x <= hi^2 for hi >= 0.
            let lo = r.lo();
            prop_assert!(lo <= 0.0 || rational(lo).mul(&rational(lo)).cmp(&ex) != Ordering::Greater);
            let hi = r.hi();
            prop_assert!(hi >= 0.0);
            prop_assert!(hi.is_infinite() || ex.cmp(&rational(hi).mul(&rational(hi))) != Ordering::Greater);
        }
    }

    #[test]
    fn powi_contains_the_exact_result((a, x) in interval_with_point(), n in -4i32..=6) {
        prop_assume!(n >= 0 || !rational(x).is_zero());
        let p = a.powi(n);
        let exact = exact_pow(&rational(x), n);
        prop_assert!(!p.is_empty());
        prop_assert!(below(p.lo(), &exact) && above(p.hi(), &exact));
    }

    #[test]
    fn results_are_never_nan(a in interval(), b in interval(), n in -4i32..=6) {
        for r in [a.add(&b), a.sub(&b), a.mul(&b), a.div(&b), a.sqrt(), a.powi(n), a.neg()] {
            prop_assert!(!r.lo().is_nan() && !r.hi().is_nan());
            prop_assert!(r.is_empty() || r.lo() <= r.hi());
        }
        prop_assert!(!a.width().is_nan());
    }

    #[test]
    fn empty_propagates(a in interval(), n in -4i32..=6) {
        let e = Interval::EMPTY;
        for r in [a.add(&e), e.add(&a), a.mul(&e), e.mul(&a), e.div(&a), a.div(&e), e.sqrt(), e.powi(n), e.neg()] {
            prop_assert!(r.is_empty());
        }
    }

    #[test]
    fn lattice_laws(a in interval(), b in interval(), c in interval()) {
        prop_assert!(same(a.hull(&b), b.hull(&a)));
        prop_assert!(same(a.intersect(&b), b.intersect(&a)));
        prop_assert!(same(a.hull(&b).hull(&c), a.hull(&b.hull(&c))));
        prop_assert!(same(a.intersect(&b).intersect(&c), a.intersect(&b.intersect(&c))));
        prop_assert!(same(a.hull(&a), a));
        prop_assert!(same(a.intersect(&a), a) || a.is_empty());
        prop_assert!(same(a.hull(&a.intersect(&b)), a));
        prop_assert!(same(a.intersect(&a.hull(&b)), a) || a.is_empty());
        prop_assert!(a.hull(&b).contains_interval(&a));
        prop_assert!(a.contains_interval(&a.intersect(&b)));
        prop_assert_eq!(a.contains_interval(&b), same(a.hull(&b), a) || b.is_empty());
    }

    #[test]
    fn exact_point_results_are_points(x in -1_000_000i32..1_000_000, y in -1_000_000i32..1_000_000) {
        let (fx, fy) = (f64::from(x), f64::from(y));
        let (px, py) = (Interval::point(fx), Interval::point(fy));
        prop_assert!(same(px.add(&py), Interval::point(fx + fy)));
        prop_assert!(same(px.mul(&py), Interval::point(fx * fy)));
    }
}

#[test]
fn abs_min_max_are_exact() {
    assert!(same(iv(-3.0, 2.0).abs(), iv(0.0, 3.0)));
    assert!(same(iv(-3.0, -2.0).abs(), iv(2.0, 3.0)));
    assert!(same(iv(1.0, 2.0).abs(), iv(1.0, 2.0)));
    assert!(Interval::EMPTY.abs().is_empty());
    assert!(same(iv(1.0, 5.0).min(&iv(2.0, 3.0)), iv(1.0, 3.0)));
    assert!(same(iv(1.0, 5.0).max(&iv(2.0, 3.0)), iv(2.0, 5.0)));
    assert!(iv(1.0, 5.0).min(&Interval::EMPTY).is_empty());
}

#[test]
fn logs_and_exp_enclose() {
    // log10(1000) = 3 exactly; the enclosure must contain it even if libm were off by an ulp.
    let l = iv(1000.0, 1000.0).log10();
    assert!(l.contains(3.0) && l.lo() < 3.0 && 3.0 < l.hi());
    assert!(iv(0.0, 100.0).log10().lo().is_infinite());
    assert!(iv(-2.0, 0.0).log10().is_empty());
    assert!(iv(1.0, 1.0).ln().contains(0.0));
    let e = iv(0.0, 1.0).exp();
    assert!(e.contains(1.0) && e.contains(core::f64::consts::E));
    assert!(e.lo() >= 0.0);
    assert!(same(Interval::ENTIRE.exp(), iv(0.0, f64::INFINITY)));
    assert!(iv(1000.0, 1000.0).exp().hi().is_infinite());
}

#[test]
fn single_point_and_start_point() {
    assert_eq!(iv(2.5, 2.5).single_point(), Some(2.5));
    assert_eq!(iv(2.5, 3.0).single_point(), None);
    assert_eq!(Interval::EMPTY.single_point(), None);
    assert_eq!(Interval::at_least(1.0).single_point(), None);
    assert_eq!(iv(1.0, 3.0).start_point(), Some(2.0));
}

proptest! {
    #[test]
    fn log10_contains_pointwise(x in 1e-300f64..1e300) {
        let r = iv(x, x).log10();
        prop_assert!(r.lo() <= libm::log10(x) && libm::log10(x) <= r.hi());
    }
}

#[test]
fn is_entire_needs_both_infinite_bounds() {
    assert!(Interval::ENTIRE.is_entire());
    for other in [
        iv(1.0, 2.0),
        Interval::at_least(-5.0),
        Interval::at_most(5.0),
        iv(-f64::MAX, f64::MAX),
        Interval::EMPTY,
    ] {
        assert!(!other.is_entire(), "{other:?}");
    }
}

#[test]
fn half_unbounded_mid_is_on_the_bounded_side() {
    assert_eq!(Interval::at_most(5.0).mid(), Some(-f64::MAX));
    assert_eq!(Interval::at_least(-5.0).mid(), Some(f64::MAX));
}

#[test]
fn log_of_a_positive_interval_has_a_finite_lower_bound() {
    let l = iv(1.0, 2.0).ln();
    assert!(l.lo() <= 0.0 && l.lo() > -1e-300, "{l:?}");
    assert!(l.hi() > core::f64::consts::LN_2 && l.hi() < 0.7, "{l:?}");
    assert_eq!(iv(0.0, 1.0).ln().lo(), f64::NEG_INFINITY);
}

#[test]
fn odd_powers_of_negative_intervals() {
    assert!(same(iv(-3.0, -2.0).powi(3), iv(-27.0, -8.0)));
    let r = iv(-3.0, -2.0).powi(-1);
    assert!(
        r.lo().to_bits() == (-0.5f64).to_bits() && r.hi() < -0.333 && r.hi() >= -1.0 / 3.0,
        "{r:?}"
    );
}

#[test]
fn negative_overflow_is_enclosed_below_minus_max() {
    let sum = Interval::point(-f64::MAX).add(&Interval::point(-f64::MAX));
    assert!(same(sum, iv(f64::NEG_INFINITY, -f64::MAX)));
}

#[test]
fn infinite_over_infinite_keeps_the_sign() {
    let pos = Interval::at_least(1.0);
    let neg = Interval::at_most(-1.0);
    assert!(same(pos.div(&pos), Interval::at_least(0.0)));
    assert!(same(neg.div(&pos), Interval::at_most(0.0)));
    assert!(same(pos.div(&neg), Interval::at_most(0.0)));
    assert!(same(neg.div(&neg), Interval::at_least(0.0)));
}

#[test]
fn sqrt_of_zero_is_exact() {
    assert!(same(Interval::point(0.0).sqrt(), Interval::point(0.0)));
}

#[test]
fn an_infinite_operand_gives_an_exact_infinite_bound() {
    let inf = f64::INFINITY;
    assert_eq!(super::add_enclosure(inf, 1.0), (inf, inf));
    assert_eq!(super::add_enclosure(1.0, -inf), (-inf, -inf));
    assert_eq!(super::mul_enclosure(inf, 2.0), (inf, inf));
    assert_eq!(super::mul_enclosure(-2.0, inf), (-inf, -inf));
}

/// Whether `r` is the tightest enclosure of `exact`: a point when a bound is exact, else one ulp wide. Results
/// near zero or of a tiny operand may be widened on both sides (`TINY`); overflowed bounds are checked elsewhere.
fn tight(r: Interval, exact: &Exact, tiny_operand: bool) -> bool {
    let (lo, hi) = (r.lo(), r.hi());
    if !lo.is_finite() || !hi.is_finite() {
        return true;
    }
    if tiny_operand || lo.abs() < 1e-270 || hi.abs() < 1e-270 {
        return lo.next_up().next_up() >= hi;
    }
    if rational(lo) == *exact || rational(hi) == *exact {
        same_float(lo, hi)
    } else {
        same_float(lo.next_up(), hi)
    }
}

proptest! {
    #[test]
    fn point_operations_are_tight(a in crate::num::testing::finite(), b in crate::num::testing::finite()) {
        let (x, y) = (Interval::point(a), Interval::point(b));
        let (ea, eb) = (rational(a), rational(b));
        let tiny = a.abs() < 1e-270 || b.abs() < 1e-270;
        prop_assert!(tight(x.add(&y), &ea.add(&eb), false), "{a} + {b}");
        prop_assert!(tight(x.sub(&y), &ea.sub(&eb), false), "{a} - {b}");
        prop_assert!(tight(x.mul(&y), &ea.mul(&eb), tiny), "{a} * {b}");
        if b != 0.0 {
            prop_assert!(tight(x.div(&y), &ea.div(&eb), tiny), "{a} / {b}");
        }
    }
}

/// Below `TINY` the fma residual can underflow to zero and fake an exact result; these cases need the
/// two-sided widening.
#[test]
fn subnormal_operands_are_still_enclosed() {
    for x in [5e-324, 3e-320, 1e-310, f64::MIN_POSITIVE / 3.0] {
        let root = Interval::point(x).sqrt();
        let exact = rational(x);
        let (lo, hi) = (rational(root.lo()), rational(root.hi()));
        assert!(
            lo.mul(&lo).cmp(&exact) != Ordering::Greater,
            "sqrt({x}) = {root:?}"
        );
        assert!(hi.mul(&hi).cmp(&exact) != Ordering::Less, "sqrt({x}) = {root:?}");
    }
    for (a, b) in [(1.5e-323, 1e-320), (5e-324, 3e-322), (7e-310, 3e-315)] {
        let q = Interval::point(a).div(&Interval::point(b));
        assert!(encloses(&q, &rational(a).div(&rational(b))), "{a} / {b} = {q:?}");
    }
}
