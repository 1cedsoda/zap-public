//! The resolved, serializable form of a diagnostic, shared by every front end.

use crate::diag::{Arg, Diagnostic, Label, LineIndex, Severity, SourceLookup, Span, normalize_by_path};

#[cfg(test)]
mod tests;

/// Where a span is, resolved: the file path and zero-based positions (columns in chars) plus the byte
/// offsets, so an adapter that counts columns differently (LSP: UTF-16) can convert with
/// [`LineIndex::line_col_in`]. Without the file's text only the bytes are known and the positions are `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Location {
    pub file: String,
    pub start: Option<crate::diag::LineCol>,
    pub end: Option<crate::diag::LineCol>,
    pub start_byte: u32,
    pub end_byte: u32,
}

/// A label or trace step with its location (`None` when detached or the file is unknown).
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReportLabel {
    pub location: Option<Location>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReportEdit {
    pub location: Option<Location>,
    pub replacement: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ReportFix {
    pub message: String,
    pub edits: Vec<ReportEdit>,
}

/// One diagnostic as plain data, the only form CLI JSON, LSP and MCP emit: severity, code, message, the
/// resolved primary location, labels, hints, fixes, instance path, trace and the structured arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Report {
    pub severity: Severity,
    pub code: String,
    pub message: String,
    pub location: Option<Location>,
    pub labels: Vec<ReportLabel>,
    pub hints: Vec<String>,
    pub fixes: Vec<ReportFix>,
    pub path: Option<String>,
    pub trace: Vec<ReportLabel>,
    pub args: Vec<Arg>,
}

impl Report {
    pub fn new(diagnostic: &Diagnostic, sources: &dyn SourceLookup) -> Report {
        let locate = |span: Span| locate(span, sources);
        let label = |l: &Label| ReportLabel {
            location: locate(l.span),
            message: l.message.clone(),
        };
        Report {
            severity: diagnostic.severity,
            code: diagnostic.code.as_str().to_owned(),
            message: diagnostic.message.clone(),
            location: locate(diagnostic.span),
            labels: diagnostic.labels.iter().map(label).collect(),
            hints: diagnostic.hints.clone(),
            fixes: diagnostic
                .fixes
                .iter()
                .map(|fix| ReportFix {
                    message: fix.message.clone(),
                    edits: fix
                        .edits
                        .iter()
                        .map(|edit| ReportEdit {
                            location: locate(edit.span),
                            replacement: edit.replacement.clone(),
                        })
                        .collect(),
                })
                .collect(),
            path: diagnostic.path.clone(),
            trace: diagnostic.trace.iter().map(label).collect(),
            args: diagnostic.args.clone(),
        }
    }
}

/// `items` deduplicated, ordered by path ([`normalize_by_path`]) and resolved.
pub fn report_all(items: &[Diagnostic], sources: &dyn SourceLookup) -> Vec<Report> {
    let mut items = items.to_vec();
    normalize_by_path(&mut items, sources);
    items.iter().map(|d| Report::new(d, sources)).collect()
}

/// Where `span` is, with line and column when the text is known; `None` when detached or the file unknown.
pub fn locate(span: Span, sources: &dyn SourceLookup) -> Option<Location> {
    if span.is_detached() {
        return None;
    }
    let file = sources.name(span.file)?.to_owned();
    let index = sources.text(span.file).map(LineIndex::new);
    let (start_byte, end_byte) = match &index {
        Some(index) => {
            let start = index.clamp(span.start);
            let end = index.clamp(span.end).max(start);
            (to_u32(start), to_u32(end))
        }
        None => (span.start, span.end),
    };
    Some(Location {
        file,
        start: index.as_ref().map(|i| i.line_col(start_byte)),
        end: index.as_ref().map(|i| i.line_col(end_byte)),
        start_byte,
        end_byte,
    })
}

fn to_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
