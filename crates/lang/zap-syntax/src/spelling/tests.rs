use zap_base::diag::{FileId, Severity};

use super::*;
use crate::{SyntaxKind, non_ascii, parse};

fn suffix(s: &str, spelling: Spelling) -> Option<String> {
    respell_suffix(s, spelling)
}

#[test]
fn every_pair_converts_both_ways() {
    // (Unicode as written, ASCII, canonical Unicode), as quantity suffixes.
    let cases = [
        ("kΩ", "kOhm", "kΩ"),
        ("k\u{2126}", "kOhm", "kΩ"),
        ("Ω", "Ohm", "Ω"),
        ("MΩ", "MOhm", "MΩ"),
        ("\u{b5}F", "uF", "\u{b5}F"),
        ("\u{3bc}F", "uF", "\u{b5}F"),
        ("\u{b5}Ω", "uOhm", "\u{b5}Ω"),
        ("\u{3bc}s", "us", "\u{b5}s"),
        ("°", "deg", "°"),
        ("°C", "degC", "°C"),
    ];
    for (written, ascii, unicode) in cases {
        assert_eq!(
            suffix(written, Spelling::Ascii).as_deref(),
            Some(ascii),
            "{written} to ASCII"
        );
        assert_eq!(
            suffix(ascii, Spelling::Unicode).as_deref(),
            Some(unicode),
            "{ascii} to Unicode"
        );
        let to_unicode = suffix(written, Spelling::Unicode);
        if written == unicode {
            assert_eq!(to_unicode, None, "{written} is canonical already");
        } else {
            assert_eq!(
                to_unicode.as_deref(),
                Some(unicode),
                "{written} to canonical Unicode"
            );
        }
        assert_eq!(suffix(ascii, Spelling::Ascii), None, "{ascii} is ASCII already");
        assert_eq!(suffix(written, Spelling::Keep), None);
    }
    assert_eq!(plus_minus_text("±", Spelling::Ascii), "+-");
    assert_eq!(plus_minus_text("+-", Spelling::Unicode), "±");
    assert_eq!(plus_minus_text("+-", Spelling::Keep), "+-");
    assert_eq!(plus_minus_text("±", Spelling::Keep), "±");
}

#[test]
fn the_pair_table_is_covered() {
    for (unicode, ascii) in PAIRS {
        if *unicode == "±" {
            assert_eq!(plus_minus_text(unicode, Spelling::Ascii), *ascii);
            continue;
        }
        // Prefixes are checked in front of a unit, units on their own.
        let (u, a) = if *ascii == "u" {
            (format!("{unicode}F"), format!("{ascii}F"))
        } else {
            ((*unicode).to_owned(), (*ascii).to_owned())
        };
        assert_eq!(suffix(&u, Spelling::Ascii), Some(a.clone()), "{u}");
        assert!(suffix(&a, Spelling::Unicode).is_some(), "{a}");
        assert!(a.is_ascii());
    }
}

#[test]
fn suffixes_outside_the_table_are_left_alone() {
    for s in ["Pa", "\u{b5}Pa", "%", "mdeg", "k°C", "", "kQ", "bar", "V", "uX"] {
        assert_eq!(suffix(s, Spelling::Ascii), None, "{s}");
        assert_eq!(suffix(s, Spelling::Unicode), None, "{s}");
    }
}

#[test]
fn quantity_text_glues_and_respells() {
    let cases = [
        ("10 kΩ", Spelling::Keep, "10kΩ"),
        ("10 kΩ", Spelling::Ascii, "10kOhm"),
        ("10\t\tkOhm", Spelling::Unicode, "10kΩ"),
        ("25 %", Spelling::Ascii, "25%"),
        ("90°", Spelling::Ascii, "90deg"),
        ("25degC", Spelling::Unicode, "25°C"),
        ("4.7 \u{3bc}F", Spelling::Unicode, "4.7\u{b5}F"),
        ("1e-9 V", Spelling::Keep, "1e-9V"),
        ("1 e5", Spelling::Keep, "1 e5"),
        ("10kΩ", Spelling::Keep, "10kΩ"),
    ];
    for (text, spelling, expected) in cases {
        assert_eq!(quantity_text(text, spelling), expected, "{text} {spelling:?}");
    }
}

fn kinds(src: &str) -> Vec<SyntaxKind> {
    let tree = parse(FileId(0), src).syntax();
    tree.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .map(|t| t.kind())
        .filter(|k| *k != SyntaxKind::WHITESPACE)
        .collect()
}

