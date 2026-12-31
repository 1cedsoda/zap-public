//! The session's journal (docs 12, "Transactions and the journal"): every committed transaction in order, whoever made
//! it, the undo histories over it, and the proposals beside it.
//!
//! - One entry is one [`Revision`]. The texts of a past revision are the current ones with the entries since taken back,
//!   so a change made against an older revision has its base.
//! - *Rebase.* A text change against an older revision is merged on the syntax trees ([`crate::merge`]). An operation is
//!   written against the current state and compared with what others changed since the revision its author saw. Where
//!   both changed one property the transaction committed first stands and the later one becomes a proposal, as a whole.
//! - *The file system* ([`Session::take_in`]) merges the same way against the text last agreed with it. What it cannot
//!   have becomes a proposal of `disk`, the rest of its change is committed: the other statements of a file someone
//!   just wrote must not vanish from it.
//! - *Undo* is a new transaction: the inverse of the participant's last one, rebased like any other.
//! - *Rights.* Whoever changes something is an [`Actor`], and every change passes [`rights::judge`]: its verdict says
//!   whether the change is committed, proposed or refused, and [`Session::commit`] takes nothing without its permit.
//! - *Files that do not parse* take text only (`ops.frozen`). What was pending on a file whose text on disk stopped to
//!   parse waits as a proposal and commits by itself once the file parses again.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Report, Span, report_all};
use zap_base::world::{ContentHash, Inputs, RootedPath, VPath};
use zap_build::Build;
use zap_lang::MAIN;
use zap_lang::project::{ProjectLinks, Sources};
use zap_protocol::op::Operation;
use zap_protocol::{
    Cause, PartAddition, ParticipantKind, PropertyChange, PropertyConflict, Proposal, ProposalId,
    ProposalReason, Revision, Transaction, TransactionOp, TransactionState,
};

pub use zap_protocol::ParticipantId;

use crate::merge::rename::Rename;
use crate::merge::{self, Conflict, Files, Merged, Prefer};
use crate::ops::apply::{CheckReport, apply_built, check_transaction};
use crate::ops::codes;
use crate::ops::edits::{FileChange, FileEdit, TextEdits};
use crate::ops::project::Project;
use crate::ops::renamed;
use crate::rights::{self, Act, Actor, Permit, Verdict};

/// How many entries the journal keeps: as far back reach undo and changes against an older revision.
const HISTORY: usize = 4096;

/// How many open proposals one participant that is no person may have: an agent that repeats itself must not fill the
/// memory and the list people read.
const OPEN: usize = 200;

/// A committed transaction.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The revision it led to.
    pub revision: Revision,
    pub transaction: Transaction,
    pub cause: Cause,
    /// Its effect on the texts before it.
    pub edits: TextEdits,
    inverse: TextEdits,
    /// What it renamed. A merge over many entries cannot tell by the texts: the object may have changed besides.
    renames: Vec<Rename>,
    permit: Permit,
}

/// Who changes something, against what.
#[derive(Clone, Debug)]
pub struct Submission {
    pub by: Actor,
    /// The revision the author saw; `None` for the current one.
    pub base: Option<Revision>,
    /// Typing in an open text editor ([`zap_protocol::EditText::live`]).
    pub live: bool,
    /// Do not commit it, only propose it.
    pub propose: bool,
    pub intent: Option<String>,
}

impl Submission {
    /// A change of the current state.
    pub fn of(by: &Actor) -> Submission {
        Submission {
            by: by.clone(),
            base: None,
            live: false,
            propose: false,
            intent: None,
        }
    }
}

/// What became of a submission that was not refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Committed(Revision),
    /// It changes nothing.
    Unchanged,
    Proposed(ProposalId),
}

/// A file as the file system has it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub path: VPath,
    /// The text last agreed with the file system, and the revision that was at.
    pub agreed: Option<String>,
    pub since: Revision,
    pub text: Option<String>,
}

/// A proposal: `target` is what its author wants to have made of `base`.
#[derive(Clone, Debug)]
struct Open {
    transaction: Transaction,
    reason: ProposalReason,
    conflicts: Vec<PropertyConflict>,
    base: Files,
    target: Files,
    /// The revision `base` is of; `None` when it is of no revision of this journal.
    since: Option<Revision>,
    /// What accepting it changes, of the texts `against`.
    changes: Vec<PropertyChange>,
    against: Files,
    /// For what was committed once and only waits for its file to parse: it commits again by itself.
    permit: Option<Permit>,
    /// What its author is.
    kind: ParticipantKind,
    /// Another one whenever the proposal is made anew.
    stamp: u64,
}

/// What the author of a proposal wants to have made of what; the fields are those of [`Open`].
struct Wish {
    base: Files,
    target: Files,
    since: Option<Revision>,
}
/// An open proposal as the adapter keeps it over a restart of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptProposal {
    pub id: ProposalId,
    pub kind: ParticipantKind,
    pub transaction: Transaction,
    pub reason: ProposalReason,
    pub conflicts: Vec<PropertyConflict>,
    /// The files it was made from and what its author wants to have made of them.
    pub base: Files,
    pub target: Files,
}

/// Who and what is in the state and in no commit yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uncommitted {
    /// The people and agents whose transactions are in it, and who accepted proposals.
    pub contributors: BTreeMap<ParticipantId, ParticipantKind>,
    /// What they said the changes are for, oldest first.
    pub intents: Vec<String>,
}
/// The part of a library that `transaction` takes in.
fn part_of(transaction: &Transaction) -> Option<&PartAddition> {
    transaction.ops.iter().find_map(|op| match op {
        TransactionOp::AddPart(part) => Some(part),
        TransactionOp::Operation(_) | TransactionOp::EditText(_) => None,
    })
}

