//! Applying fixes to source text: the one applier for `zap lint --fix`, the editor and agents. A fix is
//! atomic: all its edits, in every file they touch, or none.

use std::collections::BTreeMap;

use crate::diag::{Diagnostic, Edit, FileId, Fix};

#[cfg(test)]
mod tests;

/// Why a fix was not applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    /// The fix has no edits.
    NoEdits,
    /// An edit is in a file the caller does not offer for writing (std, a package, an unknown file).
    NotWritable,
    /// An edit reaches past the end of its text or ends before it starts.
    OutOfRange,
    /// An edit starts or ends inside a UTF-8 character.
    NotCharBoundary,
    /// An edit overlaps an edit of a fix accepted earlier or another edit of the same fix. Two insertions
    /// at one offset, or an insertion at the start of a replacement, overlap: their order would be a guess.
    Overlaps,
    /// The finding offers several fixes; which one is meant is the user's choice, so none is applied.
    Alternatives,
}

/// A fix that was not applied, by its index in the input (fix or finding).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub index: usize,
    pub reason: SkipReason,
}

/// The result of [`apply_fixes`] / [`apply_findings`]: the new text of every changed file, and the indices
/// of the applied and skipped inputs, both ascending. Only applied fixes count as fixed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub files: BTreeMap<FileId, String>,
    pub applied: Vec<usize>,
    pub skipped: Vec<Skipped>,
}

impl Applied {
    pub fn changed(&self) -> bool {
        !self.applied.is_empty()
    }
}

/// Applies `fixes` in the given order of precedence. `text_of` gives the current text of each file that
/// may be written and `None` for every other file. A fix is accepted only when every edit is valid against
/// its file's text and overlaps no edit already accepted, so it is applied entirely or not at all, across
/// files. Accepted edits are applied together against the original offsets.
pub fn apply_fixes<'t>(fixes: &[&Fix], text_of: &dyn Fn(FileId) -> Option<&'t str>) -> Applied {
    let mut accepted: BTreeMap<FileId, Vec<&Edit>> = BTreeMap::new();
    let mut result = Applied::default();
    for (index, fix) in fixes.iter().enumerate() {
        match check(fix, text_of, &accepted) {
            Ok(()) => {
                for edit in &fix.edits {
                    accepted.entry(edit.span.file).or_default().push(edit);
                }
                result.applied.push(index);
            }
            Err(reason) => result.skipped.push(Skipped { index, reason }),
        }
    }
    for (file, mut edits) in accepted {
        let Some(text) = text_of(file) else {
            continue;
        };
        edits.sort_by_key(|edit| edit.span.start);
        let mut out = String::with_capacity(text.len());
        let mut at = 0usize;
        for edit in edits {
            // Checked above: in range, on char boundaries, disjoint, so sorted by start they do not cross.
            let (start, end) = (edit.span.start as usize, edit.span.end as usize);
            out.push_str(text.get(at..start).unwrap_or_default());
            out.push_str(&edit.replacement);
            at = end;
        }
        out.push_str(text.get(at..).unwrap_or_default());
        result.files.insert(file, out);
    }
    result
}

/// Applies the fixes of `findings` (in their order, which should be canonical): a finding's only fix is
/// applied by the rules of [`apply_fixes`]; a finding with several fixes is skipped as
/// [`SkipReason::Alternatives`]; findings without fixes are ignored. Indices are finding indices.
pub fn apply_findings<'t>(findings: &[Diagnostic], text_of: &dyn Fn(FileId) -> Option<&'t str>) -> Applied {
    let mut fixes = Vec::new();
    let mut origin = Vec::new();
    let mut alternatives = Vec::new();
    for (index, finding) in findings.iter().enumerate() {
        match finding.fixes.as_slice() {
            [] => {}
            [fix] => {
                fixes.push(fix);
                origin.push(index);
            }
            _ => alternatives.push(Skipped {
                index,
                reason: SkipReason::Alternatives,
            }),
        }
    }
    let mut result = apply_fixes(&fixes, text_of);
    let to_finding = |i: usize| origin.get(i).copied().unwrap_or(i);
    result.applied = result.applied.into_iter().map(to_finding).collect();
    result.skipped = result
        .skipped
        .into_iter()
        .map(|s| Skipped {
            index: to_finding(s.index),
            reason: s.reason,
        })
        .chain(alternatives)
        .collect();
    result.skipped.sort_by_key(|s| s.index);
    result
}

fn check<'t>(
    fix: &Fix,
    text_of: &dyn Fn(FileId) -> Option<&'t str>,
    accepted: &BTreeMap<FileId, Vec<&Edit>>,
) -> Result<(), SkipReason> {
    if fix.edits.is_empty() {
        return Err(SkipReason::NoEdits);
    }
    for (i, edit) in fix.edits.iter().enumerate() {
        let span = edit.span;
        let text = text_of(span.file).ok_or(SkipReason::NotWritable)?;
        if span.start > span.end || span.end as usize > text.len() {
            return Err(SkipReason::OutOfRange);
        }
        if !text.is_char_boundary(span.start as usize) || !text.is_char_boundary(span.end as usize) {
            return Err(SkipReason::NotCharBoundary);
        }
        let taken = accepted.get(&span.file).map_or(&[][..], Vec::as_slice);
        let earlier_in_fix = fix.edits.iter().take(i);
        if taken
            .iter()
            .copied()
            .chain(earlier_in_fix)
            .any(|other| overlaps(edit, other))
        {
            return Err(SkipReason::Overlaps);
        }
    }
    Ok(())
}

fn overlaps(a: &Edit, b: &Edit) -> bool {
    if a.span.file != b.span.file {
        return false;
    }
    let (a, b) = (a.span, b.span);
    let insertion_at_same_start = a.start == b.start && (a.start == a.end || b.start == b.end);
    insertion_at_same_start || (a.start < b.end && b.start < a.end)
}
