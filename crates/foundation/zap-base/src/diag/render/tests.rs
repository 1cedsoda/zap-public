use crate::diag::{Code, Diagnostic, FileId, Fix, SourceLookup, Span, render, render_all};

/// Files by index: `(name, text)`.
struct Sources(Vec<(Option<&'static str>, Option<&'static str>)>);

impl SourceLookup for Sources {
    fn name(&self, file: FileId) -> Option<&str> {
        self.0.get(file.0 as usize).and_then(|(name, _)| *name)
    }
    fn text(&self, file: FileId) -> Option<&str> {
        self.0.get(file.0 as usize).and_then(|(_, text)| *text)
    }
}

fn span(file: u32, start: u32, end: u32) -> Span {
    Span::new(FileId(file), start, end)
}

/// Asserts that the rendered line showing `source_line` is followed by a marker line that marks exactly
/// the first occurrence of `marked` in it with `marker`. Test sources are ASCII, so bytes are columns.
fn assert_marked(out: &str, source_line: &str, marked: &str, marker: char) {
    let lines: Vec<&str> = out.lines().collect();
    let Some(i) = lines
        .iter()
        .position(|line| line.contains('|') && line.ends_with(source_line))
    else {
        panic!("no rendered line `{source_line}` in\n{out}");
    };
    let start = lines[i].len() - source_line.len() + source_line.find(marked).unwrap();
    let marks: Vec<usize> = lines[i + 1]
        .char_indices()
        .filter(|&(_, c)| c == marker)
        .map(|(column, _)| column)
        .collect();
    assert_eq!(
        marks,
        (start..start + marked.len()).collect::<Vec<_>>(),
        "marker under `{marked}` in\n{out}"
    );
}

#[test]
fn header_location_and_caret() {
    let sources = Sources(vec![(Some("main.zap"), Some("let x = 1\nlet y = }\n"))]);
    let d = Diagnostic::error(Code("syntax.unexpected_token"), span(0, 18, 19), "unexpected `}`")
        .with_hint("expected an expression");
    let out = render(&d, &sources);
    assert!(
        out.starts_with("error[syntax.unexpected_token]: unexpected `}`\n"),
        "{out}"
    );
    assert!(out.contains("main.zap:2:9"), "{out}");
    assert_marked(&out, "let y = }", "}", '^');
    assert!(out.contains("help: expected an expression"), "{out}");
    assert!(out.ends_with('\n'));
}

#[test]
fn labels_notes_path_trace_hint_fix() {
    let sources = Sources(vec![
        (Some("a.zap"), Some("net vcc\nalias vcc\n")),
        (Some("b.zap"), Some("psu()\n")),
    ]);
    let d = Diagnostic::warning(Code("names.duplicate"), span(0, 14, 17), "duplicate net `vcc`")
        .with_label(span(0, 4, 7), "first declared here")
        .with_label(Span::DETACHED, "nets are global")
        .with_path("board.psu")
        .with_trace(span(1, 0, 3), "instantiated here")
        .with_hint("rename one of them")
        .with_fix(Fix::replace("rename it", span(0, 14, 17), "vcc2"));
    let out = render(&d, &sources);
    assert!(
        out.starts_with("warning[names.duplicate]: duplicate net `vcc`\n"),
        "{out}"
    );
    assert!(out.contains("a.zap:2:7"), "{out}");
    assert_marked(&out, "alias vcc", "vcc", '^');
    assert_marked(&out, "net vcc", "vcc", '-');
    for expected in [
        "first declared here",
        "note: nets are global",
        "path: board.psu",
        "trace: instantiated here at b.zap:1:1",
        "help: rename one of them",
        "help: rename it",
        "vcc2",
    ] {
        assert!(out.contains(expected), "missing `{expected}` in\n{out}");
    }
}

#[test]
fn label_in_other_file() {
    let sources = Sources(vec![
        (Some("a.zap"), Some("abc\n")),
        (Some("b.zap"), Some("psu()\n")),
    ]);
    let d = Diagnostic::error(Code("x.y"), span(0, 0, 1), "m").with_label(span(1, 0, 3), "here");
    let out = render(&d, &sources);
    assert!(out.contains("a.zap:1:1"), "{out}");
    assert!(out.contains("b.zap"), "{out}");
    assert_marked(&out, "abc", "a", '^');
    assert_marked(&out, "psu()", "psu", '-');
}

#[test]
fn multi_line_span() {
    let sources = Sources(vec![(Some("f.zap"), Some("a {\n  b\n  c\n}\n"))]);
    let out = render(&Diagnostic::error(Code("x.y"), span(0, 2, 13), "m"), &sources);
    assert!(out.starts_with("error[x.y]: m\n"), "{out}");
    assert!(out.contains("f.zap:1:3"), "{out}");
    assert!(
        out.lines()
            .any(|line| line.starts_with("1 |") && line.ends_with("a {")),
        "{out}"
    );
    assert!(
        out.lines()
            .any(|line| line.starts_with("4 |") && line.ends_with('}')),
        "{out}"
    );
    assert!(out.contains('^'), "{out}");
}

