//! Check and apply: an operation or a transaction of several becomes one validated edit set.

use zap_base::diag::Diagnostic;

use crate::ops::edits::TextEdits;
use crate::ops::known::rejected;
use crate::ops::project::Project;

use zap_protocol::op::Operation;

/// What an operation or transaction would do, without doing it.
#[derive(Clone, Debug)]
pub struct CheckReport {
    /// The edits against the project's current texts.
    pub edits: TextEdits,
    /// All diagnostics of the resulting project, in canonical order.
    pub diagnostics: Vec<Diagnostic>,
    /// The errors of the result that the project did not have.
    pub new_errors: Vec<Diagnostic>,
    /// What an operation on many parts left as it is, and which others it changed. The places are those of the texts
    /// before.
    pub notes: Vec<Diagnostic>,
}

/// The edits of `op` and the diagnostics they would cause. Fails (with an `ops.*` diagnostic) only when the
/// operation cannot be written at all: an object that has no statement of its own (`ops.read_only`), an unknown path, an
/// invalid value, a result that does not parse. New errors of the design are reported, not refused.
pub fn check(project: &Project, op: &Operation) -> Result<CheckReport, Diagnostic> {
    check_transaction(project, std::slice::from_ref(op))
}

/// The validated edits of `op`. Like [`check`], and refuses with `ops.rejected` when the result has errors
/// the project did not have (an incompatible connection, an unresolved name).
pub fn apply(project: &Project, op: &Operation) -> Result<TextEdits, Diagnostic> {
    apply_transaction(project, std::slice::from_ref(op))
}

/// [`check`] for operations executed in order as one transaction: each sees the result of the previous ones;
/// the edits are merged into one set against the current texts, and type errors are compared once, at the
/// end (so "add an instance, then connect it" is fine even though the instance is unconnected in between).
pub fn check_transaction(project: &Project, ops: &[Operation]) -> Result<CheckReport, Diagnostic> {
    crate::ops::run(project, ops).map(|(report, _)| report)
}

/// [`apply`] for a transaction.
pub fn apply_transaction(project: &Project, ops: &[Operation]) -> Result<TextEdits, Diagnostic> {
    apply_built(project, ops).map(|(edits, ..)| edits)
}

/// What a transaction changes, the project after it with its build, and [`CheckReport::notes`].
pub(crate) type Applied = (TextEdits, Project, Vec<Diagnostic>);

/// [`apply_transaction`] with all that came of it.
pub(crate) fn apply_built(project: &Project, ops: &[Operation]) -> Result<Applied, Diagnostic> {
    let (report, after) = crate::ops::run(project, ops)?;
    if !report.new_errors.is_empty() {
        return Err(rejected(&report.new_errors, after.world()));
    }
    Ok((report.edits, after, report.notes))
}
