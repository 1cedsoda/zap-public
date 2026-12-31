//! The project of a path and the projects around it, the same for the command line, the language server and
//! the editor (docs/19, "Project root and dependency projects"). Pure over [`Disk`]: `zap-fs` reads the real
//! one, `MemoryDisk` serves tests.
//!
//! - [`Project::discover`]: the nearest `zap.toml` at or above a path is the project. The search does not
//!   leave a Git repository: the directory with `.git` is the last one looked at.
//! - [`Project::link`]: the folders below that are projects of their own (nothing in them belongs to this
//!   one) and the projects `[dependencies]` names, through all of them.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use zap_base::diag::FileId;
use zap_base::world::{
    DependencyId, Disk, EntryKind, Inputs, MANIFEST, MemoryWorld, PackageFiles, Root, RootedPath, VPath,
    WorldError,
};
use zap_lang::project::discover::{self, StdSource};
use zap_lang::project::{DependencySource, LinkProblem, Manifest, ProjectLinks};

use crate::packages::{Ask, Held, PackageCache, PackagePins, Shelf, Supply};

#[cfg(test)]
mod tests;

/// Why there is no project to work on. A broken design is never one of these.
#[inception::error]
pub enum ProjectError {
    #[code("project.not_found")]
    #[description("No `zap.toml` was found in the directory or above it in the same Git repository.")]
    NotFound { path: String },
    #[code("project.path")]
    #[description("The path cannot be addressed inside the project.")]
    Path { path: String },
    #[code("project.disk")]
    #[description("A file or directory of the project could not be read.")]
    Disk {
        #[caused_by(inception)]
        source: WorldError,
    },
    #[code("project.manifest_utf8")]
    #[description("`zap.toml` is not UTF-8 text.")]
    ManifestUtf8 { path: String },
    #[code("project.packages")]
    #[description("The locked dependencies (`zap.lock/packages.toml`) cannot be read.")]
    Packages { reason: String },
}

/// A project on disk (`docs/11-architecture.typ`, "A project on disk").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    /// The directory of `zap.toml`, or of the root file when there is no manifest; canonical.
    pub dir: PathBuf,
    /// Whether `dir` has a `zap.toml`.
    pub has_manifest: bool,
    /// The manifest as read for discovery; its problems are reported by the analysis.
    pub manifest: Manifest,
    /// The root file relative to `dir`, with `/` separators.
    pub main: String,
}

/// The projects around a project and where they are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Linked {
    /// For the checker (`BuildOptions::links`).
    pub links: ProjectLinks,
    /// The verified files of every package that is not a project in place.
    pub packages: BTreeMap<DependencyId, Arc<PackageFiles>>,
    /// The directory of every dependency, direct or not.
    pub dirs: BTreeMap<DependencyId, PathBuf>,
    /// What each dependency is, as written: its path or address.
    pub sources: BTreeMap<(Root, String), String>,
}

impl Linked {
    /// The dependencies without a project: whose `zap.toml` names it, its name and its path or address, and why.
    pub fn problems(&self) -> Vec<(String, (String, String), LinkProblem)> {
        let mut out = Vec::new();
        for ((from, name), link) in &self.links.dependencies {
            if let Err(problem) = link {
                let source = self.sources.get(&(from.clone(), name.clone()));
                let source = source.cloned().unwrap_or_default();
                out.push((manifest_of(from), (name.clone(), source), problem.clone()));
            }
        }
        out
    }
}

/// The `zap.toml` of a project, for a message.
fn manifest_of(root: &Root) -> String {
    RootedPath::new(root.clone(), VPath::manifest()).to_string()
}

/// The project directory for a path in `dir`: the nearest one at or above it with a `zap.toml`, up to the
/// root of the Git repository `dir` is in.
pub fn root_dir(disk: &dyn Disk, dir: &Path) -> Option<PathBuf> {
    for dir in dir.ancestors() {
        if has_manifest(disk, dir) {
            return Some(dir.to_path_buf());
        }
        // A file in worktrees and submodules.
        if disk.kind(&dir.join(".git")).is_some() {
            return None;
        }
    }
    None
}

/// The manifest of the project in `dir`, without its problems.
pub fn read_manifest(disk: &dyn Disk, dir: &Path) -> Result<Manifest, ProjectError> {
    let path = dir.join(MANIFEST);
    let bytes = disk.read(&path).map_err(|e| ProjectError::disk(e))?;
    let text =
        String::from_utf8(bytes).map_err(|_| ProjectError::manifest_utf8(path.display().to_string()))?;
    Ok(Manifest::parse(FileId(0), &text).0)
}

