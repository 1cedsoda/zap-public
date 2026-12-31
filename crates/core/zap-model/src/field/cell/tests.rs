use proptest::prelude::*;
use zap_base::diag::{FileId, Span, Value};
use zap_base::units::Dim;

use crate::field::{Field, Narrowing, Origin, OriginKind, Prefer, ReplaceKind, Shape, ValueSet};

const VOLT: Dim = Dim::VOLTAGE;

fn at(start: u32) -> Span {
    Span::new(FileId(0), start, start + 1)
}

fn voltage() -> Field {
    Field::new(ValueSet::quantity_any(VOLT))
}

#[test]
fn must_narrows_by_intersection() {
    let mut field = voltage();
    assert_eq!(
        field
            .must(ValueSet::between(VOLT, 0.0, 10.0), Origin::stated(at(1)))
            .unwrap(),
        Narrowing::Narrowed
    );
    assert_eq!(
        field
            .must(ValueSet::between(VOLT, 5.0, 20.0), Origin::stated(at(2)))
            .unwrap(),
        Narrowing::Narrowed
    );
    assert_eq!(
        field
            .must(ValueSet::at_most(VOLT, 30.0), Origin::stated(at(3)))
            .unwrap(),
        Narrowing::Unchanged
    );
    assert_eq!(*field.value(), ValueSet::between(VOLT, 5.0, 10.0));
    assert_eq!(field.bounds().len(), 3);
    assert!(field.conflict().is_none());
}

#[test]
fn conflict_is_minimal_and_independent_of_order() {
    let a = (ValueSet::between(VOLT, 0.0, 10.0), Origin::stated(at(10)));
    let b = (
        ValueSet::between(VOLT, 12.0, 20.0),
        Origin::policy(at(20), "IEC 62368"),
    );
    let c = (ValueSet::between(VOLT, -5.0, 30.0), Origin::default_at(at(30)));

    let mut first = voltage();
    let mut second = voltage();
    let mut events = Vec::new();
    for (set, origin) in [a.clone(), c.clone(), b.clone()] {
        events.push(first.must(set, origin).unwrap());
    }
    for (set, origin) in [b, a, c] {
        second.must(set, origin).unwrap();
    }
    assert_eq!(
        events,
        [Narrowing::Narrowed, Narrowing::Unchanged, Narrowing::Emptied]
    );

    let spans = |field: &Field| -> Vec<Span> {
        field
            .conflict()
            .unwrap()
            .statements
            .iter()
            .map(|bound| bound.origin.span)
            .collect()
    };
    assert_eq!(spans(&first), vec![at(10), at(20)]);
    assert_eq!(spans(&first), spans(&second));

    let diagnostic = first.conflict().unwrap().to_diagnostic("vbus.voltage");
    assert_eq!(diagnostic.code.0, "field.conflict");
    assert_eq!(diagnostic.labels.len(), 2);
    assert_eq!(diagnostic.path.as_deref(), Some("vbus.voltage"));
}

#[test]
fn emptied_is_reported_once() {
    let mut field = voltage();
    field
        .must(ValueSet::at_most(VOLT, 1.0), Origin::stated(at(1)))
        .unwrap();
    assert_eq!(
        field
            .must(ValueSet::at_least(VOLT, 2.0), Origin::stated(at(2)))
            .unwrap(),
        Narrowing::Emptied
    );
    assert_eq!(
        field
            .must(ValueSet::at_least(VOLT, 3.0), Origin::stated(at(3)))
            .unwrap(),
        Narrowing::Unchanged
    );
}

#[test]
fn wrong_kind_is_misuse_even_when_empty() {
    let mut field = voltage();
    let error = field
        .must(ValueSet::atoms(["Supply"]), Origin::stated(at(1)))
        .unwrap_err();
    assert_eq!(error.code(), "field.kind_mismatch");
    assert!(field.bounds().is_empty());
}

#[test]
fn innermost_preference_wins_and_is_clipped() {
    let mut field = voltage();
    field
        .must(ValueSet::between(VOLT, 3.0, 3.6), Origin::stated(at(1)))
        .unwrap();
    field.prefer(Prefer::Lower(Shape::Linear), Origin::default_at(at(2)), 0);
    field.prefer(
        Prefer::Toward {
            target: 5i64.into(),
            shape: Shape::Linear,
        },
        Origin::stated(at(3)),
        2,
    );
    let effective = field.effective_prefer().unwrap();
    assert!(effective.clipped);
    assert_eq!(effective.origin.span, at(3));
    match effective.prefer {
        Prefer::Toward { target, .. } => assert_eq!(target, 3.6.into()),
        other => panic!("expected toward, got {other:?}"),
    }
    let score = field.score(&ValueSet::point(VOLT, 3.6)).unwrap();
    assert!((score.value() - 1.0).abs() < 1e-9);
}

