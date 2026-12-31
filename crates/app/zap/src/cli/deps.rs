//! `zap deps update`, `zap deps fetch` and `zap deps vendor` (docs/19, "Dependency management"). Only `update` and
//! `fetch` go to the network, only `update` writes the lock.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;

use zap_base::world::Remotes;
use zap_build::packages::{
    Mode, PACKAGES_FILE, PackageCache, PackagePin, PackagePins, Resolved, VENDOR_DIR, read_stored, resolve,
};
use zap_build::project::Project;
use zap_fs::{GitRemotes, OsDisk, keep_package, package_cache_dir, write_package};

use crate::cli::args::{DepsArgs, DepsUpdateArgs};

use crate::cli::attach::LockWriter;
use crate::cli::error::CliError;
use crate::cli::report::write_all;
use crate::cli::{Env, project};

/// What Git does to the line ends of a file would make it another content.
const ATTRIBUTES: &str = "* -text\n";

/// Resolves the dependencies and keeps what was fetched, also when others failed: it is verified and spares the next
/// run the way. `None` when something failed, which `err` is told.
fn resolved(project: &Project, mode: Mode<'_>, err: &mut dyn Write) -> Result<Option<Resolved>, CliError> {
    let cache = package_cache_dir().ok_or_else(|| CliError::no_cache())?;
    let remotes = GitRemotes::new(&cache);
    let on_disk = PackageCache {
        disk: &OsDisk,
        dir: &cache,
    };
    let remotes: &dyn Remotes = &remotes;
    let found = resolve(project, &OsDisk, Some(on_disk), remotes, mode).map_err(|e| CliError::project(e))?;
    for files in found.fetched.values() {
        keep_package(&cache, files).map_err(|e| CliError::at(&cache, e))?;
    }
    for path in &found.left_out {
        write_all(
            err,
            &format!("note: {path} is a link or a submodule, no part of the package\n"),
        )?;
    }
    if found.failures.is_empty() {
        return Ok(Some(found));
    }
    for failure in &found.failures {
        write_all(
            err,
            &format!(
                "error[{}]: `{}` ({}): {}\n",
                failure.code, failure.name, failure.source, failure.message
            ),
        )?;
    }
    Ok(None)
}

/// `4f2c9e1a (tag v0.7.2)`, or `on disk`.
fn revision(pin: &PackagePin) -> String {
    match &pin.commit {
        Some(commit) => {
            let requests: Vec<&str> = pin.requests.iter().map(String::as_str).collect();
            format!("{} ({})", commit.short(), requests.join(", "))
        }
        None => "on disk".to_owned(),
    }
}

/// What the new pins change, one line a package.
pub fn changes(old: &PackagePins, new: &PackagePins) -> String {
    let mut out = String::new();
    let keys: BTreeSet<&String> = old.packages.keys().chain(new.packages.keys()).collect();
    for key in keys {
        let line = match (old.packages.get(key), new.packages.get(key)) {
            (None, Some(pin)) => format!("+ {} {} {key}\n", pin.name, revision(pin)),
            (Some(pin), None) => format!("- {} {key}\n", pin.name),
            (Some(a), Some(b)) if a.sha256 != b.sha256 || a.commit != b.commit => {
                // The same tag at another commit is worth a second look: tags are not meant to move.
                let moved = a.commit != b.commit
                    && a.requests
                        .intersection(&b.requests)
                        .any(|request| request.starts_with("tag "));
                let note = if moved { ", the tag was moved" } else { "" };
                format!("~ {} {} → {}{note}\n", b.name, revision(a), revision(b))
            }
            _ => continue,
        };
        out.push_str(&line);
    }
    out
}

pub fn update(
    args: &DepsUpdateArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let project = project::open(env, args.project.as_deref())?;
    let known = |name: &&String| {
        !project
            .manifest
            .dependencies
            .contains_key(&name.replace('-', "_"))
    };
    if let Some(unknown) = args.names.iter().find(known) {
        return Err(CliError::dependency(unknown.clone()));
    }
    // Before the network: who cannot write the lock need not ask.
    let writer = LockWriter::claim(&project.dir, err)?;
    let mode = Mode::Update { names: &args.names };
    let Some(found) = resolved(&project, mode, err)? else {
        write_all(err, &format!("{PACKAGES_FILE} not written\n"))?;
        return Ok(1);
    };
    let old = PackagePins::of(&OsDisk, &project.dir)
        .ok()
        .flatten()
        .unwrap_or_default();
    let count = found.pins.packages.len();
    if old == found.pins {
        write_all(out, &format!("{count} package(s), nothing changed\n"))?;
        return Ok(0);
    }
    let text = found.pins.to_toml();
    writer.write_at(&project.dir, PACKAGES_FILE, &text)?;
    write_all(out, &changes(&old, &found.pins))?;
    write_all(out, &format!("wrote {PACKAGES_FILE} ({count} package(s))\n"))?;
    Ok(0)
}

