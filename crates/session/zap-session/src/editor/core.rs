//! The session state machine (see the crate docs).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::merge;
use crate::ops::{
    Entry, FileChange as OpsChange, FileEdit, KeptProposal, Outcome, ParticipantId, Submission, Taken,
    TextEdits, Uncommitted,
};
use crate::rights::{self, Act, Actor, Authority, Grant, Registry, TokenHash};
use zap_base::color::Rgba;
use zap_base::diag::TextEdit;
use zap_base::diag::{Diagnostic, Report};
use zap_base::world::{ContentHash, MANIFEST, MemoryWorld, Root, RootedPath, VPath, World};
use zap_build::currents::CopperCurrents;
use zap_build::date::SessionDate;
use zap_build::labels::{Labels, Shown};
use zap_build::modules::Runtime;
use zap_build::release::Releases;
use zap_build::{Build, BuildOptions, Checks, ModelSource, RuleFindings};
use zap_lang::outcome::Elaborated;
use zap_lang::project::{STD_DIR, Sources, is_std};
use zap_protocol::command::Invoke;
use zap_protocol::op::Operation;
use zap_protocol::order::Solvable;
use zap_protocol::query::About;
use zap_protocol::registry::Args;
use zap_protocol::scene::SceneSnapshot;
use zap_protocol::{
    Cause, Change, ClientMessage, CommandId, Delta, EditText, FileChange, FileDelta, FileState, Hello, Level,
    ModuleInfo, PROTOCOL_VERSION, Participant, ParticipantKind, Presence, Proposal, ProposalId, Reply,
    Request, RequestId, Revision, Rights, Role, ServerMessage, SessionInfo, Snapshot, Subscription, ViewKey,
};
use zap_protocol::{OpGroup, PartAddition};
use zap_solvers::library::Libraries;

mod assets;
mod contexts;
mod dependencies;
mod documents;
mod modules;
mod peers;
mod sources;
mod vcs;

use crate::editor::aside::{AsideDone, AsideJob, Asides, Asked, Edited, Told};
use crate::editor::board::{BoardDone, BoardJob, BoardState, First};
use crate::editor::compare::{CompareDone, CompareJob, Comparison, Comparisons};
use crate::editor::kept::Kept;
use crate::editor::rules::{RulesDone, RulesJob};
use crate::editor::solve::Solved;
use crate::editor::testing::{TestJob, Tests, TestsDone};
use crate::editor::views::{Drawn, Sent, changed};
use crate::editor::{
    AddingDone, AddingJob, DocumentDone, DocumentJob, DocumentQuestion, EditorError, ExportDone, ExportJob,
    FetchDone, FetchJob, FitDone, FitJob, ModelQuestion, codes, views,
};
use assets::Assets;
pub use documents::DocumentChange;
use documents::Documents;
pub use modules::ModuleChange;
use peers::Peer;
pub use peers::{PeerBase, PeerStatus, Refusal, Remembered};
use vcs::Repository;
pub use vcs::{ConflictReport, Settled, VcsReport, Versions};
use zap_protocol::compare::Sides;

/// A connection, numbered by the adapter. Not a participant: a participant is the name it says hello with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(pub u64);

/// A project as the adapter read it from disk.
#[derive(Clone, Debug, Default)]
pub struct ProjectFiles {
    /// `[package] name`, else the directory name.
    pub name: String,
    /// The root file, project-relative (`src/main.zap`).
    pub root: String,
    /// The project files (sources and `zap.toml`) as (project-relative path, text).
    pub files: Vec<(String, String)>,
    /// The standard library as (file name, text), mounted at `std/`.
    pub std: Vec<(String, String)>,
    pub dependencies: Dependencies,
    /// The WebAssembly modules of the project and of those it depends on.
    pub modules: Vec<(RootedPath, Vec<u8>)>,
    /// What runs them, and which the person at this machine accepted for previews.
    pub code: Runtime,
    /// Where the release is looked up that a context compares with.
    pub releases: Option<Arc<dyn Releases>>,
    /// Who imports the STEP files that bodies name; without one the board shows generated bodies.
    pub models: Option<Arc<dyn ModelSource>>,
    /// The libraries on this machine that a search goes through.
    pub libraries: Option<Arc<dyn Libraries>>,
    /// The date of what the session builds; the current day follows [`Editor::set_time`].
    pub date: SessionDate,
}

/// The projects a project depends on, the session never writes them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dependencies {
    /// Which project a dependency name means and which folders are projects of their own.
    pub links: zap_lang::project::ProjectLinks,
    /// The files of the projects: sources, and what those name.
    pub files: Vec<(RootedPath, Vec<u8>)>,
    /// Where the packages are on disk; every other project is at its id, relative to this one.
    pub dirs: std::collections::BTreeMap<zap_base::world::DependencyId, std::path::PathBuf>,
    /// Their WebAssembly modules.
    pub modules: Vec<(RootedPath, Vec<u8>)>,
}

impl Dependencies {
    pub fn paths(&self) -> impl Iterator<Item = &RootedPath> {
        self.contents().map(|(path, _)| path)
    }

    /// Every file with its bytes.
    pub fn contents(&self) -> impl Iterator<Item = (&RootedPath, &[u8])> {
        let all = self.files.iter().chain(&self.modules);
        all.map(|(path, data)| (path, data.as_slice()))
    }
}

/// A file on disk changed: its new text, or `None` when it was removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskChange {
    pub path: String,
    pub text: Option<String>,
}

/// What happened, as the adapter tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Somebody the adapter let in. Without this the client's messages are refused.
    Connect(ClientId, Authority),
    Message(ClientId, ClientMessage),
    Disconnect(ClientId),
    /// Project files changed on disk (the file watcher). Paths that are not project files are ignored.
    Disk(Vec<DiskChange>),
    /// WebAssembly modules of the project changed on disk.
    Modules(Vec<ModuleChange>),
    /// `HEAD` moved, and with it these files (none for a commit): the participant `git`.
    Head(Vec<DiskChange>),
    /// Nobody changed anything for a while: write what waits ([`Editor::is_pending`]) although it does not parse.
    Idle,
    /// A group of writes the adapter did not carry out. It is tried again with the next change, or when idle.
    NotWritten(Vec<FileWrite>),
    /// Which documents the project's directory holds changed: all of them once at the start, then what the
    /// file watcher sees. Sources are not reported here.
    Documents(Vec<DocumentChange>),
    /// The projects this one depends on, all of their files: something changed there, or which they are.
    Dependencies(Dependencies),
    /// The text of a document ([`Output::Read`]), or why it cannot be shown, for people.
    Read {
        path: String,
        text: Result<String, String>,
    },
    /// The content of a file ([`Output::Load`]), or why it cannot be read, for people.
    Asset {
        path: String,
        data: Result<Vec<u8>, String>,
    },
    /// What became of an [`Output::Create`]: the size of the file, or why it is not there, for people.
    Created {
        client: ClientId,
        id: RequestId,
        path: String,
        result: Result<u64, String>,
    },
    /// The state of the repository the project is in, once at the start and when it may have changed; `None` when it
    /// is in none.
    Vcs(Option<Box<VcsReport>>),
    /// What became of an [`Output::Stage`]; the error says why, for people.
    Staged {
        client: ClientId,
        id: RequestId,
        result: Result<(), String>,
    },
    /// The rules over the design the adapter ran ([`Editor::take_rules_job`]).
    Rules(RulesDone),
    /// A board layout the adapter ran ([`Editor::take_board_job`]).
    Board(BoardDone),
    /// What came of an [`Output::Document`].
    Documented(DocumentDone),
    /// What came of an [`Output::Fetch`].
    Fetched(FetchDone),
    /// What came of an [`Output::Add`].
    Added(Box<AddingDone>),
    /// What came of an [`Output::Export`].
    Exported(ExportDone),
    /// Tests the adapter ran ([`Editor::take_test_job`]).
    Tests(TestsDone),
    /// The adapter could not run them; why, for people.
    TestsFailed(String),
    /// A comparison the adapter made ([`Editor::take_compare_job`]).
    Compared(CompareDone),
    /// The adapter could not make it; why, for people.
    CompareFailed(String),
    /// A question the adapter answered beside the session ([`Editor::take_aside_job`]).
    Aside(AsideDone),
    /// What came of an [`Output::Fit`].
    Fitted(FitDone),
    /// The working tree of an agent ([`Editor::add_peer`]) as it is now, every file of it.
    Peer(ParticipantId, Vec<(String, Result<String, String>)>),
    /// Writes into an agent's tree the adapter did not carry out ([`Output::WritePeer`]).
    PeerNotWritten(ParticipantId, Vec<FileWrite>),
}

impl Input {
    /// Whether it is a request that changes the texts: somebody waits for them to be on the disk.
    pub fn is_write(&self) -> bool {
        let Input::Message(_, message) = self else {
            return false;
        };
        match &message.request {
            Request::Apply(apply) => !apply.dry_run,
            Request::EditText(edit) => !edit.dry_run,
            Request::Undo | Request::Redo => true,
            _ => false,
        }
    }
}

/// What the adapter must do, in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Send(ClientId, ServerMessage),
    /// Read the document (project-relative path) and hand its text back as [`Input::Read`].
    Read {
        path: String,
    },
    /// Read the STEP file [`FitJob::path`], run the job off the editor's thread and hand back what it gives.
    Fit(Box<FitJob>),
    /// Answer the question about a Typst document off the editor's thread and hand back what it gives.
    Document(Box<DocumentJob>),
    /// Ask a distributor for offers of the parts off the editor's thread and hand back what it says.
    Fetch(Box<FetchJob>),
    /// Make the fab folder off the editor's thread, write it and hand back what came of it.
    Export(Box<ExportJob>),
    /// Take the part into the project off the editor's thread and hand back what came of it.
    Add(Box<AddingJob>),
    /// Read the file (project-relative path, at most [`MAX_ASSET`] bytes) and hand its content back as
    /// [`Input::Asset`].
    Load {
        path: String,
    },
    /// Write a new file (project-relative path) and answer with [`Input::Created`]: whole or not at all, never over
    /// another one. The same content there already is no failure.
    Create {
        client: ClientId,
        id: RequestId,
        path: String,
        data: Vec<u8>,
    },
    /// Write the document made from `template` for `context`, as [`Output::Create`] does.
    CreateDocument {
        client: ClientId,
        id: RequestId,
        path: String,
        template: String,
        project: String,
        context: Option<String>,
    },
    /// Write these files as one group, in path order: all or none.
    Write(Vec<FileWrite>),
    /// End the connection of the client: its rights are gone.
    Disconnect(ClientId),
    /// Write these files into the working tree of the agent, each only if it still is what the session takes it for;
    /// the others come back as [`Input::PeerNotWritten`].
    WritePeer(ParticipantId, Vec<FileWrite>),
    /// How the session takes the changes in the agent's tree, for the agent to read there.
    TellPeer(ParticipantId, PeerStatus),
    /// Keep that the person at this machine trusts these modules (path and checksum) for previews.
    KeepTrust(BTreeMap<String, ContentHash>),
    /// Keep these participants for the next start of the server.
    Remember(Vec<Remembered>),
    /// Keep these open proposals for the next start of the server, instead of those of before.
    KeepProposals(Vec<KeptProposal>),
    /// Stage these files if they are on disk as given, all or none, and answer with [`Input::Staged`].
    Stage {
        client: ClientId,
        id: RequestId,
        files: Vec<Settled>,
    },
}

/// A file to write to disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileWrite {
    /// Project-relative.
    pub path: String,
    /// The new text; `None` removes the file.
    pub text: Option<String>,
    /// What the session takes to be on disk. When something else is there, a change is on its way in: the adapter
    /// writes nothing and reports [`Input::NotWritten`].
    pub was: Option<String>,
    /// The revision `was` is from.
    pub since: Revision,
}

#[derive(Clone, Debug)]
struct Client {
    authority: Authority,
    participant: Option<Participant>,
    subscription: Subscription,
    /// Whether it asked for [`Request::Solids`].
    solids: bool,
    /// The documents it opened.
    open: BTreeSet<VPath>,
    /// The files of dependencies it opened.
    open_dependencies: BTreeSet<String>,
}

impl Client {
    /// What of `changed` it is told.
    fn scenes(&self, changed: &BTreeMap<ViewKey, zap_protocol::SceneDelta>) -> Vec<zap_protocol::SceneDelta> {
        let changed = self
            .subscription
            .views
            .iter()
            .filter_map(|view| changed.get(view));
        match self.solids {
            true => changed.cloned().collect(),
            false => changed.filter_map(|delta| delta.flat()).collect(),
        }
    }
}
/// What the clients know of the last change before the rest of it.
#[derive(Debug)]
struct Ahead {
    /// The build that all else they see is of.
    of: Arc<Build>,
    /// What they were told of the board, which its scene does not have yet.
    first: First,
}

