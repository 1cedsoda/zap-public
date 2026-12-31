use core::cmp::Ordering;
use core::fmt;
use core::str::FromStr;
use std::sync::Arc;

use crate::world::{PackageSpec, PathError};

#[cfg(test)]
mod tests;

/// File name of the project manifest at the project root.
pub const MANIFEST: &str = "zap.toml";

/// A normalized path inside a root (the project or a package): components joined by `/`, no empty, `.` or
/// `..` components, no leading slash. The root itself is the empty path. Ordered component by component, so
/// a directory's files sort together.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct VPath(Arc<str>);

impl VPath {
    pub fn root() -> VPath {
        VPath(Arc::from(""))
    }

    /// `zap.toml` at the root.
    pub fn manifest() -> VPath {
        VPath(Arc::from(MANIFEST))
    }

    /// Normalizes `text` relative to the root. A leading `/` is allowed and means the same; `..` may not
    /// climb above the root; backslashes are rejected rather than guessed at.
    pub fn new(text: &str) -> Result<VPath, PathError> {
        VPath::build(Vec::new(), text)
    }

    /// `rel` read relative to this path as a directory; a leading `/` in `rel` starts again at the root.
    pub fn join(&self, rel: &str) -> Result<VPath, PathError> {
        VPath::build(self.components().collect(), rel)
    }

    /// `rel` read relative to the directory that contains this file, as an import in this file is.
    pub fn join_from_file(&self, rel: &str) -> Result<VPath, PathError> {
        self.parent().unwrap_or_else(VPath::root).join(rel)
    }

    fn build<'a>(base: Vec<&'a str>, text: &'a str) -> Result<VPath, PathError> {
        if text.contains('\\') {
            return Err(PathError::backslash(text.to_owned()));
        }
        if text.contains('\0') {
            return Err(PathError::nul(text.to_owned()));
        }
        let mut parts = if text.starts_with('/') { Vec::new() } else { base };
        for part in text.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(PathError::escapes_root(text.to_owned()));
                    }
                }
                other => parts.push(other),
            }
        }
        Ok(VPath(Arc::from(parts.join("/"))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|part| !part.is_empty())
    }

    /// The containing directory; `None` for the root.
    pub fn parent(&self) -> Option<VPath> {
        if self.is_root() {
            return None;
        }
        Some(match self.0.rsplit_once('/') {
            Some((parent, _)) => VPath(Arc::from(parent)),
            None => VPath::root(),
        })
    }

    /// The last component; `None` for the root.
    pub fn file_name(&self) -> Option<&str> {
        if self.is_root() {
            None
        } else {
            self.0.rsplit('/').next()
        }
    }

    /// The text after the last `.` of the file name (`board.pcb.zap` gives `zap`); none for dot files.
    pub fn extension(&self) -> Option<&str> {
        let (stem, extension) = self.file_name()?.rsplit_once('.')?;
        if stem.is_empty() { None } else { Some(extension) }
    }

    /// Whether this path is `dir` or lies below it.
    pub fn starts_with(&self, dir: &VPath) -> bool {
        dir.is_root()
            || self
                .0
                .strip_prefix(&*dir.0)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

impl Ord for VPath {
    fn cmp(&self, other: &VPath) -> Ordering {
        self.components().cmp(other.components())
    }
}

impl PartialOrd for VPath {
    fn partial_cmp(&self, other: &VPath) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl FromStr for VPath {
    type Err = PathError;

    fn from_str(text: &str) -> Result<VPath, PathError> {
        VPath::new(text)
    }
}

impl fmt::Display for VPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for VPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VPath({:?})", &*self.0)
    }
}

/// A project another one depends on, by its directory relative to the project that is built
/// (`../shared-blocks`), whichever dependency names it. So two dependencies on one directory are one
/// project, and `<id>/<path>` is where the file is on disk.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DependencyId(Arc<str>);

impl DependencyId {
    pub fn new(directory: &str) -> DependencyId {
        DependencyId(Arc::from(directory))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DependencyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a virtual path is relative to. The project sorts before its dependencies and all packages.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Root {
    Project,
    /// A project named under `[dependencies]` of the project or of one of its dependencies.
    Dependency(DependencyId),
    /// An exact package version, as the lock file chose it.
    Package(PackageSpec),
}

/// A file's full address in a world; a `FileId` stands for one of these.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RootedPath {
    pub root: Root,
    pub path: VPath,
}

impl RootedPath {
    pub fn new(root: Root, path: VPath) -> RootedPath {
        RootedPath { root, path }
    }

    pub fn project(path: VPath) -> RootedPath {
        RootedPath {
            root: Root::Project,
            path,
        }
    }

    pub fn package(spec: PackageSpec, path: VPath) -> RootedPath {
        RootedPath {
            root: Root::Package(spec),
            path,
        }
    }
}

/// `src/board.zap` in the project, `../shared/src/psu.zap` in a dependency, `@ns/name:1.2.3/src/lib.zap` in a
/// package.
impl fmt::Display for RootedPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.root {
            Root::Project => write!(f, "{}", self.path),
            Root::Dependency(id) => write!(f, "{id}/{}", self.path),
            Root::Package(spec) => write!(f, "{spec}/{}", self.path),
        }
    }
}
