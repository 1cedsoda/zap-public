//! Splitting a corpus file into cases.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::expect::{Expectation, Problem, parse_expectations};
use crate::is_valid_name;

#[cfg(test)]
mod tests;

/// The line that starts a case: `// --- case: <name>`.
pub const MARKER: &str = "// --- case:";

/// Inside a case, the line that starts a further file of the case: `// --- file: <path>`. The text up to the
/// first such line is the case source, registered at [`CASE_PATH`].
pub const FILE_MARKER: &str = "// --- file:";

/// The path the case source is registered at in the compiler's world, next to the case's further files.
pub const CASE_PATH: &str = "case.zap";
const MAIN: &str = "main";

/// One case of a corpus file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    pub name: String,
    /// The case text alone, without its marker line; expectations and spans refer to it.
    pub source: String,
    /// One-based line of the corpus file where `source` starts.
    pub first_line: u32,
    pub expectations: Vec<Expectation>,
    /// Further files of the case (`// --- file: lib/helper.zap`), in the order written.
    pub files: Vec<CaseFile>,
}

/// A further file of a case: a project-relative path, its text, and the expectations written in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseFile {
    pub path: String,
    pub text: String,
    /// One-based line of the corpus file where `text` starts.
    pub first_line: u32,
    pub expectations: Vec<Expectation>,
}

impl Case {
    /// The line of the corpus file for a one-based line of the case source.
    pub fn file_line(&self, line: u32) -> u32 {
        self.first_line.saturating_add(line).saturating_sub(1)
    }

    /// Every file of the case for building the compiler's world: the source at [`CASE_PATH`] first, then
    /// the further files.
    pub fn all_files(&self) -> Vec<(&str, &str)> {
        let mut files = vec![(CASE_PATH, self.source.as_str())];
        files.extend(self.files.iter().map(|f| (f.path.as_str(), f.text.as_str())));
        files
    }
}

/// A parsed corpus file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CorpusFile {
    pub path: PathBuf,
    pub cases: Vec<Case>,
    /// Malformed markers and expectations, with lines of the corpus file.
    pub problems: Vec<Problem>,
}

impl CorpusFile {
    pub fn parse(path: impl Into<PathBuf>, text: &str) -> CorpusFile {
        let (cases, problems) = split_cases(text);
        CorpusFile {
            path: path.into(),
            cases,
            problems,
        }
    }

    /// The file name without `.zap`, the first part of reference file names.
    pub fn stem(&self) -> String {
        stem(&self.path)
    }
}

pub(crate) fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Splits `text` into cases at marker lines and parses their expectations. Problem lines are lines of
/// `text`.
pub fn split_cases(text: &str) -> (Vec<Case>, Vec<Problem>) {
    let mut cases = Vec::new();
    let mut problems = Vec::new();
    let mut names = BTreeSet::new();
    let mut current = Pending {
        name: MAIN.to_owned(),
        first_line: 1,
        source: String::new(),
        files: Vec::new(),
        prelude: true,
    };

    for (index, raw) in text.split_inclusive('\n').enumerate() {
        let line = u32::try_from(index).unwrap_or(u32::MAX - 1) + 1;
        let content = raw.trim_end_matches(['\n', '\r']).trim_start();
        if let Some(path) = content.strip_prefix(FILE_MARKER) {
            let path = path.trim().to_owned();
            if let Some(message) = file_path_problem(&path, &current.files) {
                problems.push(Problem { line, message });
            }
            current.files.push(PendingFile {
                path,
                first_line: line.saturating_add(1),
                text: String::new(),
            });
            continue;
        }
        let Some(name) = content.strip_prefix(MARKER) else {
            match current.files.last_mut() {
                Some(file) => file.text.push_str(raw),
                None => current.source.push_str(raw),
            }
            continue;
        };
        let name = name.trim().to_owned();
        if !is_valid_name(&name) {
            problems.push(Problem {
                line,
                message: format!("invalid case name `{name}` (use [A-Za-z0-9_-])"),
            });
        }
        let next = Pending {
            name,
            first_line: line.saturating_add(1),
            source: String::new(),
            files: Vec::new(),
            prelude: false,
        };
        std::mem::replace(&mut current, next).finish(&mut cases, &mut problems, &mut names);
    }
    current.finish(&mut cases, &mut problems, &mut names);
    (cases, problems)
}

struct Pending {
    name: String,
    first_line: u32,
    source: String,
    /// The text before the first marker: only a case when it is not blank.
    prelude: bool,
    files: Vec<PendingFile>,
}

struct PendingFile {
    path: String,
    first_line: u32,
    text: String,
}

/// Why `path` cannot be a further file of a case that already has `files`.
fn file_path_problem(path: &str, files: &[PendingFile]) -> Option<String> {
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        Some(format!("invalid file path `{path}` (a relative path with `/`)"))
    } else if path == CASE_PATH {
        Some(format!("`{CASE_PATH}` is the case source itself"))
    } else if files.iter().any(|f| f.path == path) {
        Some(format!("duplicate file `{path}`"))
    } else {
        None
    }
}

impl Pending {
    fn finish(self, cases: &mut Vec<Case>, problems: &mut Vec<Problem>, names: &mut BTreeSet<String>) {
        if self.prelude && self.source.trim().is_empty() {
            return;
        }
        let marker_line = self.first_line.saturating_sub(1);
        if !names.insert(self.name.clone()) {
            problems.push(Problem {
                line: marker_line,
                message: format!("duplicate case `{}`", self.name),
            });
        }
        let (expectations, expectation_problems) = parse_expectations(&self.source);
        let mut files = Vec::new();
        for file in self.files {
            let (expectations, file_problems) = parse_expectations(&file.text);
            problems.extend(file_problems.into_iter().map(|p| Problem {
                line: file.first_line.saturating_add(p.line).saturating_sub(1),
                message: p.message,
            }));
            files.push(CaseFile {
                path: file.path,
                text: file.text,
                first_line: file.first_line,
                expectations,
            });
        }
        let case = Case {
            name: self.name,
            source: self.source,
            first_line: self.first_line,
            expectations,
            files,
        };
        problems.extend(expectation_problems.into_iter().map(|p| Problem {
            line: case.file_line(p.line),
            message: p.message,
        }));
        cases.push(case);
    }
}
