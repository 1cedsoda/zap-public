//! The editor core on its own thread. Every adapter (in-process client, WebSocket connection, file
//! watcher) sends events into one channel, so the core sees them in one order and stays single-threaded.
//! What an edit leaves for later, the rules over the design ([`Editor::take_rules_job`]) and the board layout
//! ([`Editor::take_board_job`]), runs on two more threads, one job at a time on each, and comes back through the same
//! channel; the core answers the next edits meanwhile.
//!
//! The same thread writes the project's files, so what it reads there is never older than what it wrote.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use zap_client::{Client, Connection, ConnectionError, Event};
use zap_protocol::ParticipantId;
use zap_protocol::ViewKey;
use zap_protocol::{ClientMessage, Request, ServerMessage};
use zap_session::editor::views::Sent;
use zap_session::editor::{
    AddingJob, AsideJob, BoardJob, ClientId, CompareJob, Dependencies, DiskChange, DocumentChange,
    DocumentJob, Editor, ExportJob, FetchJob, FitJob, Input, NotMade, Output, RulesJob, Taken, TestJob,
};
use zap_session::editor::{FileWrite, MAX_ASSET, ModuleChange, PeerBase, Uncommitted};
use zap_session::rights::{Authority, Grant, TokenHash};
use zap_solvers::library::Libraries;

use crate::cli::library::Added;
use crate::date::CLOCK;
use crate::doc::Desk;
use crate::server::confined::Confined;
use crate::server::disk::Disk;
use crate::server::documents;

use crate::server::packed::Packed;
use crate::server::proposals;
use crate::server::repository;
use crate::server::trees;
use crate::server::watch;
use crate::sim::{Settings, Simulation};

#[cfg(test)]
mod tests;

/// How long after the last typed change a file that does not parse waits to be written, and until a write that
/// failed is tried again.
pub const IDLE: Duration = Duration::from_secs(2);

/// How long writes that follow one another go before the news of the first of them, and before a result that is in.
const WRITES_FIRST: Duration = Duration::from_millis(250);

/// Where the messages for one client go.
pub type Sink = Box<dyn FnMut(ServerMessage) + Send>;

#[allow(
    clippy::large_enum_variant,
    reason = "one at a time goes through the channel, and most are inputs"
)]
enum Command {
    Connect(ClientId, Authority, Sink),
    Input(Input),
    /// A message from the client that could not be read.
    Fault(ClientId, String, String),
    /// The state of the repository could not be read.
    RepositoryFailed(String),
    /// The rules over the design panicked; the worker is free again.
    RulesFailed(String),
    /// A board layout job panicked; the worker is free again.
    BoardFailed(String),
    /// A test job panicked; the worker is free again.
    TestsFailed(String),
    CompareFailed(String),
    /// Nothing changed for [`IDLE`] while something waits to be written.
    Idle,
    /// Somebody's rights ended, or nothing happened for [`CLOCK`].
    Time,
    /// The working tree of an agent changed.
    Tree(ParticipantId),
    /// Something the adapter wants from the core.
    Ask(Box<dyn FnOnce(&mut Core) + Send>),
    Stop,
}

/// The running editor core. Dropping it stops the thread.
#[derive(Debug)]
pub struct Host {
    handle: HostHandle,
    thread: Option<JoinHandle<()>>,
}

/// A way into the core, cheap to clone.
#[derive(Clone, Debug)]
pub struct HostHandle {
    tx: Sender<Command>,
    next: Arc<AtomicU64>,
    /// Asks for the state of the repository; `None` for a session without a directory.
    repository: Option<repository::Asked>,
    /// The scenes shown, as they are sent.
    pub(crate) packed: Packed,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Command::Connect(id, ..) => write!(f, "Connect({id:?})"),
            Command::Input(input) => write!(f, "Input({input:?})"),
            Command::Fault(id, code, _) => write!(f, "Fault({id:?}, {code})"),
            Command::RepositoryFailed(_) => f.write_str("RepositoryFailed"),
            Command::RulesFailed(_) => f.write_str("RulesFailed"),
            Command::BoardFailed(_) => f.write_str("BoardFailed"),
            Command::TestsFailed(_) => f.write_str("TestsFailed"),
            Command::CompareFailed(_) => f.write_str("CompareFailed"),
            Command::Idle => f.write_str("Idle"),
            Command::Time => f.write_str("Time"),
            Command::Tree(id) => write!(f, "Tree({id})"),
            Command::Ask(_) => f.write_str("Ask"),
            Command::Stop => f.write_str("Stop"),
        }
    }
}

impl Command {
    fn is_write(&self) -> bool {
        matches!(self, Command::Input(input) if input.is_write())
    }

    /// A result nobody asked for by itself: it is as good a moment later, and drawing it takes long.
    fn can_wait(&self) -> bool {
        matches!(self, Command::Input(Input::Board(_) | Input::Rules(_)))
    }
}

/// The commands that arrived, in their order, but for the results that a write may overtake.
struct Waiting<'a> {
    rx: &'a Receiver<Command>,
    arrived: VecDeque<Command>,
    /// Since when writes go first.
    since: Option<Instant>,
}