fn has_manifest(disk: &dyn Disk, dir: &Path) -> bool {
    disk.kind(&dir.join(MANIFEST)) == Some(EntryKind::File)
}

impl Project {
    /// The project of `path`. For a directory its root file is the manifest's `[package] main`
    /// (`src/main.zap` by default). A file is itself the root file, of the project it is in or, without a
    /// manifest, of a project of its own directory.
    pub fn discover(disk: &dyn Disk, path: &Path) -> Result<Project, ProjectError> {
        let full = disk.canonical(path).map_err(|e| ProjectError::disk(e))?;
        let file = disk.kind(&full) != Some(EntryKind::Directory);
        let start = if file { full.parent() } else { Some(full.as_path()) };
        let start = start.ok_or_else(|| ProjectError::path(full.display().to_string()))?;
        let Some(dir) = root_dir(disk, start) else {
            if !file {
                return Err(ProjectError::not_found(full.display().to_string()));
            }
            return Ok(Project {
                dir: start.to_path_buf(),
                has_manifest: false,
                manifest: Manifest::default(),
                main: relative(start, &full)?,
            });
        };
        let manifest = read_manifest(disk, &dir)?;
        let named = if file { Some(relative(&dir, &full)?) } else { None };
        let main = discover::root_file(&manifest, named.as_deref());
        Ok(Project {
            dir,
            has_manifest: true,
            manifest,
            main,
        })
    }

    /// `[package] name`, else the directory name.
    pub fn name(&self) -> String {
        let dir = self.dir.file_name().and_then(|n| n.to_str()).unwrap_or("main");
        self.manifest.name_or(dir).to_owned()
    }

    /// The std files as (path in the std, text), from where [`StdSource::choose`] says; `environment` is the
    /// directory `ZAP_STD` names.
    pub fn std_files(
        &self,
        disk: &dyn Disk,
        environment: Option<&Path>,
    ) -> Result<Vec<(String, String)>, ProjectError> {
        let Some(dir) = self.std_dir(environment) else {
            return Ok(zap_lang::project::stdlib::embedded());
        };
        let mut listing = Vec::new();
        let mut pending = vec![(dir, String::new())];
        while let Some((dir, prefix)) = pending.pop() {
            for (name, kind) in disk.list(&dir).map_err(|e| ProjectError::disk(e))? {
                let path = dir.join(&name);
                if kind == EntryKind::Directory {
                    pending.push((path, format!("{prefix}{name}/")));
                    continue;
                }
                if !discover::is_source(&name) || disk.kind(&path) != Some(EntryKind::File) {
                    continue;
                }
                let bytes = disk.read(&path).map_err(|e| ProjectError::disk(e))?;
                let text =
                    String::from_utf8(bytes).map_err(|_| ProjectError::path(path.display().to_string()))?;
                listing.push((format!("{prefix}{name}"), text));
            }
        }
        Ok(discover::std_files(listing))
    }

    /// The directory of the std files; `None` for the embedded ones.
    pub fn std_dir(&self, environment: Option<&Path>) -> Option<PathBuf> {
        let environment = environment.map(|d| d.to_string_lossy().into_owned());
        match StdSource::choose(&self.manifest, environment.as_deref()) {
            StdSource::Manifest(path) => Some(self.dir.join(path)),
            StdSource::Environment(dir) => Some(PathBuf::from(dir)),
            StdSource::Embedded => None,
        }
    }

    /// The project's files and those of its dependencies, read once. With a [`CommitDisk`] and the date of its
    /// commit this is the project as it was at that revision.
    ///
    /// [`CommitDisk`]: zap_base::world::CommitDisk
    pub fn world(
        &self,
        disk: &dyn Disk,
        linked: &Linked,
        inputs: Inputs,
    ) -> Result<MemoryWorld, ProjectError> {
        let mut world =
            MemoryWorld::from_files(files(disk, &self.dir)?).map_err(|e| ProjectError::disk(e))?;
        for (path, data) in dependency_files(disk, linked)? {
            world
                .set_file(path.root, path.path, data)
                .map_err(|e| ProjectError::disk(e))?;
        }
        world.set_inputs(inputs);
        Ok(world)
    }

