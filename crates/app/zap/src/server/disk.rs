//! Writing the session's changes into the project directory: a group of files at once, each by a temporary file
//! and a rename, never over something the session has not seen, and never through a link ([`Confined`]).

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use std::time::Duration;

use zap_base::files::{LOCK, is_lock};
use zap_session::editor::{DiskChange, FileWrite};

use crate::server::confined::{Confined, Staged};
use crate::server::owner::{self, LockOwner};

/// The permissions of a file the session makes, before the umask.
const NEW_FILE: u32 = 0o666;
/// The project directory as the editor core writes it.
#[derive(Debug)]
pub(crate) struct Disk {
    dir: PathBuf,
    /// Files that had another text than the session expected: another tool writes them.
    clashed: BTreeSet<String>,
    /// The last failure told to the clients; a write tried again every few seconds is not told again.
    told: Option<String>,
    /// Held from the first change of `zap.lock` on, if the server did not hold it before.
    owner: Option<LockOwner>,
}

/// A group that did not (all) reach the disk.
#[derive(Debug)]
pub(crate) struct Unwritten {
    pub writes: Vec<FileWrite>,
    /// What to tell the clients.
    pub failure: Option<String>,
}

impl Disk {
    pub fn new(dir: PathBuf) -> Disk {
        // The directory may be named by a link; from there on none is followed.
        let dir = dir.canonicalize().unwrap_or(dir);
        Disk {
            dir,
            clashed: BTreeSet::new(),
            told: None,
            owner: None,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// What `changes` name, as it is now: the session may have written a file since the watcher read it.
    pub fn refresh(&mut self, changes: Vec<DiskChange>) -> Vec<DiskChange> {
        changes.into_iter().filter_map(|c| self.read(c.path)).collect()
    }

    /// Those of `changes` that are on disk as they were read. What is another since then the watcher tells again, and it
    /// knows whether that was Git.
    pub fn still(&mut self, changes: Vec<DiskChange>) -> Vec<DiskChange> {
        let is_there = |c: &DiskChange| self.read(c.path.clone()).is_some_and(|now| now.text == c.text);
        changes.into_iter().filter(is_there).collect()
    }

    /// The files that clashed and nobody has told of since, as they are now.
    pub fn take_clashed(&mut self) -> Vec<DiskChange> {
        let paths = std::mem::take(&mut self.clashed);
        paths.into_iter().filter_map(|path| self.read(path)).collect()
    }

    /// Opened anew each time: the directory itself may be replaced (a restored backup), and then this is about the new one.
    fn open(&self) -> io::Result<Confined> {
        Confined::open(&self.dir)
    }

    fn read(&mut self, path: String) -> Option<DiskChange> {
        self.clashed.remove(&path);
        let text = self.open().and_then(|dir| dir.read(&path)).ok()?;
        Some(DiskChange { path, text })
    }

    /// Writes a group: all temporary files first, then the renames in path order, so that a reader who sees one
    /// new file soon sees all, and a full disk is noticed before anything changed.
    pub fn write(&mut self, writes: Vec<FileWrite>) -> Result<(), Unwritten> {
        let dir = match self.open() {
            Ok(dir) => dir,
            Err(e) => return Err(self.failed(&writes, &self.dir.display().to_string(), &e)),
        };
        let mut open = Vec::new();
        for write in &writes {
            match dir.read(&write.path) {
                Ok(there) if there == write.text => {
                    self.clashed.remove(&write.path);
                }
                Ok(there) if there == write.was => {
                    self.clashed.remove(&write.path);
                    open.push(write);
                }
                Ok(_) => {
                    self.clashed.insert(write.path.clone());
                }
                Err(e) => return Err(self.failed(&writes, &write.path, &e)),
            }
        }
        if !self.clashed.is_empty() && writes.iter().any(|w| self.clashed.contains(&w.path)) {
            return Err(Unwritten {
                writes,
                failure: None,
            });
        }
        if self.owner.is_none() && open.iter().any(|w| is_lock(&w.path)) {
            match owner::own(&self.dir, Duration::ZERO) {
                Ok(Some(owner)) => self.owner = Some(owner),
                Ok(None) => {
                    let other = io::Error::other("another process is writing it");
                    return Err(self.failed(&writes, LOCK, &other));
                }
                Err(e) => return Err(self.failed(&writes, LOCK, &e)),
            }
        }
        let mut staged: Vec<(String, Staged)> = Vec::new();
        for write in open {
            match dir.stage(&write.path, write.text.as_deref(), NEW_FILE) {
                Ok(file) => staged.extend(file.map(|file| (write.path.clone(), file))),
                Err(e) => return Err(self.failed(&writes, &write.path, &e)),
            }
        }
        for (path, file) in &mut staged {
            if let Err(e) = file.commit() {
                // What was renamed already is found to be there on the next try.
                return Err(self.failed(&writes, path, &e));
            }
        }
        self.told = None;
        Ok(())
    }

    fn failed(&mut self, writes: &[FileWrite], path: &str, error: &io::Error) -> Unwritten {
        let message = format!("writing `{path}` failed: {error}");
        let known = self.told.as_ref() == Some(&message);
        self.told = Some(message.clone());
        Unwritten {
            writes: writes.to_vec(),
            failure: (!known).then_some(message),
        }
    }
}
