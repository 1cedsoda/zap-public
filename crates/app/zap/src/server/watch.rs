//! Watching the project directory: every change to a project file (a Git checkout, an editor, `sed`, an
//! agent without the protocol) goes into the session as a [`DiskChange`] with the file's text now. What the
//! session writes comes back here too; the editor recognizes it.
//!
//! What happens until the directory is quiet is one change. A tool that needs longer holds it open: `zap batch
//! begin` and `end`, which make and remove [`hold_file`]. When `HEAD` moved in the meantime the change is Git's.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use zap_base::world::{Head, MANIFEST, Vcs as _};
use zap_build::packages::{PACKAGES_FILE, VENDOR_DIR};
use zap_build::project::Project;
use zap_fs::{GitRepository, OsDisk};
use zap_lang::project::{LinkProblem, discover};
use zap_session::editor::{Dependencies, DiskChange, DocumentChange, ModuleChange};

use crate::server::confined::Confined;
use crate::server::{HostHandle, ServerError, state};

/// How long the directory must be quiet before changes are read.
pub const QUIET: Duration = Duration::from_millis(50);

/// How long a hold lasts at most: whoever made it may have been killed.
pub const HOLD_LIMIT: Duration = Duration::from_secs(10 * 60);

/// How long `index.lock` is believed: Git leaves it behind when it is killed.
const LOCK_LIMIT: Duration = Duration::from_secs(60);

/// How long `HEAD` may take to follow the index. A checkout writes the files, then the index, and only then moves `HEAD`;
/// in between nothing says that it is not done. On a machine with much to do that takes longer than [`QUIET`].
const HEAD_FOLLOWS: Duration = Duration::from_secs(1);

/// How long a mark may take to come back ([`Marks`]). Only a machine that stands still needs that much; without a limit a
/// system that lost it would stop the watching.
const MARK_LIMIT: Duration = Duration::from_secs(5);

/// While this file is there, changes on disk wait and then go in as one (docs 19, "The file system is a peer").
pub fn hold_file(dir: &Path) -> std::io::Result<PathBuf> {
    state::file(dir, HOLD)
}

/// Its name in the project's [`state`].
pub(crate) const HOLD: &str = "hold";

/// Whether somebody holds the changes of the project in `dir`.
pub fn is_held(dir: &Path) -> bool {
    hold_file(dir).is_ok_and(|file| is_fresh(&file, HOLD_LIMIT))
}

/// Whether the file exists and was written less than `limit` ago.
pub(crate) fn is_fresh(path: &Path, limit: Duration) -> bool {
    let written = std::fs::metadata(path).and_then(|m| m.modified());
    // A time in the future is a clock that was set back: as fresh as it gets.
    written.is_ok_and(|at| {
        SystemTime::now().duration_since(at).is_ok_and(|age| age < limit) || at > SystemTime::now()
    })
}

/// Watches a project until it is dropped.
#[derive(Debug)]
pub struct ProjectWatcher {
    _files: RecommendedWatcher,
    _dependencies: Option<DependencyWatcher>,
}

/// Watches the project in `dir` and those it depends on until the returned watcher is dropped.
pub fn watch(dir: &Path, handle: HostHandle) -> Result<ProjectWatcher, ServerError> {
    let to = handle.clone();
    let files = watch_files(dir, handle)?;
    let dependencies = watch_dependencies(dir, move |now| to.dependencies(now));
    Ok(ProjectWatcher {
        _files: files,
        // The project itself is worth showing without them.
        _dependencies: dependencies.ok(),
    })
}

enum Seen {
    Paths(Vec<PathBuf>),
    Stop,
}

/// Watches the projects one depends on until it is dropped.
#[derive(Debug)]
pub struct DependencyWatcher {
    stop: mpsc::Sender<Seen>,
}

impl Drop for DependencyWatcher {
    fn drop(&mut self) {
        let _ = self.stop.send(Seen::Stop);
    }
}

