use zap_base::diag::{FileId, Span};
use zap_model::{Range, Value};

use super::*;
use crate::stack::library;

#[derive(Debug)]
#[allow(dead_code)]
struct Stated {
    value: i64,
    span: Span,
    nested: Option<Span>,
}

#[derive(Debug)]
#[allow(dead_code)]
struct TrackSpan {
    value: i64,
}

fn key(value: &dyn Debug) -> u128 {
    Fingerprint::new().debug(value).finish()
}

#[test]
fn spans_do_not_change_the_key() {
    let a = Stated {
        value: 1,
        span: Span::new(FileId(0), 3, 9),
        nested: Some(Span::new(FileId(1), 10, 20)),
    };
    let b = Stated {
        value: 1,
        span: Span::new(FileId(2), 300, 900),
        nested: Some(Span::DETACHED),
    };
    assert_eq!(key(&a), key(&b));
}

#[test]
fn everything_else_does() {
    let span = Span::new(FileId(0), 3, 9);
    let a = Stated {
        value: 1,
        span,
        nested: None,
    };
    let b = Stated {
        value: 2,
        span,
        nested: None,
    };
    let c = Stated {
        value: 1,
        span,
        nested: Some(span),
    };
    assert_ne!(key(&a), key(&b));
    assert_ne!(key(&a), key(&c));
}

#[test]
fn a_type_named_like_span_is_not_skipped() {
    assert_ne!(key(&TrackSpan { value: 1 }), key(&TrackSpan { value: 2 }));
}

#[test]
fn parts_are_separated() {
    let ab = Fingerprint::new().part(b"ab").part(b"c").finish();
    let a = Fingerprint::new().part(b"a").part(b"bc").finish();
    assert_ne!(ab, a);
}

#[test]
fn the_key_is_fixed() {
    // FNV-1a 128 of "a": a changed constant would silently change every key.
    assert_eq!(
        Fingerprint::new().write(b"a").finish(),
        0xd228_cb69_6f1a_8caf_7891_2b70_4e4a_8964
    );
}

/// The presses of a stackup are spans of copper, no places in the source.
#[test]
fn the_presses_of_a_stackup_change_the_key() {
    let (stack, _) = library::rigid_flex4();
    let mut other = stack.clone();
    other.lamination.presses = vec![crate::stack::Span::new(1, 3)];
    assert_ne!(stack.lamination, other.lamination);
    assert_ne!(key(&stack), key(&other));
}

/// A range of a value is called `Range::Span`.
#[test]
fn the_ends_of_a_range_change_the_key() {
    let to = |max: i64| Range::Span {
        min: Some(Value::Int(0)),
        max: Some(Value::Int(max)),
        nominal: None,
    };
    assert_ne!(key(&to(1)), key(&to(2)));
}

#[test]
fn a_text_that_reads_like_a_span_is_a_text() {
    assert_ne!(key(&"Span { a }"), key(&"Span { b }"));
}

/// Pins keep the keys of earlier versions, so leaving a span out has to read as it always did.
#[test]
fn a_span_leaves_nothing_behind() {
    let stated = Stated {
        value: 1,
        span: Span::new(FileId(0), 3, 9),
        nested: Some(Span::DETACHED),
    };
    let text = b"Stated { value: 1, span: , nested: Some() }";
    assert_eq!(key(&stated), Fingerprint::new().part(text).finish());
    assert_eq!(
        format!("{:?}", stated.span),
        "Span { file: FileId(0), start: 3, end: 9 }"
    );
}
