//! What a server remembers about a project: where it runs, who has tokens and logins, the open proposals, results of
//! engines. All of it gives rights or is believed, so *none of it is in the project's directory*: whoever writes the
//! repository would write it too, and a clone would come with their token. It is in the
//! user's own state directory, below a name made from the project's path:
//!
//! `$ZAP_STATE_DIR`, else `$XDG_STATE_HOME/zap`, else `~/.local/state/zap` (Windows: `%LOCALAPPDATA%\zap`).
//!
//! `.zap/` in the project has only what may be anybody's: the working trees of agents and the status they are told.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use zap_base::world::ContentHash;

/// Says whose state a directory is, for people and for [`prune`].
const OWNER: &str = "project";

/// How long the state of a project that is gone is kept: its disk may only be unplugged.
const KEPT: Duration = Duration::from_secs(30 * 24 * 3600);

fn root() -> io::Result<PathBuf> {
    let set = |name: &str| {
        let value = std::env::var_os(name).map(PathBuf::from);
        value.filter(|p| p.is_absolute())
    };
    set("ZAP_STATE_DIR")
        .or_else(|| set("XDG_STATE_HOME").map(|d| d.join("zap")))
        .or_else(|| {
            set(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" }).map(|d| {
                if cfg!(windows) {
                    d.join("zap")
                } else {
                    d.join(".local/state/zap")
                }
            })
        })
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home directory and no ZAP_STATE_DIR"))
}

/// The state directory of the project in `project`. It need not exist.
pub fn dir(project: &Path) -> io::Result<PathBuf> {
    let project = project.canonicalize().unwrap_or_else(|_| project.to_owned());
    let root = root()?;
    if root.starts_with(&project) {
        return Err(io::Error::other(format!(
            "the state directory {} is in the project itself; set ZAP_STATE_DIR",
            root.display()
        )));
    }
    let name = ContentHash::of(project.as_os_str().as_encoded_bytes()).to_string();
    Ok(root.join(name.get(..32).unwrap_or(&name)))
}

/// Where `name` of the project's state is.
pub fn file(project: &Path, name: &str) -> io::Result<PathBuf> {
    Ok(dir(project)?.join(name))
}

pub(crate) fn read(project: &Path, name: &str) -> Option<String> {
    fs::read_to_string(file(project, name).ok()?).ok()
}

/// Makes the state directory of the project, for this user only.
pub(crate) fn make(project: &Path) -> io::Result<PathBuf> {
    let dir = dir(project)?;
    if !dir.is_dir() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;
        let project = project.canonicalize().unwrap_or_else(|_| project.to_owned());
        replace(&dir.join(OWNER), &project.to_string_lossy())?;
    }
    Ok(dir)
}
/// Writes `name` so that only this user reads it and nobody sees half of it.
pub(crate) fn write(project: &Path, name: &str, text: &str) -> io::Result<PathBuf> {
    let path = make(project)?.join(name);
    replace(&path, text)?;
    Ok(path)
}

fn replace(path: &Path, text: &str) -> io::Result<()> {
    // The mode applies to new files only, so the text goes into one.
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.zap-tmp", std::process::id()));
    let temporary = path.with_file_name(name);
    remove(&temporary)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&temporary)?.write_all(text.as_bytes())?;
    fs::rename(temporary, path)
}

/// Removes a file; one that is not there is fine.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Forgets everything about the project in `project`.
pub fn forget(project: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir(project)?) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Forgets the projects that are gone for a month.
pub(crate) fn prune() {
    let entries = root().and_then(fs::read_dir).into_iter().flatten().flatten();
    for entry in entries {
        // Files are replaced in it as long as it is used, which changes its time.
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > KEPT));
        let owner = entry.path().join(OWNER);
        let gone = || fs::read_to_string(&owner).is_ok_and(|project| !Path::new(&project).exists());
        if old && gone() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