/// Tells `changed` what the project in `dir` depends on: once at the start, since it may have changed after it was read,
/// then whenever a file of a dependency or `[dependencies]` may be another.
pub fn watch_dependencies(
    dir: &Path,
    changed: impl Fn(Dependencies) + Send + 'static,
) -> Result<DependencyWatcher, ServerError> {
    let root = dir.canonicalize().map_err(|e| ServerError::at(dir, e))?;
    let (tx, rx) = mpsc::channel::<Seen>();
    let seen = tx.clone();
    let told = move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event {
            let _ = seen.send(Seen::Paths(event.paths));
        }
    };
    let config = Config::default()
        .with_event_kinds(EventKindMask::CORE | EventKindMask::ACCESS_CLOSE)
        .with_follow_symlinks(false);
    let mut watcher = RecommendedWatcher::new(told, config).map_err(|e| ServerError::watch(e))?;
    // For `zap.toml`, which editors replace by another file.
    watcher
        .watch(&root, RecursiveMode::NonRecursive)
        .map_err(|e| ServerError::watch(e))?;
    std::thread::Builder::new()
        .name("zap-watch-dependencies".to_owned())
        .spawn(move || follow(&root, watcher, &rx, &changed))
        .map_err(|e| ServerError::at(dir, e))?;
    Ok(DependencyWatcher { stop: tx })
}

