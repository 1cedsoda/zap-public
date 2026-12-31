use zap_base::num::Interval;

use super::{FieldId, Kind, Relation};

const X: FieldId = FieldId(0);
const Y: FieldId = FieldId(1);
const OUT: FieldId = FieldId(2);

fn name(id: FieldId) -> &'static str {
    ["x", "y", "out"][id.0 as usize]
}

fn terms(relation: &Relation) -> Vec<(i32, FieldId)> {
    match relation.kind() {
        Kind::Sum { terms, .. } => terms.clone(),
        Kind::Product { factors, .. } => factors.clone(),
        other => panic!("not arithmetic: {other:?}"),
    }
}

#[test]
fn like_terms_combine_and_cancel() {
    let sum = Relation::linear(OUT, [(1, Y), (1, X), (-1, X), (2, Y)], Interval::point(0.0));
    assert_eq!(terms(&sum), [(3, Y)]);
    assert!(terms(&Relation::difference(OUT, X, X)).is_empty());
}

#[test]
fn like_factors_combine_and_cancel() {
    assert!(terms(&Relation::quotient(OUT, X, X)).is_empty());
    assert_eq!(terms(&Relation::product(OUT, [Y, X, Y])), [(1, X), (2, Y)]);
}

#[test]
fn a_coefficient_out_of_range_is_flagged_not_saturated() {
    let sum = Relation::linear(OUT, [(i32::MAX, X), (1, X)], Interval::point(0.0));
    assert!(sum.overflowed());
    assert!(!Relation::linear(OUT, [(i32::MAX, X), (-1, X)], Interval::point(0.0)).overflowed());
}

#[test]
fn mapping_fields_restores_the_canonical_order() {
    let sum = Relation::linear(OUT, [(1, X), (2, Y)], Interval::point(0.0));
    let swapped = sum
        .map_fields(|f| {
            Some(FieldId(match f.0 {
                0 => 1,
                1 => 0,
                n => n,
            }))
        })
        .unwrap();
    assert_eq!(terms(&swapped), [(2, X), (1, Y)]);
    assert!(sum.map_fields(|f| (f != Y).then_some(f)).is_none());
}

#[test]
fn fields_are_sorted_and_unique() {
    assert_eq!(Relation::sum(OUT, [Y, X]).fields(), [X, Y, OUT]);
    assert_eq!(Relation::ge(X, Y).fields(), [X, Y]);
    assert_eq!(Relation::min(OUT, [Y, Y]).fields(), [Y, OUT]);
}

#[test]
fn descriptions_name_the_fields() {
    assert_eq!(
        Relation::difference(OUT, X, Y).describe(name),
        "`out` = `x` - `y`"
    );
    assert_eq!(Relation::quotient(OUT, X, Y).describe(name), "`out` = `x` / `y`");
    assert_eq!(Relation::ge(X, Y).describe(name), "`y` <= `x`");
    assert_eq!(Relation::max(OUT, [X, Y]).describe(name), "`out` = max(`x`, `y`)");
    assert_eq!(Relation::difference(OUT, X, X).describe(name), "`out` = 0");
}

#[test]
fn descriptions_list_operands_by_name_not_by_id() {
    let reversed = |id: FieldId| ["y", "x", "out"][id.0 as usize];
    // Same relation `out = x + 2 y`, with the ids of x and y swapped.
    let a = Relation::linear(OUT, [(1, X), (2, Y)], Interval::point(0.0)).describe(name);
    let b = Relation::linear(OUT, [(1, Y), (2, X)], Interval::point(0.0)).describe(reversed);
    assert_eq!(a, b);
}

#[test]
fn mapping_keeps_an_overflow_flag() {
    let sum = Relation::linear(OUT, [(i32::MAX, X), (1, X)], Interval::point(0.0));
    let mapped = sum.map_fields(Some).expect("every field maps");
    assert!(mapped.overflowed());
    assert!(
        !Relation::sum(OUT, [X, Y])
            .map_fields(Some)
            .expect("maps")
            .overflowed()
    );
}

#[test]
fn operators_and_signs_in_descriptions() {
    let ops: Vec<&str> = [
        Relation::equal(X, Y),
        Relation::sum(OUT, [X, Y]),
        Relation::product(OUT, [X, Y]),
        Relation::min(OUT, [X, Y]),
        Relation::max(OUT, [X, Y]),
        Relation::le(X, Y),
        Relation::member(X, Y),
    ]
    .iter()
    .map(Relation::operator)
    .collect();
    assert_eq!(ops, ["=", "sum", "product", "min", "max", "<=", "in"]);
    assert_eq!(
        Relation::linear(OUT, [(1, Y), (-1, X)], Interval::point(0.0)).describe(name),
        "`out` = -`x` + `y`"
    );
    let scaled = Relation::scale(OUT, Interval::point(2.0), X).describe(name);
    assert!(scaled.contains("2 * `x`"), "{scaled}");
}
