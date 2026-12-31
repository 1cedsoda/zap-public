//! The port to directories outside any root: finding a project above a path, and the projects its manifest
//! names, before a [`World`](crate::world::World) over them exists. The compiler itself never sees it.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::world::WorldError;

#[cfg(test)]
mod tests;

/// What a name in a directory stands for. A symbolic link is [`EntryKind::Other`]: walks do not follow links,
/// so they end and never leave the directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryKind {
    File,
    Directory,
    Other,
}

/// Directories and files by host path.
pub trait Disk {
    /// `path` absolute, without `.` and `..` and with links resolved, so that one directory has one path.
    /// `world.not_found` when nothing is there.
    fn canonical(&self, path: &Path) -> Result<PathBuf, WorldError>;

    /// What is at `path`, links followed; `None` when nothing (readable) is there.
    fn kind(&self, path: &Path) -> Option<EntryKind>;

    /// The entries of the directory `dir` in name order, links not followed. Names that are not Unicode are
    /// left out: no project path can express them.
    fn list(&self, dir: &Path) -> Result<Vec<(String, EntryKind)>, WorldError>;

    fn read(&self, path: &Path) -> Result<Vec<u8>, WorldError>;
}

/// Files in memory, for tests and targets without a file system. Directories exist by the files in them;
/// paths start at `/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryDisk {
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl MemoryDisk {
    pub fn new() -> MemoryDisk {
        MemoryDisk::default()
    }

    /// Adds or replaces the file at `path`.
    pub fn file(mut self, path: impl AsRef<Path>, data: impl Into<Vec<u8>>) -> MemoryDisk {
        self.files.insert(normal(path.as_ref()), data.into());
        self
    }
}

/// `path` from the root, `.` and `..` resolved in the text.
fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::from("/");
    for component in path.components() {
        match component {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    out
}

impl Disk for MemoryDisk {
    fn canonical(&self, path: &Path) -> Result<PathBuf, WorldError> {
        let full = normal(path);
        match self.kind(&full) {
            Some(_) => Ok(full),
            None => Err(WorldError::not_found(path.display().to_string())),
        }
    }

    fn kind(&self, path: &Path) -> Option<EntryKind> {
        let path = normal(path);
        if self.files.contains_key(&path) {
            Some(EntryKind::File)
        } else if self.files.keys().any(|file| file.starts_with(&path)) {
            Some(EntryKind::Directory)
        } else {
            None
        }
    }

    fn list(&self, dir: &Path) -> Result<Vec<(String, EntryKind)>, WorldError> {
        let dir = self.canonical(dir)?;
        let mut entries = BTreeMap::new();
        for file in self.files.keys() {
            let Ok(rest) = file.strip_prefix(&dir) else {
                continue;
            };
            let mut components = rest.components();
            if let Some(name) = components.next().and_then(|c| c.as_os_str().to_str()) {
                let kind = if components.next().is_some() {
                    EntryKind::Directory
                } else {
                    EntryKind::File
                };
                entries.insert(name.to_owned(), kind);
            }
        }
        Ok(entries.into_iter().collect())
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, WorldError> {
        self.files
            .get(&normal(path))
            .cloned()
            .ok_or_else(|| WorldError::not_found(path.display().to_string()))
    }
}
