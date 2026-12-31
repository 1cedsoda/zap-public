//! Libraries of parts on this machine: a repository that is kept bare at one commit in the user's cache, and what somebody
//! has, a folder or a download.
//! Both are read file by file. A library has tens of thousands of files, of which a project needs a handful, so nothing is
//! checked out.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gix::bstr::ByteSlice as _;
use gix::objs::tree::EntryKind as TreeEntry;
use zap_base::world::{CommitId, GitUrl, RemoteError};

use crate::remote::{GitRemotes, Scratch, told};
use crate::zip;

/// The largest file that is read.
const MAX_FILE: u64 = 64 * 1024 * 1024;

/// Where libraries are kept: `libraries` beside the cache of the packages.
pub fn library_cache_dir() -> Option<PathBuf> {
    let packages = crate::package_cache_dir()?;
    Some(packages.parent()?.join("libraries"))
}

/// Where ZapSourcing writes its parts for us (`zs library`): `library` in its home, which `ZS_HOME` names.
pub fn parts_library_dir() -> Option<PathBuf> {
    let home = match std::env::var_os("ZS_HOME").filter(|h| !h.is_empty()) {
        Some(home) => PathBuf::from(home),
        None => std::env::home_dir()?.join(".local/share/zapsourcing"),
    };
    Some(home.join("library"))
}
/// A repository at one commit.
#[derive(Debug)]
pub struct LibraryRepository {
    repository: gix::Repository,
    blobs: BTreeMap<String, gix::ObjectId>,
}

impl LibraryRepository {
    /// Where `name` at `commit` is kept below `cache`.
    fn dir(cache: &Path, name: &str, commit: &CommitId) -> PathBuf {
        cache.join(format!("{name}-{}.git", commit.short()))
    }

    /// The kept one; `None` where nobody fetched it yet.
    pub fn kept(
        cache: &Path,
        name: &str,
        url: &GitUrl,
        commit: &CommitId,
    ) -> Result<Option<LibraryRepository>, RemoteError> {
        let dir = LibraryRepository::dir(cache, name, commit);
        if !dir.is_dir() {
            return Ok(None);
        }
        LibraryRepository::open(&dir, url, commit).map(Some)
    }

    /// Fetches `tag` alone, without its history, and keeps it. A tag that is not at `commit` is refused.
    pub fn fetch(
        cache: &Path,
        name: &str,
        url: &GitUrl,
        tag: &str,
        commit: &CommitId,
    ) -> Result<LibraryRepository, RemoteError> {
        let failed = |e: io::Error| RemoteError::unreachable(url.to_string(), e.to_string());
        let scratch = Scratch::new(cache).map_err(failed)?;
        let new = scratch.0.join("repository");
        let repository = GitRemotes::new(cache).tag(&new, url, tag)?;
        drop(repository);
        // Opened before it gets its place: what is there is whole.
        LibraryRepository::open(&new, url, commit)?;
        let dir = LibraryRepository::dir(cache, name, commit);
        match fs::rename(&new, &dir) {
            // Another process was faster.
            Err(_) if dir.is_dir() => {}
            done => done.map_err(failed)?,
        }
        LibraryRepository::open(&dir, url, commit)
    }

