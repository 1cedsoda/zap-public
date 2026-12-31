//! The [`Remotes`] port on gitoxide: a repository is fetched into a bare one of its own in a scratch directory, the
//! files of one commit are read from its objects, and the scratch directory is deleted. Nothing is checked out, so no
//! hook, filter, link or submodule of the repository has any effect. The user's Git configuration counts for
//! credentials, proxies and `insteadOf`. `ssh://` runs `ssh`, `file://` runs `git-upload-pack`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use gix::bstr::ByteSlice as _;
use gix::objs::tree::EntryKind as TreeEntry;
use gix::remote::Direction;
use gix::remote::fetch::{Shallow, Tags};
use zap_base::world::{
    Checkout, CommitId, GitRequest, GitUrl, PackageError, PackageFiles, RemoteError, Remotes,
};

/// What one fetch may bring, in bytes on disk.
const MAX_DOWNLOAD: u64 = 1024 * 1024 * 1024;
/// How long one fetch may take.
const MAX_TIME: Duration = Duration::from_secs(600);
/// The largest object that is unpacked, so that a small pack cannot fill the memory.
const MAX_OBJECT: &str = "gitoxide.objects.allocLimit=256m";
/// How many directories the tree of a commit may have.
const MAX_DIRECTORIES: usize = 10_000;

/// Git repositories elsewhere.
#[derive(Clone, Debug)]
pub struct GitRemotes {
    scratch: PathBuf,
    limit: u64,
}

impl GitRemotes {
    /// Fetches into directories below `scratch`, each deleted when its fetch is over.
    pub fn new(scratch: impl Into<PathBuf>) -> GitRemotes {
        GitRemotes {
            scratch: scratch.into(),
            limit: MAX_DOWNLOAD,
        }
    }

    /// Stops a fetch that brings more than `bytes`.
    pub fn with_limit(self, bytes: u64) -> GitRemotes {
        GitRemotes { limit: bytes, ..self }
    }
}

