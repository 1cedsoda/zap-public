//! Reading a project, its standard library and the projects it depends on into memory, for the workspace.
//! Which files belong to a project and where the others are is [`zap_build::project`]'s.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_build::project::{Project, files};
use zap_build::release::Releases;
use zap_fs::OsDisk;
use zap_lang::project::Manifest;
use zap_session::editor::Dependencies;

use crate::lsp::error::ServerError;
use crate::lsp::workspace::{percent_decode, percent_encode};
use crate::releases::GitReleases;

/// A project as the workspace takes it.
#[derive(Debug)]
pub struct Loaded {
    /// The project directory: the one asked for, or the one above it with the `zap.toml`.
    pub dir: PathBuf,
    /// The project's files as `(path relative to dir, contents)`, in path order.
    pub files: Vec<(String, Vec<u8>)>,
    pub std: StdFiles,
    /// The projects it depends on.
    pub dependencies: Dependencies,
    /// Where the releases of the project are looked up.
    pub releases: Arc<dyn Releases>,
}

/// The std files of a project as (file name, text), and the URI of the directory they were read from.
#[derive(Clone, Debug, Default)]
pub struct StdFiles {
    pub files: Vec<(String, String)>,
    /// `None` for the embedded files.
    pub uri: Option<String>,
}

/// The project a client opened at `dir`. A directory in no project is read as one without a manifest.
/// `zap_std` is the directory `ZAP_STD` names.
pub fn open(dir: &Path, zap_std: Option<&Path>) -> Result<Loaded, ServerError> {
    let failed = |e| ServerError::project(e);
    let project = match Project::discover(&OsDisk, dir) {
        Ok(mut project) => {
            // The client's own spelling of the directory (links, case) is the one its file URIs have.
            if dir.canonicalize().is_ok_and(|full| full == project.dir) {
                project.dir = dir.to_path_buf();
            }
            project
        }
        Err(e) if e.code() == "project.not_found" => Project {
            dir: dir.to_path_buf(),
            has_manifest: false,
            manifest: Manifest::default(),
            main: Manifest::default().main().to_owned(),
        },
        Err(e) => return Err(failed(e)),
    };
    let linked = crate::deps::link(&project).map_err(failed)?;
    Ok(Loaded {
        files: load(&project.dir)?,
        std: StdFiles {
            files: project.std_files(&OsDisk, zap_std).map_err(failed)?,
            uri: project.std_dir(zap_std).map(|dir| uri_of_dir(&dir)),
        },
        dependencies: crate::server::dependencies(linked).map_err(failed)?,
        releases: GitReleases::new(&project.dir, zap_std),
        dir: project.dir,
    })
}

/// The files of the project in `dir`: every `.zap` file, `zap.toml` and the data the design checks read.
pub fn load(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, ServerError> {
    files(&OsDisk, dir).map_err(|e| ServerError::project(e))
}

/// The local directory of a `file:` URI; `None` for other schemes.
pub fn dir_of_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = percent_decode(rest)?;
    Some(PathBuf::from(decoded))
}

/// The `file:` URI of a local directory.
pub fn uri_of_dir(dir: &Path) -> String {
    format!("file://{}", percent_encode(&dir.to_string_lossy()))
}
