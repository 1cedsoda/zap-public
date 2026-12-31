//! The editor protocol (docs 12, "Editor server"; docs 11, "Editor client and editor server"): the plain-data
//! messages between an editor client (UI, live view, agent, text editor) and the editor server, one
//! protocol for every transport (an in-process channel locally, WebSocket otherwise).
//!
//! A conversation: the client sends [`Request::Hello`] and gets [`ServerMessage::Welcome`] with its
//! participant and granted [`Role`]; it then sends [`Request::Subscribe`] and gets a [`Snapshot`] of what it
//! subscribed to (files, findings, views), followed by one [`Delta`] per change of the session. Every
//! request carries a [`RequestId`] and is answered by exactly one [`ServerMessage::Reply`] (or the
//! `Welcome`/`Snapshot` it asked for), so a client can confirm an optimistic local change.
//!
//! - Revisions ([`Revision`]) count the changes of the session; a `Delta` moves a replica from `base` to
//!   `revision`. Text changes name the revision they were made against and are moved past newer changes by
//!   the server.
//! - Operations are [`crate::op::Operation`]s as they are; findings are [`zap_base::diag::Report`]s; scenes travel
//!   as [`scene`] snapshots and deltas over [`zap_scene`] items, grouped by their stable pick ids.
//! - Encoding: JSON ([`encode`], [`decode_client`], [`decode_server`]), for snapshots also [`packed`];
//!   [`PROTOCOL_VERSION`] changes with
//!   every incompatible change of these types.

pub mod command;
pub mod compare;
pub mod context;
pub mod current;
pub mod document;
pub mod drawing;
mod modules;
pub mod op;
pub mod order;
pub mod packed;
pub mod parts;
pub mod phrases;
pub mod query;
pub mod quote;
pub mod ready;
pub mod registry;
pub mod rights;
pub mod routing;
pub mod scene;
pub mod testing;
pub mod transaction;
pub mod vcs;
pub mod where_used;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use crate::op::Operation;
use serde::{Deserialize, Serialize};
use zap_base::color::Rgba;
use zap_base::diag::Report;
use zap_base::num::Point2;

pub use command::CommandId;
pub use context::{ContextList, DesignatorChoice, DesignatorRole, ModuleName, Shown};
pub use drawing::{DrawingInfo, Exchange, FileData};
pub use modules::{ModuleInfo, Standing, TrustScope};
pub use query::{Answer, Query, QueryResult};
pub use rights::{Level, OpGroup, Rights};
pub use scene::{SceneDelta, SceneSnapshot, Solids, ViewKey};
pub use transaction::{
    PartAddition, ParticipantId, PropertyChange, PropertyConflict, Proposal, ProposalId, ProposalReason,
    Transaction, TransactionOp, TransactionState,
};

pub use vcs::{FileMark, MarkState, MergeChoice, MergeConflict, MergeId, OpenMerge, VcsState};

/// The version a client states in [`Hello`]; the server refuses other versions.
pub const PROTOCOL_VERSION: u32 = 22;

/// The number of changes the session has seen; the initial state is revision 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct Revision(pub u64);

impl Revision {
    pub fn next(self) -> Revision {
        Revision(self.0.saturating_add(1))
    }
}

/// Chosen by the client, echoed in the reply; unique per connection is enough.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RequestId(pub u64);

/// Whether a participant's changes are committed. Any number of people may write at once; everyone else views, or
/// proposes: what exactly a participant may do is in its [`Rights`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Writer,
    #[default]
    Viewer,
}

