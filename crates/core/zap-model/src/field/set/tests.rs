use proptest::prelude::*;
use zap_base::num::{Decimal, Interval};
use zap_base::units::Dim;

use super::{BoolSet, ValueSet};

const VOLT: Dim = Dim::VOLTAGE;
const AMPERE: Dim = Dim::CURRENT;

fn meet(a: &ValueSet, b: &ValueSet) -> ValueSet {
    a.intersect(b).expect("sets of one kind")
}

fn join(a: &ValueSet, b: &ValueSet) -> ValueSet {
    a.union(b).expect("sets of one kind")
}

/// Integers (so parts touch and overlap often), fractions that are not binary, adjacent floats, signed
/// zeros and infinities.
fn bound() -> impl Strategy<Value = f64> {
    prop_oneof![
        6 => (-20i32..20).prop_map(f64::from),
        2 => (-2000i32..2000).prop_map(|x| f64::from(x) / 100.0),
        1 => (-20i32..20).prop_map(|x| f64::from(x).next_up()),
        1 => Just(-0.0),
        1 => Just(f64::NEG_INFINITY),
        1 => Just(f64::INFINITY),
    ]
}

fn part() -> impl Strategy<Value = Interval> {
    (bound(), bound()).prop_map(|(a, b)| Interval::new(a.min(b), a.max(b)))
}

/// Unions of up to three parts, so sets with gaps take part in every law.
fn quantity() -> BoxedStrategy<ValueSet> {
    proptest::collection::vec(part(), 0..4)
        .prop_map(|parts| ValueSet::quantity_parts(Dim::NONE, parts))
        .boxed()
}

fn discrete() -> BoxedStrategy<ValueSet> {
    proptest::collection::btree_set(prop::sample::select(vec!["A", "B", "C", "D"]), 0..4)
        .prop_map(ValueSet::atoms)
        .boxed()
}

fn boolean() -> BoxedStrategy<ValueSet> {
    prop_oneof![Just(BoolSet::False), Just(BoolSet::True), Just(BoolSet::Both)]
        .prop_map(ValueSet::Bool)
        .boxed()
}

fn of_kind(kind: u8) -> BoxedStrategy<ValueSet> {
    let base = match kind {
        0 => quantity(),
        1 => discrete(),
        _ => boolean(),
    };
    prop_oneof![8 => base, 1 => Just(ValueSet::Any), 1 => Just(ValueSet::Empty)].boxed()
}

fn triple() -> impl Strategy<Value = (ValueSet, ValueSet, ValueSet)> {
    (0u8..3).prop_flat_map(|kind| (of_kind(kind), of_kind(kind), of_kind(kind)))
}

/// A sample point and whether it lies in the set, read from the parts.
fn member(set: &ValueSet, x: f64) -> bool {
    match set {
        ValueSet::Any => true,
        ValueSet::Empty => false,
        ValueSet::Quantity(q) => q.contains(x),
        _ => false,
    }
}

