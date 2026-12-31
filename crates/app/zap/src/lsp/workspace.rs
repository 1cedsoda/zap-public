//! The server's view of a project: an in-memory world of the project files (open buffers replacing their
//! disk text) with the standard library mounted ([`ProjectWorld`]), the mapping between `file:` URIs and
//! project paths, and the manifest.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};

use lsp_types::Uri;
use zap_base::diag::{Diagnostic, FileId};
use zap_base::world::{MemoryWorld, Root, VPath, World, WorldError};
use zap_build::date::SessionDate;
use zap_build::modules::Runtime;
use zap_build::release::Releases;
use zap_build::{Build, BuildOptions, Checks};
use zap_lang::project::{LintScope, Manifest, ProjectWorld};
use zap_protocol::Shown;
use zap_session::editor::Dependencies;
use zap_syntax::highlight::Token;
use zap_syntax::spelling::Spelling;

/// A project in memory. Pure: everything it knows was given to it, so handlers over it are testable
/// without a client or a file system.
#[derive(Debug)]
pub struct Workspace {
    /// The project directory as a URI, without a trailing `/`.
    root_uri: String,
    /// Shared with the builds: an edit works on a copy as long as one is alive.
    world: Arc<ProjectWorld<MemoryWorld>>,
    /// The build of every file asked about since the last change, each as the root of its own program.
    builds: Mutex<BTreeMap<FileId, Arc<Build>>>,
    /// The directory the std files were read from, as a URI; `None` for the embedded std, whose files have
    /// no location a client can open.
    std_uri: Option<String>,
    date: SessionDate,
    /// What runs WebAssembly modules, and what the person at the editor trusts.
    code: Runtime,
    /// Where the release is looked up that a context compares with.
    releases: Option<Arc<dyn Releases>>,
    libraries: Arc<crate::libraries::KeptLibraries>,
    /// The context somebody set in the client, and what the running editor builds, which counts without it.
    context: Option<String>,
    shown: Shown,
    /// The projects around this one: what its dependencies are and their files, which are only read.
    dependencies: Dependencies,
    manifest: Manifest,
    /// Problems of `zap.toml`.
    manifest_problems: Vec<Diagnostic>,
}

/// One file as the root of a program, with its text.
#[derive(Debug)]
pub struct Analysis {
    pub file: FileId,
    pub text: String,
    pub build: Arc<Build>,
    pub project: Arc<zap_lang::project::Analysis>,
}

