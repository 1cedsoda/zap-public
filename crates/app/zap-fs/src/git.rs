//! The Git adapter of the [`Vcs`] port, on gitoxide: pure Rust, no `git` program and no libgit2. It reads the
//! repository as other tools leave it, on every call anew, and writes only to stage files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gix::bstr::{BStr, BString, ByteSlice as _};
use gix::index::entry::{Flags, Mode, Stage, Stat};
use gix::objs::tree::EntryKind as TreeEntry;
use gix::status::index_worktree;
use gix::status::index_worktree::iter::Summary;
use gix::status::tree_index::TrackRenames;
use gix::status::{Item, UntrackedFiles};
use zap_base::world::{
    Commit, CommitId, ConflictedFile, Date, EntryKind, FileState, FileStatus, Head, VPath, Vcs, VcsError,
};

/// How long staging waits for another tool that writes the index.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// A Git repository with a working tree (the main one or a linked one).
#[derive(Debug)]
pub struct GitRepository {
    inner: gix::Repository,
    root: PathBuf,
}

fn failed(action: &str) -> impl Fn(String) -> VcsError {
    move |reason| VcsError::failed(action.to_owned(), reason)
}

/// `path` of the repository; `None` for a name that is not Unicode or holds a backslash, which no project path can
/// express.
fn vpath(path: &BStr) -> Option<VPath> {
    VPath::new(path.to_str().ok()?).ok()
}

impl GitRepository {
    /// The repository whose working tree has `path`; `None` when it is in none.
    pub fn open(path: &Path) -> Option<GitRepository> {
        let inner = gix::discover(path).ok()?;
        let root = inner.workdir()?.canonicalize().ok()?;
        Some(GitRepository { inner, root })
    }

    /// Where Git keeps `HEAD` and the index of this working tree: `.git`, or `.git/worktrees/<name>` of the main
    /// repository.
    pub fn git_dir(&self) -> &Path {
        self.inner.path()
    }

    /// `path` of the file system as a path of the repository.
    pub fn relative(&self, path: &Path) -> Option<VPath> {
        let full = path.canonicalize().ok()?;
        let rest = full.strip_prefix(&self.root).ok()?;
        let parts: Option<Vec<&str>> = rest.components().map(|c| c.as_os_str().to_str()).collect();
        VPath::new(&parts?.join("/")).ok()
    }

