use zap_base::diag::{Code, Diagnostic, FileId, Span};

use super::{CASE_FILE, check_diagnostics, compare_reference};
use crate::case::{Case, split_cases};
use crate::hash::hash_ref;

const SOURCE: &str = "net a //~ error x.unknown\nnet b\n//~^ warning y.unused\n";

fn case() -> Case {
    let (mut cases, problems) = split_cases(SOURCE);
    assert!(problems.is_empty());
    cases.remove(0)
}

fn span(start: u32, end: u32) -> Span {
    Span::new(CASE_FILE, start, end)
}

#[test]
fn all_expected_diagnostics_match() {
    let diagnostics = [
        Diagnostic::warning(Code("y.unused"), span(26, 29), "unused"),
        Diagnostic::error(Code("x.unknown"), span(4, 5), "unknown"),
    ];
    assert!(check_diagnostics(&case(), "t.zap[main]", &diagnostics).is_empty());
}

#[test]
fn reports_missing_and_unexpected() {
    let diagnostics = [
        Diagnostic::error(Code("x.unknown"), span(4, 5), "unknown"),
        Diagnostic::error(Code("z.z"), span(26, 29), "boom"),
        Diagnostic::error(Code("d.d"), Span::DETACHED, "nowhere"),
        Diagnostic::error(Code("o.o"), Span::new(FileId(3), 0, 1), "elsewhere"),
    ];
    let messages = check_diagnostics(&case(), "t.zap[main]", &diagnostics);
    assert_eq!(messages.len(), 4, "{messages:#?}");
    assert!(messages[0].starts_with("unexpected diagnostic at no line in this case: error o.o\n"));
    assert!(messages[1].starts_with("unexpected diagnostic at no line in this case: error d.d\n"));
    assert!(messages[2].starts_with("unexpected diagnostic at line 2: error z.z\n"));
    assert!(messages[2].contains("    error[z.z]: boom\n     --> t.zap[main]:2:1\n"));
    assert_eq!(messages[3], "missing diagnostic at line 2: warning y.unused");
}

#[test]
fn same_code_twice_needs_two_expectations() {
    let diagnostics = [
        Diagnostic::error(Code("x.unknown"), span(4, 5), "unknown"),
        Diagnostic::error(Code("x.unknown"), span(0, 3), "unknown again"),
        Diagnostic::warning(Code("y.unused"), span(26, 29), "unused"),
    ];
    let messages = check_diagnostics(&case(), "t.zap[main]", &diagnostics);
    assert_eq!(messages.len(), 1, "{messages:#?}");
    assert!(messages[0].starts_with("unexpected diagnostic at line 1: error x.unknown\n"));
}

#[test]
fn text_references() {
    assert_eq!(compare_reference("a\nb\n", "a\nb\n"), None);
    assert_eq!(compare_reference("a\r\nb\r\n", "a\nb\n"), None);
    let changed = compare_reference("a\nb\n", "a\nc\n").unwrap_or_default();
    assert!(
        changed.starts_with("  --- reference\n  +++ output\n  @@ "),
        "{changed}"
    );
    assert!(changed.ends_with("\n   a\n  -b\n  +c\n"), "{changed}");
    let added = compare_reference("a\n", "a\nx\n").unwrap_or_default();
    assert!(added.ends_with("\n   a\n  +x\n"), "{added}");
    assert_eq!(
        compare_reference("a\n", "a").as_deref(),
        Some("  only the line breaks at the end differ\n")
    );
}

#[test]
fn long_text_diffs_are_cut() {
    let expected: String = (0..100).map(|i| format!("{i}\n")).collect();
    let actual: String = (0..100).map(|i| format!("x{i}\n")).collect();
    let diff = compare_reference(&expected, &actual).unwrap_or_default();
    assert_eq!(diff.lines().count(), super::MAX_DIFF_LINES + 1, "{diff}");
    assert!(diff.ends_with(" more diff lines\n"), "{diff}");
}

#[test]
fn hashed_references() {
    let reference = hash_ref("tree\n");
    assert_eq!(compare_reference(&reference, "tree\n"), None);
    assert_eq!(
        compare_reference(
            &format!("{}\n", reference.to_uppercase().replace("HASH:", "hash:")),
            "tree\n"
        ),
        None
    );
    let mismatch = compare_reference(&reference, "other\n");
    assert!(mismatch.is_some_and(|m| m.starts_with("hash differs")));
}
