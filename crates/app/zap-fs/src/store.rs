//! Packages on disk: the cache of the machine and the copies in `vendor/`. A package is written beside its place and
//! renamed, so it is there whole or not at all.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use zap_base::world::PackageFiles;

use crate::remote::Scratch;

/// Where the packages of all projects are kept: `ZAP_PACKAGES`, else `zap/packages` in the user's cache directory.
/// `None` without a home directory.
pub fn package_cache_dir() -> Option<PathBuf> {
    let set = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = set("ZAP_PACKAGES") {
        return Some(dir);
    }
    let base = set("XDG_CACHE_HOME")
        .filter(|dir| dir.is_absolute())
        .or_else(|| set("LOCALAPPDATA"))
        .or_else(|| Some(set("HOME")?.join(".cache")))?;
    Some(base.join("zap").join("packages"))
}

/// Puts `files` into the cache at `cache`, under their hash. A copy that is there and is not the same is replaced.
/// The files are made read-only: an editor that follows a link into the cache should not change them.
pub fn keep_package(cache: &Path, files: &PackageFiles) -> io::Result<PathBuf> {
    let dir = cache.join(files.hash().to_string());
    write_package(cache, &dir, files, true)?;
    Ok(dir)
}

/// Writes `files` as the whole contents of `dir`, by way of a directory in `scratch` on the same file system.
pub fn write_package(scratch: &Path, dir: &Path, files: &PackageFiles, read_only: bool) -> io::Result<()> {
    let scratch = Scratch::new(scratch)?;
    let new = scratch.0.join("new");
    fs::create_dir(&new)?;
    for (path, data) in files.iter() {
        // `PackageFiles` has no path that leaves its directory.
        let mut file = new.clone();
        file.extend(path.split('/'));
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&file, data)?;
        if read_only {
            let mut permissions = fs::metadata(&file)?.permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&file, permissions)?;
        }
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent)?;
    }
    // A directory is only renamed onto an empty one, so the old one goes first.
    match fs::rename(dir, scratch.0.join("old")) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    match fs::rename(&new, dir) {
        // Another process was faster with the same content.
        Err(_) if dir.is_dir() => Ok(()),
        done => done,
    }
}