/// A project edited by participants, with its journal.
#[derive(Clone, Debug)]
pub struct Session {
    project: Project,
    revision: Revision,
    entries: VecDeque<Entry>,
    /// The revisions each participant can undo and redo, last first to go.
    undo: BTreeMap<ParticipantId, Vec<Revision>>,
    redo: BTreeMap<ParticipantId, Vec<Revision>>,
    proposals: BTreeMap<ProposalId, Open>,
    next_proposal: u64,
    /// The last text that parsed, of each file that does not parse now. Operations on the other files still find
    /// what this file declares.
    readable: BTreeMap<VPath, String>,
    /// What the authors in the journal are.
    kinds: BTreeMap<ParticipantId, ParticipantKind>,
    /// The revision of the last commit in Git.
    committed: Revision,
    stamps: u64,
}

impl Session {
    pub fn new(project: Project) -> Session {
        Session {
            project,
            revision: Revision::default(),
            entries: VecDeque::new(),
            undo: BTreeMap::new(),
            redo: BTreeMap::new(),
            proposals: BTreeMap::new(),
            next_proposal: 1,
            readable: BTreeMap::new(),
            kinds: BTreeMap::new(),
            committed: Revision::default(),
            stamps: 0,
        }
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    /// See [`Project::set_built`].
    pub(crate) fn set_built(&mut self, build: Option<Arc<Build>>) {
        self.project.set_built(build);
    }
    pub(crate) fn set_inputs(&mut self, inputs: Inputs) {
        self.project.set_inputs(inputs);
    }

    /// See [`Project::set_context`].
    pub(crate) fn set_context(&mut self, name: Option<String>) {
        self.project.set_context(name);
    }
    /// See [`Project::set_dependencies`].
    pub(crate) fn set_dependencies<'a>(
        &mut self,
        gone: impl Iterator<Item = &'a RootedPath>,
        files: impl Iterator<Item = (&'a RootedPath, &'a [u8])>,
        links: ProjectLinks,
    ) {
        self.project.set_dependencies(gone, files, links);
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// The entries after `revision`, as far as they are kept.
    pub fn since(&self, revision: Revision) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries.iter().filter(move |e| e.revision > revision)
    }

    pub fn can_undo(&self, who: &ParticipantId) -> bool {
        self.undo.get(who).is_some_and(|s| !s.is_empty())
    }

    pub fn can_redo(&self, who: &ParticipantId) -> bool {
        self.redo.get(who).is_some_and(|s| !s.is_empty())
    }

    /// Whether semantic operations on the file are frozen: it does not parse.
    pub fn is_frozen(&self, path: &VPath) -> bool {
        self.project
            .text(path)
            .is_some_and(|text| !merge::parses(&path.to_string(), &text))
    }

    /// Adds a file nobody has seen the text of yet, as it is on disk: no change of the session.
    pub(crate) fn load(&mut self, path: &VPath, data: impl Into<Vec<u8>>) -> Result<(), Diagnostic> {
        self.project.load(path, data.into())
    }

    /// Takes a loaded file away again; whether it was there.
    pub(crate) fn unload(&mut self, path: &VPath) -> bool {
        self.project.unload(path)
    }

    pub(crate) fn bytes(&self, path: &VPath) -> Option<Vec<u8>> {
        self.project.bytes(path)
    }

    /// [`Project::set_module`]: no change of the session, whose journal has texts only.
    pub(crate) fn set_module(&mut self, path: &VPath, bytes: Option<Vec<u8>>) -> bool {
        self.project.set_module(path, bytes)
    }

    /// [`Project::trust_personally`]: no change of the session either.
    pub(crate) fn trust_personally(&mut self, modules: impl IntoIterator<Item = ContentHash>) {
        self.project.trust_personally(modules);
    }
    /// The state now is in the last commit ([`Project::mark_committed`]).
    pub fn mark_committed(&mut self) {
        self.project.mark_committed();
        self.committed = self.revision;
    }

    /// Who changed what since the last commit in Git, as far as the journal goes back.
    pub fn uncommitted(&self) -> Uncommitted {
        let mut out = Uncommitted::default();
        for entry in self.since(self.committed) {
            let author = &entry.transaction.author;
            if let Some(kind) = self.kinds.get(author) {
                out.contributors.insert(author.clone(), *kind);
            }
            if let Cause::Accept { by, .. } = &entry.cause {
                out.contributors
                    .insert(ParticipantId::new(by.clone()), ParticipantKind::Human);
            }
            if let Some(intent) = &entry.transaction.intent
                && !out.intents.contains(intent)
            {
                out.intents.push(intent.clone());
            }
        }
        out
    }

    fn know(&mut self, who: &Actor) {
        if matches!(who.kind, ParticipantKind::Human | ParticipantKind::Agent) {
            self.kinds.insert(who.id.clone(), who.kind);
        }
    }

    // ---- submitting ------------------------------------------------------------------------------------------------

    /// Applies `ops` as one transaction of `who` on the current state.
    pub fn execute(&mut self, who: &Actor, ops: &[Operation]) -> Result<Outcome, Diagnostic> {
        self.submit(Submission::of(who), ops)
    }

    /// Applies free text edits of `who` (`edit_text`) to the current state.
    pub fn apply_text(&mut self, who: &Actor, edits: TextEdits) -> Result<Outcome, Diagnostic> {
        self.submit_text(Submission::of(who), edits)
    }

    /// What `ops` would do.
    pub fn check(&self, ops: &[Operation]) -> Result<CheckReport, Diagnostic> {
        let report = check_transaction(&*self.readable()?, ops).map_err(|d| self.explain(d))?;
        self.refuse_frozen(&report.edits)?;
        Ok(report)
    }

    /// The project with `edits`, which `by` made against `base`, on its texts as they are now. Nothing changes; what `by` may
    /// not even propose is refused as the change itself would be.
    pub(crate) fn with_text(
        &self,
        by: &Actor,
        edits: &TextEdits,
        base: Revision,
    ) -> Result<Project, Diagnostic> {
        let ops: Vec<TransactionOp> = edits
            .to_protocol()
            .into_iter()
            .map(TransactionOp::EditText)
            .collect();
        let groups = rights::groups_of(&ops);
        let act = Act::Change(&groups);
        rights::admit(by, act)?;
        self.check_base(base)?;
        let (current, merged) = self.rebase(edits, base, Prefer::Theirs)?;
        rights::judge(by, act, &current, &merged.files)?;
        self.project.with_edits(&difference(&current, &merged.files)?)
    }
    /// Submits a transaction of operations.
    pub fn submit(&mut self, submission: Submission, ops: &[Operation]) -> Result<Outcome, Diagnostic> {
        self.submit_noted(submission, ops).map(|(outcome, _)| outcome)
    }