impl<'a> Waiting<'a> {
    fn new(rx: &'a Receiver<Command>) -> Waiting<'a> {
        Waiting {
            rx,
            arrived: VecDeque::new(),
            since: None,
        }
    }

    /// The place of a write that nothing but results is before, while writes still go first.
    fn write(&mut self) -> Option<usize> {
        self.arrived.extend(self.rx.try_iter());
        let at = self.arrived.iter().position(|c| !c.can_wait())?;
        let is_first = self.arrived.get(at).is_some_and(Command::is_write)
            && self.since.is_none_or(|since| since.elapsed() < WRITES_FIRST);
        is_first.then_some(at)
    }

    fn take(&mut self, timeout: Duration) -> Result<Command, RecvTimeoutError> {
        let at = self.write();
        if at.is_some_and(|at| at > 0) {
            self.since.get_or_insert_with(Instant::now);
        }
        match self.arrived.remove(at.unwrap_or(0)) {
            Some(command) => {
                if command.can_wait() {
                    self.since = None;
                }
                Ok(command)
            }
            None => self.rx.recv_timeout(timeout),
        }
    }

    /// Whether the news of a write are put off, since the next one is here already.
    fn puts_off_news(&mut self) -> bool {
        let puts_off = self.write().is_some();
        if puts_off {
            self.since.get_or_insert_with(Instant::now);
        } else if !self.arrived.iter().any(Command::can_wait) {
            self.since = None;
        }
        puts_off
    }
}

impl Host {
    /// Runs `editor` on a new thread. With `dir`, its changes are written below it.
    pub fn start(editor: Editor, dir: Option<PathBuf>) -> Host {
        let (tx, rx) = mpsc::channel();
        let back = tx.clone();
        let repository = dir.clone().and_then(|dir| {
            let tx = tx.clone();
            repository::start(dir, move |state| {
                let command = match state {
                    Ok(report) => Command::Input(Input::Vcs(report.map(Box::new))),
                    Err(message) => Command::RepositoryFailed(message),
                };
                tx.send(command).is_ok()
            })
        });
        let ask = repository.clone();
        let thread = std::thread::Builder::new()
            .name("zap-editor".to_owned())
            .spawn(move || run(editor, dir.map(Disk::new), ask, &rx, back))
            .ok();
        Host {
            handle: HostHandle {
                tx,
                next: Arc::new(AtomicU64::new(1)),
                repository,
                packed: Packed::default(),
            },
            thread,
        }
    }

    pub fn handle(&self) -> HostHandle {
        self.handle.clone()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.handle.tx.send(Command::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl HostHandle {
    /// Registers a client let in with `authority`, whose messages go to `sink`.
    pub fn connect(&self, authority: Authority, sink: Sink) -> ClientId {
        let id = ClientId(self.next.fetch_add(1, Ordering::Relaxed));
        let _ = self.tx.send(Command::Connect(id, authority, sink));
        id
    }

    /// Runs `f` on the core's thread and waits for what it returns; `None` once the core stopped.
    pub(crate) fn ask<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Core) -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        let ask = move |core: &mut Core| {
            let _ = tx.send(f(core));
        };
        self.tx.send(Command::Ask(Box::new(ask))).ok()?;
        rx.recv().ok()
    }

    /// Whom the token with this hash was made for, while its rights last.
    pub async fn holder(&self, hash: TokenHash) -> Option<Grant> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let ask = move |core: &mut Core| {
            let _ = tx.send(core.editor.holder(&hash).cloned());
        };
        self.tx.send(Command::Ask(Box::new(ask))).ok()?;
        rx.await.ok().flatten()
    }

    /// The working tree of the agent `id` changed.
    pub(crate) fn tree(&self, id: &ParticipantId) {
        let _ = self.tx.send(Command::Tree(id.clone()));
    }
    /// Hands a client's message to the core; `false` once the core stopped.
    pub fn message(&self, client: ClientId, message: ClientMessage) -> bool {
        self.tx
            .send(Command::Input(Input::Message(client, message)))
            .is_ok()
    }

    /// Answers an unreadable message with a fault.
    pub fn fault(&self, client: ClientId, code: &str, message: String) {
        let _ = self.tx.send(Command::Fault(client, code.to_owned(), message));
    }

    pub fn disconnect(&self, client: ClientId) {
        let _ = self.tx.send(Command::Input(Input::Disconnect(client)));
    }

    /// Files changed on disk, with their texts as they were read. One that is another by now is left out: whoever watches
    /// tells of it again.
    pub fn disk(&self, changes: Vec<DiskChange>) {
        if !changes.is_empty() {
            let _ = self.tx.send(Command::Input(Input::Disk(changes)));
        }
    }

    /// WebAssembly modules changed on disk.
    pub fn modules(&self, changes: Vec<ModuleChange>) {
        if !changes.is_empty() {
            let _ = self.tx.send(Command::Input(Input::Modules(changes)));
        }
    }

    /// `HEAD` moved, and with it these files (none for a commit).
    pub fn head(&self, changes: Vec<DiskChange>) {
        let _ = self.tx.send(Command::Input(Input::Head(changes)));
    }

    /// Documents (files that are no sources) that came, changed or went on disk.
    pub fn documents(&self, changes: Vec<DocumentChange>) {
        if !changes.is_empty() {
            let _ = self.tx.send(Command::Input(Input::Documents(changes)));
        }
    }

