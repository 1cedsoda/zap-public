//! What a Typst document of a project may read: the project's own files, the data sets ([`Sets`]) where `zap export
//! --typst` would have written them, and packages somebody installed for the `typst` program. Nothing is downloaded.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::doc::{DataSet, Sets};

/// Where the data of the contexts is: as files in the project, and under the name only this program knows.
const ROOTS: [&str; 2] = ["out/typst/", "@zap/"];

/// Reads a file of the project by its path in it.
pub type Reader = Box<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

/// The files of a project for its documents. The data of a context is made when a document reads it: what an earlier
/// export left on disk does not count.
pub struct ProjectFiles {
    /// `None` while there is no design.
    sets: Option<Arc<Sets>>,
    read: Reader,
    shown: AtomicBool,
}

impl std::fmt::Debug for ProjectFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectFiles").finish_non_exhaustive()
    }
}

impl ProjectFiles {
    pub fn new(sets: Option<Arc<Sets>>, read: Reader) -> ProjectFiles {
        ProjectFiles {
            sets,
            read,
            shown: AtomicBool::new(false),
        }
    }

    pub fn sets(&self) -> Option<&Arc<Sets>> {
        self.sets.as_ref()
    }

    /// Whether somebody asked for data of the design.
    pub fn has_shown_data(&self) -> bool {
        self.shown.load(Ordering::Relaxed)
    }

    /// The data set `path` is in and the name of the file there; `None` for a file of the project.
    pub fn data<'p>(&self, path: &'p str) -> Option<Result<(Arc<DataSet>, &'p str), String>> {
        let rest = ROOTS.iter().find_map(|root| path.strip_prefix(root))?;
        let (context, name) = rest.split_once('/')?;
        self.shown.store(true, Ordering::Relaxed);
        let Some(sets) = &self.sets else {
            return Some(Err("the design has errors that leave nothing to show".to_owned()));
        };
        Some(match sets.of(context) {
            Some(set) => Ok((set, name)),
            None => Err(format!(
                "the project has no context `{context}` that can be built"
            )),
        })
    }
}

impl zap_typst::Files for ProjectFiles {
    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        let Some(data) = self.data(path) else {
            return (self.read)(path);
        };
        let (set, name) = data?;
        match set.file(name) {
            Some(Ok(bytes)) => Ok(bytes.to_vec()),
            Some(Err(why)) => Err(why.to_string()),
            None => Err(format!("the data of `{}` has no such file", set.context())),
        }
    }

    fn package(&self, spec: &str, path: &str) -> Result<Vec<u8>, String> {
        let missing = || format!("`{spec}` is not installed; the program `typst` fetches packages");
        let (space, rest) = spec
            .strip_prefix('@')
            .unwrap_or(spec)
            .split_once('/')
            .ok_or_else(missing)?;
        let (name, version) = rest.split_once(':').ok_or_else(missing)?;
        let dirs = package_dirs().into_iter();
        let mut dirs = dirs.map(|dir| dir.join(space).join(name).join(version));
        let dir = dirs.find(|dir| dir.is_dir()).ok_or_else(missing)?;
        std::fs::read(dir.join(path)).map_err(|e| e.to_string())
    }
}

/// Where the `typst` program keeps packages: those of the person, then those it fetched.
fn package_dirs() -> Vec<PathBuf> {
    let variable = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let home = |rest: &str| variable("HOME").map(|home| home.join(rest));
    let places = if cfg!(target_os = "macos") {
        [home("Library/Application Support"), home("Library/Caches")]
    } else if cfg!(windows) {
        [variable("APPDATA"), variable("LOCALAPPDATA")]
    } else {
        [
            variable("XDG_DATA_HOME").or_else(|| home(".local/share")),
            variable("XDG_CACHE_HOME").or_else(|| home(".cache")),
        ]
    };
    places
        .into_iter()
        .flatten()
        .map(|dir| dir.join("typst/packages"))
        .collect()
}