    /// [`Session::submit`], with what the operations have to say besides ([`CheckReport::notes`]).
    pub fn submit_noted(
        &mut self,
        submission: Submission,
        ops: &[Operation],
    ) -> Result<(Outcome, Vec<Report>), Diagnostic> {
        self.know(&submission.by);
        let groups = ops.iter().map(Operation::group).collect();
        let act = Act::Change(&groups);
        rights::admit(&submission.by, act)?;
        let base = submission.base.unwrap_or(self.revision);
        self.check_base(base)?;
        let renames = self.renamed_since(base);
        let followed = (!renames.is_empty()).then(|| renamed::follow(ops, &renames));
        let ops = followed.as_deref().unwrap_or(ops);
        let (edits, after, notes) = apply_built(&*self.readable()?, ops).map_err(|d| self.explain(d))?;
        // Their places are those of the texts now.
        let notes = report_all(&notes, &Sources::collect(self.project.world(), &notes));
        self.refuse_frozen(&edits)?;
        let conflicts = self.collisions(&submission.by.id, &edits, base);
        let transaction = Transaction {
            author: submission.by.id.clone(),
            base,
            ops: ops.iter().cloned().map(TransactionOp::Operation).collect(),
            state: TransactionState::Proposed,
            intent: submission.intent,
        };
        let current = self.files(&paths(&edits), self.revision);
        let target = changed(&current, &edits)?;
        let verdict = rights::judge(&submission.by, act, &current, &target)?;
        if edits.is_empty() {
            return Ok((Outcome::Unchanged, notes));
        }
        let outcome = match verdict {
            Verdict::Commit(permit) if !submission.propose && conflicts.is_empty() => {
                let cause = Cause::Operation {
                    by: submission.by.id.0.clone(),
                    names: ops.iter().map(|op| op.name().to_owned()).collect(),
                };
                let outcome = self.record(&submission.by.id, transaction, cause, edits, permit)?;
                // The state is the one the operations were checked in.
                self.project.set_built(after.built().cloned());
                Ok(outcome)
            }
            verdict => {
                let reason = why(&conflicts, submission.propose, &verdict);
                self.propose_for(&submission.by, transaction, reason, conflicts, (current, target))
            }
        };
        outcome.map(|outcome| (outcome, notes))
    }

    /// Submits free text edits, against the texts of the submission's base.
    pub fn submit_text(&mut self, submission: Submission, edits: TextEdits) -> Result<Outcome, Diagnostic> {
        self.know(&submission.by);
        let base = submission.base.unwrap_or(self.revision);
        let transaction = Transaction {
            author: submission.by.id.clone(),
            base,
            ops: edits
                .to_protocol()
                .into_iter()
                .map(TransactionOp::EditText)
                .collect(),
            state: TransactionState::Proposed,
            intent: submission.intent,
        };
        let groups = rights::groups_of(&transaction.ops);
        let act = Act::Change(&groups);
        rights::admit(&submission.by, act)?;
        self.check_base(base)?;
        let cause = Cause::Text {
            by: submission.by.id.0.clone(),
        };
        if submission.live && !submission.propose {
            let mut edits = edits.clone();
            for entry in self.since(base) {
                edits = edits.rebase(&entry.edits).ok_or_else(|| {
                    stale("the changes overlap changes made since; resubscribe and redo them".to_owned())
                })?;
            }
            let current = self.files(&paths(&edits), self.revision);
            let target = changed(&current, &edits)?;
            // Who may only propose has no use for typing: it goes the way of any other text change.
            if let Verdict::Commit(permit) = rights::judge(&submission.by, act, &current, &target)? {
                return self.record(&submission.by.id, transaction, cause, edits, permit);
            }
        }
        let (current, merged) = self.rebase(&edits, base, Prefer::Ours)?;
        let conflicts = conflicts(merged.conflicts);
        let target = if conflicts.is_empty() {
            merged.files
        } else {
            self.rebase(&edits, base, Prefer::Theirs)?.1.files
        };
        let verdict = rights::judge(&submission.by, act, &current, &target)?;
        if current == target {
            return Ok(Outcome::Unchanged);
        }
        match verdict {
            Verdict::Commit(permit) if !submission.propose && conflicts.is_empty() => {
                let edits = difference(&current, &target)?;
                self.record(&submission.by.id, transaction, cause, edits, permit)
            }
            verdict => {
                let reason = why(&conflicts, submission.propose, &verdict);
                self.propose_for(&submission.by, transaction, reason, conflicts, (current, target))
            }
        }
    }

    fn check_base(&self, base: Revision) -> Result<(), Diagnostic> {
        if base > self.revision {
            return Err(stale(format!(
                "revision {} is in the future (the session is at {})",
                base.0, self.revision.0
            )));
        }
        let kept = self.entries.front().map_or(self.revision.next(), |e| e.revision);
        if base < self.revision && kept > base.next() {
            return Err(stale(format!("revision {} is too old to edit against", base.0)));
        }
        Ok(())
    }

    fn refuse_frozen(&self, edits: &TextEdits) -> Result<(), Diagnostic> {
        match edits.files.iter().find(|f| self.is_frozen(&f.path)) {
            Some(file) => Err(frozen(&file.path)),
            None => Ok(()),
        }
    }

