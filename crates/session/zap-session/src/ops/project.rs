//! The project state operations read and write: the files of a [`MemoryWorld`] plus the root module and the
//! projects around it. Package and std files may live in the same world; only project files are written.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use zap_base::diag::{Diagnostic, FileId, Span};
use zap_base::world::{ContentHash, IdeWorld, Inputs, MemoryWorld, Root, RootedPath, VPath, World};
use zap_build::modules::Runtime;
use zap_build::{Build, BuildOptions};
use zap_lang::project::ProjectLinks;

use crate::ops::codes;
use crate::ops::edits::{FileChange, TextEdits};

/// The files an operation sees and changes.
#[derive(Clone, Debug)]
pub struct Project {
    world: MemoryWorld,
    /// What others can have seen of the project: its files as they were opened and as they were last committed.
    known: Vec<Arc<MemoryWorld>>,
    root: VPath,
    links: ProjectLinks,
    /// The context operations are judged in, by name, instead of the project's default.
    context: Option<String>,
    code: Runtime,
    /// A build of these files or of earlier ones: what the next one is made from.
    built: Option<Arc<Build>>,
    /// Of each file a text, and whether the formatter leaves it as it is.
    canonical: Arc<Mutex<BTreeMap<VPath, (String, bool)>>>,
}

impl Project {
    /// A project whose root module is `root` and that stands alone (std under `std/`).
    pub fn new(world: MemoryWorld, root: VPath) -> Project {
        Project::with_links(world, root, ProjectLinks::default())
    }

    pub fn with_links(world: MemoryWorld, root: VPath, links: ProjectLinks) -> Project {
        let known = vec![Arc::new(world.clone())];
        Project {
            world,
            known,
            root,
            links,
            context: None,
            code: Runtime::default(),
            built: None,

            canonical: Arc::default(),
        }
    }

    /// Lets the builds of this project start from `build`, one of its files now or before: speed, never another result.
    /// They have its options.
    pub fn set_built(&mut self, build: Option<Arc<Build>>) {
        self.built = build;
    }

    pub(crate) fn built(&self) -> Option<&Arc<Build>> {
        self.built.as_ref()
    }

    /// The design of the files with the default root component; `None` if the root file does not exist. It is the build that
    /// is there where that is of these files, else made from it.
    pub(crate) fn build(&self) -> Option<Arc<Build>> {
        let root = self.world.resolve(&Root::Project, &self.root).ok()?;
        let before = self.built();
        let mut options = before.map_or_else(BuildOptions::default, |b| b.options().clone());
        // A module that somebody looks at alone is not what operations are judged by.
        let alone = options.module.take().is_some();
        options.links.clone_from(&self.links);
        options.code.clone_from(&self.code);
        options.context.clone_from(&self.context);
        // The context may be gone from the text. Saying so is up to the editor; an operation needs a design.
        let is_gone = |build: &Build| {
            let name = build.options().context.as_ref();
            name.is_some_and(|name| !build.context_names().contains(name))
        };
        if let Some(build) = before {
            let had = build.options();
            let same = !alone
                && had.context == options.context
                && had.links == options.links
                && had.code.personal == options.code.personal
                && had.code.accepted == options.code.accepted;
            if same && self.is_of(build) && !is_gone(build) {
                return Some(Arc::clone(build));
            }
        }
        let world = Arc::new(self.world.clone());
        let make = |options: BuildOptions| {
            let build = Build::new(world.clone(), root, options);
            match before {
                Some(before) => build.after(before),
                None => build,
            }
        };
        let build = make(options.clone());
        if is_gone(&build) {
            options.context = None;
            return Some(Arc::new(make(options)));
        }
        Some(Arc::new(build))
    }
    /// Whether `text`, the one the file has, is as the formatter writes it.
    pub(crate) fn is_canonical(&self, path: &VPath, text: &str) -> bool {
        let known = |all: &BTreeMap<VPath, (String, bool)>| {
            let (of, is_canonical) = all.get(path)?;
            (of == text).then_some(*is_canonical)
        };
        let known = known(&self.canonical.lock().unwrap_or_else(PoisonError::into_inner));
        known.unwrap_or_else(|| {
            let is_canonical = zap_syntax::format::format(text).as_deref() == Some(text);
            self.set_canonical(path, text.to_owned(), is_canonical);
            is_canonical
        })
    }

    /// Notes whether the formatter leaves `text` as it is.
    pub(crate) fn set_canonical(&self, path: &VPath, text: String, is_canonical: bool) {
        let mut known = self.canonical.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(path.clone(), (text, is_canonical));
    }

