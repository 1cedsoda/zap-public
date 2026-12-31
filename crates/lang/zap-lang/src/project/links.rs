//! How a project is connected to the projects around it (docs/19, "Project root and dependency projects"):
//! which of its folders are projects of their own, and which project each name under `[dependencies]` means.
//! Found on disk by `zap_build::project`; here is what the checker does with it and what is reported.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Code, Diagnostic, FileId, Severity, Span};
use zap_base::world::{DependencyId, Root, RootedPath, VPath, World};

use crate::project::manifest::Manifest;

#[cfg(test)]
mod tests;

/// A folder of the project has a `zap.toml` of its own, so its files are not the project's (warning).
pub const NESTED: Code = Code("project.nested");
/// A dependency cannot be used: nothing there, no project, or a source that is not supported (error).
pub const DEPENDENCY: Code = Code("project.dependency");
/// A dependency leads back to a project that needs it (error).
pub const DEPENDENCY_CYCLE: Code = Code("project.dependency_cycle");

/// A Git dependency is not in the lock, or the lock is about another commit than `zap.toml` (error).
pub const UNLOCKED: Code = Code("deps.unlocked");
/// A locked dependency is neither in `vendor/` nor in the cache (error).
pub const MISSING: Code = Code("deps.missing");
/// The files of a dependency are not the locked ones (error); nothing of them was read.
pub const CHECKSUM: Code = Code("deps.checksum");
/// Two projects ask for different commits of one repository (error).
pub const CONFLICT: Code = Code("deps.conflict");
/// A project on disk is not as it was when it was locked (warning).
pub const CHANGED: Code = Code("deps.changed");
/// `zap.lock/packages.toml` cannot be read (error).
pub const LOCK_UNREADABLE: Code = Code("deps.lock");
/// The standard library is another one than when the dependencies were locked (information).
pub const STD_CHANGED: Code = Code("deps.std");

/// Why a dependency has no project.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LinkProblem {
    /// There is no directory at the path.
    NotFound,
    /// The directory has no `zap.toml` that can be read.
    NoManifest,
    /// The project depends, directly or not, on the one that names it here.
    Cycle,
    /// The path leads out of the package that names it.
    Outside,
    /// A package from elsewhere names a repository of this machine.
    Local,
    /// The files are no package: why.
    Unusable(String),
    /// The lock has no entry for it.
    Unlocked,
    /// The lock has another revision than this one asks for, and nobody else needs that one.
    Stale { locked: String },
    /// `others` (`zap.toml` of a project, and what it asks for) need another commit.
    Conflict { others: Vec<String> },
    /// The content with this hash is not here.
    Missing { hash: String },
    /// The files are others than the locked ones.
    Checksum {
        at: String,
        locked: String,
        found: String,
    },
}

/// The projects around one project. Empty for a project that stands alone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ProjectLinks {
    /// The folders with a `zap.toml` of their own, in the project and in its dependencies, outermost only.
    pub nested: BTreeSet<RootedPath>,
    /// What a dependency name (as `use` writes it) means in the files of a project.
    pub dependencies: BTreeMap<(Root, String), Result<Root, LinkProblem>>,
    /// The projects on disk whose files are not the locked ones.
    pub changed: BTreeSet<DependencyId>,
    /// Why the lock of the dependencies cannot be read.
    pub lock_problem: Option<String>,
    /// The standard library is not the one of the lock, which names this version of zap.
    pub std_changed: Option<String>,
}

impl ProjectLinks {
    /// What `name` means in the files of `root`; `None` if it is no dependency there.
    pub fn dependency(&self, root: &Root, name: &str) -> Option<&Result<Root, LinkProblem>> {
        self.dependencies.get(&(root.clone(), name.to_owned()))
    }

    /// The folder with a project of its own that holds `path`, if any.
    pub fn nested_above(&self, root: &Root, path: &VPath) -> Option<&VPath> {
        self.nested
            .iter()
            .find(|n| n.root == *root && path.starts_with(&n.path))
            .map(|n| &n.path)
    }

    /// The projects the project depends on, directly or not.
    pub fn projects(&self) -> BTreeSet<&DependencyId> {
        self.dependencies
            .values()
            .filter_map(|link| match link {
                Ok(Root::Dependency(id)) => Some(id),
                _ => None,
            })
            .collect()
    }

    /// What people call each project: its name under `[dependencies]`, and `blocks/common` for `common` of the
    /// dependency `blocks`. Of several names for one project the one with the fewest steps, then the first.
    pub fn names(&self) -> BTreeMap<&DependencyId, String> {
        let mut names: BTreeMap<&DependencyId, String> = BTreeMap::new();
        let mut level = vec![(&Root::Project, String::new())];
        while !level.is_empty() {
            let mut next = Vec::new();
            for (user, prefix) in level {
                for ((root, name), link) in &self.dependencies {
                    if let Ok(project @ Root::Dependency(id)) = link
                        && root == user
                        && !names.contains_key(id)
                    {
                        let name = format!("{prefix}{name}");
                        next.push((project, format!("{name}/")));
                        names.insert(id, name);
                    }
                }
            }
            level = next;
        }
        names
    }