    /// The project as operations read it: files that do not parse as they were when they last did.
    fn readable(&self) -> Result<Cow<'_, Project>, Diagnostic> {
        if self.readable.is_empty() {
            return Ok(Cow::Borrowed(&self.project));
        }
        self.project.with_texts(&self.readable).map(Cow::Owned)
    }

    /// Without a text of the root that ever parsed, a path that is not found says nothing about the path.
    fn explain(&self, refusal: Diagnostic) -> Diagnostic {
        let root = self.project.root();
        if refusal.code == codes::UNKNOWN_PATH && !self.readable.contains_key(root) && self.is_frozen(root) {
            frozen(root)
        } else {
            refusal
        }
    }

    /// Where `edits` (of the current texts) change a property someone else changed after `base`.
    fn collisions(&self, by: &ParticipantId, edits: &TextEdits, base: Revision) -> Vec<PropertyConflict> {
        let touched = paths(edits);
        let since: Vec<&Entry> = self
            .since(base)
            .filter(|e| {
                e.transaction.author != *by && e.edits.files.iter().any(|f| touched.contains(&f.path))
            })
            .collect();
        if since.is_empty() {
            return Vec::new();
        }
        let current = self.files(&touched, self.revision);
        let Ok(after) = changed(&current, edits) else {
            return Vec::new();
        };
        let mine = merge::changes(&current, &after);
        let mut out = Vec::new();
        for entry in since {
            // Both with the names of now, as `mine`: a rename changes no property, and one renamed since is the same.
            let was = |revision: Revision| {
                let files = self.files(&touched, revision);
                merge::with_renames(MAIN, &files, &self.renamed_since(revision))
            };
            let before = was(Revision(entry.revision.0.saturating_sub(1)));
            let theirs = merge::changes(&before, &was(entry.revision));
            for other in &theirs {
                out.extend(
                    mine.iter()
                        .filter(|c| c.collides(other))
                        .map(|c| PropertyConflict {
                            file: c.file.clone(),
                            path: c.path.clone(),
                            property: c.property.clone(),
                            base: other.before.clone(),
                            current: other.after.clone(),
                            proposed: c.after.clone(),
                        }),
                );
            }
        }
        out
    }

    /// Commits `edits` of the current texts as a step `owner` can undo.
    fn record(
        &mut self,
        owner: &ParticipantId,
        transaction: Transaction,
        cause: Cause,
        edits: TextEdits,
        permit: Permit,
    ) -> Result<Outcome, Diagnostic> {
        if edits.is_empty() {
            return Ok(Outcome::Unchanged);
        }
        let revision = self.commit(transaction, cause, edits, permit)?;
        self.undo.entry(owner.clone()).or_default().push(revision);
        self.redo.remove(owner);
        self.follow();
        Ok(Outcome::Committed(revision))
    }

    fn commit(
        &mut self,
        mut transaction: Transaction,
        cause: Cause,
        edits: TextEdits,
        permit: Permit,
    ) -> Result<Revision, Diagnostic> {
        let project = &self.project;
        let inverse = edits.inverse(&|p| project.text(p))?;
        let before: Vec<(VPath, Option<String>)> = edits
            .files
            .iter()
            .map(|f| (f.path.clone(), project.text(&f.path)))
            .collect();
        self.project.apply(&edits)?;
        let (mut old, mut new) = (Files::new(), Files::new());
        for (path, before) in before {
            if !self.is_frozen(&path) {
                // A name typed letter by letter was renamed since the file parsed last.
                let before = self.readable.remove(&path).or(before);
                let name = path.to_string();
                old.extend(before.map(|text| (name.clone(), Arc::from(text))));
                new.extend(self.project.text(&path).map(|text| (name, Arc::from(text))));
            } else if let Some(text) = before.filter(|t| merge::parses(&path.to_string(), t)) {
                self.readable.insert(path, text);
            }
        }
        self.revision = self.revision.next();
        transaction.state = TransactionState::Committed;
        self.entries.push_back(Entry {
            revision: self.revision,
            transaction,
            cause,
            edits,
            inverse,
            renames: merge::renames(&old, &new),
            permit,
        });
        while self.entries.len() > HISTORY {
            self.entries.pop_front();
        }
        Ok(self.revision)
    }

    // ---- past states -----------------------------------------------------------------------------------------------

    /// The texts of `paths` at `revision`.
    fn files(&self, paths: &BTreeSet<VPath>, revision: Revision) -> Files {
        let mut texts: BTreeMap<&VPath, Option<String>> =
            paths.iter().map(|p| (p, self.project.text(p))).collect();
        for entry in self.since(revision).rev() {
            for file in &entry.inverse.files {
                if let Some(text) = texts.get_mut(&file.path) {
                    *text = match &file.change {
                        FileChange::Edit(edits) => text
                            .as_deref()
                            .and_then(|t| zap_base::diag::edits::apply(t, edits)),
                        FileChange::Create(text) => Some(text.clone()),
                        FileChange::Delete(_) => None,
                    };
                }
            }
        }
        texts
            .into_iter()
            .filter_map(|(p, t)| Some((p.to_string(), Arc::from(t?))))
            .collect()
    }

    /// `edits` of the texts at `base`, merged with everything since; also the current texts it was merged with. All
    /// files changed since take part, because a rename in one reaches the others.
    fn rebase(
        &self,
        edits: &TextEdits,
        base: Revision,
        prefer: Prefer,
    ) -> Result<(Files, Merged), Diagnostic> {
        let mut touched = paths(edits);
        touched.extend(
            self.since(base)
                .flat_map(|e| e.edits.files.iter().map(|f| f.path.clone())),
        );
        let old = self.files(&touched, base);
        let theirs = changed(&old, edits)?;
        let current = self.files(&touched, self.revision);
        let merged = self.merge(Some(base), [&old, &current, &theirs], prefer);
        Ok((current, merged))
    }

    /// Merges `theirs` into `ours`, the current texts, both made of `base`: the texts of revision `since`, if of any.
    fn merge(&self, since: Option<Revision>, versions: [&Files; 3], prefer: Prefer) -> Merged {
        // Not from the middle of a history whose beginning is gone.
        let since = since.filter(|since| self.check_base(*since).is_ok());
        let renames = since.map_or_else(Vec::new, |since| self.renamed_since(since));
        merge::merge_after(MAIN, &renames, versions, prefer)
    }

    /// What was renamed after `base`, each from its name then to that of now.
    fn renamed_since(&self, base: Revision) -> Vec<Rename> {
        let mut renames = Vec::new();
        for entry in self.since(base) {
            Rename::follow(&mut renames, &entry.renames);
        }
        renames
    }
    /// The current texts of the files `like` or `and` have.
    fn current(&self, like: &Files, and: &Files) -> Files {
        let paths = like
            .keys()
            .chain(and.keys())
            .filter_map(|p| VPath::new(p).ok())
            .collect();
        self.files(&paths, self.revision)
    }

    // ---- the file system -------------------------------------------------------------------------------------------

    /// Takes in what the file system has, as one transaction of `by` (`disk` or `git`).
    pub fn take_in(&mut self, by: &Actor, taken: Vec<Taken>) -> Result<(), Diagnostic> {
        let git = by.id.0 == ParticipantId::GIT;
        let files = |text: &dyn Fn(&Taken) -> Option<String>| -> Files {
            taken
                .iter()
                .filter_map(|t| Some((t.path.to_string(), Arc::from(text(t)?))))
                .collect()
        };
        let mut base = files(&|t| t.agreed.clone());
        let theirs = files(&|t| t.text.clone());
        let ours = files(&|t| self.project.text(&t.path));
        let since = taken.iter().map(|t| t.since).min();
        let mut waiting = Vec::new();
        for file in &taken {
            let path = file.path.to_string();
            let broken = file.text.as_ref().is_some_and(|text| !merge::parses(&path, text));
            if broken && ours.get(&path) != base.get(&path) {
                // Nothing can be merged into it: its text stands, and what was pending on it waits.
                waiting.extend(self.pending(file));
                match ours.get(&path) {
                    Some(text) => base.insert(path, text.clone()),
                    None => base.remove(&path),
                };
            }
        }
        let merged = self.merge(since, [&base, &ours, &theirs], Prefer::Ours);
        let edits = difference(&ours, &merged.files)?;
        let transaction = Transaction {
            author: by.id.clone(),
            base: since.unwrap_or(self.revision),
            ops: edits
                .to_protocol()
                .into_iter()
                .map(TransactionOp::EditText)
                .collect(),
            state: TransactionState::Proposed,
            intent: None,
        };
        let groups = rights::groups_of(&transaction.ops);
        let verdict = rights::judge(by, Act::Change(&groups), &ours, &merged.files)?;
        let cause = if git { Cause::Git } else { Cause::Disk };
        let refused = (!merged.conflicts.is_empty())
            .then(|| self.merge(since, [&base, &ours, &theirs], Prefer::Theirs).files);
        if let Verdict::Commit(permit) = verdict
            && !edits.is_empty()
        {
            self.commit(transaction.clone(), cause, edits, permit)?;
        }
        if let Some(target) = refused {
            let ops = difference(&merged.files, &target)?
                .to_protocol()
                .into_iter()
                .map(TransactionOp::EditText)
                .collect();
            let transaction = Transaction { ops, ..transaction };
            let conflicts = conflicts(merged.conflicts);
            self.propose(
                transaction,
                ProposalReason::Conflict,
                conflicts,
                merged.files,
                target,
            );
        }
        for (transaction, permit, wish) in waiting {
            let id = self.next_id();
            self.open(
                id,
                transaction,
                ProposalReason::Unparseable,
                Vec::new(),
                wish,
                Some(permit),
            );
        }
        if git {
            self.undo.clear();
            self.redo.clear();
            self.keep_rebasing();
            self.mark_committed();
        }
        self.follow();
        Ok(())
    }

    /// What was changed in `file` since the file system had it, one part per run of transactions of one author.
    /// What was changed in `file` since the file system had it, one part per run of transactions of one author, each
    /// with the permit it was committed with.
    fn pending(&self, file: &Taken) -> Vec<(Transaction, Permit, Wish)> {
        let only = BTreeSet::from([file.path.clone()]);
        let mut runs: Vec<(Transaction, Permit, Revision, Revision)> = Vec::new();
        for entry in self.since(file.since) {
            if entry.edits.file(&file.path).is_none() {
                continue;
            }
            match runs.last_mut() {
                Some((transaction, _, _, end)) if transaction.author == entry.transaction.author => {
                    transaction.ops.extend(entry.transaction.ops.iter().cloned());
                    *end = entry.revision;
                }
                _ => runs.push((
                    entry.transaction.clone(),
                    entry.permit.clone(),
                    Revision(entry.revision.0.saturating_sub(1)),
                    entry.revision,
                )),
            }
        }
        runs.into_iter()
            .map(|(transaction, permit, from, to)| {
                let wish = Wish {
                    base: self.files(&only, from),
                    target: self.files(&only, to),
                    since: Some(from),
                };
                (transaction, permit, wish)
            })
            .collect()
    }

    // ---- proposals -------------------------------------------------------------------------------------------------

    fn next_id(&mut self) -> ProposalId {
        let id = ProposalId(self.next_proposal);
        self.next_proposal += 1;
        id
    }

    fn propose(
        &mut self,
        transaction: Transaction,
        reason: ProposalReason,
        conflicts: Vec<PropertyConflict>,
        base: Files,
        target: Files,
    ) -> Outcome {
        let id = self.next_id();
        let wish = Wish {
            base,
            target,
            since: Some(self.revision),
        };
        self.open(id, transaction, reason, conflicts, wish, None);
        Outcome::Proposed(id)
    }

    /// [`Session::propose`] for `by`, who asked for the change.
    fn propose_for(
        &mut self,
        by: &Actor,
        transaction: Transaction,
        reason: ProposalReason,
        conflicts: Vec<PropertyConflict>,
        (base, target): (Files, Files),
    ) -> Result<Outcome, Diagnostic> {
        let open = self.proposals.values().filter(|p| p.transaction.author == by.id);
        if !by.kind.is_human() && open.count() >= OPEN {
            return Err(Diagnostic::error(
                codes::TOO_MANY_PROPOSALS,
                Span::DETACHED,
                format!(
                    "`{}` has {OPEN} open proposals; withdraw some or wait for a decision",
                    by.id
                ),
            ));
        }
        Ok(self.propose(transaction, reason, conflicts, base, target))
    }

    /// Proposes for `by`, who may, that the project gets a part of a library; the same proposal once more is the one that is
    /// open.
    pub fn propose_part(&mut self, by: &Actor, part: PartAddition) -> Result<Outcome, Diagnostic> {
        self.know(by);
        let intent = format!("take {} from {} into the project", part.id, part.source);
        let ops = vec![TransactionOp::AddPart(part)];
        let same = |p: &Open| p.transaction.author == by.id && p.transaction.ops == ops;
        if let Some((id, _)) = self.proposals.iter().find(|(_, open)| same(open)) {
            return Ok(Outcome::Proposed(*id));
        }
        let transaction = Transaction {
            author: by.id.clone(),
            base: self.revision,
            ops,
            state: TransactionState::Proposed,
            intent: Some(intent),
        };
        let nothing = (Files::new(), Files::new());
        self.propose_for(by, transaction, ProposalReason::Rights, Vec::new(), nothing)
    }

    /// The part that the proposal `id` is about, which only the adapter can make part of the project.
    pub fn proposed_part(&self, id: ProposalId) -> Option<&PartAddition> {
        part_of(&self.proposals.get(&id)?.transaction)
    }

    /// The project has the part `id` of the library `source` now: whoever proposed it has what they wanted.
    pub fn part_taken(&mut self, source: &str, id: &str) {
        self.proposals.retain(|_, open| {
            part_of(&open.transaction)
                .is_none_or(|part| (part.source.as_str(), part.id.as_str()) != (source, id))
        });
    }

    /// Puts a proposal of `target` instead of `base` under `id`, in place of the one there.
    fn open(
        &mut self,
        id: ProposalId,
        mut transaction: Transaction,
        reason: ProposalReason,
        conflicts: Vec<PropertyConflict>,
        Wish { base, target, since }: Wish,
        permit: Option<Permit>,
    ) {
        transaction.state = TransactionState::Proposed;
        let against = self.current(&base, &target);
        let after = self
            .merge(since, [&base, &against, &target], Prefer::Theirs)
            .files;
        self.stamps += 1;
        let kind = self.kinds.get(&transaction.author).copied();
        let changes = match part_of(&transaction) {
            Some(part) => part.changes(),
            None => self.property_changes(&against, &after),
        };
        self.proposals.insert(
            id,
            Open {
                transaction,
                reason,
                conflicts,
                base,
                target,
                since,
                changes,
                against,
                permit,
                // Only the file system proposes without having said what it is.
                kind: kind.unwrap_or(ParticipantKind::Disk),
                stamp: self.stamps,
            },
        );
    }

    /// Makes what `by` has in a working tree of its own its one proposal, in place of `standing`: the change from `base`
    /// to `target`. `None` when the state has it already.
    pub fn stand(
        &mut self,
        by: &Actor,
        standing: Option<ProposalId>,
        base: Files,
        target: Files,
    ) -> Result<Option<ProposalId>, Diagnostic> {
        self.know(by);
        let ops: Vec<TransactionOp> = difference(&base, &target)?
            .to_protocol()
            .into_iter()
            .map(TransactionOp::EditText)
            .collect();
        let current = self.current(&base, &target);
        let after = self.merge(None, [&base, &current, &target], Prefer::Theirs).files;
        // Whatever the verdict is, a working tree of an agent only proposes.
        rights::judge(by, Act::Change(&rights::groups_of(&ops)), &current, &after)?;
        if after == current {
            if let Some(id) = standing {
                self.proposals.remove(&id);
            }
            return Ok(None);
        }
        let conflicts = conflicts(
            self.merge(None, [&base, &current, &target], Prefer::Ours)
                .conflicts,
        );
        let transaction = Transaction {
            author: by.id.clone(),
            base: self.revision,
            ops,
            state: TransactionState::Proposed,
            intent: None,
        };
        let reason = if conflicts.is_empty() {
            ProposalReason::Rights
        } else {
            ProposalReason::Conflict
        };
        let id = standing
            .filter(|id| self.proposals.contains_key(id))
            .unwrap_or_else(|| self.next_id());
        let wish = Wish {
            base,
            target,
            since: None,
        };
        self.open(id, transaction, reason, conflicts, wish, None);
        Ok(Some(id))
    }

    /// Numbers that change when a proposal comes, changes or goes.
    pub fn stamps(&self) -> impl Iterator<Item = (ProposalId, u64)> {
        self.proposals.iter().map(|(id, open)| (*id, open.stamp))
    }

    /// The open proposals for the adapter to keep, without those in `but`.
    pub fn keep(&self, but: &BTreeSet<ProposalId>) -> Vec<KeptProposal> {
        self.proposals
            .iter()
            .filter(|(id, _)| !but.contains(id))
            .map(|(id, open)| KeptProposal {
                id: *id,
                kind: open.kind,
                transaction: open.transaction.clone(),
                reason: open.reason,
                conflicts: open.conflicts.clone(),
                base: open.base.clone(),
                target: open.target.clone(),
            })
            .collect()
    }

    /// Opens the proposals of an earlier run again, under their numbers. What the files have by now is left out. One
    /// that waited for its file to parse is a person's to decide now: the leave to commit it ended with the server.
    pub fn restore(&mut self, kept: Vec<KeptProposal>) {
        for proposal in kept {
            let KeptProposal {
                id,
                kind,
                mut transaction,
                reason,
                conflicts,
                base,
                target,
            } = proposal;
            self.next_proposal = self.next_proposal.max(id.0.saturating_add(1));
            let is_there = part_of(&transaction).is_none() && self.has(&base, &target);
            if self.proposals.contains_key(&id) || is_there {
                continue;
            }
            // Its revision was one of a journal that is gone.
            transaction.base = self.revision;
            if matches!(kind, ParticipantKind::Human | ParticipantKind::Agent) {
                self.kinds.insert(transaction.author.clone(), kind);
            }
            let wish = Wish {
                base,
                target,
                since: None,
            };
            self.open(id, transaction, reason, conflicts, wish, None);
        }
    }

    /// Drops a proposal its author has nothing of any more.
    pub fn withdraw(&mut self, id: ProposalId) {
        self.proposals.remove(&id);
    }

    /// Whether the state has what makes `target` of `base`.
    pub fn has(&self, base: &Files, target: &Files) -> bool {
        let current = self.current(base, target);
        self.merge(None, [base, &current, target], Prefer::Theirs).files == current
    }

    /// The open proposals, oldest first, with what each would change now.
    pub fn proposals(&self) -> Vec<Proposal> {
        self.proposals
            .iter()
            .map(|(id, open)| Proposal {
                id: *id,
                transaction: open.transaction.clone(),
                reason: open.reason,
                conflicts: open.conflicts.clone(),
                changes: open.changes.clone(),
            })
            .collect()
    }

    fn property_changes(&self, before: &Files, after: &Files) -> Vec<PropertyChange> {
        merge::changes(before, after)
            .into_iter()
            .map(|c| PropertyChange {
                file: c.file,
                path: c.path,
                property: c.property,
                before: c.before,
                after: c.after,
            })
            .collect()
    }

    /// The author of an open proposal.
    pub fn proposed_by(&self, id: ProposalId) -> Option<&ParticipantId> {
        self.proposals.get(&id).map(|p| &p.transaction.author)
    }

    /// Commits a proposal as its author's transaction, a step `who` can undo. Where the state changed since, the
    /// proposal wins: `who` has seen what it changes.
    pub fn accept(&mut self, who: &Actor, id: ProposalId) -> Result<Outcome, Diagnostic> {
        // Who may not decide does not learn which proposals there are.
        rights::admit(who, Act::Accept(&BTreeSet::new()))?;
        // The files of a part are not of the journal: [`Session::proposed_part`].
        let open = self
            .proposals
            .get(&id)
            .filter(|open| part_of(&open.transaction).is_none());
        let open = open.ok_or_else(|| unknown(id))?;
        let current = self.current(&open.base, &open.target);
        let broken = current
            .iter()
            .find(|(path, text)| !merge::parses(path, text))
            .and_then(|(path, _)| VPath::new(path).ok());
        if let Some(path) = broken {
            return Err(frozen(&path));
        }
        let merged = self.merge(open.since, [&open.base, &current, &open.target], Prefer::Theirs);
        let edits = difference(&current, &merged.files)?;
        let transaction = open.transaction.clone();
        let groups = rights::groups_of(&transaction.ops);
        let Verdict::Commit(permit) = rights::judge(who, Act::Accept(&groups), &current, &merged.files)?
        else {
            return Err(unknown(id));
        };
        let cause = Cause::Accept {
            by: who.id.0.clone(),
            author: transaction.author.0.clone(),
        };
        let outcome = self.record(&who.id, transaction, cause, edits, permit)?;
        self.proposals.remove(&id);
        Ok(outcome)
    }

    /// Drops a proposal; its transaction comes back as rejected.
    pub fn reject(&mut self, who: &Actor, id: ProposalId) -> Result<Transaction, Diagnostic> {
        let author = self.proposals.get(&id).map(|p| &p.transaction.author);
        rights::admit(
            who,
            Act::Reject {
                own: author.is_none_or(|a| *a == who.id),
            },
        )?;
        let mut open = self.proposals.remove(&id).ok_or_else(|| unknown(id))?;
        open.transaction.state = TransactionState::Rejected;
        Ok(open.transaction)
    }

    /// Drops the proposals the state moved away from.
    fn keep_rebasing(&mut self) {
        let kept: BTreeSet<ProposalId> = self
            .proposals
            .iter()
            .filter(|(_, open)| {
                let current = self.current(&open.base, &open.target);
                self.merge(open.since, [&open.base, &current, &open.target], Prefer::Ours)
                    .conflicts
                    .is_empty()
            })
            .map(|(id, _)| *id)
            .collect();
        self.proposals.retain(|id, _| kept.contains(id));
    }

    /// After a change: proposals whose wish came true are superseded, and those that waited for a file to parse
    /// commit once it does.
    fn follow(&mut self) {
        let ids: Vec<ProposalId> = self.proposals.keys().copied().collect();
        for id in ids {
            let Some(open) = self.proposals.get(&id) else {
                continue;
            };
            let current = self.current(&open.base, &open.target);
            if current == open.against {
                continue;
            }
            let after = self
                .merge(open.since, [&open.base, &current, &open.target], Prefer::Theirs)
                .files;
            if after == current {
                self.proposals.remove(&id);
                continue;
            }
            let changes = self.property_changes(&current, &after);
            if let Some(open) = self.proposals.get_mut(&id) {
                open.changes = changes;
                open.against = current.clone();
            }
            let Some(open) = self.proposals.get(&id) else {
                continue;
            };
            let parse = |files: &Files| files.iter().all(|(p, t)| merge::parses(p, t));
            let Some(permit) = open.permit.clone() else {
                continue;
            };
            if open.reason != ProposalReason::Unparseable || !parse(&current) || !parse(&open.target) {
                continue;
            }
            let merged = self.merge(open.since, [&open.base, &current, &open.target], Prefer::Ours);
            if merged.conflicts.is_empty() {
                let (transaction, author) = (open.transaction.clone(), open.transaction.author.clone());
                let cause = Cause::Text { by: author.0.clone() };
                self.proposals.remove(&id);
                // The texts are the ones just merged: the edits fit.
                if let Ok(edits) = difference(&current, &merged.files) {
                    let _ = self.record(&author, transaction, cause, edits, permit);
                }
            } else if let Some(open) = self.proposals.get_mut(&id) {
                open.reason = ProposalReason::Conflict;
                open.conflicts = conflicts(merged.conflicts);
            }
        }
    }

    // ---- undo ------------------------------------------------------------------------------------------------------

    /// Undoes the last transaction of `who`. When someone else changed the same property since, the undo becomes a
    /// proposal.
    pub fn undo(&mut self, who: &Actor) -> Result<Outcome, Diagnostic> {
        self.step(who, true)
    }

    /// Redoes the last undone transaction of `who`.
    pub fn redo(&mut self, who: &Actor) -> Result<Outcome, Diagnostic> {
        self.step(who, false)
    }

    fn step(&mut self, who: &Actor, undo: bool) -> Result<Outcome, Diagnostic> {
        self.know(who);
        rights::admit(who, Act::Change(&BTreeSet::new()))?;
        let id = &who.id;
        let (from, empty, verb) = if undo {
            (&self.undo, codes::NOTHING_TO_UNDO, "undo")
        } else {
            (&self.redo, codes::NOTHING_TO_REDO, "redo")
        };
        let last = from.get(id).and_then(|steps| steps.last()).copied();
        let entry = last.and_then(|revision| self.entries.iter().find(|e| e.revision == revision));
        let Some(entry) = entry.cloned() else {
            return Err(Diagnostic::error(
                empty,
                Span::DETACHED,
                format!("`{id}` has nothing to {verb}"),
            ));
        };
        let (current, merged) = self.rebase(&entry.inverse, entry.revision, Prefer::Ours)?;
        let conflicts = conflicts(merged.conflicts);
        let target = if conflicts.is_empty() {
            merged.files
        } else {
            self.rebase(&entry.inverse, entry.revision, Prefer::Theirs)?
                .1
                .files
        };
        let groups = rights::groups_of(&entry.transaction.ops);
        let verdict = rights::judge(who, Act::Change(&groups), &current, &target)?;
        let from = if undo { &mut self.undo } else { &mut self.redo };
        from.entry(id.clone()).or_default().pop();
        let transaction = Transaction {
            author: id.clone(),
            base: entry.revision,
            ops: entry
                .inverse
                .to_protocol()
                .into_iter()
                .map(TransactionOp::EditText)
                .collect(),
            state: TransactionState::Proposed,
            intent: Some(format!("{verb} {}", describe(&entry.transaction))),
        };
        if current == target {
            return Ok(Outcome::Unchanged);
        }
        let permit = match verdict {
            Verdict::Commit(permit) if conflicts.is_empty() => permit,
            verdict => {
                let reason = match verdict {
                    Verdict::Commit(_) => ProposalReason::Undo,
                    Verdict::Propose => ProposalReason::Rights,
                };
                return self.propose_for(who, transaction, reason, conflicts, (current, target));
            }
        };
        let edits = difference(&current, &target)?;
        let by = id.0.clone();
        let cause = if undo {
            Cause::Undo { by }
        } else {
            Cause::Redo { by }
        };
        let revision = self.commit(transaction, cause, edits, permit)?;
        let to = if undo { &mut self.redo } else { &mut self.undo };
        to.entry(id.clone()).or_default().push(revision);
        self.follow();
        Ok(Outcome::Committed(revision))
    }
}

