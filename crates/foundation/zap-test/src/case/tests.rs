use std::path::Path;

use zap_base::diag::Severity;

use super::{CorpusFile, split_cases};

#[test]
fn file_without_markers_is_main() {
    let (cases, problems) = split_cases("net a\nnet b //~ error x.y\n");
    assert!(problems.is_empty());
    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].name, "main");
    assert_eq!(cases[0].source, "net a\nnet b //~ error x.y\n");
    assert_eq!(cases[0].first_line, 1);
    assert_eq!(cases[0].expectations[0].line, 2);
}

#[test]
fn markers_split_cases_and_blank_prelude_is_dropped() {
    let text = "\n// --- case: first\na\n//~^ error x.y\n// --- case: second\r\nb //~ warning z.w\n";
    let (cases, problems) = split_cases(text);
    assert!(problems.is_empty());
    let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["first", "second"]);
    assert_eq!(cases[0].source, "a\n//~^ error x.y\n");
    assert_eq!(cases[0].first_line, 3);
    assert_eq!(cases[0].expectations[0].line, 1);
    assert_eq!(cases[1].source, "b //~ warning z.w\n");
    assert_eq!(cases[1].first_line, 6);
    assert_eq!(cases[1].expectations[0].severity, Severity::Warning);
    assert_eq!(cases[1].file_line(1), 6);
}

#[test]
fn non_blank_prelude_is_main() {
    let (cases, problems) = split_cases("x\n// --- case: other\ny\n");
    assert!(problems.is_empty());
    let names: Vec<&str> = cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["main", "other"]);
    assert_eq!(cases[0].source, "x\n");
}

#[test]
fn bad_and_duplicate_names_are_problems() {
    let text = "// --- case: a\n// --- case: a\n// --- case: no good\nz //~ bogus q.r\n";
    let (cases, problems) = split_cases(text);
    assert_eq!(cases.len(), 3);
    let lines: Vec<u32> = problems.iter().map(|p| p.line).collect();
    assert_eq!(lines, [3, 2, 4]);
    assert!(problems[0].message.contains("invalid case name"));
    assert!(problems[1].message.contains("duplicate case `a`"));
    assert!(problems[2].message.contains("unknown severity"));
}

#[test]
fn corpus_file_stem() {
    let file = CorpusFile::parse(Path::new("spec/corpus/nets.zap"), "x\n");
    assert_eq!(file.stem(), "nets");
    assert_eq!(file.cases.len(), 1);
}

#[test]
fn file_directives_split_a_case_into_files() {
    let text = "// --- case: imports\nuse lib::a\n// --- file: lib/a.zap\nnet x //~ error q.r\n// --- file: ../bad.zap\n// --- file: case.zap\n";
    let (cases, problems) = split_cases(text);
    assert_eq!(cases.len(), 1);
    let case = &cases[0];
    assert_eq!(case.source, "use lib::a\n");
    assert_eq!(case.files[0].path, "lib/a.zap");
    assert_eq!(case.files[0].text, "net x //~ error q.r\n");
    assert_eq!(case.files[0].first_line, 4);
    assert_eq!(case.files[0].expectations[0].line, 1);
    let lines: Vec<u32> = problems.iter().map(|p| p.line).collect();
    assert_eq!(lines, [5, 6], "{problems:?}");
    let paths: Vec<&str> = case.all_files().iter().map(|(path, _)| *path).collect();
    assert_eq!(paths, ["case.zap", "lib/a.zap", "../bad.zap", "case.zap"]);
}