    /// What the projects this one depends on are like now.
    pub fn dependencies(&self, now: Dependencies) {
        let _ = self.tx.send(Command::Input(Input::Dependencies(now)));
    }
    /// Something changed on disk or in Git: the state of the repository is read again.
    pub fn look_at_repository(&self) {
        if let Some(ask) = &self.repository {
            let _ = ask.send(());
        }
    }

    /// A client in this process with the rights of the owner: a [`Connection`] whose messages from the server wait in
    /// a queue.
    pub fn in_process(&self) -> InProcess {
        self.in_process_as(Authority::Owner)
    }

    /// [`HostHandle::in_process`] for somebody else.
    pub fn in_process_as(&self, authority: Authority) -> InProcess {
        let (tx, inbox) = mpsc::channel();
        let sink = move |message| {
            let _ = tx.send(message);
        };
        let id = self.connect(authority, Box::new(sink));
        InProcess {
            id,
            handle: self.clone(),
            inbox,
        }
    }
}

/// The board layout thread: runs each job and hands the result to the core.
fn board_worker(jobs: Receiver<BoardJob>, back: Sender<Command>) {
    while let Ok(job) = jobs.recv() {
        let command = match guarded(|| job.run()) {
            Ok(done) => Command::Input(Input::Board(done)),
            Err(message) => Command::BoardFailed(message),
        };
        if back.send(command).is_err() {
            break;
        }
    }
}

/// The thread of the rules over the design. They must not wait for a board that is being laid out.
fn rules_worker(jobs: &Receiver<RulesJob>, back: &Sender<Command>) {
    while let Ok(job) = jobs.recv() {
        let command = match guarded(|| job.run()) {
            Ok(done) => Command::Input(Input::Rules(done)),
            Err(message) => Command::RulesFailed(message),
        };
        if back.send(command).is_err() {
            break;
        }
    }
}

/// The test thread: runs each job, simulations included, and hands the result to the core.
fn test_worker(simulation: &Simulation, jobs: &Receiver<TestJob>, back: &Sender<Command>) {
    let engine = simulation.engine_of_tests();
    while let Ok(job) = jobs.recv() {
        let command = match guarded(|| job.run(Some(&engine))) {
            Ok(done) => Command::Input(Input::Tests(done)),
            Err(message) => Command::TestsFailed(message),
        };
        if back.send(command).is_err() {
            break;
        }
    }
}

/// The thread that compares two states of the project: each comparison takes up to two builds with their boards.
fn compare_worker(jobs: &Receiver<CompareJob>, back: &Sender<Command>) {
    while let Ok(job) = jobs.recv() {
        let command = match guarded(|| job.run()) {
            Ok(done) => Command::Input(Input::Compared(done)),
            Err(message) => Command::CompareFailed(message),
        };
        if back.send(command).is_err() {
            break;
        }
    }
}
/// The thread that answers about other designs than the one that is shown.
fn aside_worker(jobs: &Receiver<AsideJob>, back: &Sender<Command>) {
    while let Ok(job) = jobs.recv() {
        let done = guarded(|| job.run()).unwrap_or_else(|message| job.failed(INTERNAL, message));
        if back.send(Command::Input(Input::Aside(done))).is_err() {
            break;
        }
    }
}
/// The thread that imports the models that clients ask about, one after the other: each takes a CAD kernel.
fn fit_worker(dir: &std::path::Path, jobs: &Receiver<Box<FitJob>>, back: &Sender<Command>) {
    while let Ok(job) = jobs.recv() {
        let run = || match documents::bytes(dir, job.path(), documents::MAX_MODEL_BYTES) {
            Ok(step) => job.run(&step),
            Err(why) => job.failed(
                zap_session::editor::codes::UNREADABLE,
                format!("`{}`: {why}", job.path()),
            ),
        };
        let done = guarded(run).unwrap_or_else(|message| job.failed(INTERNAL, message));
        if back.send(Command::Input(Input::Fitted(done))).is_err() {
            break;
        }
    }
}

/// The thread that takes parts of libraries into the project in `dir`.
fn adding_worker(
    dir: &std::path::Path,
    libraries: Option<&dyn Libraries>,
    jobs: &Receiver<Box<AddingJob>>,
    back: &Sender<Command>,
) {
    while let Ok(job) = jobs.recv() {
        let result = guarded(|| take_part(dir, libraries, &job))
            .unwrap_or_else(|message| Err(NotMade::new(INTERNAL, message)));
        let done = Box::new(job.done(result));
        if back.send(Command::Input(Input::Added(done))).is_err() {
            break;
        }
    }
}

fn take_part(
    dir: &std::path::Path,
    libraries: Option<&dyn Libraries>,
    job: &AddingJob,
) -> Result<Taken, NotMade> {
    let failed = |message: String| NotMade::new(zap_session::editor::codes::UNREADABLE, message);
    let libraries = libraries.ok_or_else(|| failed("this session has no libraries".to_owned()))?;
    let Added { files, dependency } =
        crate::cli::library::add_here(dir, libraries, &job.source, &job.part, job.writes)
            .map_err(|e| failed(e.to_string()))?;
    let linked = || {
        let project =
            zap_build::project::Project::discover(&zap_fs::OsDisk, dir).map_err(|e| failed(e.to_string()))?;
        let linked = crate::deps::link(&project).map_err(|e| failed(e.to_string()))?;
        crate::server::dependencies(linked).map_err(|e| failed(e.to_string()))
    };
    Ok(Taken {
        files,
        dependency,
        dependencies: job.writes.then(linked).transpose()?,
    })
}
/// The thread that makes fab folders in the project in `dir`.
fn export_worker(dir: &std::path::Path, jobs: &Receiver<Box<ExportJob>>, back: &Sender<Command>) {
    while let Ok(job) = jobs.recv() {
        let result = guarded(|| crate::fab::make(dir, &job.build, job.with_errors))
            .unwrap_or_else(|message| Err(NotMade::new(INTERNAL, message)));
        if back
            .send(Command::Input(Input::Exported(job.done(result))))
            .is_err()
        {
            break;
        }
    }
}

/// The thread that asks distributors for the project in `dir`.
fn fetch_worker(dir: &std::path::Path, jobs: &Receiver<Box<FetchJob>>, back: &Sender<Command>) {
    while let Ok(job) = jobs.recv() {
        let result = guarded(|| crate::cli::supply::offers(&job.build, dir))
            .unwrap_or_else(|message| Err(NotMade::new(INTERNAL, message)));
        if back
            .send(Command::Input(Input::Fetched(job.done(result))))
            .is_err()
        {
            break;
        }
    }
}
/// The thread that lays out Typst documents, one question after the other.
fn document_worker(dir: Option<PathBuf>, jobs: &Receiver<Box<DocumentJob>>, back: &Sender<Command>) {
    let mut desk = Desk::new(dir.clone());
    while let Ok(job) = jobs.recv() {
        let result = guarded(|| desk.answer(&job.question)).unwrap_or_else(|message| {
            desk = Desk::new(dir.clone());
            Err((INTERNAL.to_owned(), message))
        });
        if back
            .send(Command::Input(Input::Documented(job.done(result))))
            .is_err()
        {
            break;
        }
    }
}

/// Runs `f`, turning a panic into its message. The core must outlive a bug in one edit: every client's
/// session (and its unsaved work) lives in it.
fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|payload| {
        payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "a panic without a message".to_owned())
    })
}