/// One message from a client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientMessage {
    pub id: RequestId,
    pub request: Request,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Joins the session (opens the project). Answered by [`ServerMessage::Welcome`].
    Hello(Hello),
    /// Replaces the client's subscription. Answered by a [`Snapshot`] of what it now covers.
    Subscribe(Subscription),
    /// Asks for what a 3D view shows, too: the meshes and bodies of the views subscribed to. Answered by
    /// [`ServerMessage::Solids`]; from then on the deltas have them, and another such message follows every snapshot.
    Solids,
    /// Free text changes (`edit_text`), one undo step; a proposal of who may only propose.
    EditText(EditText),
    /// A transaction of operations, one undo step; a proposal of who may only propose. With `dry_run` only checked,
    /// which is allowed to viewers: the reply has the new errors of the design and what the rules over the board would
    /// find that they do not find now, or not there. The board is laid out for that, so it can take seconds.
    Apply(Apply),
    /// Undoes the participant's last step.
    Undo,
    /// Redoes the participant's last undone step.
    Redo,
    /// Commits a proposal; the one who accepts it can undo it. People only, and writers only.
    Accept { proposal: ProposalId },
    /// Drops a proposal: any writing person, or its author.
    Reject { proposal: ProposalId },
    /// The participant's selection and viewport, shown to the others. Answered by a reply like any request.
    Presence(Presence),
    /// A question about the elaborated design. Answered by [`ServerMessage::Answer`]; allowed to viewers.
    Query(Query),
    /// Runs a command that changes what a person sees ([`command::Invoke::Screen`]) in the editor of the participant
    /// `to`, by default the person who writes. Its arguments are those of the registry, without `to`.
    Command {
        command: String,
        #[serde(default, skip_serializing_if = "registry::Args::is_empty")]
        args: registry::Args,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },
    /// Asks for the text of a file of the project's directory that is no source ([`DocumentInfo`]). Answered by
    /// [`ServerMessage::Opened`]; from then on the client's deltas and snapshots carry the file too.
    /// Allowed to viewers.
    Open { path: String },
    /// Puts a file that is no source into the project's directory, for a design that names it
    /// (`import_shape("/assets/logo.svg")`). Never over another file: one that is there already must be the same.
    /// It is no step of the undo history. Writers only.
    AddFile { path: String, data: FileData },
    /// Proposes what mechanical design changed: one proposal with the statements of the outline, the areas and the places
    /// that differ from [`drawing::BOARD_FILE`], and with that file as it is after the message. Its intent says what is in it
    /// and what of the message is left out.
    Exchange(Exchange),
    /// Puts a Typst document made from a template ([`document::TEMPLATES`]) into the project, at [`document::path`] for the
    /// context in force. One that is there stays as it is. Like [`Request::AddFile`] otherwise.
    AddDocument { template: String },
    /// Settles the merge Git left open ([`OpenMerge`]), with one choice for each of its conflicts, in their order:
    /// the files are changed as one undo step, written, and staged. People only, and writers only.
    Resolve {
        merge: MergeId,
        choices: Vec<MergeChoice>,
    },
    /// Chooses what the session builds, for everybody in it ([`ContextList`]). The text stays as it is. Writers only.
    Show { build: Shown },
    /// Chooses whose designators the views show, for everybody in the session ([`ContextList::designators`]). What is built
    /// and found stays as it is. Writers only.
    ShowDesignators { designators: DesignatorChoice },
    /// Lets the WebAssembly modules with these SHA-256 checksums run ([`ModuleInfo::sha256`]), for everybody who builds
    /// the project or for a preview here. People only, and writers only.
    Trust { modules: Vec<String>, scope: TrustScope },
    /// Asks the providers' price lists what the boards of the context cost, and pins the answer in the lock: it is the
    /// only thing in a session that makes a quote. One undo step; a proposal of who may only propose. What is pinned
    /// says [`Query::Quote`].
    Quote,
    /// Solves what the pins leave open or what no longer fits, with least change, and pins it: `zap solve` as one undo step; a
    /// proposal of who may only propose. What was just shown for [`Query::Solve`] is pinned as it was shown.
    Solve {
        of: order::Solvable,
        /// As if nothing had been pinned.
        #[serde(default)]
        fresh: bool,
    },
    /// Asks the distributor for offers of the parts the design needs, as `zap supply fetch` does, and puts the answer into the
    /// project as one step. Needs a network. Writers only.
    FetchOffers,
    /// Makes the fab folder of the design as `zap export` does, in the project's `out/`; the reply names what is written.
    /// With errors, or nets that are not connected, there is none: the reply has those findings. `with_errors` makes it all
    /// the same, and its job file names them; no agent may ask for that. The sources stay as they are.
    Export {
        #[serde(default)]
        with_errors: bool,
    },
    /// Takes a part or land pattern of a library on this machine into the project, as `zap library add` does: `source` and
    /// `id` are those of a hit of [`Query::Parts`] that is not `available`. It writes the package of the library and the
    /// dependency on it, and the reply names the files. From somebody who may only propose it waits as a proposal
    /// ([`PartAddition`]) that names them, and they are written when it is accepted. What is there stays. The design does not
    /// change: once the files are there, the next request can place the part with what [`Query::Part`] says.
    AddPart { source: String, id: String },
}

