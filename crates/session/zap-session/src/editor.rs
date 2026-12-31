//! The editor server core (`zap_session::editor`, docs 12 "Editor server"): one project kept open with its working
//! state, recompiled on every change, edited and watched by any number of people and agents at once, all
//! through the editor protocol ([`zap_protocol`]).
//!
//! [`Editor`] is a deterministic state machine without I/O: the adapter (`zap::server`: in-process channel,
//! WebSocket, file watching) feeds it [`Input`]s (a client connected, sent a message, left; files changed
//! on disk) and carries out the [`Output`]s (send a message to a client, write a file). The same inputs in
//! the same order give the same outputs, which is how the tests drive it headless.
//!
//! What it holds:
//! - the working state: the project files as a [`crate::ops::Session`] (which also keeps the journal, the undo
//!   histories and the proposals), plus the texts last agreed with the file system;
//! - the one compilation of the working state ([`zap_build::Build`]), a new one after every change that finds what did
//!   not change by content;
//! - answers to queries about the last design that elaborated ([`zap_protocol::Query`]: instances, nets,
//!   fields with readable values, the derivation of a field with source locations, obligations, netlist);
//! - the scenes of every view some client subscribed to ([`views`]), diffed per change into
//!   [`zap_protocol::SceneDelta`]s, and the participants with their roles and presence.
//!
//! Rules: every person who asks to write and has the right to writes; viewers may read, subscribe, show presence and dry-run operations; an agent
//! ([`zap_protocol::ParticipantKind::Agent`]) proposes, and a person accepts. What everyone may do is decided in
//! [`crate::rights`]; an [`Authority`](crate::rights::Authority) says how a connection was let in. Every change gets the next
//! [`Revision`]; changes made against an older revision are merged by statement and property, and become a
//! proposal where someone else changed the same property first (docs 12, "Merging on the syntax tree"). While the
//! design does not elaborate (a half-typed statement), views keep showing the last design that did; findings
//! always describe the current text.
//!
//! *The file system is a participant* (docs 19, "The file system is a peer"). There is no save: every change goes
//! out as an [`Output::Write`] at once, typed text once the file parses as well as it did before, else at the next
//! [`Input::Idle`]. A file another tool changed comes in as [`Input::Disk`] and is merged with what was not written
//! yet; a write of our own coming back from the watcher is recognized and ignored.

mod adding;
mod aside;
mod board;
mod compare;
mod core;
mod current;
mod document;
mod drawing;
mod exchange;
mod export;
mod fetch;
mod files;
mod inspect;
mod kept;
mod layout;
mod model;
mod parts;
pub mod provenance;
pub mod query;
mod quote;
mod ready;
mod routing;
mod rules;
mod similar;

mod solve;
pub mod testing;
pub mod views;

pub use self::core::{
    ClientId, ConflictReport, Dependencies, DiskChange, DocumentChange, Editor, FileWrite, Input,
    ModuleChange, Output, PeerBase, PeerStatus, ProjectFiles, Refusal, Remembered, Settled, VcsReport,
    Versions,
};
pub use crate::ops::{KeptProposal, Uncommitted};
pub use adding::{AddingDone, AddingJob, Taken};
pub use aside::{AsideDone, AsideJob};
pub use board::{BoardDone, BoardJob};
pub use compare::{CompareDone, CompareJob, Comparison};
pub use document::{DocumentDone, DocumentJob, DocumentQuestion};
pub use export::{ExportDone, ExportJob, Made, NotMade};

pub use fetch::{FetchDone, FetchJob, Offers};
pub use model::{FitDone, FitJob, ModelQuestion};
pub use rules::{RulesDone, RulesJob};
pub use testing::{TestJob, TestsDone};

/// The largest file a design may name ([`Output::Load`]).
pub const MAX_ASSET: u64 = zap_geom::drawing::MAX_BYTES as u64;

