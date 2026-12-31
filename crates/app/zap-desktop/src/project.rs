//! A project on disk (found and read by `zap::server`, as for `zap edit`) and the list of recent ones.

use std::fs;
use std::path::{Path, PathBuf};

use zap::server::Project;
use zap_session::editor::ProjectFiles;
use zap_ui::i18n::Language;

#[inception::error]
pub enum DesktopError {
    #[code("desktop.project")]
    #[description("The project could not be opened.")]
    Project {
        #[caused_by(inception)]
        source: zap::server::ServerError,
    },
    #[code("desktop.io")]
    #[description("Reading or writing a file failed.")]
    Io {
        path: String,
        #[caused_by]
        source: std::io::Error,
    },
    #[code("desktop.server")]
    #[description("The editor server could not start.")]
    Server { reason: String },
}

impl DesktopError {
    pub(crate) fn at(path: &Path, source: std::io::Error) -> DesktopError {
        DesktopError::io(path.display().to_string(), source)
    }
}

/// The project of `path`, as every front end finds it.
pub fn open(path: &Path) -> Result<Project, DesktopError> {
    zap::server::open(path).map_err(|e| DesktopError::project(e))
}

/// What the editor server opens for `project`; `zap_std` is the directory `ZAP_STD` names.
pub fn files(project: &Project, zap_std: Option<&Path>) -> Result<ProjectFiles, DesktopError> {
    zap::server::project_files(project, zap_std).map_err(|e| DesktopError::project(e))
}

/// Where the window's arrangement for `project` is kept (`.zap/workbench.json`, see [`zap_ui::model::workbench`]):
/// beside the sources, never one of them.
pub fn workbench_file(project: &Project) -> PathBuf {
    project.dir.join(".zap").join(zap_ui::model::workbench::FILE)
}

/// Writes the window's arrangement to `path`, creating its directory, through a temporary file renamed
/// over it, so a crash in between leaves the old file whole.
pub fn write_workbench(path: &Path, text: &str) -> Result<(), DesktopError> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| DesktopError::at(dir, e))?;
    }
    let partial = path.with_extension("json.partial");
    fs::write(&partial, text).map_err(|e| DesktopError::at(&partial, e))?;
    fs::rename(&partial, path).map_err(|e| DesktopError::at(path, e))
}

/// Where a setting of the user is kept: `$XDG_CONFIG_HOME/zap/<name>`, else under `%APPDATA%` on Windows and
/// `~/.config` elsewhere.
fn config_file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .or_else(|| std::env::var_os("APPDATA").filter(|_| cfg!(windows)))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("zap").join(name))
}

fn store(file: &Path, text: &str) -> Result<(), DesktopError> {
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(|e| DesktopError::at(parent, e))?;
    }
    fs::write(file, text).map_err(|e| DesktopError::at(file, e))
}

/// The language the UI starts in: the one the user chose, else the system's.
pub fn load_language() -> Language {
    config_file("language")
        .and_then(|f| fs::read_to_string(f).ok())
        .and_then(|text| Language::parse(text.trim()))
        .unwrap_or_else(|| Language::preferred(sys_locale::get_locales()))
}

pub fn store_language(language: Language) -> Result<(), DesktopError> {
    let Some(file) = config_file("language") else {
        return Ok(());
    };
    store(&file, &format!("{}\n", language.tag()))
}
/// The recently opened project directories, newest first, at most [`Recent::LIMIT`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recent {
    pub dirs: Vec<PathBuf>,
}

impl Recent {
    pub const LIMIT: usize = 10;

    /// One directory per line; blank lines ignored.
    pub fn parse(text: &str) -> Recent {
        let mut recent = Recent::default();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let dir = PathBuf::from(line);
            if !recent.dirs.contains(&dir) && recent.dirs.len() < Recent::LIMIT {
                recent.dirs.push(dir);
            }
        }
        recent
    }

    pub fn to_text(&self) -> String {
        self.dirs.iter().map(|d| format!("{}\n", d.display())).collect()
    }

    /// Moves `dir` to the front.
    pub fn touch(&mut self, dir: &Path) {
        self.dirs.retain(|d| d != dir);
        self.dirs.insert(0, dir.to_path_buf());
        self.dirs.truncate(Recent::LIMIT);
    }

    pub fn file() -> Option<PathBuf> {
        config_file("recent-projects")
    }

    pub fn load() -> Recent {
        Recent::file()
            .and_then(|f| fs::read_to_string(f).ok())
            .map(|t| Recent::parse(&t))
            .unwrap_or_default()
    }

    pub fn store(&self) -> Result<(), DesktopError> {
        let Some(file) = Recent::file() else { return Ok(()) };
        store(&file, &self.to_text())
    }
}
