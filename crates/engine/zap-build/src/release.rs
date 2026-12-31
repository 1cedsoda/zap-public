//! The releases of a project, for the comparison with one (spec section 10.6). A build is pure, so where a release comes
//! from is a port, [`Releases`]; [`Release::read`] makes one from any [`Vcs`].

use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use zap_base::world::{Commit, CommitDisk, Disk, Inputs, Root, VPath, Vcs};
use zap_lang::project::{Manifest as Settings, ProjectLinks, ProjectWorld};

use crate::packages::PackageCache;
use crate::project::{Project, ProjectError};
use crate::{Build, BuildOptions, Files};

pub mod manifest;

/// Where the releases of the project are found.
pub trait Releases: fmt::Debug + Send + Sync {
    /// The project as the release `tag` has it. Asked once per build: an answer should be kept, with the builds in it.
    fn release(&self, tag: &str) -> Result<Arc<Release>, NoRelease>;

    /// The project as any revision has it (`HEAD`, a branch, `main~2`, the start of an id), and which commit that is.
    fn revision(&self, _name: &str) -> Result<(Commit, Arc<Release>), NoRelease> {
        Err(NoRelease::NoRepository)
    }

    /// The last commits that changed the project, the newest first, at most `count`.
    fn history(&self, _count: usize) -> Result<Vec<Commit>, NoRelease> {
        Err(NoRelease::NoRepository)
    }
}

/// Why there is no release to compare with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoRelease {
    /// The project is under no version control, or nobody here can read it.
    NoRepository,
    UnknownTag,
    /// The project cannot be read from the release, and why.
    Unreadable(String),
}

/// A project at one revision, and what was built from it.
pub struct Release {
    files: Files,
    links: ProjectLinks,
    name: String,
    builds: Mutex<Vec<(Key, Arc<Build>)>>,
}

impl fmt::Debug for Release {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Release")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// What the build of a release depends on besides its files.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    root: String,
    context: Option<String>,
    target: Option<String>,
    fallback: Option<String>,
}

/// What of the machine a project at a revision still needs.
#[derive(Clone, Copy)]
pub struct Surroundings<'a> {
    pub disk: &'a dyn Disk,
    pub cache: Option<PackageCache<'a>>,
    /// The directory `ZAP_STD` names.
    pub zap_std: Option<&'a Path>,
}

impl fmt::Debug for Surroundings<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Surroundings")
            .field("zap_std", &self.zap_std)
            .finish_non_exhaustive()
    }
}

impl Release {
    pub fn new(files: Files, links: ProjectLinks, name: String) -> Release {
        Release {
            files,
            links,
            name,
            builds: Mutex::default(),
        }
    }

    /// The project in `dir` as `commit` has it, on the day of the commit.
    pub fn read(
        vcs: &dyn Vcs,
        commit: &Commit,
        dir: &Path,
        around: Surroundings<'_>,
    ) -> Result<Release, ProjectError> {
        let disk = CommitDisk::new(vcs, commit.id.clone());
        let project = Project::discover(&disk, dir)?;
        if project.dir != dir {
            return Err(ProjectError::not_found(dir.display().to_string()));
        }
        let linked = project.link(&disk, around.cache)?;
        let inputs = Inputs::new().with_today(commit.date);
        let world = project.world(&disk, &linked, inputs)?;
        // The directory of the environment is one of this machine, not of the commit.
        let of_environment = around.zap_std.is_some() && project.std_dir(None).is_none();
        let std = match of_environment {
            true => project.std_files(around.disk, around.zap_std)?,
            false => project.std_files(&disk, None)?,
        };
        let files = Arc::new(ProjectWorld::new(world, std));
        Ok(Release::new(files, linked.links, project.name()))
    }

    /// The release built with `options`, whose links and name are its own; `None` when it lacks the root file.
    pub fn build(&self, options: BuildOptions) -> Option<Build> {
        let (settings, _) = Settings::of(&*self.files);
        let main = VPath::new(settings.main()).ok()?;
        let root = self.files.resolve(&Root::Project, &main).ok()?;
        let options = BuildOptions {
            links: self.links.clone(),
            name: self.name.clone(),
            ..options
        };
        Some(Build::new(self.files.clone(), root, options))
    }
    /// The release built as `now` is, in its context called `context`, or in the one its project builds by default; `None`
    /// when it lacks the root file.
    pub fn build_like(&self, now: &Build, context: Option<&str>) -> Option<Arc<Build>> {
        let root = now.world().path(now.root())?.path;
        let own = now.options();
        let key = Key {
            root: root.to_string(),
            context: context.map(str::to_owned),
            target: own.target.map(|t| t.name.to_string()),
            fallback: own.fallback_target.map(|t| t.name.to_string()),
        };
        let mut builds = self.builds.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, known)) = builds.iter().find(|(k, _)| *k == key) {
            return Some(Arc::clone(known));
        }
        let file = self.files.resolve(&Root::Project, &root).ok()?;
        let options = BuildOptions {
            name: self.name.clone(),
            context: key.context.clone(),
            target: own.target,
            fallback_target: own.fallback_target,
            code: own.code.clone(),
            ..BuildOptions::linked(self.links.clone())
        };
        let build = Arc::new(Build::new(self.files.clone(), file, options));
        builds.push((key, Arc::clone(&build)));
        Some(build)
    }
}