/// What was solved and shown, and of which text.
#[derive(Debug)]
struct ShownSolution {
    generation: u64,
    of: Solvable,
    fresh: bool,
    solved: Solved,
}

/// The editor server core for one project (see the crate docs).
#[derive(Debug)]
pub struct Editor {
    name: String,
    root: VPath,
    options: BuildOptions,
    session: crate::ops::Session,
    /// The requests that [`Editor::after`] finished and that nobody heard of yet, in their order.
    untold: Vec<(ClientId, RequestId, Outcome, Vec<Report>)>,
    /// Texts from the disk were taken in that nobody heard of yet.
    arrived: bool,
    /// The clients were told what moved on the board and not yet what else came of it.
    ahead: Option<Ahead>,
    /// The project files of the working state (std not included).
    paths: BTreeSet<VPath>,
    documents: Documents,
    assets: Assets,
    dependencies: dependencies::Files,
    dependency_modules: Vec<(RootedPath, Vec<u8>)>,
    repository: Repository,
    /// The texts last agreed with the file system, each with the revision it was agreed at.
    agreed: BTreeMap<VPath, (String, Revision)>,
    /// What the clients were told last.
    revision: Revision,
    proposals: Vec<Proposal>,
    clients: BTreeMap<ClientId, Client>,
    findings: Vec<Report>,
    /// The build of the current text; `None` while the project has no root file.
    build: Option<Arc<Build>>,
    /// The contexts and what is built, and what the clients were told of it last.
    contexts: zap_protocol::ContextList,
    told_contexts: zap_protocol::ContextList,
    /// Whose designators the views show, and these of [`Editor::design`].
    shown: Shown,
    labels: Arc<Labels>,
    /// The last build whose design elaborated: `build`, or an earlier one.
    design: Option<Arc<Build>>,
    scenes: BTreeMap<ViewKey, Drawn>,
    views: Kept,
    traced: BTreeMap<ViewKey, sources::TracedView>,
    board: BoardState,
    /// The board as the routing tools need it.
    routing: crate::editor::routing::Routing,
    date: SessionDate,
    /// Counts analyses; rule findings belong to the one they were checked for.
    generation: u64,
    manifest: zap_lang::project::Manifest,
    /// The WebAssembly modules the program names now, and as the clients were told last.
    modules: Vec<ModuleInfo>,
    told_modules: Vec<ModuleInfo>,
    /// The last design rule findings that came back, with the analysis they were checked for. They stay
    /// shown until the next ones arrive.
    rules: Option<(u64, RuleFindings)>,
    /// The currents those rules saw, and the board.
    currents: Option<(Arc<CopperCurrents>, Arc<zap_build::Layout>)>,
    /// What the rules that need no board found, kept as `rules` are.
    judged: Option<(u64, RuleFindings)>,
    /// The analysis whose [`RulesJob`] was handed out.
    judging: Option<u64>,
    /// Earlier builds, until a job takes them along.
    retired: Vec<Arc<Build>>,
    /// [`Snapshot::checking`] as the clients were told last.
    told_checking: bool,
    tests: Tests,
    comparisons: Comparisons,
    asides: Asides,
    /// What [`zap_protocol::Query::Solve`] answered last, to pin just that.
    shown_solution: Option<ShownSolution>,
    /// Who has a token of its own.
    registry: Registry,
    peers: BTreeMap<ParticipantId, Peer>,
    /// Whether the registry or what is agreed on with an agent's tree changed since [`Output::Remember`].
    remember: bool,
    /// The proposals of [`Output::KeepProposals`] last.
    kept: Vec<(ProposalId, u64)>,
}

