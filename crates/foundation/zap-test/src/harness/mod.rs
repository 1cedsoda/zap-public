//! Corpus cases as individual tests of a `harness = false` integration test (through `libtest-mimic`), so
//! `cargo test` and nextest list, filter, run in parallel and report every case on its own.

use std::path::{Component, Path};
use std::sync::Arc;

use libtest_mimic::{Arguments, Trial};

use crate::case::Case;
use crate::report::{Failure, Report};
use crate::run::{Mode, Outcome, discover, file_problems, run_case};

#[cfg(test)]
mod tests;

/// The `main` of a corpus test binary: runs every case under `dir` through `compile` as one test and
/// exits with the result. Takes the usual test arguments (filter, `--list`, `--test-threads`, …) and
/// [`Mode::from_env`].
///
/// Tests are named `<path below dir without .zap>::<case>`. Malformed markers and expectations fail a
/// test named after the file alone; unreadable paths and a directory without cases fail a test too.
///
/// ```ignore
/// // Cargo.toml: [[test]] name = "corpus" harness = false
/// // tests/corpus.rs:
/// fn main() {
///     crate::main(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../spec/corpus"), |case| {
///         let (tree, diagnostics) = parse(crate::CASE_FILE, &case.source);
///         crate::Outcome::new(diagnostics).with_stage("tree", tree.dump())
///     });
/// }
/// ```
pub fn main(dir: impl AsRef<Path>, compile: impl Fn(&Case) -> Outcome + Send + Sync + 'static) -> ! {
    let args = Arguments::from_args();
    libtest_mimic::run(&args, trials(dir.as_ref(), Mode::from_env(), compile)).exit()
}

/// One trial per case, plus failing trials for problems outside any case.
pub(crate) fn trials(
    dir: &Path,
    mode: Mode,
    compile: impl Fn(&Case) -> Outcome + Send + Sync + 'static,
) -> Vec<Trial> {
    let compile: Arc<dyn Fn(&Case) -> Outcome + Send + Sync> = Arc::new(compile);
    let (files, failures) = discover(dir);
    let mut trials: Vec<Trial> = failures
        .into_iter()
        .map(|failure| failed(test_name(dir, &failure.file, None), vec![failure]))
        .collect();
    let mut cases = 0;
    for file in files {
        let problems = file_problems(&file);
        if !problems.is_empty() {
            trials.push(failed(test_name(dir, &file.path, None), problems));
        }
        cases += file.cases.len();
        let file = Arc::new(file);
        for index in 0..file.cases.len() {
            let name = test_name(dir, &file.path, Some(&file.cases[index].name));
            let (file, compile) = (Arc::clone(&file), Arc::clone(&compile));
            trials.push(Trial::test(name, move || {
                let (failures, blessed) = run_case(&file, &file.cases[index], mode, &*compile);
                announce_blessed(&blessed);
                let report = Report {
                    cases_run: 1,
                    failures,
                    blessed,
                };
                if report.is_ok() {
                    Ok(())
                } else {
                    Err(report.into())
                }
            }));
        }
    }
    if cases == 0 && trials.is_empty() {
        let failure = Failure {
            file: dir.to_owned(),
            case: None,
            message: "no corpus cases found".to_owned(),
        };
        trials.push(failed(test_name(dir, dir, None), vec![failure]));
    }
    trials
}

/// A test that always fails with `failures`.
fn failed(name: String, failures: Vec<Failure>) -> Trial {
    Trial::test(name, move || {
        Err(Report {
            cases_run: 0,
            failures,
            blessed: Vec::new(),
        }
        .into())
    })
}

/// `<path below dir without .zap>[::<case>]`, path parts joined with `/` on every platform; `corpus` for
/// `dir` itself.
pub(crate) fn test_name(dir: &Path, path: &Path, case: Option<&str>) -> String {
    let relative = path.strip_prefix(dir).unwrap_or(path);
    let relative = if relative.extension().is_some_and(|ext| ext == "zap") {
        relative.with_extension("")
    } else {
        relative.to_owned()
    };
    let parts: Vec<String> = relative
        .components()
        .filter_map(|part| match part {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    let file = if parts.is_empty() {
        "corpus".to_owned()
    } else {
        parts.join("/")
    };
    match case {
        Some(case) => format!("{file}::{case}"),
        None => file,
    }
}

/// Bless mode passes silently otherwise; the written and deleted files are worth seeing.
#[allow(clippy::print_stderr, reason = "test harness output")]
fn announce_blessed(blessed: &[std::path::PathBuf]) {
    for path in blessed {
        eprintln!("blessed {}", path.display());
    }
}