fn follow(
    root: &Path,
    mut watcher: RecommendedWatcher,
    rx: &Receiver<Seen>,
    changed: &impl Fn(Dependencies),
) {
    let manifest = root.join(MANIFEST);
    let mut watched: BTreeSet<PathBuf> = BTreeSet::new();
    let pins = root.join(PACKAGES_FILE);
    let lock = root.join(zap_base::files::LOCK);
    let vendor = root.join(VENDOR_DIR);
    let cache = zap_fs::package_cache_dir();
    let mut missing = false;
    loop {
        // While `zap.toml` is being written there is no project; the next event tells of the whole one.
        if let Ok(linked) = Project::discover(&OsDisk, root).and_then(|p| crate::deps::link(&p)) {
            let dirs: BTreeSet<PathBuf> = linked.dirs.values().cloned().collect();
            missing = linked
                .problems()
                .iter()
                .any(|(_, _, problem)| matches!(problem, LinkProblem::Missing { .. }));
            for gone in watched.difference(&dirs) {
                let _ = watcher.unwatch(gone);
            }
            // Before they are read, so that nothing is missed; one that is not there cannot be watched.
            watched.retain(|dir| dirs.contains(dir));
            for dir in dirs {
                if !watched.contains(&dir) && watcher.watch(&dir, RecursiveMode::Recursive).is_ok() {
                    watched.insert(dir);
                }
            }
            if let Ok(now) = crate::server::dependencies(linked) {
                changed(now);
            }
        }
        // Where the lock and the packages come to be. `zap deps fetch` makes the cache if there is none, so it has to be
        // there to be watched.
        if let Some(cache) = cache.as_deref().filter(|_| missing) {
            let _ = std::fs::create_dir_all(cache);
        }
        for dir in [Some(&lock), Some(&vendor), cache.as_ref()].into_iter().flatten() {
            if dir.is_dir() {
                let _ = watcher.watch(dir, RecursiveMode::NonRecursive);
            }
        }
        let concerns = |paths: &[PathBuf]| {
            let mut paths = paths.iter();
            let arrives = |p: &PathBuf| {
                let hidden = p
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with('.'));
                let within = p.parent() == Some(&vendor) || missing && p.parent() == cache.as_deref();
                *p == lock || *p == vendor || within && !hidden
            };
            paths.any(|p| {
                *p == manifest
                    || *p == pins
                    || arrives(p)
                    || watched.iter().any(|dir| p.starts_with(dir) && matters(p))
            })
        };
        loop {
            match rx.recv() {
                Ok(Seen::Paths(paths)) if concerns(&paths) => break,
                Ok(Seen::Paths(_)) => {}
                Ok(Seen::Stop) | Err(_) => return,
            }
        }
        loop {
            match rx.recv_timeout(QUIET) {
                Ok(Seen::Paths(_)) => {}
                Err(RecvTimeoutError::Timeout) => break,
                Ok(Seen::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Whether a change of `path` may be one of a source or a WebAssembly module: also a directory, which may have come or
/// gone with some in it.
fn matters(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let is_read = discover::is_source(name) || discover::is_module(name) || discover::is_shape(name);
    name == MANIFEST || is_read || path.extension().is_none()
}

/// What the system told of the files of a project.
enum Told {
    Paths(Vec<PathBuf>),
    /// The mark with this name.
    Mark(PathBuf),
}

/// Files made in the project's [`state`] to learn that the system has told of all that was written before them.
///
/// Changes are told of later than they are made, on a machine with much to do much later: that nothing came for
/// [`QUIET`] and nobody holds the changes any more does not say that all that was held has arrived. But they come in the
/// order in which they were made, also over several directories of one watcher (inotify keeps one queue).
struct Marks {
    dir: PathBuf,
    /// How many in a row did not come back. Where they never do, they are given up.
    lost: u32,
}

impl Marks {
    /// Whether `path` is a mark of any watcher.
    fn is_one(path: &Path) -> bool {
        let name = path.file_name().and_then(|n| n.to_str());
        name.is_some_and(|n| n.starts_with(MARK))
    }

    /// Collects in `paths` what was changed before now. `false` if the watcher is gone.
    fn catch_up(&mut self, rx: &Receiver<Told>, paths: &mut BTreeSet<PathBuf>) -> bool {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        if self.lost >= 3 {
            return true;
        }
        let name = format!(
            "{MARK}{}.{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mark = self.dir.join(name);
        if std::fs::write(&mark, "").is_err() {
            return true;
        }
        let end = Instant::now() + MARK_LIMIT;
        let goes_on = loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Told::Paths(more)) => paths.extend(more),
                Ok(Told::Mark(seen)) if seen == mark => {
                    self.lost = 0;
                    break true;
                }
                Ok(Told::Mark(_)) => {}
                Err(RecvTimeoutError::Timeout) => {
                    self.lost += 1;
                    break true;
                }
                Err(RecvTimeoutError::Disconnected) => break false,
            }
        };
        let _ = state::remove(&mark);
        goes_on
    }
}

/// How the names of [`Marks`] begin.
const MARK: &str = "seen.";

/// Watches the files in `dir` until the returned watcher is dropped.
fn watch_files(dir: &Path, handle: HostHandle) -> Result<RecommendedWatcher, ServerError> {
    let root = dir.canonicalize().map_err(|e| ServerError::at(dir, e))?;
    let (tx, rx) = mpsc::channel::<Told>();
    let marks = state::make(&root).and_then(|dir| dir.canonicalize()).ok();
    let base = root.clone();
    let repository = GitRepository::open(&root);
    // Before anything is watched: what moves it from here on is told of.
    let known = head(repository.as_ref());
    // The working tree may be below the repository's, or a linked one.
    let outside = repository
        .as_ref()
        .and_then(|r| r.git_dir().canonicalize().ok())
        .filter(|d| !d.starts_with(&root));
    // Without the opening of files: reading the state of the repository opens them, and would ask for itself again.
    let kinds = EventKindMask::CORE | EventKindMask::ACCESS_CLOSE;
    let aside = marks.clone();
    let mut watcher = RecommendedWatcher::new(
        move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event {
                // Of the state only the marks are of interest.
                let (own, paths): (Vec<_>, Vec<_>) = event
                    .paths
                    .into_iter()
                    .partition(|p| aside.as_ref().is_some_and(|dir| p.starts_with(dir)));
                // Once for each: that it was closed and removed is told of too.
                for mark in own
                    .into_iter()
                    .filter(|p| event.kind.is_create() && Marks::is_one(p))
                {
                    let _ = tx.send(Told::Mark(mark));
                }
                if !paths.is_empty() {
                    let _ = tx.send(Told::Paths(paths));
                }
            }
        },
        // The project's walk does not follow links either, and agents write below this directory (`.zap/agents`).
        Config::default()
            .with_event_kinds(kinds)
            .with_follow_symlinks(false),
    )
    .map_err(|e| ServerError::watch(e))?;
    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|e| ServerError::watch(e))?;
    if let Some(git) = outside {
        // Every move of `HEAD` locks it, or writes the index, in this very directory. Without it a checkout
        // counts as a change of `disk`.
        let _ = watcher.watch(&git, RecursiveMode::NonRecursive);
    }
    let marks = marks.filter(|dir| watcher.watch(dir, RecursiveMode::NonRecursive).is_ok());
    let marks = marks.map(|dir| Marks { dir, lost: 0 });
    // Ends when the watcher (and with it `tx`) is dropped.
    std::thread::Builder::new()
        .name("zap-watch".to_owned())
        .spawn(move || settle(&base, repository, known, marks, &rx, &handle))
        .map_err(|e| ServerError::at(dir, e))?;
    Ok(watcher)
}

