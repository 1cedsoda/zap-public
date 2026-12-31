//! Discovering corpus files and running them against a compiler closure.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use zap_base::diag::{Diagnostic, FileId};

use crate::case::{Case, CorpusFile, stem};
use crate::check::{check_outcome, compare_reference};
use crate::hash::hash_ref;
use crate::is_valid_name;
use crate::report::{Failure, Report};

#[cfg(test)]
mod tests;

/// Whether references are compared or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Check,
    /// Writes missing and differing references; a reference whose stage produced no output still fails.
    Bless,
    /// [`Mode::Bless`] that also deletes the references of stages that produced no output.
    Prune,
}

impl Mode {
    /// From the environment variable `ZAP_BLESS`: `1` is [`Mode::Bless`], `prune` is [`Mode::Prune`],
    /// anything else [`Mode::Check`]. Deleting a reference needs `prune`, so a regression that stops a stage
    /// from producing output cannot be blessed away by accident.
    pub fn from_env() -> Mode {
        match std::env::var("ZAP_BLESS").as_deref() {
            Ok("1") => Mode::Bless,
            Ok("prune") => Mode::Prune,
            _ => Mode::Check,
        }
    }

    fn writes(self) -> bool {
        self != Mode::Check
    }
}

/// What the compiler produced for one case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub diagnostics: Vec<Diagnostic>,
    /// Stage name to output text, compared with `<stem>.<case>.<stage>.ref`.
    pub stages: BTreeMap<String, String>,
    /// The file id the compiler gave each file of the case, by path ([`crate::CASE_PATH`] for the case
    /// source); a case source without an entry is at [`crate::CASE_FILE`].
    pub files: BTreeMap<String, FileId>,
}

impl Outcome {
    pub fn new(diagnostics: impl IntoIterator<Item = Diagnostic>) -> Outcome {
        Outcome {
            diagnostics: diagnostics.into_iter().collect(),
            stages: BTreeMap::new(),
            files: BTreeMap::new(),
        }
    }
    /// Records the id the compiler's world gave the case file at `path` ([`crate::CASE_PATH`] or a path of
    /// [`Case::files`]), so its diagnostics are matched against that file's expectations.
    pub fn with_file(mut self, path: impl Into<String>, id: FileId) -> Outcome {
        self.files.insert(path.into(), id);
        self
    }
    pub fn with_stage(mut self, name: impl Into<String>, output: impl Into<String>) -> Outcome {
        self.stages.insert(name.into(), output.into());
        self
    }
}

/// The reference file of a stage: `<stem>.<case>.<stage>.ref` next to the corpus file.
pub fn ref_path(corpus_file: &Path, case: &str, stage: &str) -> PathBuf {
    corpus_file.with_file_name(format!("{}.{case}.{stage}.ref", stem(corpus_file)))
}

/// Every `.zap` file under `dir`, recursively, parsed, in path order. Unreadable files and directories
/// become failures.
pub fn discover(dir: &Path) -> (Vec<CorpusFile>, Vec<Failure>) {
    let mut paths = Vec::new();
    let mut failures = Vec::new();
    collect(dir, &mut paths, &mut failures);
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
        match fs::read_to_string(&path) {
            Ok(text) => files.push(CorpusFile::parse(path, &text)),
            Err(error) => failures.push(Failure {
                file: path,
                case: None,
                message: format!("cannot read: {error}"),
            }),
        }
    }
    (files, failures)
}

fn collect(dir: &Path, paths: &mut Vec<PathBuf>, failures: &mut Vec<Failure>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            failures.push(Failure {
                file: dir.to_owned(),
                case: None,
                message: format!("cannot list: {error}"),
            });
            return;
        }
    };
    let mut children: Vec<PathBuf> = entries.filter_map(|entry| entry.ok().map(|e| e.path())).collect();
    children.sort();
    for child in children {
        if child.is_dir() {
            collect(&child, paths, failures);
        } else if child.extension().is_some_and(|ext| ext == "zap") {
            paths.push(child);
        }
    }
}

/// Runs every case under `dir` through `compile` and collects all mismatches. A run that finds no case
/// fails, so a wrong path cannot pass silently.
pub fn run_dir(dir: &Path, mode: Mode, mut compile: impl FnMut(&Case) -> Outcome) -> Report {
    let (files, failures) = discover(dir);
    let mut report = Report {
        cases_run: 0,
        failures,
        blessed: Vec::new(),
    };
    for file in &files {
        report.failures.extend(file_problems(file));
        for case in &file.cases {
            report.cases_run += 1;
            let (failures, blessed) = run_case(file, case, mode, &mut compile);
            report.failures.extend(failures);
            report.blessed.extend(blessed);
        }
    }
    if report.cases_run == 0 && report.failures.is_empty() {
        report.failures.push(Failure {
            file: dir.to_owned(),
            case: None,
            message: "no corpus cases found".to_owned(),
        });
    }
    report
}

/// [`run_dir`] in the mode of [`Mode::from_env`]; fails the calling test on any mismatch.
pub fn run_corpus(dir: impl AsRef<Path>, compile: impl FnMut(&Case) -> Outcome) {
    run_dir(dir.as_ref(), Mode::from_env(), compile).assert_ok();
}