impl Editor {
    /// Opens `project`. An edit is answered with the checks that need no board ([`Checks::Design`]); the design
    /// rules follow with the board ([`Editor::take_board_job`]).
    pub fn open(project: ProjectFiles) -> Result<Editor, EditorError> {
        let options = BuildOptions {
            name: project.name.clone(),
            code: project.code,
            releases: project.releases,
            models: project.models,
            libraries: project.libraries,
            ..BuildOptions::linked(project.dependencies.links.clone())
        };
        // Each with whether it is a source; `None` for std.
        let mut all: Vec<(VPath, String, Option<bool>)> = Vec::new();
        for (path, text) in &project.files {
            let p = vpath(path)?;
            if !is_std(&p) {
                // Project data (`zap.lock`, snapshots) is read by the design checks and listed as documents.
                let source = !zap_lang::project::discover::is_project_data(path);
                all.push((p, text.clone(), Some(source)));
            }
        }
        for (name, text) in &project.std {
            all.push((vpath(&format!("{STD_DIR}/{name}"))?, text.clone(), None));
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.dedup_by(|a, b| a.0 == b.0);
        let mut world =
            MemoryWorld::from_files(Vec::<(String, Vec<u8>)>::new()).map_err(|e| EditorError::world(e))?;

        let mut paths = BTreeSet::new();
        let mut agreed = BTreeMap::new();
        let mut documents = Documents::default();
        for (path, text, source) in all {
            world
                .set_file(Root::Project, path.clone(), text.clone().into_bytes())
                .map_err(|e| EditorError::world(e))?;

            match source {
                Some(true) => {
                    paths.insert(path.clone());
                }
                Some(false) => documents.add_loaded(path.clone(), &text),
                None => continue,
            }
            agreed.insert(path, (text, Revision::default()));
        }
        for (path, data) in project.dependencies.contents() {
            let RootedPath { root, path } = path.clone();
            world
                .set_file(root, path, data.to_vec())
                .map_err(|e| EditorError::world(e))?;
        }
        for (RootedPath { root, path }, bytes) in project.modules {
            world
                .set_file(root, path, bytes)
                .map_err(|e| EditorError::world(e))?;
        }
        world.set_inputs(project.date.inputs());
        let root = vpath(&project.root)?;

        let ops_project = crate::ops::Project::with_links(world, root.clone(), options.links.clone())
            .with_code(options.code.clone());
        let mut editor = Editor {
            name: project.name,
            root,
            options,
            date: project.date,
            session: crate::ops::Session::new(ops_project),
            untold: Vec::new(),
            arrived: false,
            ahead: None,
            paths,
            agreed,
            documents,
            assets: Assets::default(),
            dependencies: dependencies::by_name(&project.dependencies.files),
            dependency_modules: project.dependencies.modules,
            repository: Repository::default(),
            revision: Revision::default(),
            proposals: Vec::new(),
            clients: BTreeMap::new(),
            findings: Vec::new(),
            build: None,
            contexts: zap_protocol::ContextList::default(),
            told_contexts: zap_protocol::ContextList::default(),
            shown: Shown::default(),
            labels: Arc::default(),
            design: None,
            routing: crate::editor::routing::Routing::default(),
            scenes: BTreeMap::new(),
            views: Kept::default(),
            traced: BTreeMap::new(),
            board: BoardState::default(),
            generation: 0,
            manifest: zap_lang::project::Manifest::default(),
            modules: Vec::new(),
            told_modules: Vec::new(),
            rules: None,
            currents: None,
            judged: None,
            judging: None,
            retired: Vec::new(),
            told_checking: false,
            tests: Tests::default(),
            comparisons: Comparisons::default(),
            asides: Asides::default(),
            shown_solution: None,
            registry: Registry::default(),
            peers: BTreeMap::new(),
            remember: false,
            kept: Vec::new(),
        };
        editor.analyze();
        editor.told_contexts = editor.contexts.clone();
        Ok(editor)
    }

    /// The project's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// The working text of a project file.
    pub fn text(&self, path: &str) -> Option<String> {
        self.session.project().text(&VPath::new(path).ok()?)
    }

    /// The project files of the working state, in path order.
    pub fn files(&self) -> Vec<String> {
        self.paths.iter().map(ToString::to_string).collect()
    }

    /// The open proposals, oldest first, as the clients were told last.
    pub fn proposals(&self) -> &[Proposal] {
        &self.proposals
    }

    /// The current findings, in path order.
    pub fn findings(&self) -> &[Report] {
        &self.findings
    }

    /// Whether the working state has the file: a source, or a document that was read.
    fn holds(&self, path: &VPath) -> bool {
        self.paths.contains(path) || self.documents.loaded.contains(path)
    }

    /// Whether some file waits to be written ([`Input::Idle`]).
    pub fn is_pending(&self) -> bool {
        self.unwritten().next().is_some()
    }

    /// The files whose text is another one than on disk.
    fn unwritten(&self) -> impl Iterator<Item = &VPath> {
        let gone = self.agreed.keys().filter(|p| !self.holds(p));
        let changed = self.paths.iter().chain(&self.documents.loaded).filter(|p| {
            let agreed = self.agreed.get(*p).map(|(text, _)| text.as_str());
            !self.session.project().has_text(p, agreed)
        });
        gone.chain(changed)
    }
    /// The scene of a view now (also when nobody subscribed to it).
    pub fn scene(&self, view: &ViewKey) -> Option<SceneSnapshot> {
        match self.scenes.get(view) {
            Some(drawn) => {
                let mut drawn = drawn.clone();
                if let Some(ahead) = self.ahead.as_ref().filter(|_| *view == ViewKey::Board) {
                    ahead.first.put(&mut drawn);
                }
                Some(Arc::unwrap_or_clone(drawn.scene))
            }
            None => views::draw_labelled(view, self.design.as_deref(), &self.labels)
                .map(|drawn| Arc::unwrap_or_clone(drawn.scene)),
        }
    }

    /// The last design that elaborated, if any (it may be older than the text: see [`Editor`]).
    pub fn elaborated(&self) -> Option<&Elaborated> {
        self.design.as_ref().map(|b| &**b.elaborated())
    }

    /// The build of the current text; `None` while the project has no root file.
    pub fn build(&self) -> Option<&Arc<Build>> {
        self.build.as_ref()
    }

    /// Whether the design shown is the current text's.
    fn is_current(&self) -> bool {
        self.build.as_ref().is_some_and(|b| b.elaborated().elaborated)
    }

    /// The board layout an edit left for later, if any, handed out once: run it anywhere
    /// ([`BoardJob::run`]) and hand the result back as [`Input::Board`]. A newer edit replaces a job not
    /// taken yet; a result that came too late is kept for edits that return to its design.
    pub fn take_board_job(&mut self) -> Option<BoardJob> {
        // The rules of a design that is not the text's have no place in its findings.
        let rules = self.is_current() && self.design.as_ref().is_some_and(|b| b.checks_board());
        self.board.take_job(self.design.as_ref(), self.generation, rules)
    }

    /// The rules over the design that an edit left for later, if any, handed out once: run them anywhere
    /// ([`RulesJob::run`]) and hand the result back as [`Input::Rules`]. They need no board, so they are done long before
    /// a [`BoardJob`]; a newer edit replaces a job not taken yet.
    pub fn take_rules_job(&mut self) -> Option<RulesJob> {
        if !self.judging_pending() || self.judging == Some(self.generation) {
            return None;
        }
        self.judging = Some(self.generation);
        Some(RulesJob {
            generation: self.generation,
            build: Arc::clone(self.build.as_ref()?),
            retired: std::mem::take(&mut self.retired),
        })
    }

    /// Whether nobody has judged the design of the current text yet.
    fn judging_pending(&self) -> bool {
        self.is_current() && self.judged.as_ref().map(|j| j.0) != Some(self.generation)
    }

    /// Whether rules still run whose findings the clients will get.
    pub(super) fn is_checking(&self) -> bool {
        self.judging_pending() || self.rules_pending() || self.models_pending()
    }

    fn rules_done(&mut self, done: RulesDone) -> Vec<Output> {
        if done.generation != self.generation {
            return Vec::new();
        }
        self.judged = Some((done.generation, done.found));
        self.tell_findings(Cause::Rules, None)
    }

    /// The tests to run now, if any, handed out once: run them anywhere ([`TestJob::run`]) and hand the result back as
    /// [`Input::Tests`].
    pub fn take_test_job(&mut self) -> Option<TestJob> {
        self.tests.take_job(self.build.as_ref()?, self.generation)
    }

    /// The next comparison to make, handed out once: one that somebody asked for or looks at.
    pub fn take_compare_job(&mut self) -> Option<CompareJob> {
        let viewed = self.compared_views();
        self.comparisons
            .take_job(self.design.as_ref()?, self.generation, &viewed)
    }

    /// The next question about another design than the one that is shown, handed out once: run it anywhere
    /// ([`AsideJob::run`]) and hand the result back as [`Input::Aside`].
    pub fn take_aside_job(&mut self) -> Option<AsideJob> {
        self.asides.take_job(self.build.as_ref(), self.generation)
    }

    fn aside_done(&mut self, mut done: AsideDone) -> Vec<Output> {
        let is_current = self.asides.finish(&mut done, self.generation);
        let AsideDone { client, id, told, .. } = done;
        if !self.clients.contains_key(&client) {
            return Vec::new();
        }
        vec![match told {
            Ok(Told::Answer(result)) => self.answer(client, id, is_current, result),
            Ok(Told::Findings { findings, notes }) => {
                let reply = Reply::Done {
                    revision: self.revision,
                    findings,
                    written: Vec::new(),
                    notes,
                };
                Output::Send(client, ServerMessage::Reply { id, reply })
            }
            Ok(Told::Solved {
                of,
                fresh,
                pin,
                solved,
            }) => {
                return self.solved(client, id, is_current, (of, fresh, pin, *solved));
            }
            Err(no) => failed(client, id, no.code, no.message),
        }]
    }

    /// What solving came to: shown to who asked, or pinned.
    fn solved(
        &mut self,
        client: ClientId,
        id: RequestId,
        is_current: bool,
        (of, fresh, pin, solved): (Solvable, bool, Option<Actor>, Solved),
    ) -> Vec<Output> {
        match pin {
            Some(by) if is_current => self.pin(client, id, &by, of, solved),
            Some(_) => {
                let message = "the design changed while it was solved: solve it again".to_owned();
                vec![failed(client, id, codes::STALE, message)]
            }
            None => {
                let report = Box::new(solved.report.clone());
                if is_current {
                    self.shown_solution = Some(ShownSolution {
                        generation: self.generation,
                        of,
                        fresh,
                        solved,
                    });
                }
                let result = zap_protocol::QueryResult::Solve(report);
                vec![self.answer(client, id, is_current, result)]
            }
        }
    }
    fn compared_views(&self) -> BTreeSet<Sides> {
        let views = self.scenes.keys().filter_map(|view| match view {
            ViewKey::Diff { sides, .. } => Some(sides.clone()),
            _ => None,
        });
        views.collect()
    }
    /// Whether the current design has a fab target or pins whose rules nobody checked yet.
    fn rules_pending(&self) -> bool {
        self.is_current()
            && self.rules.as_ref().map(|r| r.0) != Some(self.generation)
            && self.design.as_ref().is_some_and(|b| b.checks_board())
    }

    /// Asks for the design rule findings of the current design when a fab target wants them and they are
    /// not there yet (laid out first if needed).
    fn want_rules(&mut self) {
        if (self.rules_pending() || self.models_pending())
            && let Some(design) = &self.design
        {
            self.board.request(design);
        }
    }

    /// Whether a STEP file of the current design was not imported yet.
    fn models_pending(&self) -> bool {
        self.is_current() && self.design.as_ref().is_some_and(|b| !b.has_models())
    }

    /// The findings of the current text and the sources they point into: the analysis' and those of the design rules,
    /// waivers these used no longer `waive.unused`, in path order.
    fn diagnostics(&self) -> (Vec<Diagnostic>, Sources) {
        let Some(build) = &self.build else {
            return Default::default();
        };
        let analysis = build.analysis(Checks::Edit);
        let (mut diagnostics, mut sources) = (analysis.diagnostics.clone(), analysis.sources.clone());
        let unused = zap_lang::facts::codes::WAIVE_UNUSED;
        for (_, RuleFindings { found, used }) in self.judged.iter().chain(&self.rules) {
            diagnostics.retain(|d| !(d.code == unused && used.contains(&d.span)));
            diagnostics.extend(found.iter().cloned());
            sources.add(build.world(), found);
        }
        let is_now = |generation: Option<u64>| generation == Some(self.generation);
        let asked = match (
            is_now(self.judged.as_ref().map(|j| j.0)),
            is_now(self.rules.as_ref().map(|r| r.0)),
        ) {
            (false, _) => Checks::Edit,
            (true, false) => Checks::Design,
            (true, true) => Checks::All,
        };
        if diagnostics.iter().any(|d| d.code == unused) {
            let undecided = build.undecided_waivers(asked);
            diagnostics.retain(|d| d.code != unused || !undecided.contains(&d.span));
        }
        if let Some(done) = self.tests.last() {
            done.add_to(&mut diagnostics, &mut sources);
        }
        if self.assets.are_loading() {
            // It is there; nobody has read it yet.
            diagnostics.retain(|d| d.code != zap_lang::query::codes::IMPORT_MISSING);
        }
        let models = build.model_findings();
        diagnostics.extend(models.iter().cloned());
        sources.add(build.world(), models);
        zap_base::diag::normalize_by_path(&mut diagnostics, &sources);
        (diagnostics, sources)
    }

    /// [`Editor::compose_findings`] of a new build. The key of its board is made at the same time where a client looks at
    /// that: both read the whole design, and neither reads the other.
    fn compose_beside_board(&self) -> Vec<Report> {
        let build = self.build.as_deref().filter(|_| self.board.seen().is_some());
        std::thread::scope(|scope| {
            // Where no thread starts, whoever wants the key makes it.
            let key = move || build.filter(|b| b.elaborated().elaborated).map(Build::board_key);
            let _ = std::thread::Builder::new().spawn_scoped(scope, key);
            self.compose_findings()
        })
    }

    fn compose_findings(&self) -> Vec<Report> {
        let (diagnostics, sources) = self.diagnostics();
        zap_base::diag::report_all(&diagnostics, &sources)
    }

    /// Runs the rules and the board layout an edit left for later here, and the tests that somebody asked for, as an
    /// adapter without workers and a simulator would.
    pub fn settle(&mut self) -> Vec<Output> {
        let mut out = Vec::new();
        loop {
            if let Some(job) = self.take_rules_job() {
                out.extend(self.handle(Input::Rules(job.run())));
            } else if let Some(job) = self.take_board_job() {
                out.extend(self.handle(Input::Board(job.run())));
            } else if let Some(job) = self.take_compare_job() {
                out.extend(self.handle(Input::Compared(job.run())));
            } else if let Some(job) = self.take_aside_job() {
                out.extend(self.handle(Input::Aside(job.run())));
            } else if let Some(job) = self.take_test_job() {
                out.extend(self.handle(Input::Tests(job.run(None))));
            } else {
                return out;
            }
        }
    }

    /// The scene of a subscribed view after a change: the board through [`BoardState`].
    fn build_view(&mut self, view: &ViewKey) -> Option<Drawn> {
        let Some(design) = &self.design else {
            return views::draw_labelled(view, None, &self.labels);
        };
        match view {
            ViewKey::Board => {
                let shared = self.views.shared(design, &self.labels);
                Some(self.board.scene(view, design, &shared))
            }
            ViewKey::Schematic { sheet } => {
                let sheet = views::sheet_path(sheet)?;
                Some(self.views.sheet(view, design, &self.labels, &sheet))
            }
            ViewKey::File { .. } | ViewKey::Diff { .. } => None,
        }
    }

    /// A finished board job: its design rule findings when they are the current analysis', and a scene
    /// delta to the board's subscribers when it settles what they see; sent as one delta at the same
    /// revision with the cause [`Cause::Board`].
    fn board_done(&mut self, done: BoardDone) -> Vec<Output> {
        let settled = done.generation() == self.generation && self.is_current();
        let mut out = self.tell_board(done);
        if settled {
            out.extend(self.keep_pins());
        }
        out
    }

    /// Writes what the solvers that run by themselves found for the settled design, as one step: the next build finds
    /// it pinned and has nothing left to write.
    fn keep_pins(&mut self) -> Vec<Output> {
        let Some(design) = self.design.clone() else {
            return Vec::new();
        };
        if design.checks_board() && !self.board.settle(&design) {
            return Vec::new();
        }
        let Some(edits) = self.pin_edits(design.pin_writes()) else {
            return Vec::new();
        };
        if edits.files.is_empty() {
            return Vec::new();
        }
        let submission = Submission {
            intent: Some("pin what was arranged".to_owned()),
            ..Submission::of(&Actor::solver())
        };
        if self.session.submit_text(submission, edits).is_err() {
            return Vec::new();
        }
        let news = self.publish();
        let mut out = self.write_through(false);
        out.extend(news);
        out
    }

    /// The files of the lock with their new texts as edits; `None` where one has no place in the project.
    fn pin_edits(&self, writes: Vec<zap_build::pins::PinWrite>) -> Option<TextEdits> {
        let mut edits = TextEdits::new();
        for write in writes {
            let Ok(path) = VPath::new(&write.path) else {
                continue;
            };
            let pushed = match self.session.project().text(&path) {
                Some(old) => edits.push_edits(
                    &path,
                    vec![TextEdit {
                        start: 0,
                        end: u32::try_from(old.len()).unwrap_or(u32::MAX),
                        insert: write.text,
                    }],
                ),
                None => edits.push_create(&path, write.text),
            };
            pushed.ok()?;
        }
        Some(edits)
    }

    /// Answers [`Request::Quote`]: a new quote for the design as it is, pinned as a step of `by`.
    fn quote(&mut self, client: ClientId, id: RequestId, by: &Actor) -> Vec<Output> {
        let no_design = |message: &str| vec![failed(client, id, codes::NO_DESIGN, message.to_owned())];
        let Some(design) = self.design.clone().filter(|_| self.is_current()) else {
            return no_design("the text has no design now: a quote is for what is written");
        };
        self.board.settle(&design);
        let ask = zap_solvers::solver::Ask::Solve(zap_solvers::solver::Bounds::All);
        let quoted = match design.quote(&ask, None) {
            Some(Ok(quoted)) => quoted,
            Some(Err(problem)) => {
                return vec![failed(client, id, problem.code.as_str(), problem.message)];
            }
            None => return no_design("without a design there is nothing to quote"),
        };
        let Some(write) = quoted.write() else {
            return vec![done(client, id, self.revision)];
        };
        let Some(edits) = self.pin_edits(vec![write]) else {
            return vec![failed(
                client,
                id,
                codes::BAD_EDIT,
                "the lock cannot be written".to_owned(),
            )];
        };
        let submission = Submission {
            intent: Some(format!("quote {}", quoted.context)),
            ..Submission::of(by)
        };
        let result = self.session.submit_text(submission, edits);
        self.after(client, id, result)
    }

    /// Answers [`Request::Solve`]: pins what [`zap_protocol::Query::Solve`] showed last where it is about the same text, else
    /// what comes of solving now.
    fn solve(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: Actor,
        of: Solvable,
        fresh: bool,
    ) -> Vec<Output> {
        if self.design.is_none() || !self.is_current() {
            let message = "the text has no design now: what is solved is what is written".to_owned();
            return vec![failed(client, id, codes::NO_DESIGN, message)];
        }
        let shown = self.shown_solution.take();
        match shown.filter(|s| (s.generation, s.of, s.fresh) == (self.generation, of, fresh)) {
            Some(shown) => self.pin(client, id, &by, of, shown.solved),
            None => {
                let pin = Some(by);
                self.asides.ask(client, id, Asked::Solve { of, fresh, pin });
                Vec::new()
            }
        }
    }

    /// Writes what was solved as a step of `by`.
    fn pin(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        of: Solvable,
        solved: Solved,
    ) -> Vec<Output> {
        if let Some(why) = solved.report.refused {
            return vec![failed(client, id, codes::NOT_SOLVED, why)];
        }
        self.write_lock(
            client,
            id,
            by,
            format!("solve {}", of.name()),
            solved.writes,
            Vec::new(),
        )
    }

    /// Puts files of the lock and of the supply into the project as one step of `by`.
    fn write_lock(
        &mut self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        intent: String,
        writes: Vec<zap_build::pins::PinWrite>,
        notes: Vec<Report>,
    ) -> Vec<Output> {
        let Some(edits) = self.pin_edits(writes) else {
            let message = "the lock cannot be written".to_owned();
            return vec![failed(client, id, codes::BAD_EDIT, message)];
        };
        if edits.files.is_empty() {
            return vec![done(client, id, self.revision)];
        }
        let submission = Submission {
            intent: Some(intent),
            ..Submission::of(by)
        };
        let result = self.session.submit_text(submission, edits);
        self.after_noted(client, id, result.map(|outcome| (outcome, notes)))
    }

    /// Answers [`Request::FetchOffers`] with what a distributor tells the adapter.
    fn fetch_offers(&mut self, client: ClientId, id: RequestId, by: &Actor) -> Vec<Output> {
        if let Err(problem) = rights::admit(by, Act::AddFile(zap_solvers::supply::SUPPLY_DIR)) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let Some(build) = self.design.clone().filter(|_| self.is_current()) else {
            let message = "the text has no design now: offers are for the parts that are written".to_owned();
            return vec![failed(client, id, codes::NO_DESIGN, message)];
        };
        vec![Output::Fetch(Box::new(FetchJob::new(client, id, by, build)))]
    }
    /// Answers [`Request::Export`] with what the adapter makes of the design as it is.
    fn export(&mut self, client: ClientId, id: RequestId, by: &Actor, with_errors: bool) -> Vec<Output> {
        if let Err(problem) = rights::admit(by, Act::Export { with_errors }) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let Some(build) = self.design.clone().filter(|_| self.is_current()) else {
            let message = "the text has no design now: what is made is what is written".to_owned();
            return vec![failed(client, id, codes::NO_DESIGN, message)];
        };
        vec![Output::Export(Box::new(ExportJob {
            client,
            id,
            build,
            with_errors,
        }))]
    }

    /// The libraries on this machine.
    pub fn libraries(&self) -> Option<Arc<dyn Libraries>> {
        self.options.libraries.clone()
    }

    /// Has the adapter take a part of a library ([`Request::AddPart`]).
    fn add_part(
        &self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        source: String,
        part: String,
    ) -> Vec<Output> {
        // Which files there will be, only the library knows; its package is where they go.
        let place = format!("{}/{source}/{MANIFEST}", zap_build::library::LIBRARY_DIR);
        let groups = BTreeSet::from([OpGroup::Project]);
        let verdict = rights::judge_files(by, Act::Change(&groups), [place.as_str(), MANIFEST]);
        let writes = match verdict {
            Ok(verdict) => matches!(verdict, rights::Verdict::Commit(_)),
            Err(problem) => return vec![failed(client, id, problem.code.as_str(), problem.message)],
        };
        vec![Output::Add(Box::new(AddingJob {
            client,
            id,
            by: by.clone(),
            source,
            part,
            writes,
        }))]
    }

    /// Has the adapter take in the part that somebody proposed.
    fn accept_part(&self, client: ClientId, id: RequestId, by: &Actor, part: &PartAddition) -> Vec<Output> {
        let groups = BTreeSet::from([OpGroup::Project]);
        let manifest = part.dependency.is_some().then_some(MANIFEST);
        let files = part.files.iter().map(String::as_str).chain(manifest);
        if let Err(problem) = rights::judge_files(by, Act::Accept(&groups), files) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        vec![Output::Add(Box::new(AddingJob {
            client,
            id,
            by: by.clone(),
            source: part.source.clone(),
            part: part.id.clone(),
            writes: true,
        }))]
    }

    fn part_added(&mut self, AddingDone { job, result }: AddingDone) -> Vec<Output> {
        let AddingJob {
            client,
            id,
            by,
            source,
            part,
            writes,
        } = job;
        let taken = match result {
            Ok(taken) => taken,
            Err(why) => {
                let reply = Reply::Failed {
                    code: why.code,
                    message: why.message,
                    findings: why.findings,
                };
                return vec![Output::Send(client, ServerMessage::Reply { id, reply })];
            }
        };
        if !writes && !(taken.files.is_empty() && taken.dependency.is_none()) {
            let addition = PartAddition {
                source,
                id: part,
                dependency: taken.dependency,
                files: taken.files,
            };
            let result = self.session.propose_part(&by, addition);
            return self.after(client, id, result);
        }
        // The watcher tells of it too, but later than an operation that imports the part.
        let mut out = match taken.dependencies {
            Some(dependencies) => self.dependencies_changed(dependencies),
            None => Vec::new(),
        };
        self.session.part_taken(&source, &part);
        out.extend(self.publish());
        let manifest = taken.dependency.map(|_| MANIFEST.to_owned());
        let reply = Reply::Done {
            revision: self.revision,
            findings: Vec::new(),
            written: taken.files.into_iter().chain(manifest).collect(),
            notes: Vec::new(),
        };
        out.push(Output::Send(client, ServerMessage::Reply { id, reply }));
        out
    }
    fn tell_board(&mut self, done: BoardDone) -> Vec<Output> {
        let view = ViewKey::Board;
        if let Some((generation, rules)) = done.rules()
            && generation == self.generation
        {
            self.rules = Some((generation, rules.clone()));
            self.currents = done.currents();
        }
        let scene = match self.scenes.get(&view).cloned() {
            None => {
                self.board.done(&view, None, done);
                None
            }
            Some(old) => {
                let design = self.design.as_deref();
                let shared = design.map(|build| self.views.shared(build, &self.labels));
                let new = self.board.done(&view, design.zip(shared.as_ref()), done);
                new.and_then(|new| {
                    let delta = changed(&old, &new);
                    self.scenes.insert(view.clone(), new);
                    delta
                })
            }
        };
        // The job may have imported models: what is wrong with them is known now.
        self.tell_findings(Cause::Board, scene)
    }

    /// Tells the clients what a job in the background changed: the findings as they are composed now, a scene, and whether
    /// rules still run.
    fn tell_findings(&mut self, cause: Cause, scene: Option<zap_protocol::SceneDelta>) -> Vec<Output> {
        let composed = self.compose_findings();
        let findings = (composed != self.findings).then(|| composed.clone());
        self.findings = composed;
        let scenes = scene
            .into_iter()
            .map(|scene| (scene.view.clone(), scene))
            .collect();
        self.tell_change(&cause, findings, &scenes)
    }

    /// Tells the clients of `findings` and `scenes` that changed at the same revision, and whether rules still run.
    fn tell_change(
        &mut self,
        cause: &Cause,
        findings: Option<Vec<Report>>,
        scenes: &BTreeMap<ViewKey, zap_protocol::SceneDelta>,
    ) -> Vec<Output> {
        let checking = self.is_checking();
        let changed = std::mem::replace(&mut self.told_checking, checking) != checking;
        if findings.is_none() && scenes.is_empty() && !changed {
            return Vec::new();
        }
        self.clients
            .iter()
            .filter(|(_, c)| c.participant.is_some())
            .filter_map(|(id, c)| {
                let sub = &c.subscription;
                let delta = Delta {
                    base: self.revision,
                    revision: self.revision,
                    cause: cause.clone(),
                    files: Vec::new(),
                    proposals: None,
                    findings: findings.clone().filter(|_| sub.findings),
                    checking,
                    scenes: c.scenes(scenes),
                };
                let checked = changed && sub.findings;
                (delta.findings.is_some() || !delta.scenes.is_empty() || checked)
                    .then_some(Output::Send(*id, ServerMessage::Delta(delta)))
            })
            .collect()
    }

    /// Finished tests: the answers to who asked, and their findings.
    fn tests_done(&mut self, done: TestsDone) -> Vec<Output> {
        let result = zap_protocol::QueryResult::Tests(done.answer());
        let asked = self.tests.finish(done, self.generation);
        let mut out = self.tell_findings(Cause::Tests, None);
        let known = |c: &ClientId| self.clients.contains_key(c);
        let asked = asked.into_iter().filter(|(client, _)| known(client));
        out.extend(asked.map(|(client, id)| self.answer(client, id, true, result.clone())));
        out
    }

    /// A comparison is made: its pictures for who looks at them, and the answers for who asked.
    fn compared(&mut self, done: CompareDone) -> Vec<Output> {
        let (sides, asked) = self.comparisons.finish(done, self.generation);
        let mut scenes = BTreeMap::new();
        if let Some(made) = self.comparisons.last(&sides) {
            let views = self.scenes.iter_mut();
            let views =
                views.filter(|(view, _)| matches!(view, ViewKey::Diff { sides: of, .. } if *of == sides));
            for (view, drawn) in views {
                let new = made.draw(view).unwrap_or_else(|| views::empty(view));
                if let Some(delta) = changed(drawn, &new) {
                    scenes.insert(view.clone(), delta);
                }
                *drawn = new;
            }
        }
        let mut out = self.tell_change(&Cause::Views, None, &scenes);
        for (client, id, made) in asked {
            if !self.clients.contains_key(&client) {
                continue;
            }
            out.push(match made {
                Ok(made) => self.answer(client, id, self.is_current(), diff_answer(&made)),
                Err(no) => failed(client, id, no.code, no.message),
            });
        }
        out
    }
    /// The participants, in name order.
    pub fn participants(&self) -> Vec<Participant> {
        let mut out: Vec<Participant> = self
            .clients
            .values()
            .filter_map(|c| c.participant.clone())
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        // The holder of a token is one participant however many connections it has; the last one tells where it looks.
        out.dedup_by(|later, earlier| {
            let same = later.name == earlier.name;
            if same {
                std::mem::swap(later, earlier);
            }
            same
        });
        out
    }

    /// Tells the time, in seconds since 1970: rights end, and with a new day waivers. Whoever has no rights left is
    /// disconnected.
    pub fn set_time(&mut self, now: u64) -> Vec<Output> {
        self.registry.set_time(now);
        let mut out = self.cut_off();
        let date = self.date.at(now);
        if date != self.date {
            self.date = date;
            self.session.set_inputs(date.inputs());
            out.extend(self.rebuild_for(&Cause::Date));
        }
        out
    }

    /// Lets the holder of the token with `hash` take part as `grant`. Only the owner gives rights.
    pub fn grant(&mut self, by: Authority, grant: Grant, hash: TokenHash) -> Result<(), Diagnostic> {
        if by != Authority::Owner {
            return Err(Diagnostic::error(
                rights::codes::HUMAN_ONLY,
                zap_base::diag::Span::DETACHED,
                "only the owner gives rights".to_owned(),
            ));
        }
        if self.participants().iter().any(|p| p.name == grant.id.0) {
            return Err(Diagnostic::error(
                rights::codes::BAD_GRANT,
                zap_base::diag::Span::DETACHED,
                format!("`{}` takes part already, without a token", grant.id),
            ));
        }
        self.registry.issue(grant, hash)?;
        self.remember = true;
        Ok(())
    }

    /// Takes the rights of `id` away and ends its connections; its open proposals stay for a person to decide on.
    /// `None` when it has none.
    pub fn revoke(&mut self, id: &ParticipantId) -> Option<Vec<Output>> {
        if !self.registry.revoke(id) {
            return None;
        }
        self.remove_peer(id);
        let mut out = self.cut_off();
        out.extend(self.remember());
        out.extend(self.keep_proposals());
        Some(out)
    }

    /// When [`Editor::set_time`] has something to do again, in seconds since 1970, if nothing happens before.
    pub fn next_end(&self) -> Option<u64> {
        self.registry.next_end()
    }
    /// Whom the token with `hash` was made for, while its rights last.
    pub fn holder(&self, hash: &TokenHash) -> Option<&Grant> {
        self.registry.find(hash)
    }

    fn cut_off(&mut self) -> Vec<Output> {
        let gone: Vec<ClientId> = self
            .clients
            .iter()
            .filter(|(_, c)| match &c.authority {
                Authority::Owner => false,
                Authority::Token(hash) => self.registry.find(hash).is_none(),
            })
            .map(|(id, _)| *id)
            .collect();
        let mut out = Vec::new();
        for client in gone {
            self.clients.remove(&client);
            let fault = ServerMessage::Fault {
                code: rights::codes::NO_ACCESS.as_str().to_owned(),
                message: "the token has ended or was revoked".to_owned(),
            };
            out.push(Output::Send(client, fault));
            out.push(Output::Disconnect(client));
        }
        if !out.is_empty() {
            self.drop_unused_scenes();
            out.extend(self.participants_changed());
        }
        out
    }

    fn remember(&mut self) -> Option<Output> {
        std::mem::take(&mut self.remember).then(|| Output::Remember(self.remembered()))
    }

    /// Handles one input and returns what to do.
    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        let mut out = self.start(input);
        out.extend(self.show_first());
        out.extend(self.finish());
        out
    }