proptest! {
    #[test]
    fn meet_is_commutative((a, b, _c) in triple()) {
        prop_assert_eq!(meet(&a, &b), meet(&b, &a));
    }

    #[test]
    fn meet_is_associative((a, b, c) in triple()) {
        prop_assert_eq!(meet(&meet(&a, &b), &c), meet(&a, &meet(&b, &c)));
    }

    #[test]
    fn meet_is_idempotent((a, _b, _c) in triple()) {
        prop_assert_eq!(meet(&a, &a), a);
    }

    #[test]
    fn any_is_identity_and_empty_absorbs((a, _b, _c) in triple()) {
        prop_assert_eq!(meet(&a, &ValueSet::Any), a.clone());
        prop_assert_eq!(meet(&a, &ValueSet::Empty), ValueSet::Empty);
        prop_assert_eq!(join(&a, &ValueSet::Empty), a.clone());
        prop_assert_eq!(join(&a, &ValueSet::Any), ValueSet::Any);
    }

    #[test]
    fn meet_only_narrows((a, b, _c) in triple()) {
        let m = meet(&a, &b);
        prop_assert!(m.is_subset(&a).expect("one kind"));
        prop_assert!(m.is_subset(&b).expect("one kind"));
    }

    #[test]
    fn join_only_widens((a, b, _c) in triple()) {
        let j = join(&a, &b);
        prop_assert!(a.is_subset(&j).expect("one kind"));
        prop_assert!(b.is_subset(&j).expect("one kind"));
    }

    #[test]
    fn join_is_commutative_associative_idempotent((a, b, c) in triple()) {
        prop_assert_eq!(join(&a, &b), join(&b, &a));
        prop_assert_eq!(join(&join(&a, &b), &c), join(&a, &join(&b, &c)));
        prop_assert_eq!(join(&a, &a), a);
    }

    #[test]
    fn absorption((a, b, _c) in triple()) {
        prop_assert_eq!(meet(&a, &join(&a, &b)), a.clone());
        prop_assert_eq!(join(&a, &meet(&a, &b)), a);
    }

    #[test]
    fn distributive((a, b, c) in triple()) {
        prop_assert_eq!(meet(&a, &join(&b, &c)), join(&meet(&a, &b), &meet(&a, &c)));
    }

    #[test]
    fn subset_is_the_lattice_order((a, b, _c) in triple()) {
        let subset = a.is_subset(&b).expect("one kind");
        prop_assert_eq!(subset, meet(&a, &b) == a);
        prop_assert_eq!(subset, join(&a, &b) == b);
    }

    #[test]
    fn meet_and_join_are_pointwise(a in quantity(), b in quantity(), x in bound().prop_filter("a number", |x| x.is_finite())) {
        prop_assert_eq!(member(&meet(&a, &b), x), member(&a, x) && member(&b, x));
        prop_assert_eq!(member(&join(&a, &b), x), member(&a, x) || member(&b, x));
    }

    #[test]
    fn parts_are_sorted_and_separated(a in quantity()) {
        let parts = a.parts().expect("quantity");
        for pair in parts.windows(2) {
            prop_assert!(pair[0].all_lt(&pair[1]));
        }
        for part in &parts {
            prop_assert!(!part.is_empty());
        }
    }

    #[test]
    fn canonical_order_agrees_with_same((a, b, _c) in triple()) {
        prop_assert_eq!(a.canonical_cmp(&b).is_eq(), a.same(&b));
        prop_assert_eq!(a.canonical_cmp(&b), b.canonical_cmp(&a).reverse());
    }
}

#[test]
fn a_choice_of_two_points_excludes_the_values_between() {
    let three_three = ValueSet::exact(VOLT, Decimal::parse("3.3").unwrap());
    let five = ValueSet::exact(VOLT, Decimal::parse("5").unwrap());
    let choice = join(&three_three, &five);
    assert_eq!(choice.parts().unwrap().len(), 2);
    let four = ValueSet::exact(VOLT, Decimal::parse("4").unwrap());
    assert!(meet(&choice, &four).is_empty());
    assert!(!four.is_subset(&choice).unwrap());
    assert_eq!(meet(&choice, &three_three), three_three);
    assert_eq!(
        choice.hull().unwrap().lower(),
        three_three.hull().unwrap().lower()
    );
}

#[test]
fn decimals_are_stored_exactly() {
    let number = |text: &str| Decimal::parse(text).unwrap();
    let tenth = ValueSet::exact(Dim::NONE, number("0.1"));
    // The float 0.1 lies a little above a tenth, so it is another number.
    assert!(!tenth.is_subset(&ValueSet::point(Dim::NONE, 0.1)).unwrap());
    assert_eq!(tenth.hull().unwrap().point_value(), Some(number("0.1").into()));
    let range = ValueSet::exact_between(Dim::NONE, number("0.1"), number("0.3"));
    assert!(tenth.is_subset(&range).unwrap());
    assert!(ValueSet::exact_between(Dim::NONE, number("2"), number("1")).is_empty());
}

#[test]
fn empty_interval_normalizes_to_empty() {
    let set = ValueSet::between(VOLT, 5.0, 3.0);
    assert!(set.is_empty());
    assert_eq!(set, ValueSet::Empty);
    assert!(ValueSet::quantity_parts(VOLT, [Interval::EMPTY, Interval::EMPTY]).is_empty());
}

#[test]
fn touching_parts_merge() {
    let set = ValueSet::quantity_parts(VOLT, [Interval::new(2.0, 3.0), Interval::new(1.0, 2.0)]);
    assert_eq!(set, ValueSet::between(VOLT, 1.0, 3.0));
}

#[test]
fn dimension_mismatch_is_an_error() {
    let volts = ValueSet::between(VOLT, 0.0, 5.0);
    let amps = ValueSet::at_most(AMPERE, 3.0);
    assert_eq!(volts.intersect(&amps).unwrap_err().code(), "field.dim_mismatch");
    assert_eq!(volts.union(&amps).unwrap_err().code(), "field.dim_mismatch");
    assert_eq!(volts.is_subset(&amps).unwrap_err().code(), "field.dim_mismatch");
}