/// The fault code of a bug in the editor core or a board job, sent instead of crashing the server.
pub const INTERNAL: &str = "server.internal";

fn run(
    editor: Editor,
    disk: Option<Disk>,
    repository: Option<repository::Asked>,
    rx: &Receiver<Command>,
    back: Sender<Command>,
) {
    let (jobs, job_rx) = mpsc::channel::<BoardJob>();
    let (rules, rules_rx) = mpsc::channel::<RulesJob>();
    let (tests, test_rx) = mpsc::channel::<TestJob>();
    let settings = Settings::from_process();
    let settings = match &disk {
        Some(disk) => settings.in_project(disk.dir()),
        None => settings,
    };
    let test_back = back.clone();
    let tester = std::thread::Builder::new()
        .name("zap-tests".to_owned())
        .spawn(move || test_worker(&Simulation::new(&settings), &test_rx, &test_back))
        .is_ok();
    let (fits, fit_rx) = mpsc::channel::<Box<FitJob>>();
    let (desk, desk_rx) = mpsc::channel::<Box<DocumentJob>>();
    {
        let (dir, back) = (disk.as_ref().map(|d| d.dir().to_path_buf()), back.clone());
        let _ = std::thread::Builder::new()
            .name("zap-documents".to_owned())
            .spawn(move || document_worker(dir, &desk_rx, &back));
    }
    if let Some(dir) = disk.as_ref().map(|d| d.dir().to_path_buf()) {
        let back = back.clone();
        // Without the thread the channel is closed, and a question is answered with that.
        let _ = std::thread::Builder::new()
            .name("zap-model".to_owned())
            .spawn(move || fit_worker(&dir, &fit_rx, &back));
    }
    let (compares, compare_rx) = mpsc::channel::<CompareJob>();
    let comparer = {
        let back = back.clone();
        std::thread::Builder::new()
            .name("zap-compare".to_owned())
            .spawn(move || compare_worker(&compare_rx, &back))
            .is_ok()
    };
    let (asides, aside_rx) = mpsc::channel::<AsideJob>();
    let asider = {
        let back = back.clone();
        std::thread::Builder::new()
            .name("zap-aside".to_owned())
            .spawn(move || aside_worker(&aside_rx, &back))
            .is_ok()
    };
    let (exports, export_rx) = mpsc::channel::<Box<ExportJob>>();
    if let Some(dir) = disk.as_ref().map(|d| d.dir().to_path_buf()) {
        let back = back.clone();
        let _ = std::thread::Builder::new()
            .name("zap-export".to_owned())
            .spawn(move || export_worker(&dir, &export_rx, &back));
    }
    let (fetches, fetch_rx) = mpsc::channel::<Box<FetchJob>>();
    if let Some(dir) = disk.as_ref().map(|d| d.dir().to_path_buf()) {
        let back = back.clone();
        let _ = std::thread::Builder::new()
            .name("zap-fetch".to_owned())
            .spawn(move || fetch_worker(&dir, &fetch_rx, &back));
    }
    let (adding, adding_rx) = mpsc::channel::<Box<AddingJob>>();
    let libraries = editor.libraries();
    if let Some(dir) = disk.as_ref().map(|d| d.dir().to_path_buf()) {
        let back = back.clone();
        let _ = std::thread::Builder::new()
            .name("zap-library".to_owned())
            .spawn(move || adding_worker(&dir, libraries.as_deref(), &adding_rx, &back));
    }
    let judge = {
        let back = back.clone();
        std::thread::Builder::new()
            .name("zap-rules".to_owned())
            .spawn(move || rules_worker(&rules_rx, &back))
            .is_ok()
    };
    let worker = std::thread::Builder::new()
        .name("zap-board".to_owned())
        .spawn(move || board_worker(job_rx, back))
        .is_ok();
    let mut core = Core {
        editor,
        disk,
        trees: BTreeMap::new(),
        repository,
        sinks: BTreeMap::new(),
        fits,
        desk,
        exports,
        fetches,
        adding,
    };
    let mut busy = false;
    let mut judging = false;
    let mut testing = false;
    let mut comparing = false;
    if let Some(dir) = core.disk.as_ref().map(|d| d.dir().to_path_buf()) {
        core.handle(Input::Documents(documents::list(&dir)));
    }
    let mut idle: Option<Instant> = None;
    let mut waiting = Waiting::new(rx);
    loop {
        // Rights end by themselves, also when nothing happens: a silent connection must not outlive them.
        let left = core.editor.next_end().map_or(CLOCK, |end| {
            Duration::from_secs(end.saturating_sub(crate::date::now())).min(CLOCK)
        });
        // The clock counts whole seconds: a little later the right one is over.
        let end = Instant::now() + left + Duration::from_millis(100);
        let at = idle.map_or(end, |idle| idle.min(end));
        let command = match waiting.take(at.saturating_duration_since(Instant::now())) {
            Ok(command) => command,
            Err(RecvTimeoutError::Timeout) if idle.is_some_and(|idle| idle <= at) => Command::Idle,
            Err(RecvTimeoutError::Timeout) => Command::Time,
            Err(RecvTimeoutError::Disconnected) => Command::Stop,
        };
        if matches!(command, Command::Input(Input::Rules(_)) | Command::RulesFailed(_)) {
            judging = false;
        }
        if matches!(command, Command::Input(Input::Board(_)) | Command::BoardFailed(_)) {
            busy = false;
        }
        if matches!(command, Command::Input(Input::Tests(_)) | Command::TestsFailed(_)) {
            testing = false;
        }
        if matches!(
            command,
            Command::Input(Input::Compared(_)) | Command::CompareFailed(_)
        ) {
            comparing = false;
        }
        let typed = match &command {
            Command::Input(Input::Message(_, message)) => matches!(message.request, Request::EditText(_)),
            _ => false,
        };
        match command {
            Command::Stop => {
                core.flush();
                break;
            }
            Command::Time => core.set_time(),
            Command::Idle => {
                if !core.disk.as_ref().is_some_and(|d| watch::is_held(d.dir())) {
                    core.flush();
                }
            }
            Command::Connect(id, authority, sink) => {
                core.sinks.insert(id, sink);
                core.handle(Input::Connect(id, authority));
            }
            Command::Input(input) if input.is_write() => {
                core.start(input);
                // The jobs wait with the news: they would be of a design that is changing already.
                if waiting.puts_off_news() {
                    continue;
                }
                core.show_first();
                if waiting.puts_off_news() {
                    continue;
                }
                core.finish();
            }
            Command::Tree(id) => core.read_tree(&id),
            Command::Ask(f) => {
                core.set_time();
                if let Err(message) = guarded(|| f(&mut core)) {
                    core.tell_all(INTERNAL, &message);
                }
                core.tend();
            }
            Command::RulesFailed(message) => {
                core.tell_all(INTERNAL, &format!("the design rules failed: {message}"));
            }
            Command::BoardFailed(message) => {
                core.tell_all(INTERNAL, &format!("board layout failed: {message}"));
            }
            Command::TestsFailed(message) => core.handle(Input::TestsFailed(message)),
            Command::CompareFailed(message) => core.handle(Input::CompareFailed(message)),
            Command::RepositoryFailed(message) => core.tell_all("server.git", &message),
            Command::Fault(id, code, message) => core.send(id, ServerMessage::Fault { code, message }),
            Command::Input(input) => {
                if let Input::Disconnect(id) = &input {
                    core.sinks.remove(id);
                }
                core.handle(input);
            }
        }
        if tester
            && !testing
            && let Ok(Some(job)) = guarded(|| core.editor.take_test_job())
        {
            testing = tests.send(job).is_ok();
        }
        if asider && let Ok(Some(job)) = guarded(|| core.editor.take_aside_job()) {
            let _ = asides.send(job);
        }
        if comparer
            && !comparing
            && let Ok(Some(job)) = guarded(|| core.editor.take_compare_job())
        {
            comparing = compares.send(job).is_ok();
        }
        if !worker || !judge {
            core.settle();
        } else if !judging && let Ok(Some(job)) = guarded(|| core.editor.take_rules_job()) {
            judging = rules.send(job).is_ok();
        }
        if worker
            && judge
            && !busy
            && let Ok(Some(job)) = guarded(|| core.editor.take_board_job())
        {
            busy = jobs.send(job).is_ok();
        }
        let now = Instant::now();
        idle = if core.disk.is_some() && core.editor.is_pending() {
            idle.filter(|at| !typed && *at > now).or(Some(now + IDLE))
        } else {
            None
        };
    }
}