    /// The first part of [`Editor::handle`]: what must not wait until everything is drawn again, the texts that a
    /// transaction changed. [`Editor::show_first`] and [`Editor::finish`] have the rest, the reply included.
    pub fn start(&mut self, input: Input) -> Vec<Output> {
        let mut out = self.tell_outcome();
        out.extend(self.take(input));
        out
    }

    /// [`Editor::start`] of an input that [writes](Input::is_write), while the news of the transactions before it
    /// still wait: [`Editor::finish`] tells of all of them at once, and draws once.
    pub fn start_next(&mut self, input: Input) -> Vec<Output> {
        match input.is_write() {
            true => self.take(input),
            false => self.start(input),
        }
    }

    /// The new texts, and what a person looks for first: a part that was moved is where it is now, before the design is
    /// checked and everything drawn again. [`Editor::finish`] tells the rest at the same revision. All of the news where
    /// nothing moved.
    pub fn show_first(&mut self) -> Vec<Output> {
        if self.untold.is_empty() && !self.arrived {
            return Vec::new();
        }
        self.news()
    }

    /// What is left after [`Editor::start`] and [`Editor::show_first`].
    pub fn finish(&mut self) -> Vec<Output> {
        let mut out = self.tell_outcome();
        out.extend(self.contexts_news());
        out.extend(self.tend());
        out
    }