#[test]
fn kind_mismatch_is_an_error() {
    let atoms = ValueSet::atoms(["Supply"]);
    let flag = ValueSet::boolean(true);
    assert_eq!(atoms.intersect(&flag).unwrap_err().code(), "field.kind_mismatch");
    assert_eq!(atoms.union(&flag).unwrap_err().code(), "field.kind_mismatch");
    assert_eq!(atoms.is_subset(&flag).unwrap_err().code(), "field.kind_mismatch");
}

#[test]
fn provided_within_required() {
    let provided = ValueSet::between(VOLT, 4.75, 5.25);
    assert!(provided.is_subset(&ValueSet::between(VOLT, 4.5, 5.5)).unwrap());
    assert!(!provided.is_subset(&ValueSet::at_most(VOLT, 5.0)).unwrap());
    let gapped = ValueSet::quantity_parts(VOLT, [Interval::new(4.5, 4.8), Interval::new(5.0, 5.5)]);
    assert!(!provided.is_subset(&gapped).unwrap());
}

#[test]
fn display() {
    assert_eq!(ValueSet::between(VOLT, 3.0, 3.6).to_string(), "3V .. 3.6V");
    assert_eq!(ValueSet::at_most(AMPERE, 3.0).to_string(), "<= 3A");
    assert_eq!(
        ValueSet::quantity_parts(AMPERE, [Interval::point(5.0), Interval::at_most(1.0)]).to_string(),
        "<= 1A | 5A"
    );
    assert_eq!(ValueSet::atoms(["V5", "V3_3"]).to_string(), "V3_3 | V5");
    assert_eq!(ValueSet::boolean(false).to_string(), "false");
}

#[test]
fn accessors_expose_the_set() {
    use super::{Atom, SetKind};
    assert_eq!(Atom::new("Supply").as_str(), "Supply");
    let gapped = ValueSet::quantity_parts(VOLT, [Interval::new(3.0, 4.0), Interval::new(0.0, 1.0)]);
    let ValueSet::Quantity(q) = &gapped else {
        panic!("expected a quantity set");
    };
    assert_eq!(q.dim(), VOLT);
    assert_eq!(q.parts().len(), 2);
    assert_eq!(q.parts()[0], Interval::new(0.0, 1.0).into());
    assert_eq!(gapped.dim(), Some(VOLT));
    assert_eq!(ValueSet::Any.dim(), None);
    assert_eq!(ValueSet::atoms(["A"]).dim(), None);

    let atoms = ValueSet::atoms(["A", "B"]);
    let ValueSet::Discrete(a) = &atoms else {
        panic!("expected an enum set");
    };
    assert_eq!(a.atoms().len(), 2);
    assert!(a.contains(&Atom::new("A")));
    assert!(!a.contains(&Atom::new("C")));

    assert!(ValueSet::Any.is_any());
    assert!(!ValueSet::Empty.is_any());
    assert!(!gapped.is_any());
    let names: Vec<_> = [
        ValueSet::Any,
        ValueSet::Empty,
        gapped,
        atoms,
        ValueSet::boolean(true),
    ]
    .iter()
    .map(|s| s.kind_name())
    .collect();
    assert_eq!(names, ["any", "empty", "quantity", "enum", "bool"]);
    assert_eq!(ValueSet::Any.kind(), SetKind::Any);
}

#[test]
fn nearest_breaks_a_tie_toward_the_lower_part() {
    let gapped = ValueSet::quantity_parts(VOLT, [Interval::new(0.0, 1.0), Interval::new(3.0, 4.0)]);
    let ValueSet::Quantity(q) = &gapped else {
        panic!("expected a quantity set");
    };
    assert_eq!(q.nearest(2.0.into()), 1.0.into());
    assert_eq!(q.nearest(2.4.into()), 3.0.into());
    assert_eq!(q.nearest(0.5.into()), 0.5.into());
    assert_eq!(q.nearest(9.0.into()), 4.0.into());
}

#[test]
fn dimensions_print_in_base_symbols() {
    assert_eq!(super::fmt_dim(VOLT), "m^2*kg*s^-3*A^-1");
    assert_eq!(super::fmt_dim(AMPERE), "A");
    assert_eq!(super::fmt_dim(Dim::NONE), "1");
}