    fn tree(&self, commit: &CommitId) -> Result<gix::Tree<'_>, VcsError> {
        let unknown = || VcsError::unknown_revision(commit.to_string());
        let id = gix::ObjectId::from_hex(commit.as_str().as_bytes()).map_err(|_| unknown())?;
        let commit = self.inner.find_commit(id).map_err(|_| unknown())?;
        commit
            .tree()
            .map_err(|e| failed("reading a commit")(e.to_string()))
    }

    fn named(&self, revision: &str) -> Result<gix::Commit<'_>, VcsError> {
        self.inner
            .rev_parse_single(revision)
            .and_then(|id| id.object())
            .and_then(|object| object.peel_to_commit())
            .map_err(|_| VcsError::unknown_revision(revision.to_owned()))
    }

    /// The object `commit` has at `path`: equal ones hold the same files.
    fn entry(&self, commit: &gix::Commit<'_>, path: &VPath) -> Result<Option<gix::ObjectId>, VcsError> {
        let failed = |e: String| failed("reading a commit")(e);
        let tree = commit.tree().map_err(|e| failed(e.to_string()))?;
        if path.is_root() {
            return Ok(Some(tree.id));
        }
        let entry = tree
            .lookup_entry(path.components())
            .map_err(|e| failed(e.to_string()))?;
        Ok(entry.map(|e| e.object_id()))
    }
    fn blob(&self, id: gix::ObjectId) -> Result<Vec<u8>, VcsError> {
        let object = self
            .inner
            .find_object(id)
            .map_err(|e| failed("reading a file")(e.to_string()))?;
        Ok(object.detach().data)
    }

    /// The items of `git status` below `within`: first how the index differs from `HEAD`, then how the working tree
    /// differs from the index.
    fn items(
        &self,
        within: &VPath,
    ) -> Result<(Vec<gix::diff::index::Change>, Vec<index_worktree::Item>), VcsError> {
        let failed = failed("reading the status");
        // From the top whatever the working directory of the process is, and with no character meaning more.
        let pattern = if within.is_root() {
            ":(top)".to_owned()
        } else {
            format!(":(top,literal){within}")
        };
        let renames = gix::diff::Rewrites::default();
        let items = self
            .inner
            .status(gix::progress::Discard)
            .map_err(|e| failed(e.to_string()))?
            .untracked_files(UntrackedFiles::Files)
            .index_worktree_submodules(None)
            .index_worktree_rewrites(renames)
            .tree_index_track_renames(TrackRenames::Given(renames))
            .into_iter([BString::from(pattern)])
            .map_err(|e| failed(e.to_string()))?;
        let (mut staged, mut worktree) = (Vec::new(), Vec::new());
        for item in items {
            match item.map_err(|e| failed(e.to_string()))? {
                Item::TreeIndex(change) => staged.push(change),
                Item::IndexWorktree(change) => worktree.push(change),
            }
        }
        Ok((staged, worktree))
    }

    fn write_index(&self, paths: &BTreeSet<&str>) -> Result<(), String> {
        let text = |e: &dyn std::fmt::Display| e.to_string();
        // The lock comes first: what another tool stages in between would be lost otherwise.
        let mut lock = gix::lock::File::acquire_to_update_resource(
            self.inner.index_path(),
            gix::lock::acquire::Fail::AfterDurationWithBackoff(LOCK_WAIT),
            None,
            self.inner.refs.shared_repository_permissions,
        )
        .map_err(|e| text(&e))?;
        let mut index = self.inner.open_index().map_err(|e| text(&e))?;
        let (mut filter, _) = self.inner.filter_pipeline(None).map_err(|e| text(&e))?;
        let mut entries = Vec::new();
        for path in paths {
            let name = BStr::new(path);
            let file = self.root.join(path);
            // Taken before the contents are read: a change in between then makes the entry look changed.
            let stat = match gix::index::fs::Metadata::from_path_no_follow(&file) {
                Ok(meta) => Some(Stat::from_fs(&meta).map_err(|e| text(&e))?),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(format!("`{path}`: {e}")),
            };
            let Some(stat) = stat else { continue };
            let object = filter
                .worktree_file_to_object(name, &index)
                .map_err(|e| format!("`{path}`: {e}"))?;
            let Some((id, kind, _)) = object else {
                return Err(format!("`{path}` is no file"));
            };
            let mode = match kind {
                TreeEntry::Blob => Mode::FILE,
                TreeEntry::BlobExecutable => Mode::FILE_EXECUTABLE,
                TreeEntry::Link => Mode::SYMLINK,
                TreeEntry::Commit | TreeEntry::Tree => return Err(format!("`{path}` is no file")),
            };
            entries.push((stat, id, mode, name));
        }
        index.remove_entries(|_, path, _| path.to_str().is_ok_and(|p| paths.contains(p)));
        for (stat, id, mode, name) in entries {
            index.dangerously_push_entry(stat, id, Flags::empty(), mode, name);
        }
        index.sort_entries();
        // Written as it was it would still count as valid, and the next commit would take the old files from it.
        index.remove_tree();
        let mut out = std::io::BufWriter::new(&mut lock);
        index
            .write_to(&mut out, gix::index::write::Options::default())
            .map_err(|e| text(&e))?;
        std::io::Write::flush(&mut out).map_err(|e| text(&e))?;
        drop(out);
        lock.commit().map_err(|e| text(&e))?;
        Ok(())
    }
}

