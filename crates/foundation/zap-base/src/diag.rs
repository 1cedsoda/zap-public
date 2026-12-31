//! Diagnostics as data. A diagnostic is never an `Error`: a design with mistakes still compiles and returns
//! its diagnostics. [`Report`] is the one resolved, serializable form that every front end (CLI JSON, LSP,
//! MCP) emits; front ends do not map [`Diagnostic`] themselves.

use std::cell::Cell;
use std::fmt;

mod apply;
pub mod edits;
mod line_index;
mod order;
mod render;
mod report;
mod text_edit;

pub use apply::{Applied, SkipReason, Skipped, apply_findings, apply_fixes};
pub use line_index::{Encoding, LineCol, LineIndex};
pub use order::{compare, compare_by_path, dedup, normalize, normalize_by_path, sort, sort_by_path};
pub use render::{render, render_all};
pub use report::{Location, Report, ReportEdit, ReportFix, ReportLabel, locate, report_all};
pub use text_edit::TextEdit;

#[cfg(test)]
mod tests;

/// A source file within one compilation, assigned by the `World` (`zap_base::world`).
///
/// An id is an opaque handle: its number depends on the session (files created later get later ids), so
/// the derived `Ord` is not a meaningful order of files. Output is ordered by path ([`sort_by_path`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct FileId(pub u32);

/// A byte range in a file. `Span::DETACHED` marks values that come from no source text (defaults, generated).
///
/// Its `Debug` text is empty within [`without_spans`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Span {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub const DETACHED: Span = Span {
        file: FileId(u32::MAX),
        start: 0,
        end: 0,
    };

    pub fn new(file: FileId, start: u32, end: u32) -> Span {
        debug_assert!(start <= end, "span start after its end");
        Span { file, start, end }
    }
    pub fn is_detached(&self) -> bool {
        self.file == FileId(u32::MAX)
    }
}

thread_local! {
    static WITHOUT_SPANS: Cell<bool> = const { Cell::new(false) };
}

/// Runs `work`, in which every [`Span`] has an empty `Debug` text: for cache keys made of the `Debug` text of a value.
/// The type itself decides, because a filter over the finished text also hits whatever else is called `Span`.
pub fn without_spans<T>(work: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            WITHOUT_SPANS.set(self.0);
        }
    }
    let _restore = Restore(WITHOUT_SPANS.replace(true));
    work()
}

impl fmt::Debug for Span {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if WITHOUT_SPANS.get() {
            return Ok(());
        }
        let Span { file, start, end } = self;
        f.debug_struct("Span")
            .field("file", file)
            .field("start", start)
            .field("end", end)
            .finish()
    }
}
/// Stable machine code `area.reason`, e.g. `syntax.unexpected_token`. Renaming one is a breaking change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Code(pub &'static str);

impl Code {
    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Ordered by importance: `Error < Warning < Info < Hint`, so sorting puts errors first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "serde", serde(rename_all = "lowercase"))]
pub enum Severity {
    Error,
    Warning,
    Info,
    Hint,
}

impl Severity {
    pub const ALL: [Severity; 4] = [Severity::Error, Severity::Warning, Severity::Info, Severity::Hint];

    /// The lower-case name used in rendered output and in test expectations (`error`, `warning`, …).
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Info => "info",
            Severity::Hint => "hint",
        }
    }

    /// Inverse of [`Severity::as_str`].
    pub fn parse(name: &str) -> Option<Severity> {
        Severity::ALL.into_iter().find(|s| s.as_str() == name)
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A structured fact of a diagnostic (a value, a bound, a path), so a consumer does not have to parse the
/// message: the message is a rendering of the arguments, not the data.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(
    feature = "serde",
    serde(tag = "kind", content = "value", rename_all = "snake_case")
)]
pub enum Value {
    Text(String),
    Bool(bool),
    Int(i64),
    /// A real number as text: an exact decimal or the shortest round-trip float (`3.3`, `1e-9`).
    Number(String),
    /// An instance path such as `board.psu.r_hi`.
    Path(String),
    /// A closed range of numbers in SI units; `None` is unbounded on that side. A point has `lo == hi`.
    Range {
        lo: Option<String>,
        hi: Option<String>,
    },
    List(Vec<Value>),
    Record(Vec<Arg>),
}

