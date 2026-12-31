use std::collections::BTreeMap;

use crate::field::ValueSet;
use zap_base::num::{Decimal, Interval};
use zap_base::units::Dim;

use super::{Range, Value, ValueKind};

const VOLT: Dim = Dim::VOLTAGE;
const AMPERE: Dim = Dim::CURRENT;

fn volts(v: f64) -> Value {
    Value::quantity(VOLT, Interval::point(v))
}

fn interval(set: &ValueSet) -> Interval {
    set.hull().expect("a quantity set").enclosure()
}

fn span(min: Option<Value>, max: Option<Value>, nominal: Option<Value>) -> Range {
    Range::Span { min, max, nominal }
}

#[test]
fn a_span_reduces_to_its_ends() {
    let set = span(Some(volts(4.5)), Some(volts(5.5)), None)
        .to_set()
        .expect("set");
    assert_eq!(set.dim(), Some(VOLT));
    assert!(interval(&set).same(&Interval::new(4.5, 5.5)));
}

#[test]
fn the_nominal_is_no_part_of_the_set() {
    let with = span(Some(volts(9.9)), Some(volts(10.1)), Some(volts(10.0)));
    let without = span(Some(volts(9.9)), Some(volts(10.1)), None);
    assert_eq!(with.to_set(), without.to_set());
    assert_eq!(with.nominal(), Some(&volts(10.0)));
    assert_eq!(without.nominal(), None);
    assert_eq!(Range::point(volts(3.0)).nominal(), Some(&volts(3.0)));
    assert!(interval(&Range::point(volts(3.0)).to_set().expect("set")).same(&Interval::point(3.0)));
}

#[test]
fn open_ranges() {
    let at_least = interval(&span(Some(volts(3.0)), None, None).to_set().expect("set"));
    assert!(at_least.contains(3.0) && at_least.contains(1e9) && !at_least.contains(2.9));
    let at_most = interval(&span(None, Some(volts(3.0)), None).to_set().expect("set"));
    assert!(at_most.contains(-1e9) && !at_most.contains(3.1));
    assert!(Range::Any.to_set().expect("set").is_any());
    assert!(span(None, None, None).to_set().expect("set").is_any());
}

#[test]
fn a_union_of_variants_is_a_discrete_set() {
    let set = Range::Union(vec![Value::variant("Rail", "V5"), Value::variant("Rail", "V3_3")]).to_set();
    assert_eq!(set, Some(ValueSet::atoms(["V3_3", "V5"])));
}

#[test]
fn mixed_dimensions_have_no_set() {
    let amps = Value::quantity(AMPERE, Interval::point(1.0));
    assert!(
        span(Some(volts(1.0)), Some(amps.clone()), None)
            .to_set()
            .is_none()
    );
    assert!(Range::Union(vec![volts(1.0), amps]).to_set().is_none());
    assert!(Value::Str("x".into()).to_set().is_none());
}

/// `1V | 5V` must not become `1V .. 5V`: a later `must(3V)` would pass (review finding 3).
#[test]
fn a_union_of_disjoint_quantities_does_not_widen_to_the_hull() {
    let choice = Range::Union(vec![volts(5.0), volts(1.0)])
        .to_set()
        .expect("a union of one dimension has a set");
    let ValueSet::Quantity(q) = &choice else {
        panic!("a quantity set: {choice:?}");
    };
    assert!(!q.contains(3.0), "{choice:?}");
    assert!(q.contains(1.0) && q.contains(5.0));
    assert_eq!(q.parts().len(), 2);
    let three = ValueSet::quantity(VOLT, Interval::point(3.0));
    assert!(choice.intersect(&three).expect("same kind").is_empty());
}

#[test]
fn a_union_of_overlapping_quantities_is_their_union() {
    let between = |lo: f64, hi: f64| Value::range(span(Some(volts(lo)), Some(volts(hi)), None));
    let set = Range::Union(vec![between(3.0, 5.0), volts(1.0), between(1.0, 3.0)])
        .to_set()
        .expect("connected members have a set");
    assert!(interval(&set).same(&Interval::new(1.0, 5.0)));
    assert!(Range::Union(vec![volts(2.0), volts(2.0)]).to_set().is_some());
}

/// Counts and dimensionless numbers do not mix (review finding 11).
#[test]
fn counts_and_numbers_are_different_kinds() {
    let half = Value::Number(Decimal::new(5, 1));
    assert_eq!(Value::Int(1).kind(), ValueKind::Int);
    assert_eq!(half.kind(), ValueKind::Number);
    assert!(
        span(Some(Value::Int(0)), Some(half.clone()), None)
            .to_set()
            .is_none()
    );
    assert!(Range::Union(vec![Value::Int(1), half]).to_set().is_none());
    assert!(
        span(Some(Value::Int(0)), Some(Value::Int(3)), None)
            .to_set()
            .is_some()
    );
}

#[test]
fn scalars_reduce_to_sets() {
    assert_eq!(Value::Bool(true).to_set(), Some(ValueSet::boolean(true)));
    let five = interval(&Value::Int(5).to_set().expect("set"));
    assert!(five.contains(5.0) && !five.contains(5.5));
    let half = interval(&Value::Number(Decimal::new(5, 1)).to_set().expect("set"));
    assert!(half.contains(0.5));
}

#[test]
fn a_variant_is_written_as_the_language_writes_it() {
    let of = |variant: &str, fields: Vec<(&str, Value)>| Value::Variant {
        ty: "Package".into(),
        variant: variant.into(),
        fields: fields.into_iter().map(|(n, v)| (n.to_owned(), v)).collect(),
    };
    let size = Value::variant("ChipSize", "I0603");
    assert_eq!(size.to_string(), "I0603");
    assert_eq!(of("Chip", vec![("0", size)]).to_string(), "Chip(I0603)");
    let many = (0..11).map(Value::Int).collect::<Vec<_>>();
    let names: Vec<String> = (0..11).map(|i| i.to_string()).collect();
    let tuple = names.iter().map(String::as_str).zip(many).collect();
    assert_eq!(
        of("Row", tuple).to_string(),
        "Row(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10)"
    );
    let pads = vec![("pads", Value::Int(56)), ("body", Value::Int(7))];
    assert_eq!(of("Qfn", pads).to_string(), "Qfn { body: 7, pads: 56 }");
}

#[test]
fn equality_is_structural() {
    let mut fields = BTreeMap::new();
    fields.insert("cells".to_owned(), Value::Int(2));
    let a = Value::Variant {
        ty: "Supply".into(),
        variant: "Battery".into(),
        fields: fields.clone(),
    };
    let b = Value::Variant {
        ty: "Supply".into(),
        variant: "Battery".into(),
        fields,
    };
    assert_eq!(a, b);
    assert!(a.to_set().is_none());
    assert_ne!(
        Value::Number(Decimal::new(15, 1)),
        Value::Number(Decimal::new(150, 2))
    );
    assert_eq!(volts(1.0), volts(1.0));
    assert_ne!(volts(1.0), Value::quantity(AMPERE, Interval::point(1.0)));
}