/// The editor core with what it acts on.
pub(crate) struct Core {
    pub editor: Editor,
    disk: Option<Disk>,
    /// The working trees of agents.
    trees: BTreeMap<ParticipantId, Confined>,
    repository: Option<repository::Asked>,
    sinks: BTreeMap<ClientId, Sink>,
    fits: Sender<Box<FitJob>>,
    desk: Sender<Box<DocumentJob>>,
    exports: Sender<Box<ExportJob>>,
    fetches: Sender<Box<FetchJob>>,
    adding: Sender<Box<AddingJob>>,
}

impl Core {
    pub fn handle(&mut self, input: Input) {
        // What a transaction writes is on the disk before the views are drawn again.
        self.start(input);
        self.show_first();
        self.finish();
    }

    /// The first half of [`Core::handle`].
    fn start(&mut self, input: Input) {
        self.set_time();
        self.catch_up(&input);
        let input = match (&mut self.disk, input) {
            (Some(disk), Input::Disk(changes)) => Input::Disk(disk.still(changes)),
            (Some(disk), Input::Head(changes)) => Input::Head(disk.refresh(changes)),
            (_, input) => input,
        };
        match guarded(|| self.editor.start_next(input)) {
            Ok(outputs) => self.act(outputs),
            Err(message) => self.tell_all(INTERNAL, &message),
        }
    }