#[test]
fn both_spellings_lex_to_the_same_kinds() {
    let pairs = [
        ("let r = 10kΩ ± 1%", "let r = 10kOhm +- 1%"),
        ("let c = 4.7µF", "let c = 4.7uF"),
        ("let c = 4.7μF", "let c = 4.7uF"),
        ("let a = 90°", "let a = 90deg"),
        ("let t = 25°C", "let t = 25degC"),
        ("let r = 10 kΩ ±  1 %", "let r = 10kOhm +- 1%"),
    ];
    for (unicode, ascii) in pairs {
        assert_eq!(kinds(unicode), kinds(ascii), "{unicode} / {ascii}");
        for src in [unicode, ascii] {
            let p = parse(FileId(0), src);
            assert_eq!(p.text(), src, "lossless");
            assert!(p.diagnostics().is_empty(), "{src}: {:#?}", p.diagnostics());
        }
    }
}

fn apply(text: &str, diagnostics: &[Diagnostic]) -> String {
    let mut edits: Vec<(usize, usize, String)> = diagnostics
        .iter()
        .flat_map(|d| d.fixes.iter())
        .flat_map(|f| f.edits.iter())
        .map(|e| (e.span.start as usize, e.span.end as usize, e.replacement.clone()))
        .collect();
    edits.sort_by_key(|e| core::cmp::Reverse(e.0));
    let mut out = text.to_owned();
    for (start, end, replacement) in edits {
        out.replace_range(start..end, &replacement);
    }
    out
}

#[test]
fn non_ascii_lint_reports_sugar_with_fixes() {
    let src = "let r = 10kΩ ± 1%\nlet c = 4.7µF\u{a0}// µ and ± in a comment\nlet s = \"Ω ±\"\nlet t = 25 °C\nlet p = 3µPa\nlet Ω = 1\n";
    let parsed = parse(FileId(5), src);
    assert!(parsed.diagnostics().is_empty(), "{:#?}", parsed.diagnostics());
    let found = non_ascii(FileId(5), &parsed.syntax());
    let flagged: Vec<&str> = found
        .iter()
        .map(|d| &src[d.span.start as usize..d.span.end as usize])
        .collect();
    assert_eq!(flagged, vec!["kΩ", "±", "µF", "\u{a0}", "°C", "µPa"]);
    for d in &found {
        assert_eq!(d.code, codes::NON_ASCII);
        assert_eq!(d.severity, Severity::Warning);
        assert_eq!(d.span.file, FileId(5));
    }
    let with_fix: Vec<usize> = found.iter().map(|d| d.fixes.len()).collect();
    assert_eq!(with_fix, vec![1, 1, 1, 1, 1, 0]);

    let fixed = apply(src, &found);
    assert_eq!(
        fixed,
        "let r = 10kOhm +- 1%\nlet c = 4.7uF // µ and ± in a comment\nlet s = \"Ω ±\"\nlet t = 25 degC\nlet p = 3µPa\nlet Ω = 1\n"
    );
    let reparsed = parse(FileId(5), &fixed);
    assert!(reparsed.diagnostics().is_empty());
    assert_eq!(kinds(src), kinds(&fixed));
    let left: Vec<&str> = non_ascii(FileId(5), &reparsed.syntax())
        .iter()
        .map(|d| &fixed[d.span.start as usize..d.span.end as usize])
        .collect();
    assert_eq!(left, vec!["µPa"]);
}

#[test]
fn ascii_text_has_no_findings() {
    let src = "let r = 10kOhm +- 1% // Ω\nlet s = \"±\"\n";
    let parsed = parse(FileId(0), src);
    assert!(non_ascii(FileId(0), &parsed.syntax()).is_empty());
}

/// The mirror tables are consistent on their own: ASCII spellings are ASCII and unique, every non-ASCII
/// spelling of a symbol is listed in `PAIRS` with that symbol's ASCII spelling, and every pair is in a table.
/// (That they equal `zap_base::units`' data is tested where both crates are visible, in `zap-lang`.)
#[test]
fn the_mirror_tables_are_consistent() {
    let symbols: Vec<&Symbol> = UNITS.iter().map(|(s, _)| s).chain(PREFIXES).collect();
    for table in [
        UNITS.iter().map(|(s, _)| s.ascii).collect::<Vec<_>>(),
        PREFIXES.iter().map(|s| s.ascii).collect(),
    ] {
        let mut sorted = table.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), table.len(), "duplicate symbol in {table:?}");
    }
    for s in &symbols {
        assert!(s.ascii.is_ascii(), "{s:?}");
        for other in std::iter::once(s.unicode).chain(s.alternatives.iter().copied()) {
            if other != s.ascii {
                assert!(!other.is_ascii(), "{s:?}");
                assert!(
                    PAIRS.contains(&(other, s.ascii)),
                    "{other} -> {} missing in PAIRS",
                    s.ascii
                );
            }
        }
    }
    for (unicode, ascii) in PAIRS {
        let listed = *unicode == "\u{b1}"
            || symbols
                .iter()
                .any(|s| s.ascii == *ascii && (s.unicode == *unicode || s.alternatives.contains(unicode)));
        assert!(listed, "{unicode} -> {ascii} is in no table");
    }
}