    /// The projects around this one, offline: packages from Git, and projects that are not at their place, as they are
    /// locked, from `vendor/` or the `cache` of the machine, and only when their files have the locked hash. What is
    /// wrong with a dependency is part of the result ([`ProjectLinks::diagnostics`] reports it); only the project's
    /// own directory must be readable.
    pub fn link(&self, disk: &dyn Disk, cache: Option<PackageCache<'_>>) -> Result<Linked, ProjectError> {
        let (pins, problem) = match PackagePins::of(disk, &self.dir) {
            Ok(pins) => (pins.unwrap_or_default(), None),
            Err(why) => (PackagePins::default(), Some(why)),
        };
        let mut linked = walk(self, disk, &mut Shelf::new(&self.dir, disk, cache, &pins))?;
        linked.links.lock_problem = problem;
        if let Some(locked) = &pins.std
            && crate::packages::std_pin(self).is_some_and(|now| now.sha256 != locked.sha256)
        {
            linked.links.std_changed = Some(locked.version.clone());
        }
        // A copy of a locked package needs no `[dependencies]` of its own.
        let vendored: BTreeSet<String> = pins
            .packages
            .values()
            .map(|pin| format!("{}/{}", crate::packages::VENDOR_DIR, pin.id()))
            .collect();
        linked
            .links
            .nested
            .retain(|n| n.root != Root::Project || !vendored.contains(n.path.as_str()));
        Ok(linked)
    }
}

/// Where the files of a project are.
#[derive(Clone, Debug)]
enum Place {
    /// A directory. Its own path dependencies start there, also when only a copy of its files is at hand.
    Directory(PathBuf),
    /// The directory `at` of a package from Git.
    Package {
        held: Held,
        at: VPath,
        /// Whether it came from another machine.
        remote: bool,
    },
}

/// A project found for a dependency.
struct Target {
    id: DependencyId,
    place: Place,
    /// Where its files are.
    dir: PathBuf,
    /// Its files, if they are no longer read from `dir`.
    files: Option<Arc<PackageFiles>>,
    changed: bool,
}

/// Follows the dependencies from the project outwards; `supply` gives what is not a project in place.
pub(crate) fn walk(
    project: &Project,
    disk: &dyn Disk,
    supply: &mut dyn Supply,
) -> Result<Linked, ProjectError> {
    let mut linked = Linked::default();
    // A lone file is its directory's only certain member: what is below is not looked at.
    if !project.has_manifest {
        return Ok(linked);
    }
    nested(disk, &project.dir, &Root::Project, &mut linked.links.nested)
        .map_err(|e| ProjectError::disk(e))?;
    let mut known: BTreeSet<DependencyId> = BTreeSet::new();
    let mut queue = VecDeque::from([(
        Root::Project,
        Place::Directory(project.dir.clone()),
        project.manifest.clone(),
    )]);
    while let Some((from, place, manifest)) = queue.pop_front() {
        let by = manifest_of(&from);
        for (name, dependency) in &manifest.dependencies {
            let found = match &dependency.source {
                DependencySource::Git { url, request } => {
                    let ask = Ask {
                        name,
                        url,
                        request,
                        by: &by,
                    };
                    match &place {
                        Place::Package { remote: true, .. } if url.is_local() => Err(LinkProblem::Local),
                        _ => supply.git(ask).map(|held| {
                            Some(Target {
                                id: DependencyId::new(&held.id),
                                dir: held.dir.clone(),
                                files: Some(Arc::clone(&held.files)),
                                place: Place::Package {
                                    held,
                                    at: VPath::root(),
                                    remote: !url.is_local(),
                                },
                                changed: false,
                            })
                        }),
                    }
                }
                DependencySource::Path(path) => match &place {
                    Place::Directory(dir) => beside(project, disk, supply, name, &dir.join(path)),
                    Place::Package { held, at, remote } => inside(held, at, *remote, path),
                },
            };
            let link = found.and_then(|target| match target {
                None => Ok(Root::Project),
                Some(target) => {
                    let root = Root::Dependency(target.id.clone());
                    if known.contains(&target.id) {
                        return Ok(root);
                    }
                    let manifest = match &target.files {
                        Some(files) => manifest_in(files),
                        None => read_manifest(disk, &target.dir).ok(),
                    };
                    let manifest = manifest.ok_or(LinkProblem::NoManifest)?;
                    match &target.files {
                        Some(files) => nested_in(files, &root, &mut linked.links.nested),
                        // Folders that cannot be read hold no module either.
                        None => drop(nested(disk, &target.dir, &root, &mut linked.links.nested)),
                    }
                    if target.changed {
                        linked.links.changed.insert(target.id.clone());
                    }
                    if let Some(files) = target.files {
                        linked.packages.insert(target.id.clone(), files);
                    }
                    linked.dirs.insert(target.id.clone(), target.dir);
                    known.insert(target.id);
                    queue.push_back((root.clone(), target.place, manifest));
                    Ok(root)
                }
            });
            let key = (from.clone(), name.clone());
            linked
                .sources
                .insert(key.clone(), dependency.source.shown().to_owned());
            linked.links.dependencies.insert(key, link);
        }
    }
    cut_cycles(&mut linked.links);
    Ok(linked)
}