    /// What a person looks for first is on its way before the rest is made ([`Editor::show_first`]).
    fn show_first(&mut self) {
        match guarded(|| self.editor.show_first()) {
            Ok(outputs) => self.act(outputs),
            Err(message) => self.tell_all(INTERNAL, &message),
        }
    }

    fn finish(&mut self) {
        match guarded(|| self.editor.finish()) {
            Ok(outputs) => self.act(outputs),
            Err(message) => self.tell_all(INTERNAL, &message),
        }
    }

    /// Before anything else: who has no rights any more is not told what comes of it.
    fn set_time(&mut self) {
        match guarded(|| self.editor.set_time(crate::date::now())) {
            Ok(outputs) => self.act(outputs),
            Err(message) => self.tell_all(INTERNAL, &message),
        }
    }

    fn tend(&mut self) {
        match guarded(|| self.editor.tend()) {
            Ok(outputs) => self.act(outputs),
            Err(message) => self.tell_all(INTERNAL, &message),
        }
    }

    /// Follows the working tree of `id` from now on.
    pub fn add_tree(&mut self, id: ParticipantId, base: PeerBase, tree: Confined) {
        self.editor.add_peer(id.clone(), base);
        self.trees.insert(id, tree);
    }

    /// The working tree of `id`.
    pub fn tree(&self, id: &ParticipantId) -> Option<&std::path::Path> {
        self.trees.get(id).map(Confined::path)
    }

    /// Writes what is only in memory, for whoever wants to read the files; says who changed them since the last commit.
    /// `None` when something could not be written.
    pub fn checkpoint(&mut self) -> Option<Uncommitted> {
        self.flush();
        (!self.editor.is_pending()).then(|| self.editor.uncommitted())
    }

    /// Has the first view of a client drawn, though nobody looks: what comes next may be a pause.
    pub fn first_view(&mut self) -> Vec<Sent> {
        guarded(|| self.editor.keep_drawn(&ViewKey::first())).unwrap_or_default()
    }
    /// Takes in what the tree of `id` has now.
    pub fn read_tree(&mut self, id: &ParticipantId) {
        let Some(tree) = self.trees.get(id) else {
            return;
        };
        // A directory that cannot be listed is not an empty one.
        let Ok(mut paths) = tree.list() else {
            return;
        };
        // A file below a link is not listed; reading it says why, so it does not count as removed.
        paths.extend(self.editor.peer_paths(id));
        paths.sort();
        paths.dedup();
        let files = paths
            .into_iter()
            .filter_map(|path| match tree.read(&path) {
                Ok(text) => Some((path, Ok(text?))),
                Err(e) => Some((path, Err(e.to_string()))),
            })
            .collect();
        self.handle(Input::Peer(id.clone(), files));
    }

    /// Takes the rights of `id` away and ends its connections; `false` when it had none.
    pub fn revoke(&mut self, id: &ParticipantId) -> bool {
        self.trees.remove(id);
        let outputs = self.editor.revoke(id);
        let known = outputs.is_some();
        self.act(outputs.unwrap_or_default());
        known
    }

    fn write_tree(&mut self, id: &ParticipantId, writes: Vec<FileWrite>) {
        let Some(tree) = self.trees.get(id) else {
            return;
        };
        let left: Vec<FileWrite> = writes
            .into_iter()
            .filter(|w| {
                !matches!(
                    tree.replace(&w.path, w.was.as_deref(), w.text.as_deref()),
                    Ok(true)
                )
            })
            .collect();
        if !left.is_empty()
            && let Err(message) = guarded(|| self.editor.handle(Input::PeerNotWritten(id.clone(), left)))
        {
            self.tell_all(INTERNAL, &message);
        }
    }

    fn settle(&mut self) {
        match guarded(|| self.editor.settle()) {
            Ok(outputs) => self.act(outputs),
            Err(message) => self.tell_all(INTERNAL, &message),
        }
    }