/// A directory that is deleted with this value.
pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub(crate) fn new(parent: &Path) -> std::io::Result<Scratch> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(parent)?;
        loop {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = parent.join(format!(".fetch-{}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Scratch(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn size_of(dir: &Path) -> u64 {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.metadata() {
            Ok(meta) if meta.is_dir() => size_of(&entry.path()),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Sets `stop` once `dir` is too large or time is up; ends when `done` is dropped.
fn watch(dir: &Path, limit: u64, stop: &AtomicBool, done: &Receiver<()>) {
    let start = Instant::now();
    while let Err(RecvTimeoutError::Timeout) = done.recv_timeout(Duration::from_millis(100)) {
        if start.elapsed() > MAX_TIME || size_of(dir) > limit {
            stop.store(true, Ordering::SeqCst);
        }
    }
}

/// An error with its causes in one line.
pub(crate) fn told(error: &dyn std::error::Error) -> String {
    let mut out = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        let text = error.to_string();
        if !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        cause = error.source();
    }
    out.lines().map(str::trim).collect::<Vec<_>>().join(" ")
}

impl GitRemotes {
    /// Gets the commit of `tag` without its history into a new repository in `dir`.
    pub(crate) fn tag(&self, dir: &Path, url: &GitUrl, tag: &str) -> Result<gix::Repository, RemoteError> {
        let name = format!("refs/tags/{tag}");
        let one = Shallow::DepthAtRemote(std::num::NonZeroU32::MIN);
        self.get(dir, url, &[format!("+{name}:{name}")], one)
    }
    /// Gets the objects of `specs` into a new repository in `dir`.
    fn get(
        &self,
        dir: &Path,
        url: &GitUrl,
        specs: &[String],
        shallow: Shallow,
    ) -> Result<gix::Repository, RemoteError> {
        let failed = |reason: String| RemoteError::unreachable(url.to_string(), reason);
        let _ = fs::remove_dir_all(dir);
        let repository = gix::ThreadSafeRepository::init_opts(
            dir,
            gix::create::Kind::Bare,
            gix::create::Options::default(),
            gix::open::Options::default().config_overrides([MAX_OBJECT]),
        )
        .map_err(|e| failed(told(&e)))?
        .to_thread_local();
        let stop = AtomicBool::new(false);
        let (done, ended) = channel::<()>();
        let result = std::thread::scope(|scope| {
            let (limit, stop) = (self.limit, &stop);
            scope.spawn(move || watch(dir, limit, stop, &ended));
            // Dropped on every way out, which ends the watch.
            let _done = done;
            let run = || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                let remote = repository
                    .remote_at(url.as_str())?
                    .with_fetch_tags(Tags::None)
                    .with_refspecs(specs.iter().map(String::as_str), Direction::Fetch)?;
                remote
                    .connect(Direction::Fetch)?
                    .prepare_fetch(gix::progress::Discard, gix::remote::ref_map::Options::default())?
                    .with_write_packed_refs_only(true)
                    .with_shallow(shallow)
                    .receive(gix::progress::Discard, stop)?;
                Ok(())
            };
            run().map_err(|e| told(&*e))
        });
        if stop.load(Ordering::SeqCst) || size_of(dir) > self.limit {
            return Err(RemoteError::too_large(url.to_string()));
        }
        result.map_err(failed)?;
        Ok(repository)
    }
}

/// The commit `revision` names, if the repository has it.
fn commit_of(repository: &gix::Repository, revision: &str) -> Option<gix::ObjectId> {
    let object = repository.rev_parse_single(revision).ok()?.object().ok()?;
    Some(object.peel_to_commit().ok()?.id)
}

impl Remotes for GitRemotes {
    fn fetch(
        &self,
        url: &GitUrl,
        request: &GitRequest,
        locked: Option<&CommitId>,
    ) -> Result<Checkout, RemoteError> {
        let scratch = Scratch::new(&self.scratch)
            .map_err(|e| RemoteError::unreachable(url.to_string(), format!("no scratch directory: {e}")))?;
        let dir = scratch.0.join("repository");
        if let GitRequest::Tag(tag) = request {
            let name = format!("refs/tags/{tag}");
            let one = std::num::NonZeroU32::MIN;
            // A server without this tag is asked again below, for everything, which also tells its other failures.
            if let Ok(repository) = self.get(
                &dir,
                url,
                &[format!("+{name}:{name}")],
                Shallow::DepthAtRemote(one),
            ) && let Some(commit) = commit_of(&repository, &name)
                && locked.is_none_or(|l| *l == CommitId::new(commit.to_string()))
            {
                return checkout(&repository, commit, url);
            }
        }
        let all = ["+refs/heads/*:refs/heads/*", "+refs/tags/*:refs/tags/*"].map(str::to_owned);
        let repository = self.get(&dir, url, &all, Shallow::NoChange)?;
        let revision = match (locked, request) {
            (Some(commit), _) => commit.to_string(),
            (None, GitRequest::Rev(rev)) => rev.clone(),
            (None, GitRequest::Tag(tag)) => format!("refs/tags/{tag}"),
        };
        let commit = commit_of(&repository, &revision)
            // Digits may also be the name of a branch or tag, which is no commit.
            .filter(|id| !matches!(request, GitRequest::Rev(rev) if locked.is_none() && !id.to_string().starts_with(rev.as_str())))
            .ok_or_else(|| {
                let shown = locked.map_or_else(|| request.to_string(), |c| format!("commit {c}"));
                RemoteError::no_revision(url.to_string(), shown)
            })?;
        checkout(&repository, commit, url)
    }
}

/// The files of `commit` from the objects of the repository.
fn checkout(
    repository: &gix::Repository,
    commit: gix::ObjectId,
    url: &GitUrl,
) -> Result<Checkout, RemoteError> {
    let mut left_out = Vec::new();
    let files =
        files(repository, commit, &mut left_out).map_err(|e| RemoteError::package(url.to_string(), e))?;
    left_out.sort();
    Ok(Checkout {
        commit: CommitId::new(commit.to_string()),
        files,
        left_out,
    })
}

fn files(
    repository: &gix::Repository,
    commit: gix::ObjectId,
    left_out: &mut Vec<String>,
) -> Result<PackageFiles, PackageError> {
    let failed = |path: &str, e: &dyn std::error::Error| PackageError::unreadable(path.to_owned(), told(e));
    let top = repository.find_commit(commit).map_err(|e| failed("", &e))?;
    let top = top.tree_id().map_err(|e| failed("", &e))?.detach();
    let mut out = PackageFiles::new();
    let mut pending = vec![(top, String::new())];
    let mut directories = 0;
    while let Some((tree, at)) = pending.pop() {
        directories += 1;
        if directories > MAX_DIRECTORIES {
            return Err(PackageError::too_large(at, MAX_DIRECTORIES as u64));
        }
        let tree = repository.find_tree(tree).map_err(|e| failed(&at, &e))?;
        for entry in tree.iter() {
            let entry = entry.map_err(|e| failed(&at, &e))?;
            let name = entry.filename();
            let Ok(name) = name.to_str() else {
                return Err(PackageError::path(format!("{at}/{name}")));
            };
            // Hidden ones are left out, but a name that is a way is an attack.
            if matches!(name, "." | "..") || name.contains(['/', '\\']) {
                return Err(PackageError::path(format!("{at}/{name}")));
            }
            let kind = entry.kind();
            if !PackageFiles::takes(name, kind == TreeEntry::Tree) {
                continue;
            }
            let path = PackageFiles::join(&at, name)?;
            match kind {
                TreeEntry::Tree => pending.push((entry.object_id(), path)),
                TreeEntry::Link | TreeEntry::Commit => left_out.push(path),
                TreeEntry::Blob | TreeEntry::BlobExecutable => {
                    let id = entry.object_id();
                    // Its size first: what is too large is never unpacked.
                    let header = repository.find_header(id).map_err(|e| failed(&path, &e))?;
                    out.room(&path, header.size())?;
                    let data = repository.find_object(id).map_err(|e| failed(&path, &e))?;
                    out.add(&path, Arc::<[u8]>::from(data.detach().data))?;
                }
            }
        }
    }
    Ok(out)
}
