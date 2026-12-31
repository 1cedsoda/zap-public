//! The file-system adapter of the [`World`] port: a project directory read with `std::fs`. An app crate,
//! so the compiler crates below it stay pure (AGENTS.md "Pure core").

mod disk;
mod git;
mod library;
mod remote;
mod store;
mod zip;

pub use disk::OsDisk;
pub use git::GitRepository;
pub use library::{LibraryFolder, LibraryRepository, library_cache_dir, parts_library_dir};
pub use remote::GitRemotes;
pub use store::{keep_package, package_cache_dir, write_package};

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use inception::Inceptioned;

use zap_base::world::{
    Bytes, DependencyId, FileId, FileTable, IdeWorld, Inputs, Lock, MANIFEST, PackageFiles, PackageName,
    PackageSpec, Root, RootedPath, Source, SourceCache, VPath, World, WorldError, decode,
};

/// A world over a project directory, read with `std::fs`, and the directories of the projects it depends on.
/// Packages live in
/// `<packages_dir>/<namespace>/<name>/<version>/`.
///
/// The project and the available locked packages are scanned when the world is built, so ids follow path
/// order there; files that appear later get the next ids, so ids carry no order (output sorts by path).
/// Bytes are read on first use and cached until [`FsWorld::invalidate`] or [`FsWorld::reset`]. Hidden
/// entries (`.git`, `.zap`), the build output directory `out/` at the project root and folders with a
/// `zap.toml` of their own are not part of the
/// project.
#[derive(Debug)]
pub struct FsWorld {
    root: PathBuf,
    packages_dir: Option<PathBuf>,
    dependencies: BTreeMap<DependencyId, PathBuf>,
    verified: BTreeMap<DependencyId, Arc<PackageFiles>>,
    lock: Lock,
    inputs: Inputs,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    table: FileTable,
    cache: SourceCache,
}

#[derive(Clone, Debug)]
pub struct FsWorldBuilder {
    root: PathBuf,
    packages_dir: Option<PathBuf>,
    dependencies: BTreeMap<DependencyId, PathBuf>,
    verified: BTreeMap<DependencyId, Arc<PackageFiles>>,
    lock: Lock,
    inputs: Inputs,
}

impl FsWorldBuilder {
    pub fn packages_dir(mut self, dir: impl Into<PathBuf>) -> FsWorldBuilder {
        self.packages_dir = Some(dir.into());
        self
    }

    /// The directories of the projects this one depends on (`Root::Dependency`).
    pub fn dependencies(mut self, dirs: BTreeMap<DependencyId, PathBuf>) -> FsWorldBuilder {
        self.dependencies = dirs;
        self
    }

    /// The dependencies whose files were checked against a hash. They are served from here and never read from disk
    /// again, where they may have changed since.
    pub fn verified(mut self, packages: BTreeMap<DependencyId, Arc<PackageFiles>>) -> FsWorldBuilder {
        self.verified = packages;
        self
    }

    pub fn lock(mut self, lock: Lock) -> FsWorldBuilder {
        self.lock = lock;
        self
    }

    pub fn inputs(mut self, inputs: Inputs) -> FsWorldBuilder {
        self.inputs = inputs;
        self
    }

    pub fn build(self) -> Result<FsWorld, WorldError> {
        let shown = self.root.display().to_string();
        match fs::metadata(&self.root) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(WorldError::not_found(shown)),
            Err(error) => return Err(io_error(shown, error)),
        }
        let world = FsWorld {
            root: self.root,
            packages_dir: self.packages_dir,
            dependencies: self.dependencies,
            verified: self.verified,
            lock: self.lock,
            inputs: self.inputs,
            state: Mutex::new(State::default()),
        };
        let table = FileTable::from_paths(world.scan()?)?;
        world.state().table = table;
        Ok(world)
    }
}