/// Watches the working tree of the agent `id` in `dir` until the returned watcher is dropped. `git_dir` is where Git
/// keeps its index, as the main repository says: what the tree says of that is the agent's to write.
pub(crate) fn watch_tree(
    dir: &Path,
    handle: HostHandle,
    id: zap_protocol::ParticipantId,
    git_dir: Option<PathBuf>,
) -> Result<RecommendedWatcher, ServerError> {
    let root = dir.canonicalize().map_err(|e| ServerError::at(dir, e))?;
    let (tx, rx) = mpsc::channel::<()>();
    let base = root.clone();
    let lock = git_dir.map(|d| d.join("index.lock"));
    std::thread::Builder::new()
        .name("zap-watch-tree".to_owned())
        .spawn(move || {
            while rx.recv().is_ok() {
                loop {
                    match rx.recv_timeout(QUIET) {
                        Ok(()) => {}
                        Err(RecvTimeoutError::Timeout)
                            if is_held(&base) || lock.as_ref().is_some_and(|l| is_fresh(l, LOCK_LIMIT)) => {}
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                handle.tree(&id);
            }
        })
        .map_err(|e| ServerError::at(dir, e))?;
    let own = root.join(".zap");
    let told = move |event: notify::Result<notify::Event>| {
        // What the server itself leaves there is no change of the agent. Reading is none either.
        if let Ok(event) = event
            && !event.kind.is_access()
            && event.paths.iter().any(|p| !p.starts_with(&own))
        {
            let _ = tx.send(());
        }
    };
    // A link to `/` in the tree must not make the server watch the machine.
    let config = notify::Config::default().with_follow_symlinks(false);
    let mut watcher = RecommendedWatcher::new(told, config).map_err(|e| ServerError::watch(e))?;
    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|e| ServerError::watch(e))?;
    Ok(watcher)
}

/// Collects changed paths until the directory has been quiet for [`QUIET`], then reads them: a tool
/// writing a file truncates it first, and the session should see the written text, not the empty file.
fn settle(
    root: &Path,
    mut repository: Option<GitRepository>,
    mut known: Head,
    mut marks: Option<Marks>,
    rx: &Receiver<Told>,
    handle: &HostHandle,
) {
    while let Ok(first) = rx.recv() {
        // One that came after it was given up.
        let Told::Paths(first) = first else { continue };
        let mut paths: BTreeSet<PathBuf> = first.into_iter().collect();
        let mut waiting: Option<Instant> = None;
        let (mut now, paths, changes) = loop {
            match rx.recv_timeout(QUIET) {
                Ok(told) => {
                    if let Told::Paths(more) = told {
                        paths.extend(more);
                    }
                    continue;
                }
                Err(RecvTimeoutError::Timeout)
                    if is_held(root) || repository.as_ref().is_some_and(is_busy) =>
                {
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if let Some(marks) = &mut marks
                && !marks.catch_up(rx, &mut paths)
            {
                return;
            }
            // Somebody may have begun meanwhile, and what they wrote is among the paths.
            if is_held(root) || repository.as_ref().is_some_and(is_busy) {
                continue;
            }
            let now = head(repository.as_ref());
            if now == known
                && repository.as_ref().is_some_and(|r| may_move_head(r, &paths))
                && waiting.get_or_insert_with(Instant::now).elapsed() < HEAD_FOLLOWS
            {
                continue;
            }
            let list: Vec<PathBuf> = paths.iter().cloned().collect();
            let changes = changes(root, &list);
            // A checkout that began while they were read would hand its texts in as those of somebody else.
            match rx.try_recv() {
                Ok(Told::Paths(more)) => paths.extend(more),
                Ok(Told::Mark(_)) => {}
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty)
                    if is_held(root)
                        || repository.as_ref().is_some_and(is_busy)
                        || head(repository.as_ref()) != now => {}
                Err(TryRecvError::Empty) => break (now, list, changes),
            }
        };
        if repository.is_none() && paths.iter().any(|p| p.starts_with(root.join(".git"))) {
            // `git init`: nothing moved `HEAD`, there is one now.
            repository = GitRepository::open(root);
            known = head(repository.as_ref());
            now = known.clone();
        }
        // Before the texts: a declaration and the module it names often change together.
        handle.modules(modules(root, &paths));
        if now == known {
            handle.disk(changes);
        } else {
            known = now;
            handle.head(changes);
        }
        handle.documents(documents(root, &paths));
        handle.look_at_repository();
    }
}

/// What `HEAD` names; nothing outside a repository.
fn head(repository: Option<&GitRepository>) -> Head {
    repository.and_then(|r| r.head().ok()).unwrap_or_default()
}

/// Whether Git is in the middle of changing the working tree.
fn is_busy(repository: &GitRepository) -> bool {
    is_fresh(&repository.git_dir().join("index.lock"), LOCK_LIMIT)
}

/// Whether `paths` may be those of a checkout: Git wrote the index, and something changed beside its own files. The lock
/// counts as well: it may be gone before the system tells of the index that took its place.
fn may_move_head(repository: &GitRepository, paths: &BTreeSet<PathBuf>) -> bool {
    let Ok(git) = repository.git_dir().canonicalize() else {
        return false;
    };
    let index = ["index", "index.lock"]
        .iter()
        .any(|name| paths.contains(&git.join(name)));
    index && paths.iter().any(|p| !p.starts_with(&git))
}

/// The project files among `paths` with their text now (`None` when gone).
pub fn changes(root: &Path, paths: &[PathBuf]) -> Vec<DiskChange> {
    // A link is as good as a file the session does not know: it may lead anywhere.
    let dir = Confined::open(root);
    let mut out: Vec<DiskChange> = paths
        .iter()
        .filter_map(|path| {
            let relative = relative(root, path, |n, m| zap_lang::project::discover::enters_dir(n, m))?;
            if !zap_lang::project::discover::is_project_file(&relative) {
                return None;
            }
            // A huge file is refused, too: it is left as it was in the session.
            let text = match &dir {
                Ok(dir) => dir.read(&relative).ok()?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(_) => return None,
            };
            Some(DiskChange { path: relative, text })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

/// The WebAssembly modules among `paths` with their bytes now (`None` when gone).
pub fn modules(root: &Path, paths: &[PathBuf]) -> Vec<ModuleChange> {
    let dir = Confined::open(root).ok();
    let mut out: Vec<ModuleChange> = paths
        .iter()
        .filter_map(|path| {
            let relative = relative(root, path, |n, m| zap_lang::project::discover::enters_dir(n, m))?;
            if !zap_lang::project::discover::is_module(&relative) {
                return None;
            }
            // One that is too large cannot run, and one behind a link is not the project's; what the session has of it
            // cannot stay either.
            let read = |dir: &Confined| {
                dir.read_bytes(&relative, zap_lang::code::MAX_MODULE as u64)
                    .ok()
                    .flatten()
            };
            let bytes = dir.as_ref().and_then(read);
            Some(ModuleChange {
                path: relative,
                bytes,
            })
        })
        .collect();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}

/// The documents (files that are no sources) among `paths` with their size now (`None` when gone); a directory
/// that appeared stands for those in it.
pub fn documents(root: &Path, paths: &[PathBuf]) -> Vec<DocumentChange> {
    let mut out = Vec::new();
    for path in paths {
        let Some(relative) = relative(root, path, |n, m| zap_lang::project::discover::lists_dir(n, m)) else {
            continue;
        };
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() => {
                let name = relative.rsplit('/').next().unwrap_or(&relative);
                if zap_lang::project::discover::lists_dir(name, || path.join(MANIFEST).is_file()) {
                    crate::server::documents::walk(path, &relative, &mut out);
                }
            }
            Ok(meta) if meta.is_file() => out.push(DocumentChange {
                path: relative,
                bytes: Some(meta.len()),
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => out.push(DocumentChange {
                path: relative,
                bytes: None,
            }),
            _ => {}
        }
    }
    out.retain(|c| zap_lang::project::discover::is_document(&c.path));
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out.dedup_by(|a, b| a.path == b.path);
    out
}
/// `path` below `root` with `/` separators; `None` outside it or inside a directory `enters` leaves out (by its
/// name, and whether it is a project of its own).
fn relative(root: &Path, path: &Path, enters: fn(&str, &dyn Fn() -> bool) -> bool) -> Option<String> {
    let rest = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    let mut dir = root.to_path_buf();
    let components: Vec<Component> = rest.components().collect();
    for (i, component) in components.iter().enumerate() {
        let Component::Normal(name) = component else {
            return None;
        };
        let name = name.to_str()?;
        dir.push(name);
        let is_dir = i + 1 < components.len();
        if is_dir && !enters(name, &|| dir.join(MANIFEST).is_file()) {
            return None;
        }
        parts.push(name);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}
