//! Where the content of a locked package is, and that it is the locked one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_base::world::{
    ContentHash, Disk, EntryKind, GitRequest, GitUrl, MANIFEST, PackageError, PackageFiles,
};
use zap_lang::project::LinkProblem;

use super::pins::{PackagePin, PackagePins};

/// The directory of a project with copies of its dependencies.
pub const VENDOR_DIR: &str = "vendor";

/// The packages of this machine, each in a directory named by its content hash, shared by all projects.
#[derive(Clone, Copy)]
pub struct PackageCache<'a> {
    pub disk: &'a dyn Disk,
    pub dir: &'a Path,
}

impl std::fmt::Debug for PackageCache<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageCache").field("dir", &self.dir).finish()
    }
}

/// How the directories of a package are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    /// A project in place: links, build output and the projects inside it are not part of it.
    InPlace,
    /// A stored copy: it has nothing beside its files, so what else is there makes it another content.
    Stored,
}

/// The files of the project in `dir` as a package. Projects inside it are packages of their own.
pub fn read_package(disk: &dyn Disk, dir: &Path) -> Result<PackageFiles, PackageError> {
    read(disk, dir, Reading::InPlace)
}

/// The files of the stored copy of a package in `dir`. A copy with anything else in it is none.
pub fn read_stored(disk: &dyn Disk, dir: &Path) -> Result<PackageFiles, PackageError> {
    read(disk, dir, Reading::Stored)
}
fn read(disk: &dyn Disk, dir: &Path, how: Reading) -> Result<PackageFiles, PackageError> {
    let mut files = PackageFiles::new();
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((dir, at)) = pending.pop() {
        let failed =
            |path: &str, e: &dyn std::fmt::Display| PackageError::unreadable(path.to_owned(), e.to_string());
        for (name, kind) in disk.list(&dir).map_err(|e| failed(&at, &e))? {
            let path = dir.join(&name);
            let hidden = name.starts_with('.');
            if hidden || kind == EntryKind::Other || !PackageFiles::takes(&name, kind == EntryKind::Directory)
            {
                if how == Reading::Stored && !hidden {
                    return Err(PackageError::path(format!("{at}/{name}")));
                }
                continue;
            }
            let inside = PackageFiles::join(&at, &name)?;
            if kind == EntryKind::Directory {
                let is_project = || disk.kind(&path.join(MANIFEST)) == Some(EntryKind::File);
                if how == Reading::Stored || !is_project() {
                    pending.push((path, inside));
                }
                continue;
            }
            files.room(&inside, 0)?;
            files.add(&inside, disk.read(&path).map_err(|e| failed(&inside, &e))?)?;
        }
    }
    Ok(files)
}

/// The content of a package, verified.
#[derive(Clone, Debug)]
pub(crate) struct Held {
    pub files: Arc<PackageFiles>,
    /// Where it is on disk, or will be once it is kept.
    pub dir: PathBuf,
    /// [`PackagePin::id`].
    pub id: String,
}

/// A dependency on a repository, as a `zap.toml` states it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ask<'a> {
    pub name: &'a str,
    pub url: &'a GitUrl,
    pub request: &'a GitRequest,
    /// Whose `zap.toml`, for a message.
    pub by: &'a str,
}

/// Gives the walk over the dependencies ([`crate::project::Project::link`]) their contents.
pub(crate) trait Supply {
    fn git(&mut self, ask: Ask<'_>) -> Result<Held, LinkProblem>;

    /// Takes note of the project in `dir`, `key` from the project that is built; whether it is another than the
    /// locked one.
    fn in_place(&mut self, name: &str, key: &str, dir: &Path) -> bool;

    /// The copy of a project that is not at its place.
    fn copy(&mut self, key: &str) -> Result<Held, LinkProblem>;
}

/// The locked packages, wherever they are. Offline.
#[derive(Debug)]
pub struct Shelf<'a> {
    dir: &'a Path,
    disk: ByDisk<'a>,
    cache: Option<PackageCache<'a>>,
    pins: &'a PackagePins,
    /// What was found, by content.
    held: BTreeMap<ContentHash, Held>,
    /// Who was given each repository.
    used: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Copy)]
struct ByDisk<'a>(&'a dyn Disk);

impl std::fmt::Debug for ByDisk<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Disk")
    }
}