/// The codes of the failures the editor replies with ([`zap_protocol::Reply::Failed`]). Operations add the
/// `ops.*` codes of `zap_session::ops`.
pub mod codes {
    /// A request before `hello`.
    pub const NO_HELLO: &str = "session.no_hello";
    /// `hello` twice on one connection.
    pub const TWICE: &str = "session.hello_twice";
    /// `hello` with another protocol version.
    pub const PROTOCOL: &str = "session.protocol";
    /// `hello` for a project the server does not have open.
    pub const UNKNOWN_PROJECT: &str = "session.unknown_project";
    /// A viewer asked for a change.
    pub const READ_ONLY: &str = "session.read_only";
    /// Only a person may do this: accept a proposal, reject someone else's, trust a module.
    pub const HUMAN_ONLY: &str = "session.human_only";
    /// `hello` as something that does not join: the file system, Git.
    pub const BAD_KIND: &str = "session.bad_kind";
    /// Changes against a revision the server no longer has, or typing that overlaps newer changes.
    pub const STALE: &str = "session.stale";
    /// A text change that does not fit the file, or names a path outside the project.
    pub const BAD_EDIT: &str = "session.bad_edit";
    /// A view that names no sheet.
    pub const UNKNOWN_VIEW: &str = "session.unknown_view";
    /// A query about a design path the design does not have.
    pub const UNKNOWN_PATH: &str = "session.unknown_path";
    /// A query whose arguments mean nothing.
    pub const BAD_QUERY: &str = "session.bad_query";
    /// A comparison ended without a result, by a defect of the program.
    pub const COMPARE: &str = "session.compare";
    /// A revision while the project is in no Git repository.
    pub const NO_REPOSITORY: &str = "session.no_repository";
    /// A revision that names no commit.
    pub const UNKNOWN_REVISION: &str = "session.unknown_revision";
    /// The tests ended without a result, by a defect of the program that runs them.
    pub const TESTS: &str = "session.tests";
    /// A query while no design has elaborated yet.
    pub const NO_DESIGN: &str = "session.no_design";
    /// A board that is not made for a fabricator: there are findings against it.
    pub const NOT_MADE: &str = "session.not_made";
    /// A context or module to build that the project does not have.
    pub const NO_CONTEXT: &str = "session.no_context";
    /// A document that is not there, or whose text cannot be read.
    pub const UNREADABLE: &str = "session.unreadable";
    /// Nobody imports STEP files here.
    pub const NO_MODELS: &str = "session.no_models";
    /// A file that cannot be added: no place for one, or another one is there.
    pub const BAD_FILE: &str = "session.bad_file";
    /// A command for a window, and nobody has one open.
    pub const NO_WINDOW: &str = "session.no_window";
    /// A command that is not one of the registry's for a window, or with other arguments than it has.
    pub const BAD_COMMAND: &str = "session.bad_command";
    /// A command pointed at a name the design does not have.
    pub const NOTHING_THERE: &str = "session.nothing_there";
    /// Solving came to nothing that can be pinned.
    pub const NOT_SOLVED: &str = "session.not_solved";
    /// Choices that do not settle the conflicts: too few, or the files would not parse.
    pub const UNSETTLED: &str = "session.unsettled";
    /// Conflicts were settled in the files, but Git does not know.
    pub const NOT_STAGED: &str = "session.not_staged";
    /// Trust for a WebAssembly module that the project does not name.
    pub const UNKNOWN_MODULE: &str = "session.unknown_module";
}

/// Why a project could not be opened.
#[inception::error]
pub enum EditorError {
    #[code("editor.path")]
    #[description("A project file path is not a valid project path.")]
    Path {
        path: String,
        #[caused_by]
        source: zap_base::world::PathError,
    },
    #[code("editor.world")]
    #[description("The project files could not be put into the working state.")]
    World {
        #[caused_by(inception)]
        source: zap_base::world::WorldError,
    },
}
