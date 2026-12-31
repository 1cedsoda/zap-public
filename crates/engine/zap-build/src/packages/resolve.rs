//! `zap deps update` and `zap deps fetch` up to the point where something is written.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use zap_base::world::{CommitId, ContentHash, Disk, PackageFiles, RemoteError, RemoteErrorKind, Remotes};
use zap_lang::project::LinkProblem;

use super::pins::{PackagePin, PackagePins, StdPin};
use super::shelf::{Ask, Held, PackageCache, Shelf, Supply, described, read_package};
use crate::project::{Linked, Project, ProjectError, walk};

/// What [`resolve`] is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode<'a> {
    /// Make the pins anew from `zap.toml`; tags are asked again, of the dependencies called `names` or, without a name,
    /// of all. A commit never changes, so what asks for one is fetched only if it is not here.
    Update { names: &'a [String] },
    /// Get what the pins name and is not here. The pins stay.
    Fetch,
}

/// A dependency that could not be resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub name: String,
    /// The path or address.
    pub source: String,
    pub code: String,
    pub message: String,
}

/// What came out.
#[derive(Clone, Debug, Default)]
pub struct Resolved {
    pub pins: PackagePins,
    pub linked: Linked,
    /// What was fetched and is not in the cache yet.
    pub fetched: BTreeMap<ContentHash, Arc<PackageFiles>>,
    /// The content of every package in use, by its key in the pins.
    pub contents: BTreeMap<String, Arc<PackageFiles>>,
    /// Links and submodules of fetched packages, which are left out.
    pub left_out: Vec<String>,
    pub failures: Vec<Failure>,
}

struct Resolver<'a> {
    shelf: Shelf<'a>,
    disk: &'a dyn Disk,
    remotes: &'a dyn Remotes,
    mode: Mode<'a>,
    out: Resolved,
    /// Who asked for each repository.
    asked: BTreeMap<String, Vec<String>>,
}

/// Follows the dependencies of `project` from `zap.toml` to `zap.toml`. Nothing is written; what failed is in
/// [`Resolved::failures`], and then the pins are not to be kept.
pub fn resolve(
    project: &Project,
    disk: &dyn Disk,
    cache: Option<PackageCache<'_>>,
    remotes: &dyn Remotes,
    mode: Mode<'_>,
) -> Result<Resolved, ProjectError> {
    let old = PackagePins::of(disk, &project.dir);
    let old = match (old, mode) {
        (Ok(pins), _) => pins.unwrap_or_default(),
        // Made anew.
        (Err(_), Mode::Update { .. }) => PackagePins::default(),
        (Err(why), Mode::Fetch) => return Err(ProjectError::packages(why)),
    };
    let mut resolver = Resolver {
        shelf: Shelf::new(&project.dir, disk, cache, &old),
        disk,
        remotes,
        mode,
        out: Resolved::default(),
        asked: BTreeMap::new(),
    };
    let linked = walk(project, disk, &mut resolver)?;
    let mut out = resolver.out;
    for (from, dependency, problem) in linked.problems() {
        let known = out
            .failures
            .iter()
            .any(|f| f.name == dependency.0 && f.source == dependency.1);
        if !known {
            let (code, message, _) = problem.explain(&dependency.0, &dependency.1);
            out.failures.push(Failure {
                name: dependency.0,
                source: dependency.1,
                code: code.as_str().to_owned(),
                message: format!("{from}: {message}"),
            });
        }
    }
    match mode {
        Mode::Update { .. } => {
            if !out.pins.packages.is_empty() {
                out.pins.std = std_pin(project);
            }
        }
        Mode::Fetch => out.pins = old.clone(),
    }
    out.linked = linked;
    Ok(out)
}

/// The embedded std as it is locked; `None` for a project with a std of its own.
pub(crate) fn std_pin(project: &Project) -> Option<StdPin> {
    if project.manifest.std_path.is_some() {
        return None;
    }
    let mut files = PackageFiles::new();
    for (name, text) in zap_lang::project::stdlib::embedded() {
        files.add(&name, text.into_bytes()).ok()?;
    }
    Some(StdPin {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        sha256: files.hash(),
    })
}