    fn open(dir: &Path, url: &GitUrl, commit: &CommitId) -> Result<LibraryRepository, RemoteError> {
        let failed = |reason: String| RemoteError::unreachable(url.to_string(), reason);
        let repository = gix::open_opts(dir, gix::open::Options::isolated()).map_err(|e| failed(told(&e)))?;
        let missing = || RemoteError::no_revision(url.to_string(), format!("commit {commit}"));
        let id = gix::ObjectId::from_hex(commit.to_string().as_bytes()).map_err(|_| missing())?;
        let top = {
            let commit = repository.find_commit(id).map_err(|_| missing())?;
            commit.tree_id().map_err(|e| failed(told(&e)))?.detach()
        };
        let mut blobs = BTreeMap::new();
        let mut pending = vec![(top, String::new())];
        while let Some((tree, at)) = pending.pop() {
            let tree = repository.find_tree(tree).map_err(|e| failed(told(&e)))?.detach();
            for entry in gix::objs::TreeRefIter::from_bytes(&tree.data, repository.object_hash()) {
                let entry = entry.map_err(|e| failed(told(&e)))?;
                let Ok(name) = entry.filename.to_str() else {
                    continue;
                };
                let path = format!("{at}{name}");
                match entry.mode.kind() {
                    TreeEntry::Tree => pending.push((entry.oid.to_owned(), format!("{path}/"))),
                    TreeEntry::Blob | TreeEntry::BlobExecutable => {
                        blobs.insert(path, entry.oid.to_owned());
                    }
                    TreeEntry::Link | TreeEntry::Commit => {}
                }
            }
        }
        Ok(LibraryRepository { repository, blobs })
    }

    pub fn paths(&self) -> impl Iterator<Item = &String> {
        self.blobs.keys()
    }

    /// # Errors
    /// Why the file cannot be read.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let id = self.blobs.get(path).ok_or("there is no such file")?;
        let header = self.repository.find_header(*id).map_err(|e| told(&e))?;
        if header.size() > MAX_FILE {
            return Err(format!("it is larger than {MAX_FILE} bytes"));
        }
        let object = self.repository.find_object(*id).map_err(|e| told(&e))?;
        Ok(object.detach().data)
    }
}

/// The files below a directory, or of a download: those of a zip archive, or one file. Hidden ones and links are left out.
#[derive(Clone, Debug)]
pub struct LibraryFolder {
    of: Files,
    paths: Vec<String>,
}

#[derive(Clone, Debug)]
enum Files {
    Below(PathBuf),
    Read(BTreeMap<String, Vec<u8>>),
}
impl LibraryFolder {
    /// How many files a folder may have: more is no library but somebody's disk.
    const MAX_FILES: usize = 200_000;

    pub fn open(root: &Path) -> io::Result<LibraryFolder> {
        if !root.is_dir() {
            if fs::metadata(root)?.len() > MAX_FILE {
                return Err(io::Error::other(format!("it is larger than {MAX_FILE} bytes")));
            }
            let data = fs::read(root)?;
            let files = if zip::is_zip(&data) {
                zip::files(&data)?
            } else {
                let name = root.file_name().unwrap_or_default().to_string_lossy();
                BTreeMap::from([(name.into_owned(), data)])
            };
            return Ok(LibraryFolder {
                paths: files.keys().cloned().collect(),
                of: Files::Read(files),
            });
        }
        let mut paths = Vec::new();
        let mut pending = vec![(root.to_path_buf(), String::new())];
        while let Some((dir, at)) = pending.pop() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let kind = entry.file_type()?;
                if name.starts_with('.') {
                    continue;
                }
                if kind.is_dir() {
                    pending.push((entry.path(), format!("{at}{name}/")));
                } else if kind.is_file() {
                    paths.push(format!("{at}{name}"));
                }
            }
            if paths.len() > LibraryFolder::MAX_FILES {
                return Err(io::Error::other("too many files for a library"));
            }
        }
        paths.sort();
        Ok(LibraryFolder {
            of: Files::Below(root.to_path_buf()),
            paths,
        })
    }

    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    /// # Errors
    /// Why the file cannot be read.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        if self.paths.binary_search_by(|p| p.as_str().cmp(path)).is_err() {
            return Err("there is no such file".to_owned());
        }
        let path = match &self.of {
            Files::Below(root) => root.join(path),
            Files::Read(files) => {
                return files
                    .get(path)
                    .cloned()
                    .ok_or_else(|| "there is no such file".to_owned());
            }
        };
        let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
        if size > MAX_FILE {
            return Err(format!("it is larger than {MAX_FILE} bytes"));
        }
        fs::read(path).map_err(|e| e.to_string())
    }
}
