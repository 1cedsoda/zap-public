// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `spec/corpus` and `spec/std` through the parser and formatter: lossless trees, exactly the expected `syntax.*`
//! findings, idempotent formatting that keeps comments, and the round trip between the two spellings. Other codes
//! are the matter of `corpus` in zap-lang.

use std::path::{Path, PathBuf};

use zap_base::diag::FileId;
use zap_syntax::format::{FormatOptions, Spelling, format, format_with};
use zap_syntax::{Parse, parse};
use zap_test::{CASE_PATH, Outcome, check_outcome, discover};

fn spec(dir: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../spec")
        .join(dir)
}

/// Every text of the corpus and of std, with a label.
fn texts() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for dir in ["corpus", "std"] {
        let (files, failures) = discover(&spec(dir));
        assert!(
            failures.is_empty() && !files.is_empty(),
            "{dir}: {}",
            failures.len()
        );
        for file in files {
            for case in &file.cases {
                for (path, text) in case.all_files() {
                    out.push((format!("{}[{}]/{path}", file.stem(), case.name), text.to_owned()));
                }
            }
        }
    }
    out
}

fn parsed(label: &str, text: &str) -> Parse {
    let parsed = parse(FileId(0), text);
    assert_eq!(parsed.text(), text, "{label}: the tree is not lossless");
    parsed
}

#[test]
fn exactly_the_expected_syntax_errors() {
    let (files, _) = discover(&spec("corpus"));
    let mut messages = Vec::new();
    for file in files {
        assert!(file.problems.is_empty(), "{:?}", file.problems);
        for mut case in file.cases {
            let mut diagnostics = Vec::new();
            let mut ids = Vec::new();
            for (i, (path, text)) in case.all_files().into_iter().enumerate() {
                let id = FileId(i as u32);
                diagnostics.extend(parse(id, text).diagnostics().to_vec());
                ids.push((path.to_owned(), id));
            }
            let mut outcome = Outcome::new(diagnostics);
            for (path, id) in ids {
                outcome = outcome.with_file(path, id);
            }
            assert!(outcome.files.contains_key(CASE_PATH));
            case.expectations.retain(|e| e.code.starts_with("syntax."));
            for f in &mut case.files {
                f.expectations.retain(|e| e.code.starts_with("syntax."));
            }
            let label = format!("{}[{}]", file.path.display(), case.name);
            messages.extend(
                check_outcome(&case, &label, &outcome)
                    .into_iter()
                    .map(|m| format!("{label}: {m}")),
            );
        }
    }
    assert!(messages.is_empty(), "{}", messages.join("\n"));
}

#[test]
fn std_parses_without_findings() {
    let (files, _) = discover(&spec("std"));
    assert!(!files.is_empty());
    for file in files {
        for case in &file.cases {
            assert_eq!(
                parsed(&file.stem(), &case.source).diagnostics(),
                [],
                "{}",
                file.stem()
            );
        }
    }
}

#[test]
fn formatting_is_idempotent_and_keeps_the_comments() {
    let mut failures = Vec::new();
    for (label, text) in texts() {
        if parsed(&label, &text).has_errors() {
            assert_eq!(format(&text), None, "{label}");
            continue;
        }
        let Some(once) = format(&text) else {
            failures.push(format!("{label}: the content check refused the result"));
            continue;
        };
        if format(&once).as_deref() != Some(once.as_str()) {
            failures.push(format!("{label}: not idempotent"));
        }
        let comments = |t: &str| {
            let parsed = parse(FileId(0), t);
            let tokens = parsed
                .syntax()
                .descendants_with_tokens()
                .filter_map(|e| e.into_token());
            tokens.filter(|t| t.kind().is_comment()).count()
        };
        if comments(&once) < comments(&text) {
            failures.push(format!("{label}: a comment is gone"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_spellings_round_trip() {
    let with = |text: &str, spelling| format_with(text, &FormatOptions { spelling });
    for (label, text) in texts() {
        let Some(unicode) = with(&text, Spelling::Unicode) else {
            continue;
        };
        let ascii = with(&unicode, Spelling::Ascii).unwrap_or_else(|| panic!("{label}: not formatted"));
        assert_eq!(
            with(&ascii, Spelling::Unicode).as_deref(),
            Some(unicode.as_str()),
            "{label}"
        );
    }
}