#[test]
fn spans_out_of_range_are_clamped() {
    let sources = Sources(vec![(Some("s.zap"), Some("ä\n"))]);
    let out = render(&Diagnostic::error(Code("x.y"), span(0, 1, 99), "m"), &sources);
    assert!(out.starts_with("error[x.y]: m\n"), "{out}");
}

#[test]
fn without_text_or_span() {
    let sources = Sources(vec![(Some("gen.zap"), None), (None, None)]);
    let located = Diagnostic::error(Code("x.y"), span(0, 3, 5), "m").with_label(span(1, 0, 1), "there");
    let out = render(&located, &sources);
    assert!(out.contains("gen.zap@3..5"), "{out}");
    assert!(out.contains("note: <file 1>@0..1: there"), "{out}");

    let detached = Diagnostic::hint(Code("x.y"), Span::DETACHED, "m")
        .with_hint("h")
        .with_fix(Fix::new("f").with_edit(Span::DETACHED, "z"));
    let out = render(&detached, &sources);
    assert!(out.starts_with("hint[x.y]: m\n"), "{out}");
    assert!(out.contains("help: h"), "{out}");
    assert!(out.contains("help: f"), "{out}");
    assert!(out.contains("<detached>: replace with `z`"), "{out}");
}

#[test]
fn render_all_separates_with_blank_line() {
    let sources = Sources(vec![]);
    let a = Diagnostic::error(Code("a.a"), Span::DETACHED, "one");
    let b = Diagnostic::warning(Code("b.b"), Span::DETACHED, "two");
    let out = render_all([&a, &b], &sources);
    let parts: Vec<&str> = out.split("\n\n").collect();
    assert_eq!(parts.len(), 2, "{out}");
    assert!(parts[0].starts_with("error[a.a]: one"), "{out}");
    assert!(parts[1].starts_with("warning[b.b]: two"), "{out}");
}

/// SNAPSHOT, TO BE BLESSED BY THE INTEGRATOR: `EXPECTED` was written by hand before the renderer ever ran
/// (rustc's ASCII layout). On the first run, review the actual output and replace `EXPECTED` with it; from
/// then on this test pins the exact format that reference files depend on.
#[test]
fn snapshot_full_output() {
    const EXPECTED: &str = "\
error[syntax.unexpected_token]: unexpected `}`
 --> main.zap:2:9
  |
2 | let y = }
  |         ^
  |
  = help: insert a value
";
    let sources = Sources(vec![(Some("main.zap"), Some("let x = 1\nlet y = }\n"))]);
    let d = Diagnostic::error(Code("syntax.unexpected_token"), span(0, 18, 19), "unexpected `}`")
        .with_hint("insert a value");
    assert_eq!(render(&d, &sources), EXPECTED);
}

#[test]
fn labels_mark_only_their_own_file() {
    let sources = Sources(vec![
        (Some("a.zap"), Some("abc\n")),
        (Some("b.zap"), Some("psu()\n")),
    ]);
    let d = Diagnostic::error(Code("x.y"), span(0, 0, 1), "m")
        .with_label(span(1, 0, 3), "here")
        .with_label(Span::DETACHED, "global");
    let out = render(&d, &sources);
    let lines: Vec<&str> = out.lines().collect();
    let i = lines.iter().position(|line| line.ends_with("| abc")).unwrap();
    assert_eq!(lines[i + 1].trim_start_matches([' ', '|']), "^", "{out}");
}

#[test]
fn fix_patches_each_file_once_with_its_own_edits() {
    let sources = Sources(vec![
        (Some("a.zap"), Some("abc def\n")),
        (Some("b.zap"), Some("psu()\n")),
    ]);
    let fix = Fix::new("rename")
        .with_edit(span(0, 0, 3), "xyz")
        .with_edit(span(0, 4, 7), "uvw")
        .with_edit(span(1, 0, 3), "qqq");
    let d = Diagnostic::error(Code("x.y"), Span::DETACHED, "m").with_fix(fix);
    let out = render(&d, &sources);
    assert_eq!(out.matches("a.zap").count(), 1, "{out}");
    assert_eq!(out.matches("b.zap").count(), 1, "{out}");
    let a_line = out.lines().find(|line| line.contains("xyz")).unwrap();
    assert!(a_line.contains("xyz uvw") && !a_line.contains("qqq"), "{out}");
    let b_line = out.lines().find(|line| line.contains("qqq")).unwrap();
    assert!(b_line.contains("qqq()") && !b_line.contains("xyz"), "{out}");
}
