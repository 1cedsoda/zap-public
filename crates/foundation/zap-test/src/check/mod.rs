//! Comparing one case's output with its expectations and references.

use std::collections::BTreeMap;

use similar::TextDiff;
use zap_base::diag::{Diagnostic, FileId, LineIndex, SourceLookup, render};

use crate::case::{CASE_PATH, Case};
use crate::expect::Expectation;
use crate::hash::fnv1a64;
use crate::run::Outcome;

#[cfg(test)]
mod tests;

/// The file id the case source has when the compiler's [`Outcome`] names none ([`Outcome::with_file`]).
/// Diagnostics in files that are not part of the case, or with detached spans, cannot be expected by line
/// and are always reported.
pub const CASE_FILE: FileId = FileId(0);

/// How many lines of the unified diff a reference mismatch shows.
const MAX_DIFF_LINES: usize = 40;

/// Unchanged lines shown around each change.
const CONTEXT_LINES: usize = 2;

/// Matches `diagnostics` against the case's expectations, with the case source at [`CASE_FILE`]; see
/// [`check_outcome`].
pub fn check_diagnostics(case: &Case, label: &str, diagnostics: &[Diagnostic]) -> Vec<String> {
    check_outcome(case, label, &Outcome::new(diagnostics.to_vec()))
}

/// One file of a case as the checker sees it.
struct Checked<'a> {
    name: String,
    text: &'a str,
    first_line: u32,
    expectations: &'a [Expectation],
}

/// Matches the outcome's diagnostics against the expectations of every file of the case, by file, line,
/// severity and code, and by column and message part where an expectation pins them. File ids come from
/// [`Outcome::files`]; the case source defaults to [`CASE_FILE`]. Returns one message per missing or
/// unexpected diagnostic, ordered by line of the corpus file; rendered snippets count lines within the
/// case's file. `label` names the case in snippets.
pub fn check_outcome(case: &Case, label: &str, outcome: &Outcome) -> Vec<String> {
    let mut files: BTreeMap<FileId, Checked<'_>> = BTreeMap::new();
    let main_id = outcome.files.get(CASE_PATH).copied().unwrap_or(CASE_FILE);
    files.insert(
        main_id,
        Checked {
            name: label.to_owned(),
            text: &case.source,
            first_line: case.first_line,
            expectations: &case.expectations,
        },
    );
    for file in &case.files {
        if let Some(id) = outcome.files.get(&file.path) {
            files.insert(
                *id,
                Checked {
                    name: format!("{label}/{}", file.path),
                    text: &file.text,
                    first_line: file.first_line,
                    expectations: &file.expectations,
                },
            );
        }
    }
    let sources = Sources(&files);
    let mut sorted = outcome.diagnostics.clone();
    zap_base::diag::sort_by_path(&mut sorted, &sources);
    let mut matched: BTreeMap<FileId, Vec<bool>> = files
        .iter()
        .map(|(id, file)| (*id, vec![false; file.expectations.len()]))
        .collect();
    let mut messages: Vec<(u32, String)> = Vec::new();

    for diagnostic in &sorted {
        let span = diagnostic.span;
        let place = if span.is_detached() {
            None
        } else {
            files
                .get(&span.file)
                .map(|file| (file, LineIndex::new(file.text).line_col(span.start)))
        };
        let found = place.and_then(|(file, at)| {
            let flags = matched.get(&span.file)?;
            file.expectations.iter().enumerate().position(|(i, e)| {
                !flags.get(i).copied().unwrap_or(true)
                    && e.severity == diagnostic.severity
                    && e.code == diagnostic.code.as_str()
                    && e.matches_place(at.line + 1, at.column + 1, &diagnostic.message)
            })
        });
        if let Some(i) = found {
            if let Some(flag) = matched.get_mut(&span.file).and_then(|flags| flags.get_mut(i)) {
                *flag = true;
            }
            continue;
        }
        let corpus_line = place.map(|(file, at)| file.first_line.saturating_add(at.line));
        let where_ = match corpus_line {
            Some(line) => format!("line {line}"),
            None => "no line in this case".to_owned(),
        };
        let rendered: String = render(diagnostic, &sources)
            .lines()
            .map(|l| format!("    {l}\n"))
            .collect();
        messages.push((
            corpus_line.unwrap_or(0),
            format!(
                "unexpected diagnostic at {where_}: {} {}\n{rendered}",
                diagnostic.severity, diagnostic.code
            ),
        ));
    }
    for (id, file) in &files {
        let flags = matched.get(id).map_or(&[][..], Vec::as_slice);
        for (expectation, _) in file.expectations.iter().zip(flags).filter(|(_, m)| !**m) {
            let line = file.first_line.saturating_add(expectation.line).saturating_sub(1);
            messages.push((line, format!("missing diagnostic at line {line}: {expectation}")));
        }
    }
    messages.sort_by_key(|(line, _)| *line);
    messages.into_iter().map(|(_, message)| message).collect()
}

/// Compares a stage output with its reference file content. A reference starting with `hash:` is
/// compared by [`fnv1a64`]; otherwise as text, with `\r\n` in either taken as `\n`. `None` when equal,
/// else a description of the difference.
pub fn compare_reference(reference: &str, actual: &str) -> Option<String> {
    if let Some(expected) = reference.strip_prefix("hash:") {
        let expected = expected.trim().to_ascii_lowercase();
        let actual = format!("{:016x}", fnv1a64(actual.as_bytes()));
        return (expected != actual).then(|| format!("hash differs: reference {expected}, output {actual}"));
    }
    let expected = reference.replace("\r\n", "\n");
    let actual = actual.replace("\r\n", "\n");
    (expected != actual).then(|| text_diff(&expected, &actual))
}

/// A unified diff from reference to output, cut after [`MAX_DIFF_LINES`] lines.
fn text_diff(expected: &str, actual: &str) -> String {
    if expected.trim_end_matches('\n') == actual.trim_end_matches('\n') {
        return "  only the line breaks at the end differ\n".to_owned();
    }
    let unified = TextDiff::from_lines(expected, actual)
        .unified_diff()
        .context_radius(CONTEXT_LINES)
        .header("reference", "output")
        .to_string();
    let lines: Vec<&str> = unified.lines().collect();
    let mut out = String::new();
    for line in lines.iter().take(MAX_DIFF_LINES) {
        out.push_str("  ");
        out.push_str(line);
        out.push('\n');
    }
    if lines.len() > MAX_DIFF_LINES {
        out.push_str(&format!(
            "  … and {} more diff lines\n",
            lines.len() - MAX_DIFF_LINES
        ));
    }
    out
}

struct Sources<'a, 'b>(&'a BTreeMap<FileId, Checked<'b>>);

impl SourceLookup for Sources<'_, '_> {
    fn name(&self, file: FileId) -> Option<&str> {
        self.0.get(&file).map(|f| f.name.as_str())
    }
    fn text(&self, file: FileId) -> Option<&str> {
        self.0.get(&file).map(|f| f.text)
    }
}
