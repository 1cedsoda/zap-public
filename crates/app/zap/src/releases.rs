//! The releases of a project in its Git repository, for the front ends (spec section 10.6).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use zap_base::world::{Commit, CommitId, Vcs as _, VcsError, VcsErrorKind};
use zap_build::packages::PackageCache;
use zap_build::release::{NoRelease, Release, Releases, Surroundings};
use zap_fs::{GitRepository, OsDisk, package_cache_dir};

/// How many releases are kept with their builds: the one the design is held against, and the two sides of a
/// comparison with one more to step to.
const KEPT: usize = 4;
/// The revisions of the repository a project is in.
#[derive(Debug)]
pub struct GitReleases {
    dir: PathBuf,
    zap_std: Option<PathBuf>,
    /// The releases read last, the latest first, at most [`KEPT`]: a session compares after every edit.
    known: Mutex<Vec<(CommitId, Arc<Release>)>>,
}

impl GitReleases {
    /// Those of the project in `dir`; `zap_std` is the directory `ZAP_STD` names.
    pub fn new(dir: &Path, zap_std: Option<&Path>) -> Arc<GitReleases> {
        Arc::new(GitReleases {
            // A commit is addressed by the paths its files have now.
            dir: dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()),
            zap_std: zap_std.map(Path::to_path_buf),
            known: Mutex::default(),
        })
    }

    /// Opened anew each time: somebody may have fetched, committed or moved a tag since.
    fn repository(&self) -> Result<GitRepository, NoRelease> {
        GitRepository::open(&self.dir).ok_or(NoRelease::NoRepository)
    }

    fn read(&self, repository: &GitRepository, commit: &Commit) -> Result<Arc<Release>, NoRelease> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = known.iter().position(|(id, _)| *id == commit.id) {
            let entry = known.remove(at);
            let release = Arc::clone(&entry.1);
            known.insert(0, entry);
            return Ok(release);
        }
        let cache = package_cache_dir();
        let around = Surroundings {
            disk: &OsDisk,
            cache: cache.as_deref().map(|dir| PackageCache { disk: &OsDisk, dir }),
            zap_std: self.zap_std.as_deref(),
        };
        let release = Release::read(repository, commit, &self.dir, around)
            .map_err(|e| NoRelease::Unreadable(e.to_string()))?;
        let release = Arc::new(release);
        known.insert(0, (commit.id.clone(), Arc::clone(&release)));
        known.truncate(KEPT);
        Ok(release)
    }
}

fn no_release(error: &VcsError) -> NoRelease {
    match error.kind() {
        VcsErrorKind::UnknownRevision { .. } => NoRelease::UnknownTag,
        _ => NoRelease::Unreadable(error.to_string()),
    }
}
/// Whether `tag` can be the name of a tag: in a revision these characters would mean something else.
pub(crate) fn is_name(tag: &str) -> bool {
    let special = |c: char| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c);
    !tag.is_empty() && !tag.contains(special) && !tag.contains("..") && !tag.contains("@{")
}

impl Releases for GitReleases {
    fn release(&self, tag: &str) -> Result<Arc<Release>, NoRelease> {
        let repository = self.repository()?;
        if !is_name(tag) {
            return Err(NoRelease::UnknownTag);
        }
        let commit = repository
            .commit(&format!("refs/tags/{tag}"))
            .map_err(|e| no_release(&e))?;
        self.read(&repository, &commit)
    }

    fn revision(&self, name: &str) -> Result<(Commit, Arc<Release>), NoRelease> {
        let repository = self.repository()?;
        let commit = repository.commit(name).map_err(|e| no_release(&e))?;
        let release = self.read(&repository, &commit)?;
        Ok((commit, release))
    }

    fn history(&self, count: usize) -> Result<Vec<Commit>, NoRelease> {
        let repository = self.repository()?;
        let within = repository.relative(&self.dir).ok_or(NoRelease::NoRepository)?;
        repository
            .history("HEAD", &within, count)
            .map_err(|e| no_release(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::is_name;

    #[test]
    fn a_tag_is_a_name_and_no_expression() {
        assert!(is_name("v2.3") && is_name("board/v1"));
        for tag in ["", "v1~2", "v1^{tree}", "v1..v2", "a b", "v1:src", "v1@{1}"] {
            assert!(!is_name(tag), "{tag}");
        }
    }
}