/// What a participant is, shown as such to the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticipantKind {
    #[default]
    Human,
    Agent,
    /// The file system of the working tree.
    Disk,
    /// A `zap` command attached to the session.
    Cli,
    /// A change of `HEAD`.
    Git,
}

impl ParticipantKind {
    pub fn is_human(&self) -> bool {
        *self == ParticipantKind::Human
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// The participant's name (a person or an agent); made unique by the server. Who connects with a token of its own
    /// has the name and the kind the token was made for, whatever it says here.
    pub name: String,
    /// The role asked for; who may not write is granted [`Role::Viewer`], and so is an agent, which may propose.
    pub role: Role,
    /// The project to open, by its name; `None` for the server's project.
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "ParticipantKind::is_human")]
    pub kind: ParticipantKind,
    /// Whether what is large may come as binary frames ([`packed`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub packed: bool,
}

impl Hello {
    /// A hello of the current protocol version for the server's project.
    pub fn new(name: impl Into<String>, role: Role) -> Hello {
        Hello {
            protocol: PROTOCOL_VERSION,
            name: name.into(),
            role,
            project: None,
            kind: ParticipantKind::Human,
            packed: false,
        }
    }

    /// A hello of an agent asking to write.
    pub fn agent(name: impl Into<String>) -> Hello {
        Hello {
            kind: ParticipantKind::Agent,
            ..Hello::new(name, Role::Writer)
        }
    }
}

/// What a client receives. A client that subscribes to nothing still gets presence and replies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    /// The texts of the project files.
    #[serde(default)]
    pub files: bool,
    /// The findings ([`Report`]s) of the analysis.
    #[serde(default)]
    pub findings: bool,
    /// The scenes of these views.
    #[serde(default)]
    pub views: Vec<ViewKey>,
}

impl Subscription {
    /// Files, findings and the given views.
    pub fn all(views: Vec<ViewKey>) -> Subscription {
        Subscription {
            files: true,
            findings: true,
            views,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditText {
    /// The revision the changes were made against. Newer changes of others are merged by statement and property
    /// (docs 12, "Merging on the syntax tree"); where they changed the same property, this becomes a proposal.
    pub base: Revision,
    /// At most one entry per file.
    pub files: Vec<FileChange>,
    /// Typing in an open text editor: moved past newer changes by position, and refused with `session.stale` where
    /// it overlaps them. The editor has the text and sorts it out with the person at the keyboard.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
    /// Only propose it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub propose: bool,
    /// Only checks it: the reply has the findings it would cause, and nothing changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apply {
    pub ops: Vec<Operation>,
    #[serde(default)]
    pub dry_run: bool,
    /// The revision the author saw. An operation on a property someone else changed since becomes a proposal;
    /// without a base the operations are about the current state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<Revision>,
    /// Only propose them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub propose: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
}

impl Apply {
    /// `ops` on the current state.
    pub fn new(ops: Vec<Operation>) -> Apply {
        Apply {
            ops,
            dry_run: false,
            base: None,
            propose: false,
            intent: None,
        }
    }

    /// Only checks `ops`.
    pub fn dry(ops: Vec<Operation>) -> Apply {
        Apply {
            dry_run: true,
            ..Apply::new(ops)
        }
    }
}

impl EditText {
    pub fn new(base: Revision, files: Vec<FileChange>) -> EditText {
        EditText {
            base,
            files,
            live: false,
            propose: false,
            dry_run: false,
            intent: None,
        }
    }
}

/// A change of one project file (`src/main.zap`, project-relative with `/`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Replacements in the current text: byte ranges, sorted by start, non-overlapping.
    Edit { edits: Vec<TextRange> },
    /// A new file.
    Create { text: String },
    /// Removes the file.
    Delete,
}

/// Replaces the bytes `start..end` (UTF-8 offsets on character boundaries) with `insert`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRange {
    pub start: u32,
    pub end: u32,
    pub insert: String,
}

/// Where a participant is and what it has selected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    /// Selected objects by design path (`psu.r_hi`).
    #[serde(default)]
    pub selection: Vec<String>,
    /// The view the participant looks at.
    #[serde(default)]
    pub view: Option<ViewKey>,
    /// The visible rectangle of that view, `(min, max)`.
    #[serde(default)]
    pub viewport: Option<(Point2, Point2)>,
    /// The file whose text the participant has in front, or changed last; the view is `None` then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// One message from the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// The answer to [`Request::Hello`].
    Welcome { id: RequestId, info: Box<SessionInfo> },
    /// The answer to [`Request::Subscribe`]: the subscribed state at `snapshot.revision`.
    Snapshot { id: RequestId, snapshot: Snapshot },
    /// The answer to [`Request::Solids`], at the revision of the last snapshot or delta sent. After a later snapshot it has
    /// the id of that.
    Solids { id: RequestId, solids: Vec<Arc<Solids>> },
    /// The answer to every other request.
    Reply { id: RequestId, reply: Reply },
    /// The answer to [`Request::Query`].
    Answer { id: RequestId, answer: Box<Answer> },
    /// The answer to [`Request::Open`]: the file at the revision of the last delta sent.
    Opened { id: RequestId, file: FileState },
    /// Which other files the project's directory holds, to clients that subscribed to files: after the
    /// snapshot and whenever it changes.
    Documents { documents: Vec<DocumentInfo> },
    /// What Git says of the project's files, to clients that subscribed to files: after the snapshot and
    /// whenever it changes. Not sent for a project outside a repository.
    Vcs { state: Box<VcsState> },
    /// The contexts of the project and what the session builds, to clients that subscribed to files: after the
    /// snapshot and whenever it changes.
    Contexts { state: Box<ContextList> },
    /// The WebAssembly modules the program names, to clients that subscribed to files: after the snapshot when there
    /// are any, and whenever they change.
    Modules { modules: Vec<ModuleInfo> },
    /// A change of the session, sent to every subscribed client in revision order.
    Delta(Delta),
    /// Who is in the session, after anyone joined, left or moved.
    Participants { participants: Vec<Participant> },
    /// The participant `by` runs a command in this client's window ([`Request::Command`]).
    Command {
        by: String,
        command: String,
        #[serde(default, skip_serializing_if = "registry::Args::is_empty")]
        args: registry::Args,
    },
    /// A message the server could not read; the connection stays open.
    Fault { code: String, message: String },
}

