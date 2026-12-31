//! Transactions and proposals (docs 12, "Transactions and the journal"): every change of a session, whoever makes it.

use serde::{Deserialize, Serialize};

use crate::op::Operation;
use crate::{FileChange, Revision};

/// Who takes part in a session: a person or an agent by the name it joined with, the file system, Git, a command.
/// Transactions, undo histories and proposals name their author by it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParticipantId(pub String);

impl ParticipantId {
    /// The file system of the session's working tree: whoever writes the files there.
    pub const DISK: &'static str = "disk";
    /// A change of `HEAD`: checkout, reset, pull.
    pub const GIT: &'static str = "git";
    /// A `zap` command attached to the session.
    pub const CLI: &'static str = "cli";
    /// The solvers that run by themselves once a change has settled.
    pub const SOLVER: &'static str = "solver";

    pub fn new(name: impl Into<String>) -> ParticipantId {
        ParticipantId(name.into())
    }

    pub fn disk() -> ParticipantId {
        ParticipantId::new(ParticipantId::DISK)
    }

    pub fn git() -> ParticipantId {
        ParticipantId::new(ParticipantId::GIT)
    }

    /// Whether `name` stands for one of the participants that are no person and no agent.
    pub fn is_reserved(name: &str) -> bool {
        [
            ParticipantId::DISK,
            ParticipantId::GIT,
            ParticipantId::CLI,
            ParticipantId::SOLVER,
        ]
        .contains(&name)
    }
}

impl std::fmt::Display for ParticipantId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A bundle of changes of one author: committed or refused as a whole, one step in the history, one undo step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub author: ParticipantId,
    /// The revision it was made against.
    pub base: Revision,
    pub ops: Vec<TransactionOp>,
    pub state: TransactionState,
    /// "add decoupling cap": the entry in the history and the suggested commit message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionOp {
    Operation(Operation),
    EditText(FileChange),
    /// [`crate::Request::AddPart`] of somebody who may only propose.
    AddPart(PartAddition),
}

/// A part of a library that the project is to have. The files are made when somebody accepts it, from the library as it is
/// then; these are those it would write now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartAddition {
    /// The library (`kicad`).
    pub source: String,
    /// The part in it (`Regulator_Linear:AP2112K-3.3`).
    pub id: String,
    /// The entry the manifest gets under `[dependencies]`, where the project does not depend on the library yet
    /// (`{ path = "lib/kicad" }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency: Option<String>,
    /// The files that come or change, project-relative.
    pub files: Vec<String>,
}

impl PartAddition {
    /// What accepting it changes, the dependency first.
    pub fn changes(&self) -> Vec<PropertyChange> {
        let new = |file: &str, path: String, after: String| PropertyChange {
            file: file.to_owned(),
            path,
            property: String::new(),
            before: None,
            after: Some(after),
        };
        let dependency = self
            .dependency
            .iter()
            .map(|entry| new("zap.toml", format!("dependencies.{}", self.source), entry.clone()));
        let files = self
            .files
            .iter()
            .map(|file| new(file, String::new(), self.id.clone()));
        dependency.chain(files).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransactionState {
    /// Waits for someone to accept it.
    Proposed,
    Committed,
    Rejected,
    /// The session has what it wanted already.
    Superseded,
}

/// Numbers the proposals of a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProposalId(pub u64);

/// A transaction that is not part of the state: shown above it until it is accepted or rejected.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: ProposalId,
    pub transaction: Transaction,
    pub reason: ProposalReason,
    /// The properties someone else changed first.
    pub conflicts: Vec<PropertyConflict>,
    /// What accepting it changes now.
    pub changes: Vec<PropertyChange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalReason {
    /// Its author asked for a review.
    Requested,
    /// Its author may only propose, or it touches what only people decide.
    Rights,
    /// Someone else committed a change of the same property first.
    Conflict,
    /// An undo that would take back someone else's later change.
    Undo,
    /// The file does not parse at the moment. It commits by itself once the file does, unless it conflicts then.
    Unparseable,
}

/// A property two transactions changed: `path` names the statement (`Main.r1`, `place r1`), `property` what of it
/// (`value.arguments.package`, `at`; empty for all of it). A text is absent where the part does not exist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyConflict {
    pub file: String,
    pub path: String,
    pub property: String,
    pub base: Option<String>,
    pub current: Option<String>,
    pub proposed: Option<String>,
}

/// A property that changes, named as in [`PropertyConflict`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyChange {
    pub file: String,
    pub path: String,
    pub property: String,
    pub before: Option<String>,
    pub after: Option<String>,
}
