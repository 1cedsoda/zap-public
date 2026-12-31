use crate::diag::{Code, Diagnostic, Diagnostics, FileId, Severity, Span};

fn at(file: u32, start: u32) -> Span {
    Span::new(FileId(file), start, start + 1)
}

#[test]
fn sorts_by_file_start_severity_code() {
    let mut items = vec![
        Diagnostic::warning(Code("b.x"), at(1, 0), "w"),
        Diagnostic::error(Code("z.z"), Span::DETACHED, "detached"),
        Diagnostic::error(Code("b.y"), at(0, 5), "e2"),
        Diagnostic::warning(Code("a.a"), at(0, 5), "w2"),
        Diagnostic::error(Code("a.a"), at(0, 5), "e1"),
        Diagnostic::hint(Code("a.a"), at(0, 1), "h"),
    ];
    crate::diag::sort(&mut items);
    let order: Vec<&str> = items.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(order, ["h", "e1", "e2", "w2", "w", "detached"]);
}

#[test]
fn sort_is_stable_for_equal_keys() {
    let first = Diagnostic::error(Code("a.a"), at(0, 0), "same").with_hint("first");
    let second = Diagnostic::error(Code("a.a"), at(0, 0), "same").with_hint("second");
    let mut items = vec![first.clone(), second.clone()];
    crate::diag::sort(&mut items);
    assert_eq!(items, [first, second]);
}

#[test]
fn dedup_keeps_first_and_order() {
    let a = Diagnostic::error(Code("a.a"), at(0, 3), "a").with_hint("kept");
    let b = Diagnostic::warning(Code("b.b"), at(0, 1), "b");
    let a_again = Diagnostic::error(Code("a.a"), at(0, 3), "a").with_hint("dropped");
    let a_other_path = Diagnostic::error(Code("a.a"), at(0, 3), "a").with_path("x.y");
    let mut items = vec![a.clone(), b.clone(), a_again, a_other_path.clone()];
    crate::diag::dedup(&mut items);
    assert_eq!(items, [a, b, a_other_path]);
}

#[test]
fn normalize_dedups_and_sorts() {
    let mut diagnostics = Diagnostics::new();
    diagnostics.push(Diagnostic::error(Code("a.a"), at(0, 9), "late"));
    diagnostics.push(Diagnostic::warning(Code("a.a"), at(0, 1), "early"));
    diagnostics.push(Diagnostic::error(Code("a.a"), at(0, 9), "late"));
    diagnostics.normalize();
    let order: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(order, ["early", "late"]);
    assert_eq!(diagnostics.len(), 2);
    assert_eq!(diagnostics.error_count(), 1);
    assert_eq!(diagnostics.warning_count(), 1);
    assert_eq!(diagnostics.count(Severity::Hint), 0);
    assert!(diagnostics.has_errors());
}

/// File names by id; `None` for a file without a name.
struct Names(Vec<Option<&'static str>>);

impl crate::diag::SourceLookup for Names {
    fn name(&self, file: FileId) -> Option<&str> {
        self.0.get(file.0 as usize).copied().flatten()
    }
    fn text(&self, _file: FileId) -> Option<&str> {
        None
    }
}

#[test]
fn path_order_does_not_depend_on_file_ids() {
    // A session that opened `b.zap` first gives it id 0; a fresh run gives `a.zap` id 0.
    let session = Names(vec![Some("b.zap"), Some("a.zap"), None]);
    let fresh = Names(vec![Some("a.zap"), Some("b.zap"), None]);
    let in_b = |names: &Names| {
        let id = u32::try_from(names.0.iter().position(|n| *n == Some("b.zap")).unwrap()).unwrap();
        Diagnostic::error(Code("x.b"), at(id, 0), "in b")
    };
    let in_a = |names: &Names| {
        let id = u32::try_from(names.0.iter().position(|n| *n == Some("a.zap")).unwrap()).unwrap();
        Diagnostic::error(Code("x.a"), at(id, 5), "in a")
    };
    let order = |names: &Names| -> Vec<String> {
        let mut items = vec![
            Diagnostic::error(Code("x.d"), Span::DETACHED, "detached"),
            Diagnostic::error(Code("x.u"), at(2, 0), "unnamed"),
            in_b(names),
            in_a(names),
        ];
        crate::diag::normalize_by_path(&mut items, names);
        items.into_iter().map(|d| d.message).collect()
    };
    assert_eq!(order(&session), ["in a", "in b", "unnamed", "detached"]);
    assert_eq!(order(&session), order(&fresh));

    let mut by_id = vec![in_a(&session), in_b(&session)];
    crate::diag::sort(&mut by_id);
    assert_eq!(by_id[0].message, "in b", "the id order is session history");
}

#[test]
fn dedup_keeps_reports_that_point_at_different_places() {
    let first = Diagnostic::error(Code("a.dup"), at(0, 3), "duplicate").with_label(at(0, 10), "other");
    let second = Diagnostic::error(Code("a.dup"), at(0, 3), "duplicate").with_label(at(0, 20), "other");
    let mut items = vec![first.clone(), second.clone(), first.clone()];
    crate::diag::dedup(&mut items);
    assert_eq!(items, [first, second]);
}