fn described(commit: &gix::Commit<'_>) -> Result<Commit, VcsError> {
    let failed = |e: String| failed("reading a commit")(e);
    let time = commit.time().map_err(|e| failed(e.to_string()))?;
    let date = Date::from_unix_seconds(time.seconds.saturating_add(i64::from(time.offset)))
        .map_err(|e| failed(e.to_string()))?;
    let summary = commit
        .message()
        .map(|m| m.summary().to_string())
        .map_err(|e| failed(e.to_string()))?;
    Ok(Commit {
        id: CommitId::new(commit.id.to_string()),
        date,
        summary,
    })
}
/// The two halves of a status as one difference between `HEAD` and the working tree.
fn combine(
    staged: Vec<gix::diff::index::Change>,
    worktree: Vec<index_worktree::Item>,
) -> BTreeMap<VPath, FileState> {
    use gix::diff::index::ChangeRef;
    let mut out: BTreeMap<VPath, FileState> = BTreeMap::new();
    for change in staged {
        let Some(path) = vpath(change.location()) else {
            continue;
        };
        let state = match &change {
            ChangeRef::Addition { .. } | ChangeRef::Rewrite { copy: true, .. } => FileState::Added,
            ChangeRef::Deletion { .. } => FileState::Deleted,
            ChangeRef::Modification { .. } => FileState::Modified,
            ChangeRef::Rewrite { source_location, .. } => match vpath(source_location.as_ref()) {
                Some(from) => FileState::Moved { from },
                None => FileState::Added,
            },
        };
        out.insert(path, state);
    }
    for item in worktree {
        let (Some(path), Some(summary)) = (vpath(item.rela_path()), item.summary()) else {
            continue;
        };
        let before = out.get(&path).cloned();
        let state = match summary {
            Summary::Conflict => FileState::Conflicted,
            Summary::Removed => match before {
                // Staged and removed again: `HEAD` never had it.
                Some(FileState::Added) => {
                    out.remove(&path);
                    continue;
                }
                Some(FileState::Moved { from }) => {
                    out.remove(&path);
                    out.insert(from, FileState::Deleted);
                    continue;
                }
                _ => FileState::Deleted,
            },
            Summary::Modified | Summary::TypeChange => match before {
                Some(state @ (FileState::Added | FileState::Moved { .. })) => state,
                _ => FileState::Modified,
            },
            Summary::Added | Summary::Copied | Summary::IntentToAdd => match before {
                // Removed from the index only.
                Some(FileState::Deleted) => FileState::Modified,
                _ => FileState::Added,
            },
            Summary::Renamed => {
                let index_worktree::Item::Rewrite { source, .. } = &item else {
                    continue;
                };
                let Some(from) = vpath(source.rela_path()) else {
                    continue;
                };
                match out.get(&from).cloned() {
                    Some(state @ (FileState::Added | FileState::Moved { .. })) => {
                        out.remove(&from);
                        state
                    }
                    _ => FileState::Moved { from },
                }
            }
        };
        out.insert(path, state);
    }
    out
}

impl Vcs for GitRepository {
    fn root(&self) -> &Path {
        &self.root
    }

    fn head(&self) -> Result<Head, VcsError> {
        let head = self
            .inner
            .head()
            .map_err(|e| failed("reading HEAD")(e.to_string()))?;
        Ok(Head {
            branch: head.referent_name().map(|name| name.shorten().to_string()),
            commit: head.id().map(|id| CommitId::new(id.detach().to_string())),
        })
    }

    fn commit(&self, revision: &str) -> Result<Commit, VcsError> {
        described(&self.named(revision)?)
    }