impl Resolver<'_> {
    fn fail(&mut self, ask: Ask<'_>, code: &str, message: String) {
        self.out.failures.push(Failure {
            name: ask.name.to_owned(),
            source: ask.url.to_string(),
            code: code.to_owned(),
            message: format!("{}: {message}", ask.by),
        });
    }

    fn remote(
        &mut self,
        ask: Ask<'_>,
        locked: Option<&CommitId>,
    ) -> Result<(CommitId, PackageFiles), LinkProblem> {
        match self.remotes.fetch(ask.url, ask.request, locked) {
            Ok(checkout) => {
                let left_out = checkout.left_out.iter().map(|p| format!("{}: {p}", ask.name));
                self.out.left_out.extend(left_out);
                Ok((checkout.commit, checkout.files))
            }
            Err(error) => {
                let message = explained(&error);
                self.fail(ask, error.code(), message.clone());
                Err(LinkProblem::Unusable(message))
            }
        }
    }

    /// The content of a fetched package, for the cache.
    fn keep(&mut self, pin: &PackagePin, files: PackageFiles) -> Held {
        let files = Arc::new(files);
        self.out.fetched.insert(pin.sha256, Arc::clone(&files));
        Held {
            files,
            dir: self.shelf.place(pin),
            id: pin.id(),
        }
    }

    fn fetch(&mut self, ask: Ask<'_>) -> Result<Held, LinkProblem> {
        let pin = self.shelf.answer(ask)?;
        let held = match self.shelf.find(pin) {
            Err(LinkProblem::Missing { .. }) => match self.out.fetched.get(&pin.sha256) {
                Some(files) => Held {
                    files: Arc::clone(files),
                    dir: self.shelf.place(pin),
                    id: pin.id(),
                },
                None => {
                    let (_, files) = self.remote(ask, pin.commit.as_ref())?;
                    let found = files.hash();
                    if found != pin.sha256 {
                        return Err(LinkProblem::Checksum {
                            at: ask.url.to_string(),
                            locked: pin.sha256.to_string(),
                            found: found.to_string(),
                        });
                    }
                    self.keep(pin, files)
                }
            },
            found => found?,
        };
        let key = ask.url.key().to_owned();
        self.out.contents.insert(key, Arc::clone(&held.files));
        Ok(held)
    }

    fn update(&mut self, ask: Ask<'_>, names: &[String]) -> Result<Held, LinkProblem> {
        let key = ask.url.key().to_owned();
        let request = ask.request.to_string();
        let others = self.asked.entry(key.clone()).or_default();
        others.push(format!("{} ({request})", ask.by));
        let others = others[..others.len() - 1].to_vec();
        if let Some(pin) = self.out.pins.packages.get(&key).cloned() {
            if !pin.requests.contains(&request) {
                let (commit, _) = self.remote(ask, None)?;
                if pin.commit.as_ref() != Some(&commit) {
                    return Err(LinkProblem::Conflict { others });
                }
                if let Some(pin) = self.out.pins.packages.get_mut(&key) {
                    pin.requests.insert(request);
                }
            }
            let files = self.out.contents.get(&key).cloned().unwrap_or_default();
            return Ok(Held {
                files,
                dir: self.shelf.place(&pin),
                id: pin.id(),
            });
        }
        let old = self.shelf.pin(&key).filter(|p| p.requests.contains(&request));
        let moves = matches!(ask.request, zap_base::world::GitRequest::Tag(_))
            && (names.is_empty() || names.iter().any(|n| n.replace('-', "_") == ask.name));
        let kept = old.filter(|_| !moves);
        let (mut pin, held) = match kept.map(|pin| (pin, self.shelf.find(pin))) {
            Some((pin, Ok(held))) => (pin.clone(), held),
            missing => {
                let commit = missing.and_then(|(pin, _)| pin.commit.as_ref());
                let (commit, files) = self.remote(ask, commit)?;
                let pin = PackagePin {
                    name: old.map_or_else(|| ask.name.to_owned(), |p| p.name.clone()),
                    commit: Some(commit),
                    requests: BTreeSet::new(),
                    sha256: files.hash(),
                    modules: files.modules(),
                };
                let held = self.keep(&pin, files);
                (pin, held)
            }
        };
        pin.requests = BTreeSet::from([request]);
        self.out.contents.insert(key.clone(), Arc::clone(&held.files));
        self.out.pins.packages.insert(key, pin);
        Ok(held)
    }
}

impl Supply for Resolver<'_> {
    fn git(&mut self, ask: Ask<'_>) -> Result<Held, LinkProblem> {
        match self.mode {
            Mode::Update { names } => self.update(ask, names),
            Mode::Fetch => self.fetch(ask),
        }
    }

    fn in_place(&mut self, name: &str, key: &str, dir: &Path) -> bool {
        let files = match read_package(self.disk, dir) {
            Ok(files) => files,
            Err(e) => {
                self.out.failures.push(Failure {
                    name: name.to_owned(),
                    source: key.to_owned(),
                    code: e.code().to_owned(),
                    message: described(&e),
                });
                return false;
            }
        };
        let sha256 = files.hash();
        let old = self.shelf.pin(key);
        let changed = old.is_some_and(|pin| pin.sha256 != sha256);
        let pin = PackagePin {
            name: old.map_or_else(|| name.to_owned(), |p| p.name.clone()),
            commit: None,
            requests: BTreeSet::new(),
            sha256,
            modules: files.modules(),
        };
        self.out.contents.insert(key.to_owned(), Arc::new(files));
        self.out.pins.packages.insert(key.to_owned(), pin);
        changed && self.mode == Mode::Fetch
    }

    fn copy(&mut self, key: &str) -> Result<Held, LinkProblem> {
        let held = self.shelf.copy(key)?;
        if let Some(pin) = self.shelf.pin(key) {
            self.out.pins.packages.insert(key.to_owned(), pin.clone());
        }
        self.out.contents.insert(key.to_owned(), Arc::clone(&held.files));
        Ok(held)
    }
}

/// Why a fetch failed, in one line.
fn explained(error: &RemoteError) -> String {
    match error.kind() {
        RemoteErrorKind::Unreachable { reason, .. } => format!(
            "the repository could not be fetched ({reason}); without a network only what is in the cache or in `vendor/` can be used"
        ),
        RemoteErrorKind::NoRevision { revision, .. } => {
            format!("no branch or tag of the repository has {revision}")
        }
        RemoteErrorKind::TooLarge { .. } => {
            "the repository is larger or slower than a fetch may be; it was stopped".to_owned()
        }
        RemoteErrorKind::Package { source, .. } => {
            format!("the commit is no package: {}", described(source))
        }
    }
}