#[test]
fn waive_replaces_and_is_recorded() {
    let mut field = voltage();
    field
        .must(ValueSet::at_most(VOLT, 1.0), Origin::stated(at(1)))
        .unwrap();
    field
        .must(ValueSet::at_least(VOLT, 2.0), Origin::stated(at(2)))
        .unwrap();
    assert!(field.is_empty());
    field
        .replace(
            ReplaceKind::Waive,
            ValueSet::between(VOLT, 0.0, 5.0),
            Origin::stated(at(3)).because("bench only"),
        )
        .unwrap();
    assert!(!field.is_empty());
    assert_eq!(field.replacements().len(), 1);
    assert_eq!(field.superseded().len(), 2);
    assert_eq!(*field.value(), ValueSet::between(VOLT, 0.0, 5.0));
}
#[test]
fn replace_supersedes_statements_made_before_and_after() {
    let stated_before = (ValueSet::at_most(VOLT, 1.0), Origin::stated(at(1)));
    let stated_after = (ValueSet::at_least(VOLT, 4.0), Origin::stated(at(2)));
    let derived = (ValueSet::at_most(VOLT, 4.5), Origin::derived(at(3)));
    let replacement = ValueSet::between(VOLT, 0.0, 5.0);

    let mut early = voltage();
    early
        .must(stated_before.0.clone(), stated_before.1.clone())
        .unwrap();
    early
        .replace(ReplaceKind::Override, replacement.clone(), Origin::stated(at(4)))
        .unwrap();
    assert_eq!(
        early
            .must(stated_after.0.clone(), stated_after.1.clone())
            .unwrap(),
        Narrowing::Superseded
    );
    assert_eq!(
        early.must(derived.0.clone(), derived.1.clone()).unwrap(),
        Narrowing::Narrowed
    );

    let mut late = voltage();
    late.must(derived.0.clone(), derived.1.clone()).unwrap();
    late.must(stated_after.0, stated_after.1).unwrap();
    late.must(stated_before.0, stated_before.1).unwrap();
    assert!(late.is_empty());
    late.replace(ReplaceKind::Override, replacement, Origin::stated(at(4)))
        .unwrap();

    // The old `replace` dropped statements made before it and kept those after it: 4 .. 4.5 against 0 .. 5.
    assert_eq!(*early.value(), ValueSet::between(VOLT, 0.0, 4.5));
    assert_eq!(early.value(), late.value());
    assert_eq!(early.superseded().len(), 2);
    assert_eq!(late.superseded().len(), 2);
    assert_eq!(early.bounds().len(), 2);
}

#[test]
fn a_second_replacement_is_a_conflict_not_last_wins() {
    let mut first = voltage();
    let mut second = voltage();
    let a = (ValueSet::between(VOLT, 0.0, 5.0), Origin::stated(at(1)));
    let b = (ValueSet::between(VOLT, 3.0, 9.0), Origin::stated(at(2)));
    first
        .replace(ReplaceKind::Override, a.0.clone(), a.1.clone())
        .unwrap();
    first
        .replace(ReplaceKind::Waive, b.0.clone(), b.1.clone())
        .unwrap();
    second.replace(ReplaceKind::Waive, b.0, b.1).unwrap();
    second.replace(ReplaceKind::Override, a.0, a.1).unwrap();
    assert_eq!(*first.value(), ValueSet::between(VOLT, 3.0, 5.0));
    assert_eq!(first.value(), second.value());
    let conflict = first.replacement_conflict().unwrap();
    let spans: Vec<Span> = conflict
        .replacements
        .iter()
        .map(|r| r.bound().origin.span)
        .collect();
    assert_eq!(spans, [at(1), at(2)]);
    let other: Vec<Span> = second
        .replacement_conflict()
        .unwrap()
        .replacements
        .iter()
        .map(|r| r.bound().origin.span)
        .collect();
    assert_eq!(spans, other);
    let diagnostic = conflict.to_diagnostic("vbus.voltage");
    assert_eq!(diagnostic.code.0, "field.replaced_twice");
    assert_eq!(diagnostic.labels[0].message, "override to 0V .. 5V");
    assert!(voltage().replacement_conflict().is_none());
}

#[test]
fn statements_from_one_origin_have_a_fixed_conflict_order() {
    let origin = Origin::stated(at(7));
    let low = ValueSet::at_most(VOLT, 1.0);
    let high = ValueSet::at_least(VOLT, 2.0);
    let sets = |field: &Field| -> Vec<ValueSet> {
        field
            .conflict()
            .unwrap()
            .statements
            .into_iter()
            .map(|b| b.set)
            .collect()
    };
    let mut first = voltage();
    first.must(low.clone(), origin.clone()).unwrap();
    first.must(high.clone(), origin.clone()).unwrap();
    let mut second = voltage();
    second.must(high, origin.clone()).unwrap();
    second.must(low, origin).unwrap();
    assert_eq!(sets(&first), sets(&second));
}