    fn history(&self, revision: &str, within: &VPath, count: usize) -> Result<Vec<Commit>, VcsError> {
        use gix::revision::walk::Sorting;
        use gix::traverse::commit::simple::CommitTimeOrder;
        let failed = |e: String| failed("reading the history")(e);
        let newest_first = Sorting::ByCommitTime(CommitTimeOrder::NewestFirst);
        let walk = self
            .named(revision)?
            .ancestors()
            .sorting(newest_first)
            .all()
            .map_err(|e| failed(e.to_string()))?;
        let mut out = Vec::new();
        for info in walk {
            if out.len() == count {
                break;
            }
            let info = info.map_err(|e| failed(e.to_string()))?;
            let commit = info.object().map_err(|e| failed(e.to_string()))?;
            let here = self.entry(&commit, within)?;
            let mut parents = commit.parent_ids().peekable();
            let changed = match parents.peek() {
                None => here.is_some(),
                Some(_) => {
                    let mut changed = true;
                    for parent in parents {
                        // The history of a shallow clone ends at a commit whose parents are not there.
                        let Ok(parent) = self.inner.find_commit(parent.detach()) else {
                            continue;
                        };
                        changed &= self.entry(&parent, within)? != here;
                    }
                    changed
                }
            };
            if changed {
                out.push(described(&commit)?);
            }
        }
        Ok(out)
    }

    fn status(&self, within: &VPath) -> Result<Vec<FileStatus>, VcsError> {
        let (staged, worktree) = self.items(within)?;
        Ok(combine(staged, worktree)
            .into_iter()
            .map(|(path, state)| FileStatus { path, state })
            .collect())
    }

    fn conflicts(&self, within: &VPath) -> Result<Vec<ConflictedFile>, VcsError> {
        let index = self
            .inner
            .index_or_empty()
            .map_err(|e| failed("reading the index")(e.to_string()))?;
        let mut out: BTreeMap<VPath, ConflictedFile> = BTreeMap::new();
        for entry in index.entries() {
            let stage = entry.stage();
            if stage == Stage::Unconflicted || entry.mode == Mode::COMMIT {
                continue;
            }
            let Some(path) = vpath(entry.path(&index)).filter(|p| p.starts_with(within)) else {
                continue;
            };
            let file = out.entry(path.clone()).or_insert(ConflictedFile {
                path,
                base: None,
                ours: None,
                theirs: None,
            });
            let version = Some(self.blob(entry.id)?);
            match stage {
                Stage::Base => file.base = version,
                Stage::Ours => file.ours = version,
                Stage::Theirs => file.theirs = version,
                Stage::Unconflicted => {}
            }
        }
        Ok(out.into_values().collect())
    }

    fn list(&self, commit: &CommitId, dir: &VPath) -> Result<Vec<(String, EntryKind)>, VcsError> {
        let mut tree = self.tree(commit)?;
        let failed = |e: String| failed("reading a directory")(e);
        if !dir.is_root() {
            let entry = tree
                .lookup_entry(dir.components())
                .map_err(|e| failed(e.to_string()))?
                .filter(|e| e.mode().is_tree())
                .ok_or_else(|| VcsError::not_found(dir.to_string()))?;
            tree = entry.object().map_err(|e| failed(e.to_string()))?.into_tree();
        }
        let mut out = Vec::new();
        for entry in tree.iter() {
            let entry = entry.map_err(|e| failed(e.to_string()))?;
            let kind = match entry.kind() {
                TreeEntry::Tree => EntryKind::Directory,
                TreeEntry::Blob | TreeEntry::BlobExecutable => EntryKind::File,
                TreeEntry::Link | TreeEntry::Commit => EntryKind::Other,
            };
            if let Ok(name) = entry.filename().to_str() {
                out.push((name.to_owned(), kind));
            }
        }
        out.sort();
        Ok(out)
    }

    fn read(&self, commit: &CommitId, path: &VPath) -> Result<Vec<u8>, VcsError> {
        let entry = self
            .tree(commit)?
            .lookup_entry(path.components())
            .map_err(|e| failed("reading a file")(e.to_string()))?
            .filter(|e| e.mode().is_blob())
            .ok_or_else(|| VcsError::not_found(path.to_string()))?;
        self.blob(entry.object_id())
    }

    fn stage(&self, paths: &[VPath]) -> Result<(), VcsError> {
        let paths: BTreeSet<&str> = paths.iter().map(VPath::as_str).collect();
        self.write_index(&paths).map_err(failed("staging"))
    }
}