    /// Takes in the files in conflict as they are on disk, before a client is told of the conflict and before it is
    /// settled. Git's state is read on another thread than the watcher's and can come first; a merge settled over the
    /// text from before it clashes with the disk, so nothing is written or staged.
    fn catch_up(&mut self, input: &Input) {
        let paths: Vec<String> = match input {
            Input::Vcs(Some(report)) => report.conflicts.iter().map(|c| c.path.clone()).collect(),
            Input::Message(_, message) if matches!(message.request, Request::Resolve { .. }) => {
                let merge = self.editor.vcs().and_then(|state| state.merge.as_ref());
                merge.map(|merge| merge.files.clone()).unwrap_or_default()
            }
            _ => return,
        };
        let Some(disk) = &mut self.disk else { return };
        let named = paths
            .into_iter()
            .map(|path| DiskChange { path, text: None })
            .collect();
        let now = disk.refresh(named);
        self.take_in(now);
    }

    /// Hands the editor what was just read from disk.
    fn take_in(&mut self, changes: Vec<DiskChange>) {
        let (documents, sources): (Vec<DiskChange>, Vec<DiskChange>) = changes
            .into_iter()
            .partition(|c| zap_lang::project::discover::is_document(&c.path));
        if !sources.is_empty() {
            self.handle(Input::Disk(sources));
        }
        for DiskChange { path, text } in documents {
            self.handle(match text {
                Some(text) => Input::Read { path, text: Ok(text) },
                None => Input::Documents(vec![DocumentChange { path, bytes: None }]),
            });
        }
    }

    /// Writes whatever is not on disk yet. A file that clashed is taken in first: the watcher would have told of it
    /// by now if there were one and it had seen the change.
    fn flush(&mut self) {
        let clashed = self.disk.as_mut().map(Disk::take_clashed).unwrap_or_default();
        self.take_in(clashed);
        self.handle(Input::Idle);
    }

    fn act(&mut self, outputs: Vec<Output>) {
        let mut unwritten = Vec::new();
        let mut failures = Vec::new();
        let mut outputs = std::collections::VecDeque::from(outputs);
        while let Some(output) = outputs.pop_front() {
            match output {
                Output::Send(id, message) => self.send(id, message),
                Output::Disconnect(id) => {
                    self.sinks.remove(&id);
                }
                Output::WritePeer(id, writes) => self.write_tree(&id, writes),
                Output::TellPeer(id, status) => {
                    // The agent can do without; the tree may be gone.
                    if let Some(tree) = self.trees.get(&id) {
                        let _ = trees::tell(tree, &status);
                    }
                }
                Output::Remember(all) => {
                    if let Some(disk) = &self.disk
                        && let Err(e) = trees::save(disk.dir(), all)
                    {
                        failures.push(format!("the participants with tokens could not be kept: {e}"));
                    }
                }
                Output::KeepTrust(modules) => {
                    if let Some(disk) = &self.disk
                        && let Err(e) = crate::code::trust_personally(disk.dir(), &modules)
                    {
                        failures.push(format!("the trust for this machine could not be kept: {e}"));
                    }
                }
                Output::KeepProposals(all) => {
                    if let Some(disk) = &self.disk
                        && let Err(e) = proposals::save(disk.dir(), all)
                    {
                        failures.push(format!("the open proposals could not be kept: {e}"));
                    }
                }
                Output::Read { path } => {
                    let text = match &self.disk {
                        Some(disk) => documents::read(disk.dir(), &path),
                        None => Err("this session has no directory".to_owned()),
                    };
                    match guarded(|| self.editor.handle(Input::Read { path, text })) {
                        Ok(more) => outputs.extend(more),
                        Err(message) => self.tell_all(INTERNAL, &message),
                    }
                }
                Output::Fit(job) => {
                    if let Err(mpsc::SendError(job)) = self.fits.send(job) {
                        let done = job.failed(INTERNAL, "this session imports no files".to_owned());
                        outputs.extend(self.editor.handle(Input::Fitted(done)));
                    }
                }
                Output::Document(job) => {
                    if let Err(mpsc::SendError(job)) = self.desk.send(job) {
                        let why = (
                            INTERNAL.to_owned(),
                            "this session lays out no documents".to_owned(),
                        );
                        outputs.extend(self.editor.handle(Input::Documented(job.done(Err(why)))));
                    }
                }
                Output::Export(job) => {
                    if let Err(mpsc::SendError(job)) = self.exports.send(job) {
                        let why = NotMade::new(INTERNAL, "this session has no directory");
                        outputs.extend(self.editor.handle(Input::Exported(job.done(Err(why)))));
                    }
                }
                Output::Fetch(job) => {
                    if let Err(mpsc::SendError(job)) = self.fetches.send(job) {
                        let why = NotMade::new(INTERNAL, "this session has no directory");
                        outputs.extend(self.editor.handle(Input::Fetched(job.done(Err(why)))));
                    }
                }
                Output::Add(job) => {
                    if let Err(mpsc::SendError(job)) = self.adding.send(job) {
                        let why = NotMade::new(INTERNAL, "this session has no directory");
                        let done = Box::new(job.done(Err(why)));
                        outputs.extend(self.editor.handle(Input::Added(done)));
                    }
                }
                Output::Load { path } => {
                    let data = self.confined().and_then(|dir| {
                        let there = dir.read_bytes(&path, MAX_ASSET).map_err(|e| e.to_string())?;
                        there.ok_or_else(|| "it is gone".to_owned())
                    });
                    match guarded(|| self.editor.handle(Input::Asset { path, data })) {
                        Ok(more) => outputs.extend(more),
                        Err(message) => self.tell_all(INTERNAL, &message),
                    }
                }
                Output::CreateDocument {
                    client,
                    id,
                    path,
                    template,
                    project,
                    context,
                } => {
                    let context = context.as_deref().unwrap_or(crate::doc::UNNAMED);
                    let text = zap_typst::Template::find(&template).map(|t| t.document(&project, context));
                    let result = match text {
                        Some(text) => self.create(&path, text.as_bytes()),
                        None => Err(format!("there is no template `{template}`")),
                    };
                    outputs.extend(self.created(Input::Created {
                        client,
                        id,
                        path,
                        result,
                    }));
                }
                Output::Create {
                    client,
                    id,
                    path,
                    data,
                } => {
                    let result = self.create(&path, &data);
                    outputs.extend(self.created(Input::Created {
                        client,
                        id,
                        path,
                        result,
                    }));
                }
                Output::Write(writes) => {
                    if let Some(disk) = &mut self.disk
                        && let Err(left) = disk.write(writes)
                    {
                        unwritten.push(left.writes);
                        failures.extend(left.failure);
                    }
                    self.look_at_repository();
                }
                Output::Stage { client, id, files } => {
                    let result = match &self.disk {
                        Some(disk) => repository::stage(disk.dir(), &files),
                        None => Err("this session has no directory".to_owned()),
                    };
                    self.look_at_repository();
                    match guarded(|| self.editor.handle(Input::Staged { client, id, result })) {
                        Ok(more) => outputs.extend(more),
                        Err(message) => self.tell_all(INTERNAL, &message),
                    }
                }
            }
        }
        for writes in unwritten {
            // It has nothing to say itself: what a request left to tell comes when that finishes.
            if let Err(message) = guarded(|| self.editor.not_written(writes)) {
                self.tell_all(INTERNAL, &message);
            }
        }
        for message in failures {
            self.tell_all("server.write", &message);
        }
    }

