//! The projects around a project on this machine: the one place where every front end reads `vendor/` and the package
//! cache. Offline; what is not here comes with `zap deps fetch` ([`crate::cli::deps`]).

use zap_build::packages::PackageCache;
use zap_build::project::{Linked, Project, ProjectError};
use zap_fs::{OsDisk, package_cache_dir};

/// [`Project::link`] with the disk and the package cache of this machine.
pub fn link(project: &Project) -> Result<Linked, ProjectError> {
    let dir = package_cache_dir();
    let cache = dir.as_deref().map(|dir| PackageCache { disk: &OsDisk, dir });
    project.link(&OsDisk, cache)
}