    /// Whether `build` read what the files are now.
    pub(crate) fn is_of(&self, build: &Build) -> bool {
        let (mine, theirs) = (&self.world, build.files());
        let (Ok(files), Ok(others)) = (mine.files(), theirs.files()) else {
            return false;
        };
        let same = |id: FileId| {
            let (a, b) = (mine.bytes(id), theirs.bytes(id));
            mine.path(id) == theirs.path(id) && matches!((a, b), (Ok(a), Ok(b)) if a.hash() == b.hash())
        };
        mine.path(build.root())
            .is_some_and(|p| p.root == Root::Project && p.path == self.root)
            && files == others
            && mine.inputs() == theirs.inputs()
            && mine.packages() == theirs.packages()
            && files.into_iter().all(same)
    }

    /// Judges operations in the context `name` from now on; `None` for the project's default.
    pub fn set_context(&mut self, name: Option<String>) {
        self.context = name;
    }

    /// With what runs its WebAssembly modules; without it they give nothing.
    #[must_use]
    pub fn with_code(self, code: Runtime) -> Project {
        Project { code, ..self }
    }

    /// Lets the modules with these checksums run for this person.
    pub(crate) fn trust_personally(&mut self, modules: impl IntoIterator<Item = ContentHash>) {
        self.code.personal.extend(modules);
    }
    /// Project files from `(path, text)` pairs; `root` is one of the paths.
    pub fn from_files(files: &[(&str, &str)], root: &str) -> Result<Project, Diagnostic> {
        let world = MemoryWorld::from_files(files.iter().map(|(p, t)| (*p, t.as_bytes().to_vec())))
            .map_err(|e| Diagnostic::error(codes::UNKNOWN_FILE, Span::DETACHED, e.to_string()))?;
        Ok(Project::new(world, path(root)?))
    }

    pub fn world(&self) -> &MemoryWorld {
        &self.world
    }

    pub fn root(&self) -> &VPath {
        &self.root
    }

    pub fn links(&self) -> &ProjectLinks {
        &self.links
    }

    /// The text of a project file; `None` if it does not exist or is not UTF-8.
    pub fn text(&self, path: &VPath) -> Option<String> {
        text_in(&self.world, path)
    }

