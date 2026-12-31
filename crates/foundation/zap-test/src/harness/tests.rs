use std::fs;
use std::path::{Path, PathBuf};

use libtest_mimic::Arguments;
use zap_base::diag::{Code, Diagnostic, Span};

use super::{test_name, trials};
use crate::check::CASE_FILE;
use crate::run::{Mode, Outcome};

#[test]
fn names_are_relative_paths_and_cases() {
    let dir = Path::new("spec/corpus");
    assert_eq!(
        test_name(dir, &dir.join("nets/basic.zap"), Some("main")),
        "nets/basic::main"
    );
    assert_eq!(test_name(dir, &dir.join("top.zap"), None), "top");
    assert_eq!(test_name(dir, dir, None), "corpus");
}

/// A scratch corpus directory, removed on drop.
struct Corpus(PathBuf);

impl Corpus {
    fn new(name: &str, files: &[(&str, &str)]) -> Corpus {
        let dir = std::env::temp_dir().join(format!("zap-test-harness-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (path, text) in files {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Corpus(dir)
    }
}

impl Drop for Corpus {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn args() -> Arguments {
    Arguments {
        test_threads: Some(1),
        quiet: true,
        ..Arguments::default()
    }
}

#[test]
fn one_trial_per_case_and_failures_per_case() {
    let corpus = Corpus::new(
        "cases",
        &[(
            "sub/f.zap",
            "// --- case: good\nok\n// --- case: bad\nboom //~ error x.y\n// --- case: Bad!\n",
        )],
    );
    let trials = trials(&corpus.0, Mode::Check, |_| Outcome::default());
    let mut names: Vec<&str> = trials.iter().map(|trial| trial.name()).collect();
    names.sort_unstable();
    assert_eq!(names, ["sub/f", "sub/f::Bad!", "sub/f::bad", "sub/f::good"]);
    let conclusion = libtest_mimic::run(&args(), trials);
    // `bad` misses its expected diagnostic; `sub/f` reports the invalid case name `Bad!`.
    assert_eq!(
        (conclusion.num_passed, conclusion.num_failed),
        (2, 2),
        "{conclusion:?}"
    );
}

#[test]
fn expected_diagnostic_passes() {
    let corpus = Corpus::new("pass", &[("f.zap", "boom //~ error x.y\n")]);
    let trials = trials(&corpus.0, Mode::Check, |_| {
        Outcome::new([Diagnostic::error(Code("x.y"), Span::new(CASE_FILE, 0, 4), "boom")])
    });
    let conclusion = libtest_mimic::run(&args(), trials);
    assert_eq!(
        (conclusion.num_passed, conclusion.num_failed),
        (1, 0),
        "{conclusion:?}"
    );
}

#[test]
fn empty_directory_fails() {
    let corpus = Corpus::new("empty", &[("readme.txt", "no cases\n")]);
    let trials = trials(&corpus.0, Mode::Check, |_| Outcome::default());
    assert_eq!(
        trials.iter().map(|trial| trial.name()).collect::<Vec<_>>(),
        ["corpus"]
    );
    let conclusion = libtest_mimic::run(&args(), trials);
    assert_eq!(conclusion.num_failed, 1);
}

fn conclusion(
    corpus: &Corpus,
    mode: Mode,
    compile: impl Fn(&crate::Case) -> Outcome + Send + Sync + 'static,
) -> (u64, u64) {
    let conclusion = libtest_mimic::run(&args(), trials(&corpus.0, mode, compile));
    (conclusion.num_passed, conclusion.num_failed)
}

#[test]
fn a_missing_reference_fails_until_blessed() {
    let corpus = Corpus::new("missing-ref", &[("f.zap", "x\n")]);
    let compile = |_: &crate::Case| Outcome::default().with_stage("netlist", "net a\n");
    assert_eq!(conclusion(&corpus, Mode::Check, compile), (0, 1));
    assert_eq!(conclusion(&corpus, Mode::Bless, compile), (1, 0));
    assert_eq!(
        fs::read_to_string(corpus.0.join("f.main.netlist.ref")).unwrap(),
        "net a\n"
    );
    assert_eq!(conclusion(&corpus, Mode::Check, compile), (1, 0));
}

#[test]
fn a_stage_that_stops_producing_output_is_deleted_only_by_prune() {
    let corpus = Corpus::new(
        "stale-ref",
        &[("f.zap", "x\n"), ("f.main.netlist.ref", "net a\n")],
    );
    let silent = |_: &crate::Case| Outcome::default();
    assert_eq!(conclusion(&corpus, Mode::Check, silent), (0, 1));
    assert_eq!(conclusion(&corpus, Mode::Bless, silent), (0, 1));
    assert!(corpus.0.join("f.main.netlist.ref").exists());
    assert_eq!(conclusion(&corpus, Mode::Prune, silent), (1, 0));
    assert!(!corpus.0.join("f.main.netlist.ref").exists());
}

#[test]
fn a_mismatching_hashed_reference_leaves_the_output() {
    let corpus = Corpus::new(
        "hash-ref",
        &[("f.zap", "x\n"), ("f.main.tree.ref", "hash:0000000000000000\n")],
    );
    let compile = |_: &crate::Case| Outcome::default().with_stage("tree", "tree\n");
    assert_eq!(conclusion(&corpus, Mode::Check, compile), (0, 1));
    assert_eq!(
        fs::read_to_string(corpus.0.join("f.main.tree.ref.actual")).unwrap(),
        "tree\n"
    );
}

#[test]
fn diagnostics_in_further_case_files_meet_their_expectations() {
    let text =
        "use lib::helper //~ warning a.unused\n// --- file: lib/helper.zap\nnet x //~ error b.bad @5\n";
    let corpus = Corpus::new("files", &[("f.zap", text)]);
    let compile = |case: &crate::Case| {
        assert_eq!(case.all_files().len(), 2);
        let (main, helper) = (zap_base::diag::FileId(7), zap_base::diag::FileId(3));
        Outcome::new([
            Diagnostic::warning(Code("a.unused"), Span::new(main, 4, 7), "unused"),
            Diagnostic::error(Code("b.bad"), Span::new(helper, 4, 5), "bad"),
        ])
        .with_file(crate::CASE_PATH, main)
        .with_file("lib/helper.zap", helper)
    };
    assert_eq!(conclusion(&corpus, Mode::Check, compile), (1, 0));
    // The same diagnostic one column off fails the pinned expectation.
    let off = |case: &crate::Case| {
        let ids = [zap_base::diag::FileId(7), zap_base::diag::FileId(3)];
        assert_eq!(case.files.len(), 1);
        Outcome::new([
            Diagnostic::warning(Code("a.unused"), Span::new(ids[0], 4, 7), "unused"),
            Diagnostic::error(Code("b.bad"), Span::new(ids[1], 5, 6), "bad"),
        ])
        .with_file(crate::CASE_PATH, ids[0])
        .with_file("lib/helper.zap", ids[1])
    };
    assert_eq!(conclusion(&corpus, Mode::Check, off), (0, 1));
}
