use crate::diag::{Code, Diagnostic, FileId, Fix, SkipReason, Skipped, Span, apply_findings, apply_fixes};

const FILE: FileId = FileId(0);
const OTHER: FileId = FileId(1);

fn span(start: u32, end: u32) -> Span {
    Span::new(FILE, start, end)
}

fn only<'t>(text: &'t str) -> impl Fn(FileId) -> Option<&'t str> {
    move |file| (file == FILE).then_some(text)
}

fn text_of(applied: &crate::diag::Applied, original: &str) -> String {
    applied
        .files
        .get(&FILE)
        .cloned()
        .unwrap_or_else(|| original.to_owned())
}

#[test]
fn a_multi_edit_fix_is_all_or_nothing() {
    let text = "let a = 1; let b = 2;";
    // The second fix renames `a` at both places, but its second edit overlaps the first fix: the old
    // `zap_lang::lint` applier applied the first edit and silently dropped the other.
    let first = Fix::replace("one", span(8, 9), "10");
    let rename = Fix::new("rename")
        .with_edit(span(4, 5), "x")
        .with_edit(span(8, 9), "x");
    let result = apply_fixes(&[&first, &rename], &only(text));
    assert_eq!(text_of(&result, text), "let a = 10; let b = 2;");
    assert_eq!(result.applied, [0]);
    assert_eq!(
        result.skipped,
        [Skipped {
            index: 1,
            reason: SkipReason::Overlaps
        }]
    );
}

#[test]
fn a_fix_across_files_is_atomic() {
    let (a, b) = ("alpha", "beta");
    let texts = |file: FileId| match file.0 {
        0 => Some(a),
        1 => Some(b),
        _ => None,
    };
    let both = Fix::new("both")
        .with_edit(span(0, 1), "A")
        .with_edit(Span::new(OTHER, 0, 1), "B");
    let broken = Fix::new("broken")
        .with_edit(span(1, 2), "L")
        .with_edit(Span::new(OTHER, 2, 99), "x");
    let result = apply_fixes(&[&both, &broken], &texts);
    assert_eq!(result.files.get(&FILE).map(String::as_str), Some("Alpha"));
    assert_eq!(result.files.get(&OTHER).map(String::as_str), Some("Beta"));
    assert_eq!(result.skipped[0].reason, SkipReason::OutOfRange);
}

#[test]
fn edits_apply_against_original_offsets() {
    let text = "abcdef";
    let fix = Fix::new("both")
        .with_edit(span(4, 6), "XY_")
        .with_edit(span(0, 1), "_");
    let result = apply_fixes(&[&fix], &only(text));
    assert_eq!(text_of(&result, text), "_bcdXY_");
    assert!(result.changed());
}

#[test]
fn invalid_edits_reject_their_whole_fix() {
    let text = "aé";
    let cases = [
        (Fix::new("none"), SkipReason::NoEdits),
        (
            Fix::new("far")
                .with_edit(span(0, 1), "x")
                .with_edit(span(2, 9), "y"),
            SkipReason::OutOfRange,
        ),
        (
            Fix::new("mid-char")
                .with_edit(span(0, 1), "x")
                .with_edit(span(2, 3), "y"),
            SkipReason::NotCharBoundary,
        ),
        (
            Fix::new("std")
                .with_edit(span(0, 1), "x")
                .with_edit(Span::new(OTHER, 0, 1), "y"),
            SkipReason::NotWritable,
        ),
        (
            Fix::new("self-overlap")
                .with_edit(span(0, 1), "x")
                .with_edit(span(0, 1), "y"),
            SkipReason::Overlaps,
        ),
    ];
    for (fix, reason) in cases {
        let result = apply_fixes(&[&fix], &only(text));
        assert!(result.files.is_empty(), "{}", fix.message);
        assert_eq!(result.skipped, [Skipped { index: 0, reason }], "{}", fix.message);
    }
}

#[test]
fn two_insertions_at_one_offset_conflict() {
    let text = "ab";
    let first = Fix::replace("first", span(1, 1), "1");
    let second = Fix::replace("second", span(1, 1), "2");
    let replace = Fix::replace("replace", span(1, 2), "B");
    let result = apply_fixes(&[&first, &second, &replace], &only(text));
    assert_eq!(text_of(&result, text), "a1b");
    assert_eq!(result.applied, [0]);
    assert_eq!(result.skipped.len(), 2);
    let after = Fix::replace("after", span(2, 2), "!");
    let result = apply_fixes(&[&replace, &after], &only(text));
    assert_eq!(text_of(&result, text), "aB!");
}

#[test]
fn alternatives_are_not_chosen_and_indices_are_findings() {
    let bare = Diagnostic::warning(Code("a.none"), span(0, 1), "none");
    let choice = Diagnostic::warning(Code("a.two"), span(1, 2), "two")
        .with_fix(Fix::replace("p", span(1, 2), "p"))
        .with_fix(Fix::replace("q", span(1, 2), "q"));
    let single =
        Diagnostic::warning(Code("a.one"), span(0, 1), "one").with_fix(Fix::replace("f", span(0, 1), "x"));
    let result = apply_findings(&[bare, choice, single], &only("ab"));
    assert_eq!(text_of(&result, "ab"), "xb");
    assert_eq!(result.applied, [2]);
    assert_eq!(
        result.skipped,
        [Skipped {
            index: 1,
            reason: SkipReason::Alternatives
        }]
    );
}

#[test]
fn nothing_applied_is_unchanged() {
    let result = apply_fixes(&[], &only("ab"));
    assert!(!result.changed());
    let result = apply_findings(
        &[Diagnostic::warning(Code("a.a"), span(0, 1), "bare")],
        &only("ab"),
    );
    assert!(!result.changed());
}

#[test]
fn a_replacement_starting_at_an_accepted_insertion_overlaps() {
    let text = "abc";
    let insert = Fix::replace("insert", span(1, 1), "_");
    let replace = Fix::replace("replace", span(1, 2), "B");
    let result = apply_fixes(&[&insert, &replace], &only(text));
    assert_eq!(text_of(&result, text), "a_bc");
    assert_eq!(
        result.skipped,
        [Skipped {
            index: 1,
            reason: SkipReason::Overlaps
        }]
    );
}

#[test]
fn an_insertion_at_the_start_of_an_accepted_replacement_overlaps() {
    let text = "abc";
    let replace = Fix::replace("replace", span(1, 2), "B");
    let insert = Fix::replace("insert", span(1, 1), "_");
    let result = apply_fixes(&[&replace, &insert], &only(text));
    assert_eq!(text_of(&result, text), "aBc");
    assert_eq!(result.applied, [0]);
}

#[test]
fn adjacent_replacements_do_not_overlap() {
    let text = "abc";
    let right = Fix::replace("right", span(1, 2), "B");
    let left = Fix::replace("left", span(0, 1), "A");
    let result = apply_fixes(&[&right, &left], &only(text));
    assert_eq!(text_of(&result, text), "ABc");
    assert_eq!(result.applied, [0, 1]);
}