impl<'a> Shelf<'a> {
    /// For the project in `dir` with its `pins`.
    pub fn new(
        dir: &'a Path,
        disk: &'a dyn Disk,
        cache: Option<PackageCache<'a>>,
        pins: &'a PackagePins,
    ) -> Shelf<'a> {
        Shelf {
            dir,
            disk: ByDisk(disk),
            cache,
            pins,
            held: BTreeMap::new(),
            used: BTreeMap::new(),
        }
    }

    pub(super) fn pin(&self, key: &str) -> Option<&'a PackagePin> {
        self.pins.packages.get(key)
    }

    /// Where a package with the content of `pin` belongs on this machine.
    pub(super) fn place(&self, pin: &PackagePin) -> PathBuf {
        match &self.cache {
            Some(cache) => cache.dir.join(pin.sha256.to_string()),
            None => self.dir.join(VENDOR_DIR).join(pin.id()),
        }
    }

    /// The content of `pin`: every file is read and hashed before any of it is given to anyone.
    pub(super) fn find(&mut self, pin: &PackagePin) -> Result<Held, LinkProblem> {
        if let Some(held) = self.held.get(&pin.sha256) {
            return Ok(Held {
                id: pin.id(),
                ..held.clone()
            });
        }
        let vendored = self.dir.join(VENDOR_DIR).join(pin.id());
        let cached = self.cache.map(|c| (c.disk, c.dir.join(pin.sha256.to_string())));
        let places = [Some((self.disk.0, vendored)), cached];
        let place = places
            .into_iter()
            .flatten()
            .find(|(disk, dir)| disk.kind(dir) == Some(EntryKind::Directory));
        let Some((disk, dir)) = place else {
            return Err(LinkProblem::Missing {
                hash: pin.sha256.to_string(),
            });
        };
        let differs = |found: String| LinkProblem::Checksum {
            at: dir.display().to_string(),
            locked: pin.sha256.to_string(),
            found,
        };
        let files = read_stored(disk, &dir).map_err(|e| differs(described(&e)))?;
        let found = files.hash();
        if found != pin.sha256 {
            return Err(differs(found.to_string()));
        }
        // They follow from the files, so a lock that says otherwise was changed by hand.
        if files.modules() != pin.modules {
            return Err(differs("other compiled modules".to_owned()));
        }
        let held = Held {
            files: Arc::new(files),
            dir,
            id: pin.id(),
        };
        self.held.insert(pin.sha256, held.clone());
        Ok(held)
    }

    /// The pin that answers `ask`.
    pub(super) fn answer(&mut self, ask: Ask<'_>) -> Result<&'a PackagePin, LinkProblem> {
        let key = ask.url.key();
        let pin = self.pin(key).filter(|p| p.commit.is_some());
        let pin = pin.ok_or(LinkProblem::Unlocked)?;
        let others = self.used.entry(key.to_owned()).or_default();
        if !pin.requests.contains(&ask.request.to_string()) {
            return Err(if others.is_empty() {
                let requests: Vec<&str> = pin.requests.iter().map(String::as_str).collect();
                LinkProblem::Stale {
                    locked: requests.join(", "),
                }
            } else {
                LinkProblem::Conflict {
                    others: others.clone(),
                }
            });
        }
        others.push(format!("{} ({})", ask.by, ask.request));
        Ok(pin)
    }
}

impl Supply for Shelf<'_> {
    fn git(&mut self, ask: Ask<'_>) -> Result<Held, LinkProblem> {
        let pin = self.answer(ask)?;
        self.find(pin)
    }

    fn in_place(&mut self, _: &str, key: &str, dir: &Path) -> bool {
        // One that was never locked has nothing to differ from.
        self.pin(key)
            .is_some_and(|pin| read_package(self.disk.0, dir).map_or(true, |f| f.hash() != pin.sha256))
    }

    fn copy(&mut self, key: &str) -> Result<Held, LinkProblem> {
        let pin = self.pin(key).filter(|p| p.commit.is_none());
        match self.find(pin.ok_or(LinkProblem::NotFound)?) {
            Err(LinkProblem::Missing { .. }) => Err(LinkProblem::NotFound),
            found => found,
        }
    }
}

/// What is wrong with files, in one line.
pub(super) fn described(error: &PackageError) -> String {
    use zap_base::world::PackageErrorKind as K;
    match error.kind() {
        K::Path { path } => format!("`{path}` is no file a package can have"),
        K::Case { path } => format!("`{path}` differs from another file only in upper and lower case"),
        K::TooLarge { path, limit } => format!("`{path}` is beyond the limit of {limit}"),
        K::Unreadable { path, reason } => format!("`{path}` cannot be read: {reason}"),
    }
}