impl Workspace {
    /// A workspace rooted at `root_uri` with project files as `(path relative to the root, contents)` and
    /// the embedded standard library.
    pub fn new(
        root_uri: &str,
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Result<Workspace, WorldError> {
        Workspace::with_std(root_uri, files, zap_lang::project::stdlib::embedded(), None)
    }

    /// [`Workspace::new`] with the std `files` ((file name, text)) read from the directory at `std_uri`
    /// (`None`: they have no location, as the embedded ones).
    pub fn with_std(
        root_uri: &str,
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
        std: Vec<(String, String)>,
        std_uri: Option<String>,
    ) -> Result<Workspace, WorldError> {
        let world = Arc::new(ProjectWorld::new(MemoryWorld::from_files(files)?, std));
        let mut workspace = Workspace {
            root_uri: root_uri.trim_end_matches('/').to_owned(),
            world,
            builds: Mutex::default(),
            std_uri: std_uri.map(|u| u.trim_end_matches('/').to_owned()),
            date: SessionDate::default(),
            code: Runtime::default(),
            releases: None,
            libraries: crate::libraries::KeptLibraries::new(),
            context: None,
            shown: Shown::Default,
            dependencies: Dependencies::default(),
            manifest: Manifest::default(),
            manifest_problems: Vec::new(),
        };
        workspace.reload_manifest();
        Ok(workspace)
    }

    pub fn with_dependencies(mut self, dependencies: Dependencies) -> Workspace {
        self.set_dependencies(dependencies);
        self
    }

    /// Puts the dependencies as they are `now` in place of those before; `false` when they are the same.
    pub fn set_dependencies(&mut self, now: Dependencies) -> bool {
        if now == self.dependencies {
            return false;
        }
        self.changed();
        let before = std::mem::replace(&mut self.dependencies, now);
        let world = Arc::make_mut(&mut self.world).base_mut();
        for path in before.paths() {
            world.remove_file(&path.root, &path.path);
        }
        for (path, data) in self.dependencies.contents() {
            // Fails only for a world with four billion files.
            let _ = world.set_file(path.root.clone(), path.path.clone(), data.to_vec());
        }
        true
    }

    /// The builds are of this date.
    pub fn with_date(mut self, date: SessionDate) -> Workspace {
        self.set_date(date);
        self
    }

    fn set_date(&mut self, date: SessionDate) {
        self.changed();
        self.date = date;
        let world = Arc::make_mut(&mut self.world).base_mut();
        world.set_inputs(date.inputs());
    }

    /// Tells the time, in seconds since 1970; whether a new day began.
    pub fn set_time(&mut self, now: u64) -> bool {
        let date = self.date.at(now);
        let new = date != self.date;
        if new {
            self.set_date(date);
        }
        new
    }

    /// The root file of the project, as `zap.toml` names it.
    pub fn root_file(&self) -> Option<FileId> {
        let main = VPath::new(self.manifest.main()).ok()?;
        self.world.resolve(&Root::Project, &main).ok()
    }

    /// Runs WebAssembly modules with `code`; without it they are findings.
    pub fn with_code(mut self, code: Runtime) -> Workspace {
        self.code = code;
        self
    }

    /// Builds the main file in the context called `name`, whatever the running editor builds.
    pub fn with_context(mut self, name: Option<String>) -> Workspace {
        self.set_context(name);
        self
    }

    /// See [`Workspace::with_context`]; `false` when it is the same as before.
    pub fn set_context(&mut self, name: Option<String>) -> bool {
        if name == self.context {
            return false;
        }
        self.context = name;
        self.changed();
        true
    }

    /// Takes what the running editor builds `now`; `false` when that changes nothing here.
    pub fn set_shown(&mut self, now: Shown) -> bool {
        if now == self.shown {
            return false;
        }
        self.shown = now;
        if self.context.is_some() {
            return false;
        }
        self.changed();
        true
    }

    /// Compares with the `releases` of the project where a context names one.
    pub fn with_releases(mut self, releases: Arc<dyn Releases>) -> Workspace {
        self.releases = Some(releases);
        self
    }

    pub fn world(&self) -> &ProjectWorld<MemoryWorld> {
        &self.world
    }

    pub fn root_uri(&self) -> &str {
        &self.root_uri
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn manifest_problems(&self) -> &[Diagnostic] {
        &self.manifest_problems
    }

    /// `[style] spelling` of the manifest.
    pub fn spelling(&self) -> Spelling {
        self.manifest.spelling()
    }

    /// Reads `zap.toml`, if there is one; defaults otherwise. A changed `[std] path` takes effect when the
    /// server restarts (the std files are read from disk once).
    fn reload_manifest(&mut self) {
        let (manifest, problems) = Manifest::of(&*self.world);
        self.manifest = manifest;
        self.manifest_problems = problems;
    }

    /// The project path of a `file:` URI under the root.
    pub fn path_of(&self, uri: &Uri) -> Option<VPath> {
        let rest = uri
            .as_str()
            .strip_prefix(self.root_uri.as_str())?
            .strip_prefix('/')?;
        VPath::new(&percent_decode(rest)?).ok()
    }

    /// The URI of a file of this world: project files under the root, files of dependencies where they are on
    /// disk, std files under the std directory they were read from; `None` for package files, embedded std
    /// files and unknown ids.
    pub fn uri_of(&self, file: FileId) -> Option<Uri> {
        let path = self.world.path(file)?;
        match &path.root {
            Root::Project => {}
            Root::Dependency(id) => {
                let base = match self.dependencies.dirs.get(id) {
                    Some(dir) => crate::lsp::project::uri_of_dir(dir),
                    None => below(&self.root_uri, id.as_str())?,
                };
                return Uri::from_str(&format!("{base}/{}", percent_encode(path.path.as_str()))).ok();
            }
            Root::Package(_) => return None,
        }
        let text = if self.world.is_std(file) {
            let name = path.path.components().last()?;
            format!("{}/{}", self.std_uri.as_ref()?, percent_encode(name))
        } else {
            format!("{}/{}", self.root_uri, percent_encode(path.path.as_str()))
        };
        Uri::from_str(&text).ok()
    }

    pub fn file_of(&self, uri: &Uri) -> Option<FileId> {
        let path = self.path_of(uri)?;
        self.world.resolve(&Root::Project, &path).ok()
    }

    /// Sets the text of the file at `uri` (an open buffer or a changed file). `None` for URIs outside the
    /// project.
    pub fn set_text(&mut self, uri: &Uri, text: &str) -> Option<FileId> {
        let path = self.path_of(uri)?;
        self.set_path(path, text).ok()
    }

    /// Sets the text of a project file by path.
    pub fn set_path(&mut self, path: VPath, text: &str) -> Result<FileId, WorldError> {
        let is_manifest = path == VPath::manifest();
        self.changed();
        let base = Arc::make_mut(&mut self.world).base_mut().set_file(
            Root::Project,
            path,
            text.as_bytes().to_vec(),
        )?;
        if is_manifest {
            self.reload_manifest();
        }
        ProjectWorld::<MemoryWorld>::from_base(base).ok_or_else(|| WorldError::too_many_files())
    }

    pub fn text(&self, file: FileId) -> Option<String> {
        self.world.source(file).ok().map(|s| s.text().to_owned())
    }

    /// Forgets the builds of the files before a change.
    fn changed(&mut self) {
        let builds = self.builds.get_mut().unwrap_or_else(PoisonError::into_inner);
        builds.clear();
        Build::next_edit();
    }

    /// The program rooted at `file`, in the context that is set or shown where it has one; the lints report on that file.
    pub fn build(&self, file: FileId) -> Arc<Build> {
        let mut builds = self.builds.lock().unwrap_or_else(PoisonError::into_inner);
        let build = builds.entry(file).or_insert_with(|| {
            let options = BuildOptions {
                lint_scope: LintScope::Root,
                code: self.code.clone(),
                releases: self.releases.clone(),
                libraries: Some(self.libraries.clone()),
                ..BuildOptions::linked(self.dependencies.links.clone())
            };
            let default = Build::new(self.world.clone(), file, options.clone());
            let of = |options| Build::new(self.world.clone(), file, options);
            // The files that have no contexts are looked at on their own, as without a choice. One that is set but
            // missing is a finding of the main file.
            let has = |name: &String| default.context_names().contains(name);
            let is_main = self.root_file() == Some(file);
            Arc::new(match (&self.context, &self.shown) {
                (Some(name), _) if is_main || has(name) => of(BuildOptions {
                    context: Some(name.clone()),
                    ..options
                }),
                (None, Shown::Context(name)) if has(name) => of(BuildOptions {
                    context: Some(name.clone()),
                    ..options
                }),
                (None, Shown::Module(module)) if self.is_at(file, &module.file) => of(BuildOptions {
                    module: Some((module.file.clone(), module.name.clone())),
                    ..options
                }),
                _ => default,
            })
        });
        Arc::clone(build)
    }

    fn is_at(&self, file: FileId, path: &str) -> bool {
        let of = self.world.path(file);
        of.is_some_and(|p| p.root == Root::Project && p.path.as_str() == path)
    }

    /// The classes of the tokens of `file`.
    pub fn tokens(&self, file: FileId) -> Vec<Token> {
        self.build(file).tokens(file)
    }

    /// The program rooted at `file` with its findings; with `rules` the design rules of the fab target are among them
    /// (they need the board), without only the checks that need none.
    pub fn analyze(&self, file: FileId, rules: bool) -> Option<Analysis> {
        let text = self.text(file)?;
        let build = self.build(file);
        let checks = if rules { Checks::All } else { Checks::Design };
        let project = Arc::clone(build.analysis(checks));
        Some(Analysis {
            file,
            text,
            build,
            project,
        })
    }
}

/// The URI of the directory `relative` (with leading `..`) from the directory at `uri`.
fn below(uri: &str, relative: &str) -> Option<String> {
    let mut base = uri;
    let mut rest = relative;
    loop {
        if rest == ".." {
            return Some(base.rsplit_once('/')?.0.to_owned());
        }
        let Some(up) = rest.strip_prefix("../") else { break };
        base = base.rsplit_once('/')?.0;
        rest = up;
    }
    Some(format!("{base}/{}", percent_encode(rest)))
}

/// `%XX` escapes decoded; `None` when the result is not UTF-8 or an escape is malformed.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Escapes everything but unreserved characters and `/`.
pub(crate) fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
pub(crate) fn uri(text: &str) -> Uri {
    Uri::from_str(text).unwrap_or_else(|_| panic!("bad uri {text}"))
}

#[cfg(test)]
mod tests {
    use super::{Workspace, percent_decode, percent_encode, uri};

    #[test]
    fn uris_and_paths() {
        let ws = Workspace::new(
            "file:///home/me/my%20board/",
            [("src/a b.zap".to_owned(), b"component A() {}\n".to_vec())],
        )
        .unwrap();
        let u = uri("file:///home/me/my%20board/src/a%20b.zap");
        let file = ws.file_of(&u).unwrap();
        assert_eq!(ws.uri_of(file).unwrap().as_str(), u.as_str());
        assert!(ws.file_of(&uri("file:///elsewhere/x.zap")).is_none());
    }

    #[test]
    fn std_files_have_a_uri_only_when_read_from_disk() {
        let embedded = Workspace::new("file:///p", Vec::<(String, Vec<u8>)>::new()).unwrap();
        let units = embedded.file_of(&uri("file:///p/std/units.zap")).unwrap();
        assert!(embedded.world().is_std(units));
        assert!(embedded.uri_of(units).is_none());
        let std = vec![("units.zap".to_owned(), "dim Length\n".to_owned())];
        let on_disk = Workspace::with_std(
            "file:///p",
            Vec::<(String, Vec<u8>)>::new(),
            std,
            Some("file:///lib/std/".to_owned()),
        )
        .unwrap();
        let units = on_disk.file_of(&uri("file:///p/std/units.zap")).unwrap();
        assert_eq!(
            on_disk.uri_of(units).unwrap().as_str(),
            "file:///lib/std/units.zap"
        );
    }

    #[test]
    fn percent_round_trip() {
        assert_eq!(percent_decode("a%20%C3%A9").as_deref(), Some("a é"));
        assert_eq!(percent_encode("a é/x"), "a%20%C3%A9/x");
        assert_eq!(percent_decode("bad%2"), None);
    }

    #[test]
    fn manifest_sets_the_policy() {
        let mut ws = Workspace::new("file:///p", Vec::<(String, Vec<u8>)>::new()).unwrap();
        assert_eq!(ws.spelling(), zap_syntax::spelling::Spelling::Keep);
        let path = zap_base::world::VPath::manifest();
        ws.set_path(path, "[style]\nspelling = \"ascii\"\n[lints]\nbogus = \"warn\"\n")
            .unwrap();
        assert_eq!(ws.spelling(), zap_syntax::spelling::Spelling::Ascii);
        assert_eq!(ws.manifest_problems().len(), 1);
    }
}