    /// Writes a new file and says how large it is.
    fn create(&self, path: &str, data: &[u8]) -> Result<u64, String> {
        self.confined()?.create(path, data).map_err(|e| e.to_string())?;
        Ok(data.len() as u64)
    }

    /// Tells the core what became of a new file.
    fn created(&mut self, created: Input) -> Vec<Output> {
        self.look_at_repository();
        guarded(|| self.editor.handle(created)).unwrap_or_else(|message| {
            self.tell_all(INTERNAL, &message);
            Vec::new()
        })
    }

    /// The project's directory, out of which no link leads.
    fn confined(&self) -> Result<Confined, String> {
        let disk = self.disk.as_ref().ok_or("this session has no directory")?;
        let dir = disk.dir().canonicalize().map_err(|e| e.to_string())?;
        Confined::open(&dir).map_err(|e| e.to_string())
    }

    /// Without the watcher nobody else would tell that a write changed the state of the files.
    fn look_at_repository(&self) {
        if let Some(ask) = &self.repository {
            let _ = ask.send(());
        }
    }

    fn send(&mut self, client: ClientId, message: ServerMessage) {
        if let Some(sink) = self.sinks.get_mut(&client) {
            sink(message);
        }
    }

    /// A fault for every client: an internal failure is not one client's doing.
    fn tell_all(&mut self, code: &str, message: &str) {
        for sink in self.sinks.values_mut() {
            sink(ServerMessage::Fault {
                code: code.to_owned(),
                message: message.to_owned(),
            });
        }
    }
}

/// A client connection inside this process.
#[derive(Debug)]
pub struct InProcess {
    id: ClientId,
    handle: HostHandle,
    inbox: Receiver<ServerMessage>,
}

impl InProcess {
    pub fn id(&self) -> ClientId {
        self.id
    }

    /// The next message from the server, if one is waiting.
    pub fn try_recv(&self) -> Option<ServerMessage> {
        self.inbox.try_recv().ok()
    }

    /// The next message, waiting up to `timeout`.
    pub fn recv_timeout(&self, timeout: Duration) -> Option<ServerMessage> {
        self.inbox.recv_timeout(timeout).ok()
    }
}

impl Connection for InProcess {
    fn send(&mut self, message: ClientMessage) -> Result<(), ConnectionError> {
        if self.handle.message(self.id, message) {
            Ok(())
        } else {
            Err(ConnectionError::closed("the editor stopped".to_owned()))
        }
    }
}

impl Drop for InProcess {
    fn drop(&mut self) {
        self.handle.disconnect(self.id);
    }
}

/// Hands the messages waiting for `client` to it, waiting up to `timeout` for the first one, until `until`
/// is true of the events so far or the time is up. Returns the events.
pub fn drain(
    client: &mut Client<InProcess>,
    timeout: Duration,
    until: impl Fn(&[Event]) -> bool,
) -> Vec<Event> {
    let deadline = Instant::now() + timeout;
    let mut events = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let Some(message) = client.connection().recv_timeout(left) else {
            break;
        };
        events.extend(client.receive(message));
        if until(&events) {
            break;
        }
    }
    events
}