/// The malformed markers and expectations of a corpus file as failures.
pub(crate) fn file_problems(file: &CorpusFile) -> Vec<Failure> {
    file.problems
        .iter()
        .map(|problem| Failure {
            file: file.path.clone(),
            case: None,
            message: problem.to_string(),
        })
        .collect()
}

/// Runs one case of `file`: its failures and the reference files written or deleted in bless mode.
pub(crate) fn run_case(
    file: &CorpusFile,
    case: &Case,
    mode: Mode,
    compile: impl FnOnce(&Case) -> Outcome,
) -> (Vec<Failure>, Vec<PathBuf>) {
    let file_name = file
        .path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let outcome = compile(case);
    let label = format!("{file_name}[{}]", case.name);
    let mut failures = Vec::new();
    let mut fail = |message: String| {
        failures.push(Failure {
            file: file.path.clone(),
            case: Some(case.name.clone()),
            message,
        });
    };
    for message in check_outcome(case, &label, &outcome) {
        fail(message);
    }
    let mut blessed = Vec::new();
    for (stage, output) in &outcome.stages {
        if !is_valid_name(stage) {
            fail(format!("invalid stage name `{stage}` (use [A-Za-z0-9_-])"));
            continue;
        }
        let path = ref_path(&file.path, &case.name, stage);
        match check_stage(&path, output, mode) {
            Ok(StageResult::Same) => {}
            Ok(StageResult::Blessed) => blessed.push(path),
            Err(message) => fail(format!("stage `{stage}`: {message}")),
        }
    }
    match existing_refs(&file.path, &case.name) {
        Ok(refs) => {
            for (stage, path) in refs
                .into_iter()
                .filter(|(stage, _)| !outcome.stages.contains_key(stage))
            {
                if mode == Mode::Prune {
                    match fs::remove_file(&path) {
                        Ok(()) => blessed.push(path),
                        Err(error) => fail(format!("cannot delete {}: {error}", path.display())),
                    }
                } else {
                    fail(format!(
                        "reference {} has no output for stage `{stage}` (ZAP_BLESS=prune deletes it)",
                        path.display()
                    ));
                }
            }
        }
        Err(error) => fail(format!("cannot list references: {error}")),
    }
    (failures, blessed)
}

enum StageResult {
    Same,
    Blessed,
}

fn check_stage(path: &Path, output: &str, mode: Mode) -> Result<StageResult, String> {
    let reference = match fs::read_to_string(path) {
        Ok(reference) => Some(reference),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
    };
    let content = match &reference {
        Some(reference) => match compare_reference(reference, output) {
            None => return Ok(StageResult::Same),
            Some(diff) if !mode.writes() => {
                let mut message = format!(
                    "output differs from {} (ZAP_BLESS=1 updates it)\n{diff}",
                    path.display()
                );
                // A hash alone does not show what changed; the full output next to it does.
                if reference.starts_with("hash:") {
                    let actual = actual_path(path);
                    let note = match fs::write(&actual, output) {
                        Ok(()) => format!("  the output is in {}\n", actual.display()),
                        Err(error) => format!("  cannot write {}: {error}\n", actual.display()),
                    };
                    message.push_str(&note);
                }
                return Err(message);
            }
            Some(_) if reference.starts_with("hash:") => format!("{}\n", hash_ref(output)),
            Some(_) => output.to_owned(),
        },
        None if !mode.writes() => {
            return Err(format!(
                "missing reference {} (ZAP_BLESS=1 writes it)",
                path.display()
            ));
        }
        None => output.to_owned(),
    };
    fs::write(path, content).map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(StageResult::Blessed)
}

/// `<ref>.actual`, where a mismatching hashed reference leaves the full output (ignored by git).
pub fn actual_path(reference: &Path) -> PathBuf {
    let mut name = reference.as_os_str().to_owned();
    name.push(".actual");
    PathBuf::from(name)
}

/// The `.zap` files directly in `dir` as `(<prefix>/<file name>, text)`, sorted: the standard library or
/// shared files a corpus runner adds to every case's world. An unreadable directory or file is an error.
pub fn read_files(dir: &Path, prefix: &str) -> io::Result<Vec<(String, String)>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "zap")
            && let Some(name) = path.file_name()
        {
            let text = fs::read_to_string(&path)?;
            files.push((format!("{prefix}/{}", name.to_string_lossy()), text));
        }
    }
    files.sort();
    Ok(files)
}

/// The reference files of one case on disk: stage name and path.
fn existing_refs(corpus_file: &Path, case: &str) -> io::Result<Vec<(String, PathBuf)>> {
    let prefix = format!("{}.{case}.", stem(corpus_file));
    let dir = corpus_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut refs = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let stage = name
            .strip_prefix(prefix.as_str())
            .and_then(|rest| rest.strip_suffix(".ref"));
        if let Some(stage) = stage.filter(|stage| is_valid_name(stage)) {
            refs.push((stage.to_owned(), path.clone()));
        }
    }
    refs.sort();
    Ok(refs)
}
