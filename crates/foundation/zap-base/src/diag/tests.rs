use crate::diag::{Code, Diagnostic, Diagnostics, FileId, Fix, Severity, Span};

#[test]
fn severity_names_round_trip() {
    for severity in Severity::ALL {
        assert_eq!(Severity::parse(severity.as_str()), Some(severity));
        assert_eq!(severity.to_string(), severity.as_str());
    }
    assert_eq!(Severity::parse("fatal"), None);
}

#[test]
fn builders_fill_fields() {
    let span = Span::new(FileId(0), 1, 2);
    let d = Diagnostic::info(Code("a.b"), span, "m")
        .with_label(span, "l")
        .with_hint("h")
        .with_fix(Fix::replace("f", span, "x").with_edit(span, "y"))
        .with_path("p.q")
        .with_trace(Span::DETACHED, "t");
    assert_eq!(d.severity, Severity::Info);
    assert_eq!(d.code.to_string(), "a.b");
    assert_eq!(d.labels.len(), 1);
    assert_eq!(d.hints, ["h"]);
    assert_eq!(d.fixes[0].edits.len(), 2);
    assert_eq!(d.fixes[0].edits[1].replacement, "y");
    assert_eq!(d.path.as_deref(), Some("p.q"));
    assert_eq!(d.trace[0].message, "t");
    assert!(!d.is_error());
}

#[test]
fn collection_conversions() {
    let span = Span::new(FileId(0), 0, 0);
    let items = vec![
        Diagnostic::error(Code("a.a"), span, "e"),
        Diagnostic::warning(Code("a.b"), span, "w"),
    ];
    let mut diagnostics: Diagnostics = items.clone().into_iter().collect();
    assert_eq!(diagnostics, Diagnostics::from(items.clone()));
    assert_eq!(diagnostics.errors().count(), 1);
    diagnostics.extend_iter(items.clone());
    assert_eq!(diagnostics.len(), 4);
    diagnostics.retain(|d| d.severity == Severity::Warning);
    assert_eq!((&diagnostics).into_iter().count(), 2);
    assert_eq!(diagnostics.into_sorted_vec().len(), 1);
}

struct Names;

impl crate::diag::SourceLookup for Names {
    fn name(&self, file: FileId) -> Option<&str> {
        match file.0 {
            0 => Some("b.zap"),
            1 => Some("a.zap"),
            _ => None,
        }
    }
    fn text(&self, _file: FileId) -> Option<&str> {
        None
    }
}

#[test]
fn collection_queries_count_by_severity() {
    let span = Span::new(FileId(0), 0, 0);
    let mut diagnostics = Diagnostics::new();
    assert!(diagnostics.is_empty());
    assert!(!diagnostics.has_errors());
    assert_eq!(diagnostics.warning_count(), 0);
    diagnostics.push(Diagnostic::warning(Code("a.w"), span, "w"));
    assert!(!diagnostics.is_empty());
    assert!(!diagnostics.has_errors(), "a warning is not an error");
    let mut more = Diagnostics::new();
    more.push(Diagnostic::error(Code("a.e"), span, "e1"));
    more.push(Diagnostic::error(Code("a.f"), span, "e2"));
    diagnostics.extend(more);
    assert!(diagnostics.has_errors());
    assert!(diagnostics.as_slice()[1].is_error());
    assert_eq!(diagnostics.as_slice().len(), 3);
    assert_eq!(diagnostics.error_count(), 2);
    assert_eq!(diagnostics.warning_count(), 1);
    assert_eq!(diagnostics.count(Severity::Info), 0);
    let errors: Vec<&str> = diagnostics.errors().map(|d| d.message.as_str()).collect();
    assert_eq!(errors, ["e1", "e2"]);
    Extend::extend(&mut diagnostics, [Diagnostic::hint(Code("a.h"), span, "h")]);
    assert_eq!(diagnostics.len(), 4);
    let messages: Vec<String> = diagnostics.clone().into_iter().map(|d| d.message).collect();
    assert_eq!(messages, ["w", "e1", "e2", "h"]);
    assert_eq!(diagnostics.into_vec().len(), 4);
}

#[test]
fn collection_sort_dedup_normalize_render() {
    let at = |file: u32, start: u32| Span::new(FileId(file), start, start + 1);
    let late = Diagnostic::error(Code("a.a"), at(0, 9), "late");
    let early = Diagnostic::error(Code("a.a"), at(0, 1), "early");
    let in_a = Diagnostic::error(Code("a.a"), at(1, 5), "in a");

    let mut sorted = Diagnostics::from(vec![late.clone(), early.clone()]);
    sorted.sort();
    assert_eq!(sorted.as_slice(), [early.clone(), late.clone()]);

    let mut deduped = Diagnostics::from(vec![late.clone(), early.clone(), late.clone()]);
    deduped.dedup();
    assert_eq!(deduped.as_slice(), [late.clone(), early.clone()]);

    // By id `b.zap` (0) comes first, by path `a.zap` (1).
    let mut by_path = Diagnostics::from(vec![late.clone(), in_a.clone(), late.clone()]);
    by_path.normalize_by_path(&Names);
    assert_eq!(by_path.as_slice(), [in_a.clone(), late.clone()]);

    let out = by_path.render(&Names);
    assert!(out.starts_with("error[a.a]: in a\n"), "{out}");
    assert!(out.contains("error[a.a]: late"), "{out}");
}