    /// What there is to do after rights were given or a working tree was added.
    pub fn tend(&mut self) -> Vec<Output> {
        let mut out = self.load_assets();
        out.extend(self.tend_peers());
        out.extend(self.tell_modules());
        out.extend(self.remember());
        out.extend(self.keep_proposals());
        out
    }

    /// Those of a working tree are left out: they are made again from the tree.
    fn keep_proposals(&mut self) -> Option<Output> {
        let standing = self.standing();
        let now: Vec<_> = self
            .session
            .stamps()
            .filter(|(id, _)| !standing.contains(id))
            .collect();
        if now == self.kept {
            return None;
        }
        self.kept = now;
        Some(Output::KeepProposals(self.session.keep(&standing)))
    }

    /// Opens the proposals of an earlier run again ([`Output::KeepProposals`]), before anybody connects.
    pub fn restore_proposals(&mut self, kept: Vec<KeptProposal>) {
        self.session.restore(kept);
        self.proposals = self.session.proposals();
    }

    /// Who changed what since the last commit in Git.
    pub fn uncommitted(&self) -> Uncommitted {
        self.session.uncommitted()
    }
    fn take(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::Connect(id, authority) => {
                let client = Client {
                    authority,
                    participant: None,
                    subscription: Subscription::default(),
                    solids: false,
                    open: BTreeSet::new(),
                    open_dependencies: BTreeSet::new(),
                };
                self.clients.insert(id, client);
                Vec::new()
            }
            Input::Disconnect(id) => match self.clients.remove(&id) {
                Some(Client {
                    participant: Some(_), ..
                }) => {
                    self.drop_unused_scenes();
                    self.participants_changed()
                }
                _ => Vec::new(),
            },
            Input::Message(client, message) => self.request(client, message),
            Input::Disk(changes) => self.disk(&Actor::disk(), changes),
            Input::Modules(changes) => self.modules_changed(changes),
            Input::Head(changes) => self.head(changes),
            Input::Idle => {
                let mut out = self.write_through(true);
                // The pins of a design with a board are kept once that is laid out.
                if self.is_current() && self.design.as_ref().is_some_and(|b| !b.checks_board()) {
                    out.extend(self.keep_pins());
                }
                out
            }
            Input::NotWritten(writes) => {
                self.not_written(writes);
                Vec::new()
            }
            Input::Documents(changes) => self.documents_changed(changes),
            Input::Dependencies(now) => self.dependencies_changed(now),
            Input::Read { path, text } => self.document_read(&path, text),
            Input::Asset { path, data } => self.asset_read(&path, data),
            Input::Created {
                client,
                id,
                path,
                result,
            } => self.file_created(client, id, path, result),
            Input::Vcs(report) => self.vcs_changed(report.map(|r| *r)),
            Input::Staged { client, id, result } => self.staged(client, id, result),
            Input::Board(done) => self.board_done(done),
            Input::Rules(done) => self.rules_done(done),
            Input::Documented(DocumentDone { client, id, result }) => vec![match result {
                Ok(result) => self.answer(client, id, self.is_current(), result),
                Err((code, message)) => failed(client, id, &code, message),
            }],
            Input::Exported(ExportDone { client, id, result }) => {
                let reply = match result {
                    Ok(made) => Reply::Done {
                        revision: self.revision,
                        findings: made.findings,
                        written: made.written,
                        notes: Vec::new(),
                    },
                    Err(why) => Reply::Failed {
                        code: why.code,
                        message: why.message,
                        findings: why.findings,
                    },
                };
                vec![Output::Send(client, ServerMessage::Reply { id, reply })]
            }
            Input::Fetched(FetchDone {
                client,
                id,
                by,
                result,
            }) => match result {
                Ok(offers) => {
                    let notes = offers.reports();
                    let intent = "fetch offers".to_owned();
                    self.write_lock(client, id, &by, intent, vec![offers.file], notes)
                }
                Err(why) => vec![failed(client, id, &why.code, why.message)],
            },
            Input::Added(done) => self.part_added(*done),
            Input::Tests(done) => self.tests_done(done),
            Input::TestsFailed(why) => {
                let message = format!("the tests ended without a result: {why}");
                let waiting = self.tests.give_up().into_iter();
                let refused = waiting.map(|(client, id)| failed(client, id, codes::TESTS, message.clone()));
                refused.collect()
            }
            Input::Compared(done) => self.compared(done),
            Input::CompareFailed(why) => match self.comparisons.give_up(&why) {
                Some(done) => self.compared(done),
                None => Vec::new(),
            },
            Input::Aside(done) => self.aside_done(done),
            Input::Fitted(FitDone { client, id, result }) => vec![match result {
                Ok(info) => {
                    let current = self.is_current();
                    self.answer(client, id, current, zap_protocol::QueryResult::Model(info))
                }
                Err((code, message)) => failed(client, id, &code, message),
            }],
            Input::Peer(id, files) => self.peer_read(&id, files),
            Input::PeerNotWritten(id, writes) => {
                self.peer_not_written(&id, writes);
                Vec::new()
            }
        }
    }

    /// Who the client is and what it may do now.
    fn actor(&self, client: ClientId) -> Result<Actor, (&'static str, String)> {
        let nobody = || (codes::NO_HELLO, "say hello first".to_owned());
        let known = self.clients.get(&client).ok_or_else(nobody)?;
        let you = known.participant.as_ref().ok_or_else(nobody)?;
        let rights = match &known.authority {
            Authority::Owner => you.rights.clone(),
            // The rights as they are now, not as they were when it said hello, but no more than the seat it got.
            Authority::Token(hash) => {
                let grant = self.registry.find(hash).ok_or_else(no_access)?;
                grant.rights.clone().at_most(you.rights.level)
            }
        };
        Ok(Actor {
            id: ParticipantId::new(you.name.clone()),
            kind: you.kind,
            rights,
        })
    }
    fn request(&mut self, client: ClientId, message: ClientMessage) -> Vec<Output> {
        let ClientMessage { id, request } = message;
        if let Request::Hello(hello) = request {
            return self.hello(client, id, hello);
        }
        let by = match self.actor(client) {
            Ok(actor) => actor,
            Err((code, message)) => return vec![failed(client, id, code, message)],
        };
        match request {
            Request::Hello(_) => Vec::new(),
            Request::Subscribe(subscription) => self.subscribe(client, id, subscription),
            Request::Solids => {
                if let Some(c) = self.clients.get_mut(&client) {
                    c.solids = true;
                }
                vec![self.solids(client, id)]
            }
            Request::EditText(edit) => self.edit_text(client, id, &by, edit),
            Request::Apply(apply) => {
                if let Some(first) = self.load_for(client, id, &apply) {
                    return first;
                }
                if apply.dry_run {
                    return self.dry_run(client, id, &apply.ops);
                }
                let submission = Submission {
                    by,
                    base: apply.base,
                    live: false,
                    propose: apply.propose,
                    intent: apply.intent,
                };
                let result = self.session.submit_noted(submission, &apply.ops);
                self.after_noted(client, id, result)
            }
            Request::Undo => {
                let result = self.session.undo(&by);
                self.after(client, id, result)
            }
            Request::Redo => {
                let result = self.session.redo(&by);
                self.after(client, id, result)
            }
            Request::Accept { proposal } => {
                if let Some(part) = self.session.proposed_part(proposal) {
                    return self.accept_part(client, id, &by, part);
                }
                let result = self.session.accept(&by, proposal);
                self.after(client, id, result)
            }
            Request::Reject { proposal } => {
                let result = self.session.reject(&by, proposal).map(|_| Outcome::Unchanged);
                self.after(client, id, result)
            }
            Request::Presence(presence) => self.presence(client, id, presence),
            Request::Query(query) => self.query(client, id, &query),
            Request::AddFile { path, data } => self.add_file(client, id, &by, path, data),
            Request::Exchange(message) => self.exchange(client, id, &by, message),
            Request::AddDocument { template } => self.add_document(client, id, &by, template),
            Request::Command { command, args, to } => {
                self.command(client, id, &by, &command, &args, to.as_deref())
            }
            Request::Show { build } => self.show(client, id, &by, build),
            Request::ShowDesignators { designators } => self.show_designators(client, id, &by, &designators),
            Request::Open { path } => self.open_document(client, id, &path),
            Request::Resolve { merge, choices } => {
                if let Err(problem) = rights::admit(&by, Act::Settle) {
                    return vec![failed(client, id, problem.code.as_str(), problem.message)];
                }
                self.resolve(client, id, &by, merge, choices)
            }
            Request::Trust { modules, scope } => self.trust(client, id, &by, &modules, scope),
            Request::Solve { of, fresh } => self.solve(client, id, by, of, fresh),
            Request::FetchOffers => self.fetch_offers(client, id, &by),
            Request::Quote => self.quote(client, id, &by),
            Request::Export { with_errors } => self.export(client, id, &by, with_errors),
            Request::AddPart { source, id: part } => self.add_part(client, id, &by, source, part),
        }
    }

    fn query(&mut self, client: ClientId, id: RequestId, query: &zap_protocol::Query) -> Vec<Output> {
        if let zap_protocol::Query::Drawing { .. } = query {
            return self.ask_drawing(client, id, query);
        }
        if query.is_of_document() {
            return self.ask_document(client, id, query);
        }
        if let zap_protocol::Query::Part { .. } = query {
            self.asides.ask(client, id, Asked::Part(Box::new(query.clone())));
            return Vec::new();
        }
        // The build of a module alone is of no context.
        let shown = self
            .contexts
            .context
            .as_deref()
            .filter(|_| self.options.module.is_none());
        if query.context().is_some() && query.context() != shown {
            self.asides.ask(client, id, Asked::Query(Box::new(query.clone())));
            return Vec::new();
        }
        if let zap_protocol::Query::Solve { of, fresh } = query {
            let asked = Asked::Solve {
                of: of.unwrap_or_default(),
                fresh: fresh.unwrap_or(false),
                pin: None,
            };
            self.asides.ask(client, id, asked);
            return Vec::new();
        }
        if let zap_protocol::Query::Findings { .. } = query {
            let (diagnostics, sources) = self.diagnostics();
            // Rules run in jobs of their own; until those are done not everything is said.
            let complete = !self.is_checking();
            return match crate::editor::query::findings(&diagnostics, &sources, query) {
                Ok(result) => vec![self.answer(client, id, complete, result)],
                Err(no) => vec![failed(client, id, no.code, no.message)],
            };
        }
        if matches!(query, zap_protocol::Query::Ready { .. }) {
            return vec![self.ready(client, id)];
        }
        if matches!(query, zap_protocol::Query::Contexts) {
            let list = zap_protocol::QueryResult::Contexts(Box::new(self.contexts.clone()));
            return vec![self.answer(client, id, true, list)];
        }
        // The copper is looked at in the background, and no question waits for it: until then the last answer stands.
        if let zap_protocol::Query::Currents { net, map } = query
            && self.is_checking()
        {
            let known = self.currents.as_ref().map(|(found, laid_out)| {
                crate::editor::current::report(
                    found,
                    &laid_out.board,
                    net.as_deref(),
                    map.unwrap_or_default(),
                )
            });
            let result = zap_protocol::QueryResult::Currents(Box::new(known.unwrap_or_default()));
            return vec![self.answer(client, id, false, result)];
        }
        if let Some(sides) = query.sides() {
            if self.design.is_none() {
                let message = "the design has not elaborated yet".to_owned();
                return vec![failed(client, id, codes::NO_DESIGN, message)];
            }
            return match self.comparisons.known(&sides, self.generation) {
                Some(Ok(made)) => vec![self.answer(client, id, self.is_current(), diff_answer(made))],
                Some(Err(no)) => vec![failed(client, id, no.code, no.message.clone())],
                None => {
                    self.comparisons.ask(client, id, sides);
                    Vec::new()
                }
            };
        }
        // The design may be older than the text; what a query says about the text never is.
        let about_design = query.about() != About::Text;
        let build = match about_design {
            true => self.design.as_ref().or(self.build.as_ref()),
            false => self.build.as_ref(),
        };
        let Some(build) = build else {
            let message = format!("the project has no root file `{}`", self.root);
            return vec![failed(client, id, codes::NO_DESIGN, message)];
        };
        if let (zap_protocol::Query::Netlist, Some(why)) = (query, build.unmade()) {
            let message = format!("the design is not complete: {}", why.message);
            return vec![failed(client, id, codes::NO_DESIGN, message)];
        }
        self.board.settle(build);
        if let zap_protocol::Query::Tests { name, probes } = query {
            let wanted = super::testing::Wanted::of(name, probes);
            if let Some(done) = self.tests.known(self.generation, &wanted) {
                let result = zap_protocol::QueryResult::Tests(done.answer());
                return vec![self.answer(client, id, true, result)];
            }
            self.tests.ask(client, id, wanted);
            return Vec::new();
        }
        if let zap_protocol::Query::Model { path, on, shape } = query {
            let shape = shape.unwrap_or_default();
            return vec![match self.fit(build, (client, id), path, on.as_deref(), shape) {
                Ok(job) => Output::Fit(Box::new(job)),
                Err((code, message)) => failed(client, id, code, message),
            }];
        }
        if let Some(result) = self.routing.answer(build, query) {
            return vec![self.answer(client, id, self.is_current(), result)];
        }
        if let (Some(view), true) = (query.view(), self.design.is_some()) {
            let build = Arc::clone(build);
            return vec![match self.ask_sources(&build, &view, query) {
                Ok(result) => self.answer(client, id, self.is_current(), result),
                Err(no) => failed(client, id, no.code, no.message),
            }];
        }
        match crate::editor::query::answer(build, query, None) {
            Ok(result) => vec![self.answer(client, id, !about_design || self.is_current(), result)],
            Err(no) => vec![failed(client, id, no.code, no.message)],
        }
    }

    /// The verdict from the findings the session has, so that it lays out and checks nothing here.
    fn ready(&mut self, client: ClientId, id: RequestId) -> Output {
        let Some(build) = &self.build else {
            let message = format!("the project has no root file `{}`", self.root);
            return failed(client, id, codes::NO_DESIGN, message);
        };
        self.board.settle(build);
        let (diagnostics, sources) = self.diagnostics();
        let checking = self.is_checking();
        let report = crate::editor::ready::report(build, &build.ready_by(&diagnostics), sources, checking);
        let result = zap_protocol::QueryResult::Ready(Box::new(report));
        self.answer(client, id, !checking, result)
    }

    fn ask_document(&mut self, client: ClientId, id: RequestId, query: &zap_protocol::Query) -> Vec<Output> {
        let build = self.design.as_ref().or(self.build.as_ref());
        if let Some(build) = build {
            self.board.settle(build);
        }
        let project = self.session.project();
        let opened = self.documents.loaded.iter();
        let texts = opened.filter_map(|path| Some((path.to_string(), project.text(path)?)));
        let question = DocumentQuestion {
            query: query.clone(),
            build: build.cloned(),
            texts: texts.collect(),
            date: match self.date {
                SessionDate::Stated(date) => Some(date),
                _ => None,
            },
        };
        vec![Output::Document(Box::new(DocumentJob { client, id, question }))]
    }

    /// The job that answers [`zap_protocol::Query::Model`]: `path` is a file of the project, `on` a part.
    fn fit(
        &self,
        build: &Arc<Build>,
        request: (ClientId, RequestId),
        path: &str,
        on: Option<&str>,
        shape: bool,
    ) -> Result<FitJob, (&'static str, String)> {
        let Some(source) = self.options.models.clone() else {
            return Err((codes::NO_MODELS, "nobody imports STEP files here".to_owned()));
        };
        let known = VPath::new(path).ok().filter(|p| self.documents.contains(p));
        let Some(file) = known else {
            return Err((codes::UNREADABLE, format!("the project has no file `{path}`")));
        };
        let question = ModelQuestion::new(build, file.to_string(), on, shape, source)?;
        let board = build.laid_out().map(|l| &l.board).or(self.board.seen());
        Ok(match board {
            Some(board) => FitJob::new(request, question.on_board(board), None),
            None => FitJob::new(request, question, on.map(|_| Arc::clone(build))),
        })
    }

    fn answer(
        &self,
        client: ClientId,
        id: RequestId,
        current: bool,
        result: zap_protocol::QueryResult,
    ) -> Output {
        let answer = Box::new(zap_protocol::Answer {
            revision: self.revision,
            current,
            result,
        });
        Output::Send(client, ServerMessage::Answer { id, answer })
    }

    /// Hands a command to the window it is for. Only what the registry says changes no design: the person there would
    /// be the author of anything else.
    fn command(
        &self,
        client: ClientId,
        id: RequestId,
        by: &Actor,
        command: &str,
        args: &Args,
        to: Option<&str>,
    ) -> Vec<Output> {
        if let Err(problem) = rights::admit(by, Act::Show) {
            return vec![failed(client, id, problem.code.as_str(), problem.message)];
        }
        let args = match CommandId::read(command, args) {
            Ok((known, args)) if known.spec().invoke == Invoke::Screen => args,
            Ok(_) => {
                let message =
                    format!("`{command}` is not a command for a window: ask or change the design yourself");
                return vec![failed(client, id, codes::BAD_COMMAND, message)];
            }
            Err(e) => return vec![failed(client, id, codes::BAD_COMMAND, e.message().to_owned())],
        };
        // Whoever points at something wants to know when there is nothing of that name, and the window cannot say so.
        if let Some(path) = args.get("path").and_then(|p| p.as_str())
            && command == CommandId::FocusSelection.id()
            && let Some(build) = self.design.as_ref().or(self.build.as_ref())
            && !crate::editor::views::can_focus(build, path)
        {
            let message = format!("the design has no net, pin or wired instance `{path}`");
            return vec![failed(client, id, codes::NOTHING_THERE, message)];
        }
        if let Some(sheet) = args.get("sheet").and_then(|s| s.as_str())
            && let Some(build) = self.design.as_ref().or(self.build.as_ref())
            && !crate::editor::views::has_sheet(build, sheet)
        {
            let message = format!("the design has no sheet `{sheet}`");
            return vec![failed(client, id, codes::NOTHING_THERE, message)];
        }
        let mut windows: Vec<(ClientId, &Participant)> = self
            .clients
            .iter()
            .filter(|(other, _)| **other != client)
            .filter_map(|(other, c)| Some((*other, c.participant.as_ref()?)))
            .filter(|(_, p)| p.kind.is_human() && to.is_none_or(|to| p.name == to))
            .collect();
        // The one who writes has the design in front of them.
        windows.sort_by_key(|(_, p)| p.role != Role::Writer);
        let Some((window, _)) = windows.first() else {
            let message = match to {
                Some(name) => format!("no editor of `{name}` is open"),
                None => "nobody has an editor open".to_owned(),
            };
            return vec![failed(client, id, codes::NO_WINDOW, message)];
        };
        let message = ServerMessage::Command {
            by: by.id.0.clone(),
            command: command.to_owned(),
            args,
        };
        vec![Output::Send(*window, message), done(client, id, self.revision)]
    }

    fn participant(&self, client: ClientId) -> Option<&Participant> {
        self.clients.get(&client)?.participant.as_ref()
    }

    fn hello(&mut self, client: ClientId, id: RequestId, hello: Hello) -> Vec<Output> {
        let Some(authority) = self.clients.get(&client).map(|c| c.authority) else {
            let message = "the server does not know this connection".to_owned();
            return vec![failed(client, id, codes::NO_HELLO, message)];
        };
        if self.participant(client).is_some() {
            return vec![failed(
                client,
                id,
                codes::TWICE,
                "this connection said hello already".to_owned(),
            )];
        }
        if hello.protocol != PROTOCOL_VERSION {
            return vec![failed(
                client,
                id,
                codes::PROTOCOL,
                format!(
                    "the server speaks protocol {PROTOCOL_VERSION}, the client {}",
                    hello.protocol
                ),
            )];
        }
        if let Some(project) = &hello.project
            && project != &self.name
        {
            return vec![failed(
                client,
                id,
                codes::UNKNOWN_PROJECT,
                format!("the server has `{}` open, not `{project}`", self.name),
            )];
        }
        let (name, kind, granted) = match authority {
            Authority::Token(hash) => match self.registry.find(&hash) {
                Some(grant) => (grant.id.0.clone(), grant.kind, grant.rights.clone()),
                None => {
                    let (code, message) = no_access();
                    return vec![failed(client, id, code, message)];
                }
            },
            Authority::Owner => {
                let name = match hello.kind {
                    ParticipantKind::Human | ParticipantKind::Agent => self.unique_name(&hello.name),
                    ParticipantKind::Cli => ParticipantId::CLI.to_owned(),
                    ParticipantKind::Disk | ParticipantKind::Git => {
                        let message = "the file system and Git do not join by hello".to_owned();
                        return vec![failed(client, id, codes::BAD_KIND, message)];
                    }
                };
                (name, hello.kind, Rights::of(Level::Write))
            }
        };
        let seat = match kind {
            _ if hello.role == Role::Viewer => Level::Read,
            ParticipantKind::Agent => Level::Propose,
            _ => Level::Write,
        };
        let rights = granted.at_most(seat);
        let role = if rights.level == Level::Write {
            Role::Writer
        } else {
            Role::Viewer
        };
        let you = Participant {
            color: color_of(&name),
            name,
            role,
            kind,
            presence: Presence::default(),
            rights,
        };
        if let Some(c) = self.clients.get_mut(&client) {
            c.participant = Some(you.clone());
        }
        let info = SessionInfo {
            protocol: PROTOCOL_VERSION,
            project: self.name.clone(),
            root: self.root.to_string(),
            root_component: zap_lang::MAIN.to_owned(),
            you,
            revision: self.revision,
            participants: self.participants(),
            grids: self.manifest.grids,
        };
        let mut out = vec![Output::Send(
            client,
            ServerMessage::Welcome {
                id,
                info: Box::new(info),
            },
        )];
        out.extend(self.participants_changed());
        out
    }

    /// `name`, or `name#2`, `name#3`, … when a participant has it already.
    fn unique_name(&self, name: &str) -> String {
        let base = if name.trim().is_empty() || ParticipantId::is_reserved(name.trim()) {
            "guest"
        } else {
            name.trim()
        };
        let mut taken: BTreeSet<String> = self.participants().into_iter().map(|p| p.name).collect();
        // The name of a token's holder is nobody else's, also while it is away.
        if self.registry.owns(base) {
            taken.insert(base.to_owned());
        }
        if !taken.contains(base) {
            return base.to_owned();
        }
        (2u32..)
            .map(|n| format!("{base}#{n}"))
            .find(|candidate| !taken.contains(candidate))
            .unwrap_or_else(|| base.to_owned())
    }

    fn participants_changed(&self) -> Vec<Output> {
        let participants = self.participants();
        self.clients
            .iter()
            .filter(|(_, c)| c.participant.is_some())
            .map(|(id, _)| {
                Output::Send(
                    *id,
                    ServerMessage::Participants {
                        participants: participants.clone(),
                    },
                )
            })
            .collect()
    }

    /// The scene of a view a client asks for, or why it cannot have one.
    fn view_scene(&mut self, view: &ViewKey) -> Result<Drawn, String> {
        if let ViewKey::File { path } = view {
            return self.file_scene(view, path);
        }
        if let ViewKey::Diff { sides, .. } = view {
            // Empty until it is made, and where neither side has the sheet.
            let made = self.comparisons.last(sides).and_then(|made| made.draw(view));
            return Ok(made.unwrap_or_else(|| views::empty(view)));
        }
        let known = views::exists(view, self.elaborated());
        self.build_view(view)
            .filter(|_| known)
            .ok_or_else(|| format!("`{view:?}` names no sheet"))
    }

    fn file_scene(&self, view: &ViewKey, path: &str) -> Result<Drawn, String> {
        let text = VPath::new(path)
            .ok()
            .filter(|p| self.documents.loaded.contains(p))
            .and_then(|p| self.session.project().text(&p))
            .ok_or_else(|| format!("`{path}` is not open"))?;
        crate::editor::files::scene(view, path, &self.root.to_string(), &text).map(Drawn::unsourced)
    }

    fn subscribe(&mut self, client: ClientId, id: RequestId, subscription: Subscription) -> Vec<Output> {
        for view in &subscription.views {
            if !self.scenes.contains_key(view) {
                match self.view_scene(view) {
                    Ok(scene) => {
                        self.scenes.insert(view.clone(), scene);
                    }
                    Err(why) => return vec![failed(client, id, codes::UNKNOWN_VIEW, why)],
                }
            }
        }
        let snapshot = Snapshot {
            revision: self.revision,
            files: subscription.files.then(|| self.file_states(client)),
            findings: subscription.findings.then(|| self.findings.clone()),
            proposals: self.proposals.clone(),
            checking: self.is_checking(),
            scenes: subscription
                .views
                .iter()
                .filter_map(|v| Some(Arc::clone(&self.scenes.get(v)?.sent().flat)))
                .collect(),
        };
        // The listing does not change with what a client looks at: once is enough.
        let lists = subscription.files && self.clients.get(&client).is_none_or(|c| !c.subscription.files);
        if let Some(c) = self.clients.get_mut(&client) {
            c.subscription = subscription;
        }
        self.drop_unused_scenes();
        let mut out = vec![Output::Send(client, ServerMessage::Snapshot { id, snapshot })];
        if self.clients.get(&client).is_some_and(|c| c.solids) {
            out.push(self.solids(client, id));
        }
        if lists {
            out.push(Output::Send(client, self.documents_message()));
            out.extend(self.vcs_message().map(|m| Output::Send(client, m)));
            out.push(Output::Send(client, self.contexts_message()));
            if !self.modules.is_empty() {
                out.push(Output::Send(client, self.modules_message()));
            }
        }
        out
    }

    /// What a 3D view shows of the views `client` subscribed to.
    fn solids(&self, client: ClientId, id: RequestId) -> Output {
        let views = self.clients.get(&client).map(|c| c.subscription.views.iter());
        let drawn = views.into_iter().flatten().filter_map(|v| self.scenes.get(v));
        let solids = drawn.map(|d| Arc::clone(&d.sent().solids)).collect();
        Output::Send(client, ServerMessage::Solids { id, solids })
    }
    /// Draws those of `views` that nobody looks at and keeps them until the next client comes or goes. Returns all that
    /// can be drawn.
    pub fn keep_drawn(&mut self, views: &[ViewKey]) -> Vec<Sent> {
        for view in views {
            if !self.scenes.contains_key(view)
                && let Ok(scene) = self.view_scene(view)
            {
                self.scenes.insert(view.clone(), scene);
            }
        }
        let drawn = views.iter().filter_map(|v| self.scenes.get(v));
        drawn.map(|d| d.sent().clone()).collect()
    }

    fn drop_unused_scenes(&mut self) {
        let used: BTreeSet<&ViewKey> = self
            .clients
            .values()
            .flat_map(|c| &c.subscription.views)
            .collect();
        let unused: Vec<ViewKey> = self
            .scenes
            .keys()
            .filter(|v| !used.contains(v))
            .cloned()
            .collect();
        for view in unused {
            if view == ViewKey::Board {
                self.board.hide(self.rules_pending() || self.models_pending());
            }
            self.scenes.remove(&view);
        }
        let viewed = self.compared_views();
        self.comparisons.tidy(&viewed);
    }

    /// The sources, and the documents `client` opened.
    fn file_states(&self, client: ClientId) -> Vec<FileState> {
        let client = self.clients.get(&client);
        let open = client.map(|c| &c.open);
        let foreign = client.map(|c| &c.open_dependencies).into_iter().flatten();
        self.paths
            .iter()
            .chain(open.into_iter().flatten())
            .filter_map(|p| {
                Some(FileState {
                    path: p.to_string(),
                    text: self.session.project().text(p)?,
                })
            })
            .chain(foreign.filter_map(|p| self.dependency(p)))
            .collect()
    }

    fn edit_text(&mut self, client: ClientId, id: RequestId, by: &Actor, edit: EditText) -> Vec<Output> {
        let edits = match self.text_edits(&edit.files) {
            Ok(edits) => edits,
            Err(message) => return vec![failed(client, id, codes::BAD_EDIT, message)],
        };
        if edit.dry_run {
            return match self.session.with_text(by, &edits, edit.base) {
                Ok(after) => {
                    self.asides.ask(client, id, Asked::Texts(Box::new(after)));
                    Vec::new()
                }
                Err(d) => {
                    let reply = failure(self.session.project().world(), &d);
                    vec![Output::Send(client, ServerMessage::Reply { id, reply })]
                }
            };
        }
        let submission = Submission {
            by: by.clone(),
            base: Some(edit.base),
            live: edit.live,
            propose: edit.propose,
            intent: edit.intent,
        };
        let result = self.session.submit_text(submission, edits);
        self.after(client, id, result)
    }

    /// The protocol's file changes as `zap_session::ops` edits against the current texts.
    fn text_edits(&self, files: &[FileChange]) -> Result<TextEdits, String> {
        let mut out = TextEdits::new();
        let mut seen = BTreeSet::new();
        for file in files {
            let document = VPath::new(&file.path)
                .ok()
                .filter(|p| self.is_editable_document(p));
            let path = match document {
                // Data is changed in place; making and removing files other tools read is theirs.
                Some(path) if matches!(file.change, Change::Edit { .. }) => path,
                Some(path) => return Err(format!("`{path}` can only be edited here")),
                // The server is the one who writes the lock, so it makes it too.
                None if zap_base::files::is_lock(&file.path)
                    && matches!(file.change, Change::Create { .. }) =>
                {
                    VPath::new(&file.path).map_err(|e| e.to_string())?
                }
                None => self.project_path(&file.path)?,
            };
            if !seen.insert(path.clone()) {
                return Err(format!("`{path}` is changed twice"));
            }
            match &file.change {
                Change::Edit { edits } => {
                    let edits = edits
                        .iter()
                        .map(|r| TextEdit {
                            start: r.start,
                            end: r.end,
                            insert: r.insert.clone(),
                        })
                        .collect();
                    out.push_edits(&path, edits).map_err(|d| d.message)?;
                }
                Change::Create { text } => out.push_create(&path, text.clone()).map_err(|d| d.message)?,
                Change::Delete => {
                    let text = self
                        .session
                        .project()
                        .text(&path)
                        .ok_or_else(|| format!("`{path}` does not exist"))?;
                    out.files.push(FileEdit {
                        path,
                        change: OpsChange::Delete(text),
                    });
                    out.files.sort_by(|a, b| a.path.cmp(&b.path));
                }
            }
        }
        Ok(out)
    }

    fn project_path(&self, path: &str) -> Result<VPath, String> {
        let p = VPath::new(path).map_err(|e| e.to_string())?;
        let is_project = zap_lang::project::discover::is_project_file(&p.to_string())
            && peers::is_reachable(&p.to_string());
        if !is_project || is_std(&p) {
            return Err(format!("`{path}` is not a project source"));
        }
        Ok(p)
    }

    /// Says what `ops` would cause: the new errors of the design, and off this thread what the rules say of the board as
    /// they leave it.
    fn dry_run(&mut self, client: ClientId, id: RequestId, ops: &[Operation]) -> Vec<Output> {
        let project = self.session.project();
        let edited = self.session.check(ops).and_then(|report| {
            let after = project.with_edits(&report.edits)?;
            Ok(Edited {
                errors: reports(after.world(), &report.new_errors),
                notes: reports(project.world(), &report.notes),
                after,
            })
        });
        let reply = match edited {
            Ok(edited) if self.build.is_some() && !ops.is_empty() => {
                self.asides.ask(client, id, Asked::Operations(Box::new(edited)));
                return Vec::new();
            }
            Ok(edited) => Reply::Done {
                revision: self.revision,
                findings: edited.errors,
                written: Vec::new(),
                notes: edited.notes,
            },
            Err(d) => failure(project.world(), &d),
        };
        vec![Output::Send(client, ServerMessage::Reply { id, reply })]
    }

    /// Finishes a request that may have changed the texts: they go to the disk, and [`Editor::tell_outcome`] tells of it.
    fn after(&mut self, client: ClientId, id: RequestId, result: Result<Outcome, Diagnostic>) -> Vec<Output> {
        self.after_noted(client, id, result.map(|outcome| (outcome, Vec::new())))
    }

    /// [`Editor::after`] with what the reply says besides.
    fn after_noted(
        &mut self,
        client: ClientId,
        id: RequestId,
        result: Result<(Outcome, Vec<Report>), Diagnostic>,
    ) -> Vec<Output> {
        match result {
            Ok((outcome, notes)) => {
                let new: Vec<Entry> = self.session.since(self.revision).cloned().collect();
                self.follow_files(&new);
                // On disk before anyone hears of it: who reads the file after the reply finds the change.
                let out = self.write_through(false);
                self.untold.push((client, id, outcome, notes));
                out
            }
            Err(d) => {
                let reply = failure(self.session.project().world(), &d);
                // The places it names are those of the texts now, which the client has to know first.
                let mut out = self.tell_outcome();
                out.push(Output::Send(client, ServerMessage::Reply { id, reply }));
                out
            }
        }
    }

    /// The news of the requests that [`Editor::after`] finished, and the replies to them.
    fn tell_outcome(&mut self) -> Vec<Output> {
        let untold = std::mem::take(&mut self.untold);
        if untold.is_empty() && !self.arrived && self.ahead.is_none() {
            return Vec::new();
        }
        let mut out = self.publish();
        let revision = self.revision;
        out.extend(untold.into_iter().map(|(client, id, outcome, notes)| {
            let reply = match outcome {
                Outcome::Proposed(proposal) => Reply::Proposed {
                    revision,
                    proposal,
                    notes,
                },
                Outcome::Committed(_) | Outcome::Unchanged => Reply::Done {
                    revision,
                    findings: Vec::new(),
                    written: Vec::new(),
                    notes,
                },
            };
            Output::Send(client, ServerMessage::Reply { id, reply })
        }));
        out
    }

    /// Which files there are after `entries`.
    fn follow_files(&mut self, entries: &[Entry]) {
        for file in entries.iter().flat_map(|e| &e.edits.files) {
            match self.session.project().text(&file.path) {
                Some(_) => {
                    if self.is_source_path(&file.path) {
                        self.paths.insert(file.path.clone());
                    } else {
                        self.documents.loaded.insert(file.path.clone());
                    }
                }
                None => {
                    self.paths.remove(&file.path);
                    self.documents.loaded.remove(&file.path);
                }
            }
        }
    }

    /// Tells every client what the journal and the proposals have that it was not told, and all that came of it.
    fn publish(&mut self) -> Vec<Output> {
        let mut out = self.news();
        out.extend(self.follow_up());
        out
    }

    /// Tells every client what the journal and the proposals have that it was not told: one delta per
    /// transaction, the last with the findings and scenes that came of them, or one at the same revision when only
    /// the proposals changed. Where parts of the board moved, that has only these, and [`Editor::follow_up`] the rest.
    fn news(&mut self) -> Vec<Output> {
        self.arrived = false;
        let entries: Vec<Entry> = self.session.since(self.revision).cloned().collect();
        let open = self.session.proposals();
        let proposals = (open != self.proposals).then(|| open.clone());
        self.proposals = open;
        if entries.is_empty() {
            return match proposals {
                Some(_) => self.broadcast(
                    Delta {
                        base: self.revision,
                        revision: self.revision,
                        cause: Cause::Proposals,
                        files: Vec::new(),
                        findings: None,
                        scenes: Vec::new(),
                        proposals,
                        checking: self.is_checking(),
                    },
                    &BTreeMap::new(),
                ),
                None => Vec::new(),
            };
        }
        self.follow_files(&entries);
        let base = self.revision;
        self.revision = self.session.revision();
        let mut news = contexts::Rebuilt::default();
        if entries.iter().any(|e| self.changes_design(&e.edits)) {
            let before = self.catch_up().or_else(|| self.design.clone());
            self.build_anew();
            match before.and_then(|before| self.moved(before)) {
                Some(ahead) => {
                    news.scenes.insert(ViewKey::Board, ahead.first.delta.clone());
                    self.ahead = Some(ahead);
                }
                None => news = self.see_anew(),
            }
        }
        let files: Vec<(ViewKey, String)> = self
            .scenes
            .keys()
            .filter_map(|view| match view {
                ViewKey::File { path } => Some((view.clone(), path.clone())),
                _ => None,
            })
            .collect();
        for (view, path) in files {
            let touched = entries
                .iter()
                .flat_map(|e| &e.edits.files)
                .any(|f| f.path.to_string() == path);
            // While a file being rewritten cannot be read, its last image stays.
            let Some(new) = touched.then(|| self.file_scene(&view, &path).ok()).flatten() else {
                continue;
            };
            let old = self.scenes.insert(view.clone(), new.clone());
            if let Some(delta) = old.and_then(|old| changed(&old, &new)) {
                news.scenes.insert(view, delta);
            }
        }
        let contexts::Rebuilt { findings, scenes } = news;
        let checking = self.ahead.is_some() || self.is_checking();
        self.told_checking = checking;
        let mut out = Vec::new();
        let mut from = base;
        let last = entries.len() - 1;
        for (i, entry) in entries.into_iter().enumerate() {
            let delta = Delta {
                base: from,
                revision: entry.revision,
                cause: entry.cause,
                files: entry
                    .edits
                    .to_protocol()
                    .into_iter()
                    .map(|f| FileDelta {
                        path: f.path,
                        change: f.change,
                    })
                    .collect(),
                findings: findings.clone().filter(|_| i == last),
                scenes: Vec::new(),
                proposals: proposals.clone().filter(|_| i == last),
                checking,
            };
            from = entry.revision;
            let none = BTreeMap::new();
            out.extend(self.broadcast(delta, if i == last { &scenes } else { &none }));
        }
        out
    }

    /// What the last build moved on the board, where that is to be seen before the rest. `of` is the build that the
    /// clients see.
    fn moved(&mut self, of: Arc<Build>) -> Option<Ahead> {
        let now = self.build.clone().filter(|_| self.is_current())?;
        let shared = self.views.shared(&of, &self.labels);
        let drawn = self.scenes.get(&ViewKey::Board)?;
        let first = self.board.moved(drawn, (&of, &now), &shared)?;
        Some(Ahead { of, first })
    }

    /// Puts into the scene of the board what the clients were told of it already. Returns the build that the rest of what
    /// they see is of, if that is an earlier one.
    fn catch_up(&mut self) -> Option<Arc<Build>> {
        let Ahead { of, first } = self.ahead.take()?;
        if let Some(drawn) = self.scenes.get_mut(&ViewKey::Board) {
            first.put(drawn);
        }
        Some(of)
    }

    /// What [`Editor::news`] left out, at the same revision.
    fn follow_up(&mut self) -> Vec<Output> {
        if self.catch_up().is_none() {
            return Vec::new();
        }
        let contexts::Rebuilt { findings, scenes } = self.see_anew();
        self.tell_change(&Cause::Views, findings, &scenes)
    }

    /// `delta` for every client, with what it subscribed to.
    fn broadcast(&self, delta: Delta, scenes: &BTreeMap<ViewKey, zap_protocol::SceneDelta>) -> Vec<Output> {
        self.clients
            .iter()
            .filter(|(_, c)| c.participant.is_some())
            .map(|(id, c)| {
                let sub = &c.subscription;
                let mut delta = delta.clone();
                delta.files.retain(|f| {
                    let document = VPath::new(&f.path).ok().filter(|p| !self.is_source_path(p));
                    match document {
                        Some(path) => c.open.contains(&path),
                        None => sub.files,
                    }
                });
                if !sub.findings {
                    delta.findings = None;
                }
                delta.scenes = c.scenes(scenes);
                Output::Send(*id, ServerMessage::Delta(delta))
            })
            .collect()
    }

    /// Whether `path` names a source (also one just removed), rather than a document.
    fn is_source_path(&self, path: &VPath) -> bool {
        !zap_lang::project::discover::is_document(&path.to_string())
    }

    /// Builds the working state: its findings with the checks that need no board, and the design when it elaborates.
    fn analyze(&mut self) {
        self.build_anew();
        self.read_build();
    }

    /// The first half of [`Editor::analyze`]: the build, and the design when it elaborates.
    fn build_anew(&mut self) {
        let world = self.session.project().world();
        self.manifest = zap_lang::project::Manifest::of(world).0;
        self.generation += 1;
        let root = world.resolve(&Root::Project, &self.root);
        Build::next_edit();
        // Without a design no job comes that would take them.
        if self.retired.len() > 2 {
            self.retired.clear();
        }
        let before = self.build.take();
        // An operation was checked in the state it made: that build is this one, unless somebody looks at a module alone.
        let made = self.session.project().built().filter(|made| {
            let is_new = before.as_ref().is_some_and(|before| !Arc::ptr_eq(before, made));
            let same = made.options().context == self.options.context && self.options.module.is_none();
            is_new && same && self.session.project().is_of(made)
        });
        self.build = match made {
            Some(made) => Some(Arc::clone(made)),
            None => root.ok().map(|root| {
                let build = Build::new(Arc::new(world.clone()), root, self.options.clone());
                Arc::new(match &before {
                    Some(before) => build.after(before),
                    None => build,
                })
            }),
        };
        self.session.set_built(self.build.clone());
        self.retired.extend(before);
        if self.is_current() {
            let old = std::mem::replace(&mut self.design, self.build.clone());
            self.retired.extend(old);
        }
    }

    /// The second half of [`Editor::analyze`].
    fn read_build(&mut self) {
        self.want_assets();
        self.findings = self.compose_beside_board();
        self.modules = self.modules_of_build();
        self.read_labels();
        self.read_contexts();
        self.want_rules();
    }

    /// Writes what is not on disk yet, as one group: every file whose text parses at least as well as the one there,
    /// or with `all` every file. A statement being typed waits that way, for its end or a pause.
    fn write_through(&mut self, all: bool) -> Vec<Output> {
        let errors = |path: &VPath, text: &str| merge::syntax_errors(&path.to_string(), text);
        let ready = self
            .unwritten()
            .filter(|path| {
                let text = self.session.project().text(path);
                let there = self.agreed.get(*path);
                all || text.is_none_or(|text| {
                    let new = errors(path, &text);
                    new == 0 || there.is_some_and(|(old, _)| new <= errors(path, old))
                })
            })
            .cloned()
            .collect();
        self.write_files(ready)
    }

    /// Writes the files `ready`, whose text is another one than on disk, as one group.
    fn write_files(&mut self, ready: Vec<VPath>) -> Vec<Output> {
        let mut writes = Vec::new();
        // The clients may not have heard of it yet.
        let revision = self.session.revision();
        for path in ready {
            let text = self.session.project().text(&path);
            let before = match &text {
                Some(text) => self.agreed.insert(path.clone(), (text.clone(), revision)),
                None => self.agreed.remove(&path),
            };
            let (was, since) = before.map_or((None, revision), |(text, since)| (Some(text), since));
            writes.push(FileWrite {
                path: path.to_string(),
                text,
                was,
                since,
            });
        }
        if writes.is_empty() {
            return Vec::new();
        }
        writes.sort_by(|a, b| a.path.cmp(&b.path));
        vec![Output::Write(writes)]
    }

    /// [`Input::NotWritten`], which says nothing back.
    pub fn not_written(&mut self, writes: Vec<FileWrite>) {
        for write in writes {
            let Ok(path) = VPath::new(&write.path) else {
                continue;
            };
            match write.was {
                Some(was) => self.agreed.insert(path, (was, write.since)),
                None => self.agreed.remove(&path),
            };
        }
    }
    fn presence(&mut self, client: ClientId, id: RequestId, presence: Presence) -> Vec<Output> {
        if let Some(p) = self.clients.get_mut(&client).and_then(|c| c.participant.as_mut()) {
            p.presence = presence;
        }
        let mut out = self.participants_changed();
        out.push(done(client, id, self.revision));
        out
    }

    /// Takes in files changed on disk (see [`Editor::absorb`]).
    fn disk(&mut self, by: &Actor, changes: Vec<DiskChange>) -> Vec<Output> {
        let sources = changes
            .into_iter()
            .filter_map(|c| Some((self.project_path(&c.path).ok()?, c.text)))
            .collect();
        self.take_in(by, sources)
    }

    /// [`Editor::take_in`], and tells the clients all of it.
    fn absorb(&mut self, by: &Actor, changes: Vec<(VPath, Option<String>)>) -> Vec<Output> {
        let mut out = self.take_in(by, changes);
        out.extend(self.publish());
        out
    }

    /// Takes in texts found on disk (`None`: the file is gone) as one transaction of `by`, merged with what was not
    /// written yet, and writes back what the merge made of them. A file that is as the session left it is a write
    /// of our own. The clients hear of it with [`Editor::show_first`].
    fn take_in(&mut self, by: &Actor, changes: Vec<(VPath, Option<String>)>) -> Vec<Output> {
        let mut taken: BTreeMap<VPath, Taken> = BTreeMap::new();
        for (path, text) in changes {
            let agreed = self.agreed.get(&path);
            if agreed.map(|(text, _)| text) == text.as_ref() {
                continue;
            }
            let file = Taken {
                path: path.clone(),
                agreed: agreed.map(|(text, _)| text.clone()),
                since: agreed.map_or(Revision::default(), |(_, since)| *since),
                text,
            };
            taken.entry(path).or_insert(file);
        }
        let files: Vec<Taken> = taken.into_values().collect();
        if !files.is_empty() && self.session.take_in(by, files.clone()).is_err() {
            return Vec::new();
        }
        for file in files {
            // While something still waits to be written, its transactions are the ones since the older revision.
            let settled = self.session.project().text(&file.path) == file.text;
            let since = if settled {
                self.session.revision()
            } else {
                file.since
            };
            match file.text {
                Some(text) => self.agreed.insert(file.path, (text, since)),
                None => self.agreed.remove(&file.path),
            };
        }
        self.arrived = true;
        self.write_through(false)
    }

    /// `HEAD` moved: what is on disk now is in the last commit, as far as the session can tell.
    fn head(&mut self, changes: Vec<DiskChange>) -> Vec<Output> {
        let moved = changes.iter().any(|c| {
            VPath::new(&c.path).is_ok_and(|p| self.agreed.get(&p).map(|(text, _)| text) != c.text.as_ref())
        });
        if moved {
            return self.disk(&Actor::git(), changes);
        }
        self.session.mark_committed();
        Vec::new()
    }
}

