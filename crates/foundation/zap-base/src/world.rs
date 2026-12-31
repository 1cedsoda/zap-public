//! The environment port: files, packages and inputs as tracked data, and the in-memory adapter.
//!
//! The compiler sees everything outside itself through [`World`]: project files by virtual path, packages
//! resolved through the lock file, and explicit inputs (the date, named build inputs). Nothing here reads a
//! clock or the environment, so a world built from the same data gives the same answers on every platform.
//! [`MemoryWorld`] serves tests and the browser; the file-system adapter `FsWorld` is an app crate
//! (`zap-fs`), so this crate does no I/O.

mod dependency;
mod disk;
mod error;
mod hash;
mod inputs;
mod memory;
mod package;
mod path;
mod source;
mod vcs;

pub use crate::diag::FileId;
pub use dependency::{
    Checkout, GitRequest, GitUrl, MAX_BYTES, MAX_FILE_BYTES, MAX_FILES, PackageError, PackageErrorKind,
    PackageFiles, RemoteError, RemoteErrorKind, Remotes,
};
pub use disk::{Disk, EntryKind, MemoryDisk};
pub use error::{ParseError, ParseErrorKind, PathError, PathErrorKind, WorldError, WorldErrorKind};
pub use hash::ContentHash;
pub use inputs::{Date, Inputs};
pub use memory::{MemoryWorld, MemoryWorldBuilder};
pub use package::{Lock, LockEntry, PackageName, PackageSpec, PackageVersion};
pub use path::{DependencyId, MANIFEST, Root, RootedPath, VPath};
pub use source::{Bytes, FileTable, Source, SourceCache, decode};
pub use vcs::{
    Commit, CommitDisk, CommitId, ConflictedFile, FileState, FileStatus, Head, Vcs, VcsError, VcsErrorKind,
};

/// What the compiler can observe of the outside. Every read goes through these methods, so an incremental
/// engine that records them knows exactly which files and inputs a result depends on.
///
/// Ids are stable for the life of a world: a path keeps its id even when its file changes or disappears.
/// They are handles, not an order: a file created during a session gets a later id than a fresh world would
/// give it, so anything shown or compared (diagnostics, listings) is sorted by [`World::path`], e.g. with
/// `crate::diag::normalize_by_path`.
pub trait World {
    /// The id of an existing file. Fails with `world.not_found` when there is no file at the path.
    fn resolve(&self, root: &Root, path: &VPath) -> Result<FileId, WorldError>;

    /// The path an id stands for; `None` for ids this world did not assign.
    fn path(&self, id: FileId) -> Option<RootedPath>;

    /// The file as UTF-8 text; `world.not_utf8` if it is not.
    fn source(&self, id: FileId) -> Result<Source, WorldError>;

    /// The file's raw bytes, for imported data files.
    fn bytes(&self, id: FileId) -> Result<Bytes, WorldError>;

    /// The exact package `pkg("ns/name")` refers to, as locked by the project's lock file. A build has one
    /// version per package name (the lock maps names to versions), whichever package asks. Its files are
    /// then resolved under `Root::Package`.
    fn package(&self, name: &PackageName) -> Result<PackageSpec, WorldError>;

    /// Explicit build inputs.
    fn inputs(&self) -> &Inputs;

    /// The project manifest (`zap.toml` at the project root), if the project has one.
    fn manifest(&self) -> Option<FileId> {
        self.resolve(&Root::Project, &VPath::manifest()).ok()
    }

    /// The date used for sourcing snapshots and title blocks; `None` if the caller fixed none.
    fn today(&self) -> Option<Date> {
        self.inputs().today()
    }

    /// A named build input (`sys.inputs`).
    fn input<'a>(&'a self, name: &str) -> Option<&'a str> {
        self.inputs().get(name)
    }
}

/// Enumeration for editors (completion of import paths and package names). Kept out of [`World`] so that
/// compiled results never depend on a directory listing.
pub trait IdeWorld: World {
    /// Every existing file, project first, in path order.
    fn files(&self) -> Result<Vec<FileId>, WorldError>;

    /// Locked packages that are available, in name order.
    fn packages(&self) -> Vec<PackageSpec>;
}