/// What the server tells a client that joined.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub protocol: u32,
    /// The project's name (`[package] name`).
    pub project: String,
    /// The root file (`src/main.zap`).
    pub root: String,
    /// The root component (`Main`); operations address instances as `Main.r1`.
    pub root_component: String,
    /// The joined participant, with its unique name and granted role.
    pub you: Participant,
    pub revision: Revision,
    pub participants: Vec<Participant>,
    /// The project's grid and snap steps (`zap.toml` `[editor.grid]`).
    #[serde(default, skip_serializing_if = "zap_base::grid::ViewGrids::is_empty")]
    pub grids: zap_base::grid::ViewGrids,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    pub name: String,
    pub role: Role,
    #[serde(default, skip_serializing_if = "ParticipantKind::is_human")]
    pub kind: ParticipantKind,
    /// Derived from the name, the same in every client.
    pub color: Rgba,
    pub presence: Presence,
    /// What it may do now.
    #[serde(default)]
    pub rights: Rights,
}

/// The subscribed state at one revision; parts the client did not subscribe to are `None` or empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: Revision,
    pub files: Option<Vec<FileState>>,
    pub findings: Option<Vec<Report>>,
    /// Without meshes and bodies ([`Request::Solids`]). Shared with the server that drew them.
    pub scenes: Vec<Arc<SceneSnapshot>>,
    /// The open proposals, oldest first; every client gets them.
    #[serde(default)]
    pub proposals: Vec<Proposal>,
    /// Rules still run in the background: until they are done, the findings are those of the last change they judged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checking: bool,
}

/// A file of the project's directory that is no source (data, documents, generated files), or one of a dependency. Its text
/// travels only to clients that open it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentInfo {
    pub path: String,
    /// Its size on disk.
    pub bytes: u64,
    /// Nobody edits it here: a tool makes it, or it belongs to a project this one depends on
    /// (`../blocks/src/ldo.zap`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// Where the file is in a project this one depends on; `None` for a file of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency: Option<DependencyFile>,
}

/// The place of a file in a dependency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DependencyFile {
    /// The name under `[dependencies]`; `blocks/common` for `common` of the dependency `blocks`.
    pub name: String,
    /// Relative to the directory of the dependency.
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileState {
    pub path: String,
    pub text: String,
}

