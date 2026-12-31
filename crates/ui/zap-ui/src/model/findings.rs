//! Findings as rows of the findings list and table, and their counts for the status bar.

use std::collections::BTreeMap;

use crate::theme::Severity;
use gpui::SharedString;
use zap_base::diag::Report;
use zap_protocol::testing::{TestOutcome, TestReport};
use zap_protocol::{Change, FileChange, Reply, TextRange};

use super::inspector::Headlines;
use super::within;

/// One finding as the panels show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindingRow {
    /// Position in the replica's findings.
    pub index: usize,
    pub severity: Severity,
    pub code: String,
    pub message: String,
    /// The headline of the code in the UI's language, where that is not English, which the message is in.
    pub headline: Option<String>,
    /// `src/main.zap:12:5` (one-based), or empty.
    pub location: String,
    /// The file and the zero-based line and column to jump to.
    pub target: Option<(String, u32, u32)>,
    /// The design path the finding is about.
    pub path: Option<String>,
}

pub fn severity(severity: zap_base::diag::Severity) -> Severity {
    match severity {
        zap_base::diag::Severity::Error => Severity::Error,
        zap_base::diag::Severity::Warning => Severity::Warning,
        zap_base::diag::Severity::Info => Severity::Info,
        zap_base::diag::Severity::Hint => Severity::Hint,
    }
}

/// `text` below the headline of `code`, if there is one in the UI's language.
pub fn headed(headlines: &Headlines, code: &str, text: &str) -> String {
    match headlines.get(code) {
        Some(headline) => format!("{headline}\n{text}"),
        None => text.to_owned(),
    }
}

/// What the toast says of an export: how it went, a title, and where the folder is or what is against it.
pub fn exported(reply: &Reply) -> (Severity, SharedString, SharedString) {
    let (Reply::Done { findings, .. } | Reply::Failed { findings, .. }) = reply else {
        // An export changes no source, so it is no proposal either.
        return (Severity::Info, t!("export-refused"), SharedString::default());
    };
    let is_error = |r: &&Report| r.severity == zap_base::diag::Severity::Error;
    let against = findings.iter().filter(is_error).count();
    let warnings = findings.len() - against;
    let (severity, title, body) = match reply {
        Reply::Done { written, .. } => {
            let folder = written.first().cloned().unwrap_or_default();
            (Severity::Success, t!("export-made"), folder.into())
        }
        Reply::Failed { message, .. } if against == 0 => {
            (Severity::Warning, t!("export-refused"), message.clone().into())
        }
        _ => {
            let body = t!("export-findings", count = against);
            (Severity::Error, t!("export-refused"), body)
        }
    };
    let body = match warnings {
        0 => body,
        count => t!("export-warnings", before = body, count = count),
    };
    (severity, title, body)
}

/// What the toast says of tests that ran: how it went, a title and the counts with the first test that did not pass.
pub fn tested(report: &TestReport) -> (Severity, SharedString, SharedString) {
    if report.tests.is_empty() {
        return match report.findings.first() {
            Some(error) => (
                Severity::Error,
                t!("tests-none-ran"),
                error.message.clone().into(),
            ),
            None => (Severity::Info, t!("tests-none"), t!("tests-none-hint")),
        };
    }
    let s = &report.summary;
    let counts = [
        (s.failed, t!("tests-count-failed", count = s.failed)),
        (s.not_run, t!("tests-count-not-run", count = s.not_run)),
        (s.undecided, t!("tests-count-undecided", count = s.undecided)),
    ];
    let mut body = t!("tests-count-passed", count = s.passed);
    for (_, count) in counts.iter().filter(|(n, _)| *n > 0) {
        body = t!("tests-and", before = body, count = count);
    }
    if let Some(first) = report.tests.iter().find(|t| t.outcome != TestOutcome::Passed) {
        body = t!("tests-first", counts = body, name = first.name);
    }
    match (s.passed == report.tests.len(), s.failed + s.not_run > 0) {
        (true, _) => (Severity::Success, t!("tests-passed"), body),
        (false, true) => (Severity::Error, t!("tests-not-passed"), body),
        (false, false) => (Severity::Warning, t!("tests-undecided"), body),
    }
}
/// Rows in the replica's order (the server sends findings sorted by path).
pub fn rows(findings: &[Report], headlines: &Headlines) -> Vec<FindingRow> {
    findings
        .iter()
        .enumerate()
        .map(|(index, report)| {
            let (location, target) = match &report.location {
                Some(location) => match location.start {
                    Some(start) => (
                        format!("{}:{start}", location.file),
                        Some((location.file.clone(), start.line, start.column)),
                    ),
                    None => (location.file.clone(), Some((location.file.clone(), 0, 0))),
                },
                None => (String::new(), None),
            };
            FindingRow {
                index,
                severity: severity(report.severity),
                code: report.code.clone(),
                message: report.message.clone(),
                headline: headlines.get(&report.code).cloned(),
                location,
                target,
                path: report.path.clone(),
            }
        })
        .collect()
}

/// The change a finding brings along, as the button for it says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFix {
    pub label: SharedString,
    pub files: Vec<FileChange>,
}

/// The longest text a button shows.
const SHOWN: usize = 60;

/// The change that settles `report`, where it names exactly one and all of it is in files of the project (`is_ours`).
pub fn text_fix(report: &Report, is_ours: impl Fn(&str) -> bool) -> Option<TextFix> {
    let [fix] = report.fixes.as_slice() else {
        return None;
    };
    let mut files: BTreeMap<&str, Vec<TextRange>> = BTreeMap::new();
    for edit in &fix.edits {
        let at = edit.location.as_ref().filter(|at| is_ours(&at.file))?;
        files.entry(&at.file).or_default().push(TextRange {
            start: at.start_byte,
            end: at.end_byte,
            insert: edit.replacement.clone(),
        });
    }
    let texts = fix.edits.iter().map(|e| e.replacement.trim());
    // An import only serves what is written.
    let text = texts.max_by_key(|text| (!text.starts_with("use "), text.len()))?;
    let label = match text {
        "" => t!("fix-delete"),
        _ => {
            let line = text.lines().next().unwrap_or_default();
            let mut shown: String = line.chars().take(SHOWN).collect();
            if shown.len() < text.len() {
                shown.push('…');
            }
            t!("fix-write", text = shown)
        }
    };
    let files = files.into_iter().map(|(path, mut edits)| {
        edits.sort_by_key(|e| (e.start, e.end));
        FileChange {
            path: path.to_owned(),
            change: Change::Edit { edits },
        }
    });
    Some(TextFix {
        label,
        files: files.collect(),
    })
}
/// How many findings of each severity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    pub hints: usize,
}

pub fn counts(findings: &[Report]) -> Counts {
    let mut counts = Counts::default();
    for report in findings {
        match report.severity {
            zap_base::diag::Severity::Error => counts.errors += 1,
            zap_base::diag::Severity::Warning => counts.warnings += 1,
            zap_base::diag::Severity::Info => counts.infos += 1,
            zap_base::diag::Severity::Hint => counts.hints += 1,
        }
    }
    counts
}

/// The findings about `path` or something inside it.
pub fn about<'a>(findings: &'a [Report], path: &str) -> Vec<&'a Report> {
    findings
        .iter()
        .filter(|r| r.path.as_deref().is_some_and(|p| within(p, path)))
        .collect()
}

/// The findings located in `file`.
pub fn in_file<'a>(findings: &'a [Report], file: &str) -> Vec<&'a Report> {
    findings
        .iter()
        .filter(|r| r.location.as_ref().is_some_and(|l| l.file == file))
        .collect()
}