/// The project at `dir`, or the locked copy of the one that was there; `None` for the project itself.
fn beside(
    project: &Project,
    disk: &dyn Disk,
    supply: &mut dyn Supply,
    name: &str,
    dir: &Path,
) -> Result<Option<Target>, LinkProblem> {
    match find(disk, dir) {
        Ok(dir) if dir == project.dir => Ok(None),
        Ok(dir) => {
            let id = between(&project.dir, &dir);
            Ok(Some(Target {
                changed: supply.in_place(name, &id, &dir),
                id: DependencyId::new(&id),
                place: Place::Directory(dir.clone()),
                dir,
                files: None,
            }))
        }
        Err(LinkProblem::NotFound) => {
            let dir = lexical(dir);
            let id = between(&project.dir, &dir);
            let held = supply.copy(&id)?;
            Ok(Some(Target {
                id: DependencyId::new(&id),
                place: Place::Directory(dir),
                dir: held.dir,
                files: Some(held.files),
                changed: false,
            }))
        }
        Err(problem) => Err(problem),
    }
}

/// The project at `path` from the directory `at` of a package: never one outside the package, whose files nobody
/// locked and nobody meant to show it.
fn inside(held: &Held, at: &VPath, remote: bool, path: &str) -> Result<Option<Target>, LinkProblem> {
    if Path::new(path).is_absolute() {
        return Err(LinkProblem::Outside);
    }
    let at = at.join(path).map_err(|_| LinkProblem::Outside)?;
    let files = held.files.below(&at);
    if files.is_empty() {
        return Err(LinkProblem::NotFound);
    }
    let mut dir = held.dir.clone();
    dir.extend(at.components());
    let id = match at.is_root() {
        true => held.id.clone(),
        false => format!("{}/{at}", held.id),
    };
    Ok(Some(Target {
        id: DependencyId::new(&id),
        dir,
        files: Some(Arc::new(files)),
        place: Place::Package {
            held: held.clone(),
            at,
            remote,
        },
        changed: false,
    }))
}

fn manifest_in(files: &PackageFiles) -> Option<Manifest> {
    let text = core::str::from_utf8(files.get(MANIFEST)?).ok()?;
    Some(Manifest::parse(FileId(0), text).0)
}

/// [`nested`] of a package in memory.
fn nested_in(files: &PackageFiles, root: &Root, found: &mut BTreeSet<RootedPath>) {
    let mut outer: Vec<VPath> = Vec::new();
    let dirs = files
        .directories_with(MANIFEST)
        .into_iter()
        .filter(|d| !d.is_empty());
    let mut dirs: Vec<VPath> = dirs.filter_map(|d| VPath::new(d).ok()).collect();
    dirs.sort();
    for dir in dirs {
        if !outer.iter().any(|o| dir.starts_with(o)) {
            found.insert(RootedPath::new(root.clone(), dir.clone()));
            outer.push(dir);
        }
    }
}

/// `path` with `.` and `..` resolved in the text, for a directory that is not there.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The project a path dependency names.
fn find(disk: &dyn Disk, dir: &Path) -> Result<PathBuf, LinkProblem> {
    let dir = disk.canonical(dir).map_err(|_| LinkProblem::NotFound)?;
    if disk.kind(&dir) != Some(EntryKind::Directory) {
        return Err(LinkProblem::NotFound);
    }
    if !has_manifest(disk, &dir) {
        return Err(LinkProblem::NoManifest);
    }
    Ok(dir)
}

/// Adds the folders below `dir`, the directory of `root`, that have a `zap.toml` of their own. What is below
/// one of them is its business.
fn nested(
    disk: &dyn Disk,
    dir: &Path,
    root: &Root,
    found: &mut BTreeSet<RootedPath>,
) -> Result<(), WorldError> {
    let mut pending = vec![(dir.to_path_buf(), VPath::root())];
    while let Some((dir, at)) = pending.pop() {
        let entries = match disk.list(&dir) {
            Ok(entries) => entries,
            Err(e) if at.is_root() => return Err(e),
            Err(_) => continue,
        };
        for (name, kind) in entries {
            if kind != EntryKind::Directory || discover::skips_dir(&name) {
                continue;
            }
            let Ok(path) = at.join(&name) else { continue };
            let dir = dir.join(&name);
            if has_manifest(disk, &dir) {
                found.insert(RootedPath::new(root.clone(), path));
            } else {
                pending.push((dir, path));
            }
        }
    }
    Ok(())
}