impl Value {
    pub fn text(text: impl Into<String>) -> Value {
        Value::Text(text.into())
    }
    pub fn path(path: impl Into<String>) -> Value {
        Value::Path(path.into())
    }
    /// A float as its shortest round-trip text; infinite bounds are not numbers and become `Text("inf")`.
    pub fn float(x: f64) -> Value {
        if x.is_finite() {
            Value::Number(format!("{x:?}"))
        } else {
            Value::Text(x.to_string())
        }
    }
    /// A float range; infinite bounds become `None`.
    pub fn range(lo: f64, hi: f64) -> Value {
        let bound = |x: f64| x.is_finite().then(|| format!("{x:?}"));
        Value::Range {
            lo: bound(lo),
            hi: bound(hi),
        }
    }
    pub fn record(fields: impl IntoIterator<Item = Arg>) -> Value {
        Value::Record(fields.into_iter().collect())
    }
}

/// A named [`Value`]. Names are stable per diagnostic code, like the code itself.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Arg {
    pub name: String,
    pub value: Value,
}

impl Arg {
    pub fn new(name: impl Into<String>, value: Value) -> Arg {
        Arg {
            name: name.into(),
            value,
        }
    }
}

/// A secondary place in the source with a short explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub message: String,
}

impl Label {
    pub fn new(span: Span, message: impl Into<String>) -> Label {
        Label {
            span,
            message: message.into(),
        }
    }
}

/// One text replacement; a fix applies all its edits together.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Edit {
    pub span: Span,
    pub replacement: String,
}

impl Edit {
    pub fn new(span: Span, replacement: impl Into<String>) -> Edit {
        Edit {
            span,
            replacement: replacement.into(),
        }
    }
}

/// A suggested change: one or more edits that apply together or not at all ([`apply_fixes`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fix {
    pub message: String,
    pub edits: Vec<Edit>,
}

impl Fix {
    /// A fix without edits yet; add them with [`Fix::with_edit`].
    pub fn new(message: impl Into<String>) -> Fix {
        Fix {
            message: message.into(),
            edits: Vec::new(),
        }
    }
    /// A fix that replaces one span.
    pub fn replace(message: impl Into<String>, span: Span, replacement: impl Into<String>) -> Fix {
        Fix::new(message).with_edit(span, replacement)
    }
    /// Adds an edit; all edits of a fix apply together.
    pub fn with_edit(mut self, span: Span, replacement: impl Into<String>) -> Fix {
        self.edits.push(Edit::new(span, replacement));
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: Code,
    pub message: String,
    /// Where the problem is.
    pub span: Span,
    /// Further places that explain it (the other side of a conflict, the declaration).
    pub labels: Vec<Label>,
    pub hints: Vec<String>,
    pub fixes: Vec<Fix>,
    /// The instance path the problem belongs to, when it is about an elaborated object (`board.psu.r_hi`).
    pub path: Option<String>,
    /// Call or derivation steps that led here, outermost first.
    pub trace: Vec<Label>,
    /// Structured facts behind the message, in the order the producer wrote them.
    pub args: Vec<Arg>,
}

impl Diagnostic {
    pub fn new(severity: Severity, code: Code, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            severity,
            code,
            message: message.into(),
            span,
            labels: Vec::new(),
            hints: Vec::new(),
            fixes: Vec::new(),
            path: None,
            trace: Vec::new(),
            args: Vec::new(),
        }
    }
    pub fn error(code: Code, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(Severity::Error, code, span, message)
    }
    pub fn warning(code: Code, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(Severity::Warning, code, span, message)
    }
    pub fn info(code: Code, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(Severity::Info, code, span, message)
    }
    pub fn hint(code: Code, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(Severity::Hint, code, span, message)
    }
    pub fn with_label(mut self, span: Span, message: impl Into<String>) -> Diagnostic {
        self.labels.push(Label {
            span,
            message: message.into(),
        });
        self
    }
    pub fn with_hint(mut self, hint: impl Into<String>) -> Diagnostic {
        self.hints.push(hint.into());
        self
    }
    pub fn with_fix(mut self, fix: Fix) -> Diagnostic {
        self.fixes.push(fix);
        self
    }
    pub fn with_path(mut self, path: impl Into<String>) -> Diagnostic {
        self.path = Some(path.into());
        self
    }
    /// Appends a trace step; push the outermost step first.
    pub fn with_trace(mut self, span: Span, message: impl Into<String>) -> Diagnostic {
        self.trace.push(Label {
            span,
            message: message.into(),
        });
        self
    }
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
    /// Adds a structured fact; see [`Value`].
    pub fn with_arg(mut self, name: impl Into<String>, value: Value) -> Diagnostic {
        self.args.push(Arg::new(name, value));
        self
    }
    /// The value of the first argument called `name`.
    pub fn arg(&self, name: &str) -> Option<&Value> {
        self.args.iter().find(|a| a.name == name).map(|a| &a.value)
    }
    /// This diagnostic resolved against its sources; see [`Report`].
    pub fn report(&self, sources: &dyn SourceLookup) -> Report {
        Report::new(self, sources)
    }
}