/// Why something was proposed and not committed.
fn why(conflicts: &[PropertyConflict], asked: bool, verdict: &Verdict) -> ProposalReason {
    match verdict {
        _ if !conflicts.is_empty() => ProposalReason::Conflict,
        Verdict::Commit(_) if asked => ProposalReason::Requested,
        _ => ProposalReason::Rights,
    }
}

/// A transaction in a few words, for the history.
fn describe(transaction: &Transaction) -> String {
    if let Some(intent) = &transaction.intent {
        return intent.clone();
    }
    let mut names: Vec<&str> = transaction
        .ops
        .iter()
        .map(|op| match op {
            TransactionOp::Operation(op) => op.name(),
            TransactionOp::EditText(_) => "edit_text",
            TransactionOp::AddPart(_) => "add_part",
        })
        .collect();
    names.dedup();
    names.join(", ")
}

fn paths(edits: &TextEdits) -> BTreeSet<VPath> {
    edits.files.iter().map(|f| f.path.clone()).collect()
}

/// `files` with `edits` applied.
fn changed(files: &Files, edits: &TextEdits) -> Result<Files, Diagnostic> {
    let mut out = files.clone();
    for file in &edits.files {
        let path = file.path.to_string();
        let misfit = || {
            Diagnostic::error(
                codes::EDIT_CONFLICT,
                Span::DETACHED,
                format!("the edits of `{path}` do not fit its text"),
            )
        };
        let text = match &file.change {
            FileChange::Edit(edits) => files
                .get(&path)
                .and_then(|t| zap_base::diag::edits::apply(t, edits))
                .ok_or_else(misfit)?,
            FileChange::Create(_) if files.contains_key(&path) => return Err(misfit()),
            FileChange::Create(text) => text.clone(),
            FileChange::Delete(_) => {
                out.remove(&path);
                continue;
            }
        };
        out.insert(path, Arc::from(text));
    }
    Ok(out)
}

