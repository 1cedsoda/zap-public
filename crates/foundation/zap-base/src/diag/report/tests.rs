use crate::diag::{Code, Diagnostic, Diagnostics, FileId, Fix, LineCol, SourceLookup, Span, Value};

struct Sources;

impl SourceLookup for Sources {
    fn name(&self, file: FileId) -> Option<&str> {
        match file.0 {
            0 => Some("b.zap"),
            1 => Some("a.zap"),
            _ => None,
        }
    }
    fn text(&self, file: FileId) -> Option<&str> {
        (file.0 == 0).then_some("net vcc\nmust vcc.v in 3.3V\n")
    }
}

#[test]
fn a_report_resolves_spans_and_keeps_arguments() {
    let span = Span::new(FileId(0), 13, 18);
    let diagnostic = Diagnostic::error(Code("field.conflict"), span, "no value")
        .with_label(Span::new(FileId(1), 4, 9), "other side")
        .with_label(Span::DETACHED, "default")
        .with_fix(Fix::replace("loosen", span, "vcc"))
        .with_path("board.vcc")
        .with_arg("set", Value::range(3.3, 3.3))
        .with_arg("unbounded", Value::range(0.0, f64::INFINITY));
    let report = diagnostic.report(&Sources);
    assert_eq!(report.code, "field.conflict");
    let location = report.location.as_ref().unwrap();
    assert_eq!(location.file, "b.zap");
    assert_eq!(location.start, Some(LineCol { line: 1, column: 5 }));
    assert_eq!(location.end, Some(LineCol { line: 1, column: 10 }));
    assert_eq!((location.start_byte, location.end_byte), (13, 18));
    // No text for `a.zap`: bytes only.
    let other = report.labels[0].location.as_ref().unwrap();
    assert_eq!((other.file.as_str(), other.start), ("a.zap", None));
    assert_eq!(report.labels[1].location, None);
    assert_eq!(report.fixes[0].edits[0].replacement, "vcc");
    assert_eq!(report.path.as_deref(), Some("board.vcc"));
    assert_eq!(
        diagnostic.arg("set"),
        Some(&Value::Range {
            lo: Some("3.3".to_owned()),
            hi: Some("3.3".to_owned())
        })
    );
    assert_eq!(
        report.args[1].value,
        Value::Range {
            lo: Some("0.0".to_owned()),
            hi: None
        }
    );
}

#[test]
fn reports_are_ordered_by_path() {
    let diagnostics: Diagnostics = [
        Diagnostic::error(Code("x.b"), Span::new(FileId(0), 0, 1), "in b"),
        Diagnostic::error(Code("x.a"), Span::new(FileId(1), 9, 10), "in a"),
    ]
    .into_iter()
    .collect();
    let order: Vec<String> = diagnostics
        .reports(&Sources)
        .into_iter()
        .map(|r| r.message)
        .collect();
    assert_eq!(order, ["in a", "in b"]);
}

#[cfg(feature = "serde")]
#[test]
fn a_report_round_trips_through_json() {
    let diagnostic = Diagnostic::warning(Code("a.b"), Span::new(FileId(0), 0, 3), "m").with_arg(
        "value",
        Value::record([crate::diag::Arg::new("unit", Value::text("V"))]),
    );
    let report = diagnostic.report(&Sources);
    let json = serde_json::to_string(&report).unwrap();
    assert!(json.contains("\"severity\":\"warning\""), "{json}");
    let back: crate::diag::Report = serde_json::from_str(&json).unwrap();
    assert_eq!(back, report);
}