    /// The findings of the project in `world`, whose manifest is `manifest`: nested projects no dependency
    /// names, dependencies without a project, and errors in the manifests of the dependencies.
    pub fn diagnostics(&self, world: &dyn World, manifest: &Manifest) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let projects = self.projects();
        let file = world.manifest();
        let top = file.map_or(Span::DETACHED, |file| Span::new(file, 0, 0));
        for nested in self.nested.iter().filter(|n| n.root == Root::Project) {
            let folder = &nested.path;
            // The id of a dependency inside the project is its folder.
            if projects.iter().any(|id| id.as_str() == folder.as_str()) {
                continue;
            }
            out.push(
                Diagnostic::warning(
                    NESTED,
                    top,
                    format!("`{folder}` has a `zap.toml` of its own: its files are not part of this project"),
                )
                .with_hint(format!(
                    "to use its modules, name it under `[dependencies]`: `name = {{ path = \"{folder}\" }}`"
                )),
            );
        }
        if let Some(why) = &self.lock_problem {
            let message = format!("the locked dependencies (`zap.lock/packages.toml`) cannot be read: {why}");
            out.push(
                Diagnostic::error(LOCK_UNREADABLE, top, message)
                    .with_hint("take the file from Git, or delete it and run `zap deps update`".to_owned()),
            );
        }
        if let Some(version) = &self.std_changed {
            let message = format!(
                "the dependencies were locked with the standard library of zap {version}, this is another"
            );
            out.push(
                Diagnostic::info(STD_CHANGED, top, message)
                    .with_hint("`zap deps update` records this one".to_owned()),
            );
        }
        self.unlinked(&Root::Project, manifest, &mut out);
        for id in projects {
            let root = Root::Dependency(id.clone());
            let Ok(file) = world.resolve(&root, &VPath::manifest()) else {
                continue;
            };
            let (manifest, problems) = manifest_of(world, file);
            out.extend(problems.into_iter().filter(|d| d.severity == Severity::Error));
            self.unlinked(&root, &manifest, &mut out);
        }
        out
    }

    /// The dependencies of `manifest`, the one of `root`, that lead to no project.
    fn unlinked(&self, root: &Root, manifest: &Manifest, out: &mut Vec<Diagnostic>) {
        for (name, dependency) in &manifest.dependencies {
            let at = dependency.source.shown();
            let span = dependency.span;
            let problem = match self.dependency(root, name) {
                Some(Ok(Root::Dependency(id))) if self.changed.contains(id) => {
                    out.push(
                        Diagnostic::warning(
                            CHANGED,
                            span,
                            format!("`{name}` is not as it was when it was locked"),
                        )
                        .with_hint("`zap deps update` locks it as it is now".to_owned()),
                    );
                    continue;
                }
                Some(Ok(_)) => continue,
                Some(Err(problem)) => problem,
                None => {
                    out.push(
                        Diagnostic::error(
                            DEPENDENCY,
                            span,
                            format!("`{name}` was not a dependency when the project was opened"),
                        )
                        .with_hint("open the project again to read its files".to_owned()),
                    );
                    continue;
                }
            };
            let (code, message, hint) = problem.explain(name, at);
            let mut finding = Diagnostic::error(code, span, message);
            if let Some(hint) = hint {
                finding = finding.with_hint(hint.to_owned());
            }
            out.push(finding);
        }
    }
}

impl LinkProblem {
    /// The finding about the dependency `name` at the path or address `at`: its code, what is wrong, what to do.
    pub fn explain(&self, name: &str, at: &str) -> (Code, String, Option<&'static str>) {
        match self {
            LinkProblem::NotFound => (
                DEPENDENCY,
                format!("there is no directory `{at}`"),
                Some("a path dependency is relative to the directory of this `zap.toml`"),
            ),
            LinkProblem::NoManifest => (
                DEPENDENCY,
                format!("`{at}` is not a project: it has no readable `zap.toml`"),
                None,
            ),
            LinkProblem::Cycle => (
                DEPENDENCY_CYCLE,
                format!("the project at `{at}` depends on this one, so neither can come first"),
                Some("move what both need into a third project"),
            ),
            LinkProblem::Outside => (
                DEPENDENCY,
                format!("`{at}` leads out of this package"),
                Some("a package from Git names other packages by `git`, or by a path inside itself"),
            ),
            LinkProblem::Local => (
                DEPENDENCY,
                format!("`{at}` is on this machine, and the package that names it is not"),
                None,
            ),
            LinkProblem::Unusable(why) => (DEPENDENCY, format!("`{at}` cannot be used: {why}"), None),
            LinkProblem::Unlocked => (
                UNLOCKED,
                format!("`{name}` is not in the lock"),
                Some("run `zap deps update`"),
            ),
            LinkProblem::Stale { locked } => (
                UNLOCKED,
                format!("the lock has `{name}` at {locked}, which is not what this asks for"),
                Some("run `zap deps update`"),
            ),
            LinkProblem::Conflict { others } => (
                CONFLICT,
                format!("`{name}` is needed at two commits: also by {}", others.join(", ")),
                Some("make them ask for the same `rev` or `tag`"),
            ),
            LinkProblem::Missing { hash } => (
                MISSING,
                format!("`{name}` is not on this machine (content {hash})"),
                Some("run `zap deps fetch` once with a network, or commit `vendor/` (`zap deps vendor`)"),
            ),
            LinkProblem::Checksum { at, locked, found } => (
                CHECKSUM,
                format!("the files of `{name}` in `{at}` are not the locked ones: {found}, locked {locked}"),
                Some(
                    "delete that directory and run `zap deps fetch`; `zap deps update` accepts another content",
                ),
            ),
        }
    }
}
fn manifest_of(world: &dyn World, file: FileId) -> (Manifest, Vec<Diagnostic>) {
    match world.source(file) {
        Ok(source) => Manifest::parse(file, source.text()),
        Err(_) => (Manifest::default(), Vec::new()),
    }
}
