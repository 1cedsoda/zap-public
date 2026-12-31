//! The port to version control: what is committed, what changed since, and the three sides of a merge conflict.
//! [`CommitDisk`] shows a commit as a [`Disk`], so everything that opens a project from a directory opens a past
//! revision of it too. The adapter on Git is `zap_fs::GitRepository`; the compiler itself never sees any of this.

use core::fmt;
use std::path::{Component, Path, PathBuf};

use crate::world::{Date, Disk, EntryKind, VPath, WorldError};

#[cfg(test)]
mod tests;

/// Why version control could not answer.
#[inception::error]
#[derive(Clone, PartialEq, Eq)]
pub enum VcsError {
    #[code("vcs.unknown_revision")]
    #[description("The revision names no commit of the repository.")]
    UnknownRevision { revision: String },
    #[code("vcs.not_found")]
    #[description("The commit has no file or directory at the path.")]
    NotFound { path: String },
    #[code("vcs.failed")]
    #[description("The repository could not be read or written.")]
    Failed { action: String, reason: String },
}

/// The full name of a commit, in hexadecimal digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitId(String);

impl CommitId {
    /// `hex` as the adapter spells it; [`Vcs::commit`] is how others get one.
    pub fn new(hex: impl Into<String>) -> CommitId {
        CommitId(hex.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first digits, for people.
    pub fn short(&self) -> &str {
        self.0.get(..8).unwrap_or(&self.0)
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: CommitId,
    /// The day it was committed, where its committer was. The default date of a build.
    pub date: Date,
    /// The first line of its message.
    pub summary: String,
}

/// What `HEAD` names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Head {
    /// The branch (`main`); `None` when a commit is checked out by itself.
    pub branch: Option<String>,
    /// `None` before the first commit.
    pub commit: Option<CommitId>,
}

/// How a file of the working tree differs from the commit `HEAD` names, whether or not the change is staged.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FileState {
    /// Not in the commit; files Git ignores are not reported.
    Added,
    Modified,
    /// It was at `from`, with the same or a similar text.
    Moved {
        from: VPath,
    },
    Deleted,
    /// A merge left more than one version of it.
    Conflicted,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileStatus {
    pub path: VPath,
    pub state: FileState,
}

/// A file a merge could not decide, with the versions it left. A missing one means that side has no such file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictedFile {
    pub path: VPath,
    pub base: Option<Vec<u8>>,
    /// The version of `HEAD`.
    pub ours: Option<Vec<u8>>,
    /// The version of what is merged into it.
    pub theirs: Option<Vec<u8>>,
}

/// A repository with a working tree. Every path is relative to the top of the working tree ([`Vcs::root`]).
pub trait Vcs {
    /// The top directory of the working tree, canonical.
    fn root(&self) -> &Path;

    fn head(&self) -> Result<Head, VcsError>;

    /// The commit a revision names: `HEAD`, a branch, a tag, `main~2`, the start of an id.
    fn commit(&self, revision: &str) -> Result<Commit, VcsError>;

    /// The commits up to `revision` that changed something at or below `within`, the newest first, at most `count`.
    /// A merge that took one side as it was changed nothing.
    fn history(&self, revision: &str, within: &VPath, count: usize) -> Result<Vec<Commit>, VcsError>;
    /// The files at or below `within` that are not as in `HEAD`, in path order.
    fn status(&self, within: &VPath) -> Result<Vec<FileStatus>, VcsError>;

    /// The files at or below `within` in conflict, in path order.
    fn conflicts(&self, within: &VPath) -> Result<Vec<ConflictedFile>, VcsError>;

    /// The entries of a directory in a commit, in name order; symbolic links and submodules are
    /// [`EntryKind::Other`].
    fn list(&self, commit: &CommitId, dir: &VPath) -> Result<Vec<(String, EntryKind)>, VcsError>;

    /// A file in a commit, byte for byte as it is stored.
    fn read(&self, commit: &CommitId, path: &VPath) -> Result<Vec<u8>, VcsError>;

    /// Puts the files as they are in the working tree into the next commit (`git add`), a missing one as removed.
    /// That settles a conflict. All of them or, on an error, none.
    fn stage(&self, paths: &[VPath]) -> Result<(), VcsError>;
}

/// The working tree of a repository as a commit has it, at the paths the files have on disk now.
#[derive(Clone)]
pub struct CommitDisk<'a> {
    vcs: &'a dyn Vcs,
    commit: CommitId,
}

impl fmt::Debug for CommitDisk<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommitDisk")
            .field("root", &self.vcs.root())
            .field("commit", &self.commit)
            .finish()
    }
}

impl<'a> CommitDisk<'a> {
    pub fn new(vcs: &'a dyn Vcs, commit: CommitId) -> CommitDisk<'a> {
        CommitDisk { vcs, commit }
    }

    pub fn commit(&self) -> &CommitId {
        &self.commit
    }

    /// `path` below the top of the working tree.
    fn relative(&self, path: &Path) -> Option<VPath> {
        let full = normal(path);
        let rest = full.strip_prefix(self.vcs.root()).ok()?;
        let parts: Option<Vec<&str>> = rest.components().map(|c| c.as_os_str().to_str()).collect();
        VPath::new(&parts?.join("/")).ok()
    }

    fn located(&self, path: &Path) -> Result<VPath, WorldError> {
        self.relative(path)
            .ok_or_else(|| WorldError::not_found(path.display().to_string()))
    }
}

/// `path` with `.` and `..` resolved in the text: a commit's links are not followed.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn unreadable(path: &Path, error: &VcsError) -> WorldError {
    let shown = path.display().to_string();
    match error.kind() {
        VcsErrorKind::NotFound { .. } => WorldError::not_found(shown),
        _ => WorldError::io(
            shown,
            inception::Inceptioned::new(std::io::Error::other(error.to_string())),
        ),
    }
}

impl Disk for CommitDisk<'_> {
    fn canonical(&self, path: &Path) -> Result<PathBuf, WorldError> {
        match self.kind(path) {
            Some(_) => Ok(normal(path)),
            None => Err(WorldError::not_found(path.display().to_string())),
        }
    }

    fn kind(&self, path: &Path) -> Option<EntryKind> {
        let path = self.relative(path)?;
        // The top of the repository ends the search for a project ([`Disk`] of a real directory has `.git` there).
        if path.is_root() || path.as_str() == ".git" {
            return Some(EntryKind::Directory);
        }
        let name = path.file_name()?;
        let entries = self.vcs.list(&self.commit, &path.parent()?).ok()?;
        entries.into_iter().find(|(n, _)| n == name).map(|(_, kind)| kind)
    }

    fn list(&self, dir: &Path) -> Result<Vec<(String, EntryKind)>, WorldError> {
        self.vcs
            .list(&self.commit, &self.located(dir)?)
            .map_err(|e| unreadable(dir, &e))
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, WorldError> {
        self.vcs
            .read(&self.commit, &self.located(path)?)
            .map_err(|e| unreadable(path, &e))
    }
}
