//! `zap fmt`: formats Zap files in place with zap-syntax's canonical formatter.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use zap_base::diag::FileId;
use zap_base::world::MANIFEST;
use zap_build::project::{read_manifest, root_dir};
use zap_fs::OsDisk;
use zap_lang::project::{Sources, discover};
use zap_syntax::format::FormatOptions;
use zap_syntax::spelling::Spelling;

use crate::cli::Env;
use crate::cli::args::FmtArgs;
use crate::cli::commands::write_file;
use crate::cli::error::CliError;
use crate::cli::project;
use crate::cli::report::{MessageFormat, emit, write_all};

/// Formats every file of `args.paths` (the current project when empty). With `--check` the names of files
/// that would change go to `out` and nothing is written. Files with syntax errors are reported and left
/// alone. Exit code 1 if a file has syntax errors or, with `--check`, is not formatted.
pub fn fmt(args: &FmtArgs, env: &Env, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let targets: Vec<PathBuf> = if args.paths.is_empty() {
        vec![project::open(env, None)?.dir]
    } else {
        args.paths.iter().map(|p| env.cwd.join(p)).collect()
    };
    let mut files = Vec::new();
    for target in &targets {
        if target.is_dir() {
            // Inside a project its files are meant; a directory above several projects stands for all of them.
            let in_project = root_dir(&OsDisk, target).is_some();
            walk(target, in_project, &mut files)?;
        } else {
            files.push(target.clone());
        }
    }
    files.sort();
    files.dedup();

    let mut spellings: BTreeMap<PathBuf, Spelling> = BTreeMap::new();
    let mut failed = false;
    let mut unformatted = false;
    for file in files {
        let text = fs::read_to_string(&file).map_err(|e| CliError::at(&file, e))?;
        let spelling = match args.spelling {
            Some(spelling) => spelling.into(),
            None => project_spelling(&file, &mut spellings)?,
        };
        let formatted = zap_syntax::format::format_with(&text, &FormatOptions { spelling });
        let name = shown(&file, env);
        match formatted {
            Some(new) if new == text => {}
            Some(new) => {
                if args.check {
                    unformatted = true;
                    write_all(out, &format!("{name}\n"))?;
                } else {
                    write_file(&file, &new)?;
                }
            }
            None => {
                failed = true;
                let diagnostics = zap_syntax::parse(FileId(0), &text).diagnostics().to_vec();
                if diagnostics.is_empty() {
                    write_all(
                        err,
                        &format!("zap: {name} was not formatted: the result would change its meaning\n"),
                    )?;
                } else {
                    let mut sources = Sources::new();
                    sources.insert(FileId(0), name, text);
                    emit(&diagnostics, &sources, MessageFormat::Human, out, err)?;
                }
            }
        }
    }
    Ok(u8::from(failed || unformatted))
}

/// The `[style] spelling` of the project `file` belongs to; `keep` outside a project. Cached per project.
fn project_spelling(file: &Path, cache: &mut BTreeMap<PathBuf, Spelling>) -> Result<Spelling, CliError> {
    let Some(dir) = file.parent().and_then(|dir| root_dir(&OsDisk, dir)) else {
        return Ok(Spelling::Keep);
    };
    if let Some(spelling) = cache.get(&dir) {
        return Ok(*spelling);
    }
    let manifest = read_manifest(&OsDisk, &dir).map_err(|e| CliError::project(e))?;
    let spelling = manifest.spelling();
    cache.insert(dir, spelling);
    Ok(spelling)
}

/// `.zap` files below `dir`, without hidden entries and build output and, with `in_project`, without the
/// folders that are projects of their own.
fn walk(dir: &Path, in_project: bool, files: &mut Vec<PathBuf>) -> Result<(), CliError> {
    for entry in fs::read_dir(dir).map_err(|e| CliError::at(dir, e))? {
        let entry = entry.map_err(|e| CliError::at(dir, e))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = entry.path();
        let kind = entry.file_type().map_err(|e| CliError::at(&path, e))?;
        if kind.is_dir() {
            if discover::enters_dir(&name, || in_project && path.join(MANIFEST).is_file()) {
                walk(&path, in_project, files)?;
            }
        } else if discover::is_source(&name) {
            files.push(path);
        }
    }
    Ok(())
}

/// `path` relative to the working directory when it is below it.
fn shown(path: &Path, env: &Env) -> String {
    path.strip_prefix(&env.cwd).unwrap_or(path).display().to_string()
}