/// One change of the session: the replica at `base` becomes the state at `revision`. A delta may carry
/// nothing a client subscribed to; it still moves the revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delta {
    pub base: Revision,
    pub revision: Revision,
    pub cause: Cause,
    pub files: Vec<FileDelta>,
    /// The complete findings, when they changed.
    pub findings: Option<Vec<Report>>,
    pub scenes: Vec<SceneDelta>,
    /// All open proposals, when they changed.
    #[serde(default)]
    pub proposals: Option<Vec<Proposal>>,
    /// As [`Snapshot::checking`], from now on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checking: bool,
}

/// Why the session changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Cause {
    Text {
        by: String,
    },
    /// A transaction; `names` are the operation names (`place`, `connect`).
    Operation {
        by: String,
        names: Vec<String>,
    },
    Undo {
        by: String,
    },
    Redo {
        by: String,
    },
    /// `by` accepted a proposal of `author`.
    Accept {
        by: String,
        author: String,
    },
    /// Only the open proposals changed.
    Proposals,
    /// A tool outside the session changed files on disk.
    Disk,
    /// `HEAD` moved: a checkout, a reset, a pull. The undo histories are closed.
    Git,
    /// `by` chose other designators to show ([`Request::ShowDesignators`]); a delta with only scenes and no new revision.
    Designators {
        by: String,
    },
    /// `by` chose another context to build ([`Request::Show`]); a delta with no new revision.
    Build {
        by: String,
    },
    /// The board view finished laying out what the last change left for later (placement by constraint,
    /// routing, zones); a delta with only scenes and no new revision.
    Board,
    /// What came of the last change besides the parts that it moved, which the clients were shown already: the findings
    /// and the views; no new revision.
    Views,
    /// The rules over the design have judged the last change; a delta with only findings and no new revision.
    Rules,
    /// The tests ran; a delta with only findings and no new revision.
    Tests,
    /// A file that the design names (a drawing, a model) was read, or is another one now; no new revision.
    Asset,
    /// A new day began, and with it waivers expired; no new revision.
    Date,
    /// A WebAssembly module changed on disk, or this person accepted one for a preview; no new revision.
    Modules,
}

impl Cause {
    /// The person or agent whose request it was.
    pub fn by(&self) -> Option<&str> {
        match self {
            Cause::Operation { by, .. }
            | Cause::Text { by }
            | Cause::Undo { by }
            | Cause::Redo { by }
            | Cause::Accept { by, .. }
            | Cause::Designators { by }
            | Cause::Build { by } => Some(by),
            Cause::Proposals
            | Cause::Disk
            | Cause::Git
            | Cause::Views
            | Cause::Board
            | Cause::Rules
            | Cause::Tests
            | Cause::Asset
            | Cause::Date
            | Cause::Modules => None,
        }
    }
}
/// The change of one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDelta {
    pub path: String,
    pub change: Change,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Reply {
    /// Done; the session is at `revision` (the change's own revision, or the current one when nothing
    /// changed). `findings` are the findings a dry run would cause, or those of the board an export made, else empty.
    Done {
        revision: Revision,
        #[serde(default)]
        findings: Vec<Report>,
        /// What an export wrote, project-relative.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        written: Vec<String>,
        /// What an operation on many parts left as it is, and which others it changed.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<Report>,
    },
    /// Not committed but kept as a proposal: its author asked for that, or someone else changed the same property
    /// first.
    Proposed {
        revision: Revision,
        proposal: ProposalId,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<Report>,
    },
    /// Refused; nothing changed. `code` is a diagnostic code (`session.read_only`, `ops.rejected`).
    Failed {
        code: String,
        message: String,
        #[serde(default)]
        findings: Vec<Report>,
    },
}

impl Reply {
    pub fn is_done(&self) -> bool {
        matches!(self, Reply::Done { .. })
    }
}

/// Why a message could not be encoded or decoded.
#[inception::error]
pub enum ProtocolError {
    #[code("protocol.json")]
    #[description("The message is not valid JSON of the protocol.")]
    Json {
        #[caused_by]
        source: serde_json::Error,
    },
}

/// The JSON text of a message.
pub fn encode<T: Serialize>(message: &T) -> Result<String, ProtocolError> {
    serde_json::to_string(message).map_err(|e| ProtocolError::json(e))
}

pub fn decode_client(text: &str) -> Result<ClientMessage, ProtocolError> {
    serde_json::from_str(text).map_err(|e| ProtocolError::json(e))
}

pub fn decode_server(text: &str) -> Result<ServerMessage, ProtocolError> {
    serde_json::from_str(text).map_err(|e| ProtocolError::json(e))
}
