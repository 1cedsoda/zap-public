use zap_base::diag::Severity;

use super::{Expectation, Problem, parse_expectations};

fn exp(line: u32, severity: Severity, code: &str) -> Expectation {
    Expectation {
        line,
        severity,
        code: code.to_owned(),
        column: None,
        message: None,
    }
}

#[test]
fn same_line_and_carets() {
    let source =
        "net a //~ error names.unknown\nnet b\n//~^ warning names.unused\n\n//~^^ hint style.blank\n";
    let (expectations, problems) = parse_expectations(source);
    assert!(problems.is_empty());
    assert_eq!(
        expectations,
        [
            exp(1, Severity::Error, "names.unknown"),
            exp(2, Severity::Warning, "names.unused"),
            exp(3, Severity::Hint, "style.blank"),
        ]
    );
}

#[test]
fn several_on_one_line() {
    let (expectations, problems) = parse_expectations("x //~ error a.b //~ info c.d\r\n");
    assert!(problems.is_empty());
    assert_eq!(
        expectations,
        [exp(1, Severity::Error, "a.b"), exp(1, Severity::Info, "c.d")]
    );
}

#[test]
fn malformed_expectations_are_problems() {
    let source = "//~^ error a.b\nx //~ fatal a.b\ny //~ error\nz //~ error a.b extra\n";
    let (expectations, problems) = parse_expectations(source);
    assert!(expectations.is_empty());
    let lines: Vec<u32> = problems.iter().map(|p: &Problem| p.line).collect();
    assert_eq!(lines, [1, 2, 3, 4]);
    assert!(problems[0].message.contains("above the first line"));
    assert!(problems[1].message.contains("unknown severity `fatal`"));
}

#[test]
fn plain_comments_are_ignored() {
    let (expectations, problems) = parse_expectations("// a comment\n/// doc\nx // ~ not one\n");
    assert!(expectations.is_empty());
    assert!(problems.is_empty());
}

#[test]
fn column_and_message_are_optional_pins() {
    let (expectations, problems) =
        parse_expectations("x //~ error a.b @7 \"expected Voltage\" //~ warning c.d @3\n");
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(expectations[0].column, Some(7));
    assert_eq!(expectations[0].message.as_deref(), Some("expected Voltage"));
    assert_eq!(expectations[1].column, Some(3));
    assert_eq!(expectations[1].message, None);
    assert!(expectations[0].matches_place(1, 7, "a mismatch: expected Voltage, found Current"));
    assert!(!expectations[0].matches_place(1, 6, "expected Voltage"));
    assert!(!expectations[0].matches_place(1, 7, "expected Current"));
    assert_eq!(expectations[0].to_string(), "error a.b @7 \"expected Voltage\"");
}

#[test]
fn malformed_pins_are_problems() {
    let (expectations, problems) =
        parse_expectations("a //~ error a.b @x\nb //~ error a.b @0\nc //~ error a.b \"open\n");
    assert!(expectations.is_empty());
    assert_eq!(problems.len(), 3, "{problems:?}");
}