pub fn fetch(args: &DepsArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.project.as_deref())?;
    let Some(found) = resolved(&project, Mode::Fetch, err)? else {
        return Ok(1);
    };
    write_all(
        out,
        &format!(
            "{} package(s) as locked, {} fetched\n",
            found.contents.len(),
            found.fetched.len()
        ),
    )?;
    Ok(0)
}

pub fn vendor(args: &DepsArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let project = project::open(env, args.project.as_deref())?;
    let Some(found) = resolved(&project, Mode::Fetch, err)? else {
        return Ok(1);
    };
    let unlocked: Vec<&String> = found
        .contents
        .iter()
        .filter(|(key, files)| {
            found
                .pins
                .packages
                .get(*key)
                .is_none_or(|p| p.sha256 != files.hash())
        })
        .map(|(key, _)| key)
        .collect();
    if !unlocked.is_empty() {
        for key in unlocked {
            write_all(
                err,
                &format!("error[deps.changed]: `{key}` is not as it is locked; run `zap deps update`\n"),
            )?;
        }
        return Ok(1);
    }
    let vendor = project.dir.join(VENDOR_DIR);
    // Through a link the copies would land, and the old ones be deleted, somewhere else.
    if fs::symlink_metadata(&vendor).is_ok_and(|m| !m.is_dir()) {
        return Err(CliError::vendor(vendor.display().to_string()));
    }
    let mut kept = BTreeSet::new();
    let mut written = 0;
    for (key, files) in &found.contents {
        // A project inside this one is with it already.
        let inside = !key.starts_with("..") && !key.contains(':') && !key.starts_with('/');
        let Some(pin) = found.pins.packages.get(key).filter(|_| !inside) else {
            continue;
        };
        let dir = vendor.join(pin.id());
        kept.insert(pin.id());
        if stored(&dir) != Some(pin.sha256.to_string()) {
            write_package(&vendor, &dir, files, false).map_err(|e| CliError::at(&dir, e))?;
            written += 1;
        }
    }
    let removed = if vendor.is_dir() {
        remove_old(&vendor, &kept)?
    } else {
        0
    };
    if !kept.is_empty() {
        let file = vendor.join(".gitattributes");
        if fs::read(&file).ok().as_deref() != Some(ATTRIBUTES.as_bytes()) {
            fs::write(&file, ATTRIBUTES).map_err(|e| CliError::at(&file, e))?;
        }
    }
    write_all(
        out,
        &format!(
            "{} package(s) in {VENDOR_DIR}/, {written} written, {removed} removed\n",
            kept.len()
        ),
    )?;
    Ok(0)
}

/// The content hash of the copy in `dir`.
fn stored(dir: &Path) -> Option<String> {
    Some(read_stored(&OsDisk, dir).ok()?.hash().to_string())
}

/// Deletes the copies of packages the lock no longer has: only directories named by the hash of what is in them, so
/// nothing anybody put or changed there.
fn remove_old(vendor: &Path, kept: &BTreeSet<String>) -> Result<usize, CliError> {
    let mut removed = 0;
    for entry in fs::read_dir(vendor).map_err(|e| CliError::at(vendor, e))? {
        let entry = entry.map_err(|e| CliError::at(vendor, e))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        let Some((_, start)) = name.split_once('@').filter(|(_, hash)| hash.len() == 12) else {
            continue;
        };
        if is_dir
            && !kept.contains(&name)
            && stored(&entry.path()).is_some_and(|hash| hash.starts_with(start))
        {
            fs::remove_dir_all(entry.path()).map_err(|e| CliError::at(&entry.path(), e))?;
            removed += 1;
        }
    }
    Ok(removed)
}
