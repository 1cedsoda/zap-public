//! Deterministic order and deduplication of diagnostics.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use crate::diag::{Code, Diagnostic, FileId, Severity, SourceLookup, Span};

#[cfg(test)]
mod tests;

/// Order by file id, start offset, severity (errors first), code, then end offset, message and path as
/// tie-breakers so that the order is total over everything a report shows first. Detached spans sort after
/// every file. File ids follow the session ([`FileId`]); use [`compare_by_path`] for output.
pub fn compare(a: &Diagnostic, b: &Diagnostic) -> Ordering {
    a.span.file.cmp(&b.span.file).then_with(|| within_file(a, b))
}

/// The canonical order: like [`compare`], but files are ordered by their path (`SourceLookup::name`), so a
/// long editor session and a fresh run list the same diagnostics in the same order. Detached spans sort
/// after every file; files without a name after named ones, among themselves by id.
pub fn compare_by_path(a: &Diagnostic, b: &Diagnostic, sources: &dyn SourceLookup) -> Ordering {
    file_key(a.span, sources)
        .cmp(&file_key(b.span, sources))
        .then_with(|| within_file(a, b))
}

/// Detached last, then unnamed, then by name; the id only separates unnamed files.
fn file_key(span: Span, sources: &dyn SourceLookup) -> (bool, bool, Option<&str>, Option<FileId>) {
    if span.is_detached() {
        return (true, true, None, None);
    }
    match sources.name(span.file) {
        Some(name) => (false, false, Some(name), None),
        None => (false, true, None, Some(span.file)),
    }
}

fn within_file(a: &Diagnostic, b: &Diagnostic) -> Ordering {
    a.span
        .start
        .cmp(&b.span.start)
        .then(a.severity.cmp(&b.severity))
        .then(a.code.cmp(&b.code))
        .then(a.span.end.cmp(&b.span.end))
        .then_with(|| a.message.cmp(&b.message))
        .then_with(|| a.path.cmp(&b.path))
}

/// Stable sort by [`compare`]; diagnostics that compare equal keep their relative order.
pub fn sort(items: &mut [Diagnostic]) {
    items.sort_by(compare);
}

/// Stable sort by [`compare_by_path`].
pub fn sort_by_path(items: &mut [Diagnostic], sources: &dyn SourceLookup) {
    items.sort_by(|a, b| compare_by_path(a, b, sources));
}

type DedupKey = (Severity, Code, Span, String, Option<String>, Vec<Span>);

/// Removes later reports of the same problem: same severity, code, span, message, path and label spans.
/// The first report wins with its hints and fixes; the remaining order is unchanged. A check that runs once
/// per instance of a definition thereby reports a problem in the definition once, while two conflicts at one
/// span that point at different other places both stay.
pub fn dedup(items: &mut Vec<Diagnostic>) {
    let mut seen: BTreeSet<DedupKey> = BTreeSet::new();
    items.retain(|d| {
        seen.insert((
            d.severity,
            d.code,
            d.span,
            d.message.clone(),
            d.path.clone(),
            d.labels.iter().map(|l| l.span).collect(),
        ))
    });
}

/// [`dedup`] then [`sort`].
pub fn normalize(items: &mut Vec<Diagnostic>) {
    dedup(items);
    sort(items);
}

/// [`dedup`] then [`sort_by_path`]: the canonical form for output and comparison.
pub fn normalize_by_path(items: &mut Vec<Diagnostic>, sources: &dyn SourceLookup) {
    dedup(items);
    sort_by_path(items, sources);
}