/// Collected diagnostics of one run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn new() -> Diagnostics {
        Diagnostics::default()
    }
    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.items.push(diagnostic);
    }
    pub fn extend(&mut self, other: Diagnostics) {
        self.items.extend(other.items);
    }
    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter()
    }
    pub fn into_vec(self) -> Vec<Diagnostic> {
        self.items
    }
    /// Appends every diagnostic of `items`, in order.
    pub fn extend_iter(&mut self, items: impl IntoIterator<Item = Diagnostic>) {
        self.items.extend(items);
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn as_slice(&self) -> &[Diagnostic] {
        &self.items
    }
    pub fn count(&self, severity: Severity) -> usize {
        self.items.iter().filter(|d| d.severity == severity).count()
    }
    pub fn error_count(&self) -> usize {
        self.count(Severity::Error)
    }
    pub fn warning_count(&self) -> usize {
        self.count(Severity::Warning)
    }
    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter().filter(|d| d.severity == Severity::Error)
    }
    pub fn retain(&mut self, keep: impl FnMut(&Diagnostic) -> bool) {
        self.items.retain(keep);
    }
    /// Sorts deterministically, see [`compare`].
    pub fn sort(&mut self) {
        sort(&mut self.items);
    }
    /// Removes repeated reports, see [`dedup`].
    pub fn dedup(&mut self) {
        dedup(&mut self.items);
    }
    /// Deduplicates and sorts by file id. Ids follow the session, so prefer
    /// [`Diagnostics::normalize_by_path`] for anything shown or compared across runs.
    pub fn normalize(&mut self) {
        normalize(&mut self.items);
    }
    /// Deduplicates and sorts by file path: the canonical form for output and comparison.
    pub fn normalize_by_path(&mut self, sources: &dyn SourceLookup) {
        normalize_by_path(&mut self.items, sources);
    }
    /// The diagnostics deduplicated and sorted by file id (see [`Diagnostics::normalize`]).
    pub fn into_sorted_vec(mut self) -> Vec<Diagnostic> {
        self.normalize();
        self.items
    }
    /// The diagnostics in canonical form as reports, ready to serialize.
    pub fn reports(&self, sources: &dyn SourceLookup) -> Vec<Report> {
        report_all(&self.items, sources)
    }
    /// Renders every diagnostic in the current order, separated by blank lines.
    pub fn render(&self, sources: &dyn SourceLookup) -> String {
        render_all(&self.items, sources)
    }
}

impl From<Vec<Diagnostic>> for Diagnostics {
    fn from(items: Vec<Diagnostic>) -> Diagnostics {
        Diagnostics { items }
    }
}

impl FromIterator<Diagnostic> for Diagnostics {
    fn from_iter<I: IntoIterator<Item = Diagnostic>>(iter: I) -> Diagnostics {
        Diagnostics {
            items: iter.into_iter().collect(),
        }
    }
}

impl Extend<Diagnostic> for Diagnostics {
    fn extend<I: IntoIterator<Item = Diagnostic>>(&mut self, iter: I) {
        self.items.extend(iter);
    }
}

impl IntoIterator for Diagnostics {
    type Item = Diagnostic;
    type IntoIter = std::vec::IntoIter<Diagnostic>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

impl<'a> IntoIterator for &'a Diagnostics {
    type Item = &'a Diagnostic;
    type IntoIter = std::slice::Iter<'a, Diagnostic>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

/// What rendering and ordering need from the outside: file names and text. `name` is the file's path as
/// shown to the user; it is the sort key of diagnostics, so it must not depend on the session.
pub trait SourceLookup {
    fn name(&self, file: FileId) -> Option<&str>;
    fn text(&self, file: FileId) -> Option<&str>;
}