/// The edits that turn `from` into `to`.
fn difference(from: &Files, to: &Files) -> Result<TextEdits, Diagnostic> {
    let mut out = TextEdits::new();
    let paths: BTreeSet<&String> = from.keys().chain(to.keys()).collect();
    for path in paths {
        let vpath = crate::ops::project::path(path)?;
        let change = match (from.get(path), to.get(path)) {
            (Some(a), Some(b)) if a == b => continue,
            (Some(a), Some(b)) => FileChange::Edit(merge::edits(a, b)),
            (None, Some(b)) => FileChange::Create(b.to_string()),
            (Some(a), None) => FileChange::Delete(a.to_string()),
            (None, None) => continue,
        };
        out.files.push(FileEdit { path: vpath, change });
    }
    out.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn conflicts(found: Vec<Conflict>) -> Vec<PropertyConflict> {
    found
        .into_iter()
        .map(|c| PropertyConflict {
            file: c.file,
            path: c.path,
            property: c.property,
            base: c.base,
            current: c.ours,
            proposed: c.theirs,
        })
        .collect()
}

fn stale(message: String) -> Diagnostic {
    Diagnostic::error(codes::STALE, Span::DETACHED, message)
}

fn frozen(path: &VPath) -> Diagnostic {
    Diagnostic::error(
        codes::FROZEN,
        Span::DETACHED,
        format!("`{path}` does not parse at the moment; only text edits apply to it until it does"),
    )
    .with_path(path.to_string())
}

fn unknown(id: ProposalId) -> Diagnostic {
    Diagnostic::error(
        codes::UNKNOWN_PROPOSAL,
        Span::DETACHED,
        format!("there is no open proposal {}", id.0),
    )
}