impl FsWorld {
    pub fn builder(root: impl Into<PathBuf>) -> FsWorldBuilder {
        FsWorldBuilder {
            root: root.into(),
            packages_dir: None,
            dependencies: BTreeMap::new(),
            verified: BTreeMap::new(),
            lock: Lock::new(),
            inputs: Inputs::new(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Forgets the cached contents of one file, after it changed on disk.
    pub fn invalidate(&self, id: FileId) {
        self.state().cache.invalidate(id);
    }

    /// Forgets all cached contents; ids are kept.
    pub fn reset(&self) {
        self.state().cache.clear();
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // The state stays consistent across a panic in another thread: every update is a single insert.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn package_dir(&self, spec: &PackageSpec) -> Option<PathBuf> {
        let dir = self.packages_dir.as_ref()?;
        Some(
            dir.join(spec.name.namespace())
                .join(spec.name.name())
                .join(spec.version.to_string()),
        )
    }

    fn available(&self, spec: &PackageSpec) -> bool {
        self.package_dir(spec).is_some_and(|dir| dir.is_dir())
    }

    fn verified(&self, root: &Root) -> Option<&PackageFiles> {
        match root {
            Root::Dependency(id) => self.verified.get(id).map(Arc::as_ref),
            Root::Project | Root::Package(_) => None,
        }
    }

    fn base_dir(&self, root: &Root) -> Result<PathBuf, WorldError> {
        match root {
            Root::Project => Ok(self.root.clone()),
            Root::Dependency(id) => self
                .dependencies
                .get(id)
                .cloned()
                .ok_or_else(|| WorldError::not_found(id.to_string())),
            Root::Package(spec) => self
                .package_dir(spec)
                .ok_or_else(|| WorldError::package_missing(spec.to_string())),
        }
    }

    fn fs_path(&self, path: &RootedPath) -> Result<PathBuf, WorldError> {
        let mut full = self.base_dir(&path.root)?;
        full.extend(path.path.components());
        Ok(full)
    }

    /// Every file of the project, its dependencies and the available locked packages, sorted.
    fn scan(&self) -> Result<Vec<RootedPath>, WorldError> {
        let mut found = Vec::new();
        walk(&self.root, &Root::Project, &mut found)?;
        for (id, package) in &self.verified {
            list(package, &Root::Dependency(id.clone()), &mut found);
        }
        let on_disk = self
            .dependencies
            .iter()
            .filter(|(id, _)| !self.verified.contains_key(*id));
        for (id, dir) in on_disk {
            walk(dir, &Root::Dependency(id.clone()), &mut found)?;
        }
        for spec in self.lock.specs() {
            if let Some(dir) = self.package_dir(&spec).filter(|dir| dir.is_dir()) {
                walk(&dir, &Root::Package(spec), &mut found)?;
            }
        }
        found.sort();
        Ok(found)
    }
}

/// Collects the files of `package`, without the projects inside it.
fn list(package: &PackageFiles, root: &Root, found: &mut Vec<RootedPath>) {
    let mut nested = package.directories_with(MANIFEST);
    nested.remove("");
    let paths = package
        .iter()
        .filter_map(|(path, _)| VPath::new(path).ok().map(|v| (path, v)));
    let own = paths.filter(|(path, _)| {
        let mut above = path.match_indices('/').filter_map(|(at, _)| path.get(..at));
        !above.any(|dir| nested.contains(dir))
    });
    found.extend(own.map(|(_, path)| RootedPath::new(root.clone(), path)));
}

/// Collects the files below `dir`. Symlinked directories are not followed (no cycles); symlinked files are
/// when their target lies below `dir` too, so a link to a file elsewhere (`~/.ssh/id_rsa`, another
/// checkout) never becomes part of the project.
fn walk(dir: &Path, root: &Root, found: &mut Vec<RootedPath>) -> Result<(), WorldError> {
    let base = dir.to_path_buf();
    let is_package = matches!(root, Root::Package(_));
    let mut pending = vec![(dir.to_path_buf(), VPath::root())];
    while let Some((dir, prefix)) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|error| io_error(dir.display().to_string(), error))?;
        for entry in entries {
            let entry = entry.map_err(|error| io_error(dir.display().to_string(), error))?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') || (!is_package && prefix.is_root() && name == "out") {
                continue;
            }
            // A name that is no valid path component (a backslash) cannot be addressed; leave it out.
            let Ok(path) = prefix.join(&name) else { continue };
            let file_type = entry
                .file_type()
                .map_err(|error| io_error(entry.path().display().to_string(), error))?;
            if file_type.is_dir() {
                // A project of its own, not a part of this one.
                if !entry.path().join(MANIFEST).is_file() {
                    pending.push((entry.path(), path));
                }
            } else if file_type.is_file()
                || (file_type.is_symlink() && entry.path().is_file() && inside(&base, &entry.path()))
            {
                found.push(RootedPath::new(root.clone(), path));
            }
        }
    }
    Ok(())
}