fn no_access() -> (&'static str, String) {
    (
        rights::codes::NO_ACCESS.as_str(),
        "the token has ended or was revoked".to_owned(),
    )
}

fn vpath(path: &str) -> Result<VPath, EditorError> {
    VPath::new(path).map_err(|e| EditorError::path(path.to_owned(), e))
}

fn done(client: ClientId, id: RequestId, revision: Revision) -> Output {
    Output::Send(
        client,
        ServerMessage::Reply {
            id,
            reply: Reply::Done {
                revision,
                findings: Vec::new(),
                written: Vec::new(),
                notes: Vec::new(),
            },
        },
    )
}

fn failed(client: ClientId, id: RequestId, code: &str, message: String) -> Output {
    Output::Send(
        client,
        ServerMessage::Reply {
            id,
            reply: Reply::Failed {
                code: code.to_owned(),
                message,
                findings: Vec::new(),
            },
        },
    )
}

fn failure(world: &dyn World, d: &Diagnostic) -> Reply {
    Reply::Failed {
        code: d.code.as_str().to_owned(),
        message: d.message.clone(),
        findings: reports(world, std::slice::from_ref(d)),
    }
}

fn diff_answer(made: &Comparison) -> zap_protocol::QueryResult {
    zap_protocol::QueryResult::Diff(Box::new(made.report.clone()))
}
pub(super) fn reports(world: &dyn World, diagnostics: &[Diagnostic]) -> Vec<Report> {
    let sources = Sources::collect(world, diagnostics);
    zap_base::diag::report_all(diagnostics, &sources)
}

/// A participant's color: one of eight distinct hues, chosen by the name.
fn color_of(name: &str) -> Rgba {
    const PALETTE: [Rgba; 8] = [
        Rgba::opaque(0xe6, 0x4a, 0x19),
        Rgba::opaque(0x1e, 0x88, 0xe5),
        Rgba::opaque(0x43, 0xa0, 0x47),
        Rgba::opaque(0x8e, 0x24, 0xaa),
        Rgba::opaque(0xf9, 0xa8, 0x25),
        Rgba::opaque(0x00, 0x89, 0x7b),
        Rgba::opaque(0xd8, 0x1b, 0x60),
        Rgba::opaque(0x5d, 0x40, 0x37),
    ];
    let index = zap_base::num::hash::fnv1a64(name.as_bytes()) % 8;
    PALETTE
        .get(usize::try_from(index).unwrap_or(0))
        .copied()
        .unwrap_or(Rgba::BLACK)
}