    /// The files of the project itself.
    pub(crate) fn paths(&self) -> impl Iterator<Item = VPath> {
        project_paths(&self.world)
    }
    /// Whether `text` is what the file has, as [`Project::text`] reads it.
    pub fn has_text(&self, path: &VPath, text: Option<&str>) -> bool {
        let source = self
            .world
            .resolve(&Root::Project, path)
            .and_then(|id| self.world.source(id));
        source.as_ref().ok().map(|s| s.text()) == text
    }
    /// The states of the project others can have seen: names in them may be in use outside the session.
    pub(crate) fn known(&self) -> impl Iterator<Item = Known<'_>> {
        self.known.iter().map(|world| Known { world, project: self })
    }

    /// Notes that the files as they are now are in the last commit.
    pub fn mark_committed(&mut self) {
        self.known.truncate(1);
        self.known.push(Arc::new(self.world.clone()));
    }

    /// A copy in which `texts` stand in for what the files have now.
    pub(crate) fn with_texts<'a>(
        &self,
        texts: impl IntoIterator<Item = (&'a VPath, &'a String)>,
    ) -> Result<Project, Diagnostic> {
        let mut next = self.clone();
        for (path, text) in texts {
            next.world
                .set_file(Root::Project, path.clone(), text.clone().into_bytes())
                .map_err(|e| conflict(e.to_string()))?;
        }
        Ok(next)
    }

    /// Adds a file as it is on disk.
    pub(crate) fn load(&mut self, path: &VPath, data: Vec<u8>) -> Result<(), Diagnostic> {
        self.world
            .set_file(Root::Project, path.clone(), data)
            .map_err(|e| conflict(e.to_string()))?;
        Ok(())
    }

    pub(crate) fn unload(&mut self, path: &VPath) -> bool {
        self.world.remove_file(&Root::Project, path).is_some()
    }

    /// The content of a project file, text or not.
    pub(crate) fn bytes(&self, path: &VPath) -> Option<Vec<u8>> {
        let id = self.world.resolve(&Root::Project, path).ok()?;
        Some(self.world.bytes(id).ok()?.as_slice().to_vec())
    }

    /// Puts a WebAssembly module there as it is on disk, or takes it away; whether that is a change.
    pub(crate) fn set_module(&mut self, path: &VPath, bytes: Option<Vec<u8>>) -> bool {
        let there = self.world.resolve(&Root::Project, path).ok();
        let old = there.and_then(|id| self.world.bytes(id).ok());
        match bytes {
            Some(new) if old.as_ref().is_some_and(|old| old.as_slice() == new.as_slice()) => false,
            Some(new) => self.world.set_file(Root::Project, path.clone(), new).is_ok(),
            None => self.world.remove_file(&Root::Project, path).is_some(),
        }
    }
    /// Puts `files` of the projects this one depends on in place of `gone`; `links` says what they are to it.
    pub(crate) fn set_dependencies<'a>(
        &mut self,
        gone: impl Iterator<Item = &'a RootedPath>,
        files: impl Iterator<Item = (&'a RootedPath, &'a [u8])>,
        links: ProjectLinks,
    ) {
        for path in gone {
            self.world.remove_file(&path.root, &path.path);
        }
        for (path, data) in files {
            // Fails only for a world with four billion files.
            let _ = self
                .world
                .set_file(path.root.clone(), path.path.clone(), data.to_vec());
        }
        self.links = links;
    }

    pub(crate) fn set_inputs(&mut self, inputs: Inputs) {
        self.world.set_inputs(inputs);
    }
    /// Writes `edits` into the files. All or nothing: on an error no file changes.
    pub fn apply(&mut self, edits: &TextEdits) -> Result<(), Diagnostic> {
        let mut writes: Vec<(VPath, Option<String>)> = Vec::new();
        for f in &edits.files {
            let current = self.text(&f.path);
            let new = match (&f.change, current) {
                (FileChange::Edit(e), Some(text)) => Some(
                    zap_base::diag::edits::apply(&text, e)
                        .ok_or_else(|| conflict(format!("edits of `{}` do not fit its text", f.path)))?,
                ),
                (FileChange::Create(text), None) => Some(text.clone()),
                (FileChange::Delete(expected), Some(text)) if *expected == text => None,
                (FileChange::Delete(_), Some(_)) => {
                    return Err(conflict(format!("`{}` changed since; not deleted", f.path)));
                }
                (FileChange::Create(_), Some(_)) => {
                    return Err(conflict(format!("`{}` exists already", f.path)));
                }
                (_, None) => return Err(conflict(format!("`{}` does not exist", f.path))),
            };
            writes.push((f.path.clone(), new));
        }
        for (path, new) in writes {
            match new {
                Some(text) => {
                    self.world
                        .set_file(Root::Project, path.clone(), text.into_bytes())
                        .map_err(|e| conflict(e.to_string()))?;
                }
                None => {
                    self.world.remove_file(&Root::Project, &path);
                }
            }
        }
        Ok(())
    }

    /// A copy with `edits` applied.
    pub fn with_edits(&self, edits: &TextEdits) -> Result<Project, Diagnostic> {
        let mut next = self.clone();
        next.apply(edits)?;
        Ok(next)
    }
}

/// A state of the project others can have seen.
pub(crate) struct Known<'a> {
    world: &'a MemoryWorld,
    project: &'a Project,
}

impl Known<'_> {
    pub fn text(&self, path: &VPath) -> Option<String> {
        text_in(self.world, path)
    }

    /// The sources of this state whose text is another one now, or that are gone.
    pub fn changed_since(&self) -> Vec<VPath> {
        project_paths(self.world)
            .filter(|p| zap_lang::project::discover::is_source(&p.to_string()))
            .filter(|p| self.text(p) != self.project.text(p))
            .collect()
    }
}

fn project_paths(world: &MemoryWorld) -> impl Iterator<Item = VPath> {
    let files = world.files().unwrap_or_default().into_iter();
    files
        .filter_map(|id| world.path(id))
        .filter(|p| p.root == Root::Project)
        .map(|p| p.path)
}
fn text_in(world: &MemoryWorld, path: &VPath) -> Option<String> {
    let id = world.resolve(&Root::Project, path).ok()?;
    Some(world.source(id).ok()?.text().to_owned())
}

fn conflict(message: String) -> Diagnostic {
    Diagnostic::error(codes::EDIT_CONFLICT, Span::DETACHED, message)
}

pub(crate) fn path(text: &str) -> Result<VPath, Diagnostic> {
    VPath::new(text).map_err(|e| Diagnostic::error(codes::UNKNOWN_FILE, Span::DETACHED, e.to_string()))
}