#[test]
fn equal_preferences_pick_the_same_one_in_any_order() {
    let toward = |target: f64| Prefer::Toward {
        target: target.into(),
        shape: Shape::Linear,
    };
    let mut first = voltage();
    first.prefer(toward(1.0), Origin::stated(at(1)), 0);
    first.prefer(toward(2.0), Origin::stated(at(1)), 0);
    let mut second = voltage();
    second.prefer(toward(2.0), Origin::stated(at(1)), 0);
    second.prefer(toward(1.0), Origin::stated(at(1)), 0);
    let target = |field: &Field| match field.effective_prefer().unwrap().prefer {
        Prefer::Toward { target, .. } => target,
        other => panic!("expected toward, got {other:?}"),
    };
    assert_eq!(target(&first), target(&second));
}

#[test]
fn a_conflict_carries_its_statements_as_arguments() {
    let mut field = voltage();
    field
        .must(
            ValueSet::at_most(VOLT, 1.0),
            Origin::stated(at(1)).because("rail"),
        )
        .unwrap();
    field
        .must(ValueSet::at_least(VOLT, 2.0), Origin::default_at(at(2)))
        .unwrap();
    let diagnostic = field.conflict().unwrap().to_diagnostic("vbus.voltage");
    assert_eq!(diagnostic.arg("field"), Some(&Value::path("vbus.voltage")));
    let Some(Value::List(statements)) = diagnostic.arg("statements") else {
        panic!("statements missing: {:?}", diagnostic.args);
    };
    assert_eq!(statements.len(), 2);
    let Value::Record(first) = &statements[0] else {
        panic!("a statement is a record");
    };
    assert_eq!(first[1].value, Value::text("stated"));
    assert_eq!(first[2].value, Value::text("rail"));
}

#[derive(Clone, Debug)]
struct Statement {
    lo: i32,
    hi: i32,
    kind: OriginKind,
    span: u32,
    replace: bool,
}

fn statement() -> impl Strategy<Value = Statement> {
    (
        -5i32..10,
        0i32..10,
        prop::sample::select(vec![OriginKind::Derived, OriginKind::Stated, OriginKind::Default]),
        0u32..4,
        prop::bool::weighted(0.25),
    )
        .prop_map(|(lo, width, kind, span, replace)| Statement {
            lo,
            hi: lo + width,
            kind,
            span,
            replace,
        })
}

fn apply(statements: &[Statement]) -> Field {
    let mut field = voltage();
    for s in statements {
        let set = ValueSet::between(VOLT, f64::from(s.lo), f64::from(s.hi));
        let origin = Origin::new(s.kind, at(s.span));
        if s.replace {
            field.replace(ReplaceKind::Override, set, origin).unwrap();
        } else {
            field.must(set, origin).unwrap();
        }
    }
    field
}

fn summary(field: &Field) -> (ValueSet, Vec<(ValueSet, Span)>, usize, usize) {
    let conflict = field
        .conflict()
        .map(|c| c.statements.into_iter().map(|b| (b.set, b.origin.span)).collect())
        .unwrap_or_default();
    (
        field.value().clone(),
        conflict,
        field.superseded().len(),
        field.replacements().len(),
    )
}

proptest! {
    #[test]
    fn field_is_independent_of_statement_order(
        (original, shuffled) in proptest::collection::vec(statement(), 0..7)
            .prop_flat_map(|v| (Just(v.clone()), Just(v).prop_shuffle()))
    ) {
        prop_assert_eq!(summary(&apply(&original)), summary(&apply(&shuffled)));
    }
}

#[test]
fn only_defaults_are_soft_and_origins_display_their_reason() {
    assert!(Origin::stated(at(1)).is_firm());
    assert!(Origin::derived(at(1)).is_firm());
    assert!(!Origin::default_at(at(1)).is_firm());
    assert_eq!(Origin::target(at(1)).to_string(), "target");
    assert_eq!(
        Origin::policy(at(1), "IEC 62368").to_string(),
        "policy because \"IEC 62368\""
    );
}

#[test]
fn one_replacement_is_no_conflict_and_statements_keep_everything() {
    let mut field = voltage();
    field
        .must(ValueSet::at_most(VOLT, 1.0), Origin::stated(at(1)))
        .unwrap();
    field
        .replace(
            ReplaceKind::Override,
            ValueSet::between(VOLT, 0.0, 5.0),
            Origin::stated(at(2)),
        )
        .unwrap();
    field
        .must(ValueSet::at_least(VOLT, 2.0), Origin::stated(at(3)))
        .unwrap();
    assert!(field.replacement_conflict().is_none());
    assert_eq!(field.statements().len(), 2);
    assert_eq!(field.bounds().len(), 1);
    field.prefer(Prefer::Lower(Shape::Linear), Origin::stated(at(4)), 0);
    assert_eq!(field.prefers().len(), 1);
}