/// Whether every component of `path` below `base` is listed by its directory with exactly this spelling.
fn spelled_exactly(base: &Path, path: &VPath) -> bool {
    let mut dir = base.to_path_buf();
    for component in path.components() {
        let listed = fs::read_dir(&dir).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.file_name() == OsStr::new(component))
        });
        if !listed {
            return false;
        }
        dir.push(component);
    }
    true
}

/// Whether `full`, with symbolic links resolved, lies below `base` (also resolved).
fn inside(base: &Path, full: &Path) -> bool {
    match (fs::canonicalize(base), fs::canonicalize(full)) {
        (Ok(base), Ok(full)) => full.starts_with(base),
        _ => false,
    }
}

fn io_error(path: String, error: io::Error) -> WorldError {
    match error.kind() {
        io::ErrorKind::NotFound => WorldError::not_found(path),
        io::ErrorKind::IsADirectory => WorldError::is_directory(path),
        _ => WorldError::io(path, Inceptioned::new(error)),
    }
}

impl World for FsWorld {
    /// A path resolves only when it names the file exactly as it is spelled on disk and, through symbolic
    /// links, stays inside its root, so a project resolves the same on a case-insensitive file system
    /// (macOS, Windows) as on Linux and never reads files of other directories.
    fn resolve(&self, root: &Root, path: &VPath) -> Result<FileId, WorldError> {
        let rooted = RootedPath::new(root.clone(), path.clone());
        if let Some(package) = self.verified(root) {
            let wanted = path.to_string();
            if package.get(&wanted).is_none() {
                let respelled = package.iter().any(|(p, _)| p.eq_ignore_ascii_case(&wanted));
                let rooted = rooted.to_string();
                return Err(if respelled {
                    WorldError::case_mismatch(rooted)
                } else {
                    WorldError::not_found(rooted)
                });
            }
            return self.state().table.intern(rooted);
        }
        let full = self.fs_path(&rooted)?;
        match fs::metadata(&full) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Err(WorldError::is_directory(rooted.to_string())),
            Err(error) => return Err(io_error(rooted.to_string(), error)),
        }
        let base = self.base_dir(root)?;
        if !spelled_exactly(&base, path) {
            return Err(WorldError::case_mismatch(rooted.to_string()));
        }
        if !inside(&base, &full) {
            return Err(WorldError::outside_root(rooted.to_string()));
        }
        self.state().table.intern(rooted)
    }

    fn path(&self, id: FileId) -> Option<RootedPath> {
        self.state().table.path(id).cloned()
    }

    fn source(&self, id: FileId) -> Result<Source, WorldError> {
        let bytes = self.bytes(id)?;
        let mut state = self.state();
        let name = state.table.path(id).map(ToString::to_string).unwrap_or_default();
        match state.cache.source(id, || name.clone()) {
            Some(result) => result,
            None => decode(&bytes, name),
        }
    }

    fn bytes(&self, id: FileId) -> Result<Bytes, WorldError> {
        let path = {
            let state = self.state();
            if let Some(bytes) = state.cache.bytes(id) {
                return Ok(bytes);
            }
            state
                .table
                .path(id)
                .cloned()
                .ok_or_else(|| WorldError::unknown_file(id.0))?
        };
        let bytes = if let Some(package) = self.verified(&path.root) {
            let data = package.get(&path.path.to_string());
            let data = data.ok_or_else(|| WorldError::not_found(path.to_string()))?;
            Bytes::new(id, Arc::clone(data))
        } else {
            let full = self.fs_path(&path)?;
            Bytes::new(
                id,
                fs::read(&full).map_err(|error| io_error(path.to_string(), error))?,
            )
        };
        self.state().cache.insert(bytes.clone());
        Ok(bytes)
    }

    fn package(&self, name: &PackageName) -> Result<PackageSpec, WorldError> {
        let spec = self
            .lock
            .spec(name)
            .ok_or_else(|| WorldError::package_not_locked(name.to_string()))?;
        if self.available(&spec) {
            Ok(spec)
        } else {
            Err(WorldError::package_missing(spec.to_string()))
        }
    }

    fn inputs(&self) -> &Inputs {
        &self.inputs
    }
}

impl IdeWorld for FsWorld {
    fn files(&self) -> Result<Vec<FileId>, WorldError> {
        let found = self.scan()?;
        let mut state = self.state();
        found.into_iter().map(|path| state.table.intern(path)).collect()
    }

    fn packages(&self) -> Vec<PackageSpec> {
        self.lock.specs().filter(|spec| self.available(spec)).collect()
    }
}
