//! Plain-text rendering through `annotate-snippets` (rustc's renderer), without colors, so reference tests
//! can store the output.
//!
//! Mapping from [`Diagnostic`]:
//! - header `<severity>[<code>]: <message>`; `Severity::Hint` shows as `hint`.
//! - one source snippet per file: the primary span marked with `^`, labels with `-` and their message.
//! - labels without span or source text, the instance path, trace steps (outermost first) and hints become
//!   `= note:`, `= path:`, `= trace:` and `= help:` lines, in that order.
//! - every fix is a `help:` group showing its edits as a patch.
//!
//! Spans are clamped into the text and to char boundaries. A file without text is located as
//! `name@start..end`, a file without a name as `<file N>`. The output ends in `\n`.

use std::borrow::Cow;
use std::ops::Range;

use annotate_snippets::{
    Annotation, AnnotationKind, Element, Group, Level, Origin, Patch, Renderer, Snippet,
};

use crate::diag::line_index::LineIndex;
use crate::diag::{Diagnostic, FileId, Severity, SourceLookup, Span};

#[cfg(test)]
mod tests;

/// Renders one diagnostic; see the module documentation for the format.
pub fn render(diagnostic: &Diagnostic, sources: &dyn SourceLookup) -> String {
    let groups = Adapter { sources }.groups(diagnostic);
    let mut out = Renderer::plain().render(&groups);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Renders diagnostics in the given order, separated by one blank line.
pub fn render_all<'d>(
    diagnostics: impl IntoIterator<Item = &'d Diagnostic>,
    sources: &dyn SourceLookup,
) -> String {
    let mut out = String::new();
    for (i, diagnostic) in diagnostics.into_iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&render(diagnostic, sources));
    }
    out
}

struct Adapter<'s> {
    sources: &'s dyn SourceLookup,
}

impl<'s> Adapter<'s> {
    fn groups(&self, d: &Diagnostic) -> Vec<Group<'s>> {
        let mut elements: Vec<Element<'s>> = Vec::new();

        // Snippets: the primary file first, then label files in order of appearance.
        let mut files: Vec<FileId> = Vec::new();
        for span in std::iter::once(d.span).chain(d.labels.iter().map(|label| label.span)) {
            if self.text(span).is_some() && !files.contains(&span.file) {
                files.push(span.file);
            }
        }
        if files.first() != Some(&d.span.file) && !d.span.is_detached() {
            elements.push(Origin::path(self.location(d.span)).into());
        }
        for file in files {
            let Some(text) = self.file_text(file) else {
                continue;
            };
            let mut snippet: Snippet<'s, Annotation<'s>> = Snippet::source(text).path(self.name(file));
            if !d.span.is_detached() && d.span.file == file {
                snippet = snippet.annotation(AnnotationKind::Primary.span(range(text, d.span)));
            }
            for label in d
                .labels
                .iter()
                .filter(|label| !label.span.is_detached() && label.span.file == file)
            {
                let message = (!label.message.is_empty()).then(|| label.message.clone());
                snippet = snippet.annotation(
                    AnnotationKind::Context
                        .span(range(text, label.span))
                        .label(message),
                );
            }
            elements.push(snippet.into());
        }

        for label in &d.labels {
            if label.span.is_detached() {
                elements.push(Level::NOTE.message(label.message.clone()).into());
            } else if self.text(label.span).is_none() {
                let note = format!("{}: {}", self.location(label.span), label.message);
                elements.push(Level::NOTE.message(note).into());
            }
        }
        if let Some(path) = d.path.as_ref().filter(|p| !p.is_empty()) {
            elements.push(Level::NOTE.with_name("path").message(path.clone()).into());
        }
        for step in &d.trace {
            let text = match (step.span.is_detached(), step.message.is_empty()) {
                (true, _) => step.message.clone(),
                (false, true) => self.location(step.span),
                (false, false) => format!("{} at {}", step.message, self.location(step.span)),
            };
            elements.push(Level::NOTE.with_name("trace").message(text).into());
        }
        for hint in &d.hints {
            elements.push(Level::HELP.message(hint.clone()).into());
        }

        let mut groups = vec![
            level(d.severity)
                .primary_title(d.message.clone())
                .id(d.code.as_str())
                .elements(elements),
        ];
        for fix in &d.fixes {
            let mut elements: Vec<Element<'s>> = Vec::new();
            let mut files: Vec<FileId> = Vec::new();
            for edit in &fix.edits {
                if self.text(edit.span).is_some() && !files.contains(&edit.span.file) {
                    files.push(edit.span.file);
                }
            }
            for file in files {
                let Some(text) = self.file_text(file) else {
                    continue;
                };
                let patches = fix
                    .edits
                    .iter()
                    .filter(|edit| !edit.span.is_detached() && edit.span.file == file)
                    .map(|edit| Patch::new(range(text, edit.span), edit.replacement.clone()));
                let snippet: Snippet<'s, Patch<'s>> =
                    Snippet::source(text).path(self.name(file)).patches(patches);
                elements.push(snippet.into());
            }
            for edit in fix.edits.iter().filter(|edit| self.text(edit.span).is_none()) {
                let note = format!(
                    "{}: replace with `{}`",
                    self.location(edit.span),
                    edit.replacement
                );
                elements.push(Level::NOTE.message(note).into());
            }
            groups
                .push(Group::with_title(Level::HELP.secondary_title(fix.message.clone())).elements(elements));
        }
        groups
    }

    fn file_text(&self, file: FileId) -> Option<&'s str> {
        let sources: &'s dyn SourceLookup = self.sources;
        sources.text(file)
    }

    /// The text of the span's file, `None` for detached spans and files without text.
    fn text(&self, span: Span) -> Option<&'s str> {
        if span.is_detached() {
            None
        } else {
            self.file_text(span.file)
        }
    }

    fn name(&self, file: FileId) -> Cow<'s, str> {
        let sources: &'s dyn SourceLookup = self.sources;
        match sources.name(file) {
            Some(name) => Cow::Borrowed(name),
            None => Cow::Owned(format!("<file {}>", file.0)),
        }
    }

    fn location(&self, span: Span) -> String {
        if span.is_detached() {
            return "<detached>".to_owned();
        }
        match self.text(span) {
            Some(text) => format!(
                "{}:{}",
                self.name(span.file),
                LineIndex::new(text).line_col(span.start)
            ),
            None => format!("{}@{}..{}", self.name(span.file), span.start, span.end),
        }
    }
}

fn level(severity: Severity) -> Level<'static> {
    match severity {
        Severity::Error => Level::ERROR,
        Severity::Warning => Level::WARNING,
        Severity::Info => Level::INFO,
        Severity::Hint => Level::HELP.with_name("hint"),
    }
}

/// The span as a byte range of `text`, clamped into it and to char boundaries.
fn range(text: &str, span: Span) -> Range<usize> {
    let start = crate::diag::line_index::clamp(text, span.start);
    let end = crate::diag::line_index::clamp(text, span.end).max(start);
    start..end
}