/// Makes every dependency that leads back to a project on the way to it a [`LinkProblem::Cycle`], walking
/// from the project in name order.
fn cut_cycles(links: &mut ProjectLinks) {
    let mut edges: BTreeMap<Root, Vec<(String, Root)>> = BTreeMap::new();
    for ((from, name), link) in &links.dependencies {
        if let Ok(to) = link {
            edges
                .entry(from.clone())
                .or_default()
                .push((name.clone(), to.clone()));
        }
    }
    let mut done = BTreeSet::new();
    // The way from the project: each project with its dependencies still to follow, last first.
    let mut way: Vec<(Root, Vec<(String, Root)>)> = Vec::new();
    let mut enter = |root: Root, way: &mut Vec<(Root, Vec<(String, Root)>)>| {
        let mut next = edges.remove(&root).unwrap_or_default();
        next.reverse();
        way.push((root, next));
    };
    enter(Root::Project, &mut way);
    while let Some((from, next)) = way.last_mut() {
        let from = from.clone();
        let Some((name, to)) = next.pop() else {
            done.insert(from);
            way.pop();
            continue;
        };
        if way.iter().any(|(root, _)| *root == to) {
            links.dependencies.insert((from, name), Err(LinkProblem::Cycle));
        } else if !done.contains(&to) {
            enter(to, &mut way);
        }
    }
}

/// `file` relative to `dir`, with `/` separators.
fn relative(dir: &Path, file: &Path) -> Result<String, ProjectError> {
    let shown = || ProjectError::path(file.display().to_string());
    let rest = file.strip_prefix(dir).map_err(|_| shown())?;
    let parts: Option<Vec<&str>> = rest.components().map(|c| c.as_os_str().to_str()).collect();
    parts.map(|p| p.join("/")).ok_or_else(shown)
}

/// The way from the directory `from` to `to`, both canonical, with `/` separators; `to` itself when they
/// share no root (two drives).
fn between(from: &Path, to: &Path) -> String {
    let from: Vec<Component> = from.components().collect();
    let to_parts: Vec<Component> = to.components().collect();
    let shared = from.iter().zip(&to_parts).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return to.display().to_string().replace('\\', "/");
    }
    let up = from.len() - shared;
    let mut parts = vec!["..".to_owned(); up];
    parts.extend(
        to_parts
            .iter()
            .skip(shared)
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

/// The files of the project in `dir` an analysis reads (`discover::is_loaded`, WebAssembly modules, drawings and models),
/// as (path relative to `dir`, contents) in path order; folders that are projects of their own are left out.
pub fn files(disk: &dyn Disk, dir: &Path) -> Result<Vec<(String, Vec<u8>)>, ProjectError> {
    let mut out = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for (name, kind) in disk.list(&dir).map_err(|e| ProjectError::disk(e))? {
            let path = dir.join(&name);
            let relative = format!("{prefix}{name}");
            match kind {
                EntryKind::Directory if discover::enters_dir(&name, || has_manifest(disk, &path)) => {
                    pending.push((path, format!("{relative}/")));
                }
                EntryKind::File
                    if discover::is_loaded(&relative)
                        || discover::is_module(&relative)
                        || discover::is_shape(&relative) =>
                {
                    out.push((relative, disk.read(&path).map_err(|e| ProjectError::disk(e))?));
                }
                _ => {}
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The files of every dependency of `linked`, each in its root.
pub fn dependency_files(
    disk: &dyn Disk,
    linked: &Linked,
) -> Result<Vec<(RootedPath, Vec<u8>)>, ProjectError> {
    let mut out = Vec::new();
    for (id, dir) in &linked.dirs {
        if let Some(package) = linked.packages.get(id) {
            let root = Root::Dependency(id.clone());
            let loaded = |path: &str| discover::is_loaded(path) || discover::is_module(path);
            for (path, data) in package.iter().filter(|(path, _)| loaded(path)) {
                if let Ok(path) = VPath::new(path)
                    && linked.links.nested_above(&root, &path).is_none()
                {
                    out.push((RootedPath::new(root.clone(), path), data.to_vec()));
                }
            }
            continue;
        }
        for (path, data) in files(disk, dir)? {
            // A name no project path can express cannot be imported either.
            if let Ok(path) = VPath::new(&path) {
                out.push((RootedPath::new(Root::Dependency(id.clone()), path), data));
            }
        }
    }
    Ok(out)
}
