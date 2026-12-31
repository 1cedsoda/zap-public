//! `zap import kicad PATH [--out DIR]`: a KiCad project (its schematic hierarchy and board) lifted into a
//! new Zap project by `zap_io::kicad`, a symbol library into components (`src/<library>.zap`), footprints
//! into `footprints/` of a project. What the import could not carry over is listed in the project's
//! `kicad-import.md` and summed up on standard error.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use zap_base::world::MANIFEST;
use zap_build::project::root_dir;
use zap_fs::OsDisk;
use zap_io::kicad::names::Scope;
use zap_io::kicad::{Input, KicadError};
use zap_syntax::format::FormatOptions;

use crate::cli::Env;
use crate::cli::args::{AltiumImportArgs, KicadImportArgs};
use crate::cli::error::CliError;
use crate::cli::report::write_all;

fn read(path: &Path) -> Result<String, CliError> {
    fs::read_to_string(path).map_err(|e| CliError::at(path, e))
}

fn unreadable(path: &Path) -> impl Fn(KicadError) -> CliError + '_ {
    move |e| CliError::kicad(path.display().to_string(), e)
}

/// The files of a new project with their Zap in canonical form.
fn formatted(mut files: Vec<(String, String)>) -> Vec<(String, String)> {
    for (name, text) in &mut files {
        if name.ends_with(".zap")
            && let Some(canonical) = zap_syntax::format::format_with(text, &FormatOptions::default())
        {
            *text = canonical;
        }
    }
    files
}

fn write(root: &Path, files: &[(String, String)]) -> Result<(), CliError> {
    for (name, text) in files {
        let path = root.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| CliError::at(parent, e))?;
        }
        fs::write(&path, text).map_err(|e| CliError::at(&path, e))?;
    }
    Ok(())
}

/// A project name from a file stem: ASCII letters, digits, `-` and `_`.
fn project_name(stem: &str) -> String {
    let name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if name.is_empty() {
        "imported".to_owned()
    } else {
        name
    }
}

/// The schematic and board of a project: by the `.kicad_pro` in a directory (or the only schematic or
/// board there), or the files next to a given one with the same stem.
fn project_files(path: &Path) -> Result<(String, Option<PathBuf>, Option<PathBuf>), CliError> {
    let (dir, stem) = if path.is_dir() {
        let mut found: Vec<PathBuf> = fs::read_dir(path)
            .map_err(|e| CliError::at(path, e))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .is_some_and(|x| x == "kicad_pro" || x == "kicad_sch" || x == "kicad_pcb")
            })
            .collect();
        found.sort();
        let pick = found
            .iter()
            .find(|p| p.extension().is_some_and(|x| x == "kicad_pro"))
            .or_else(|| found.first())
            .ok_or_else(|| CliError::import(path.display().to_string()))?;
        (path.to_path_buf(), stem_of(pick))
    } else {
        (
            path.parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf),
            stem_of(path),
        )
    };
    let existing = |ext: &str| Some(dir.join(format!("{stem}.{ext}"))).filter(|p| p.is_file());
    let (sch, pcb) = (existing("kicad_sch"), existing("kicad_pcb"));
    if sch.is_none() && pcb.is_none() {
        return Err(CliError::import(path.display().to_string()));
    }
    Ok((stem, sch, pcb))
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported")
        .to_owned()
}

pub fn kicad(args: &KicadImportArgs, env: &Env, err: &mut dyn Write) -> Result<u8, CliError> {
    let path = env.resolve(Some(&args.path));
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("");
    let out_dir = |stem: &str| {
        args.out
            .as_ref()
            .map_or_else(|| env.cwd.join(stem), |o| env.cwd.join(o))
    };
    if ext == "kicad_sym" {
        let stem = stem_of(&path);
        let source = zap_io::kicad::symbol_library(&read(&path)?).map_err(unreadable(&path))?;
        let root = out_dir(&stem);
        let module = Scope::new().fresh(&zap_io::kicad::names::ident(&stem, true), "parts");
        let file = format!("src/{module}.zap");
        let mut files = vec![(file.clone(), source)];
        if root_dir(&OsDisk, &root).is_none() {
            files.push((
                MANIFEST.to_owned(),
                format!(
                    "[package]\nname = \"{}\"\nkind = \"library\"\n",
                    project_name(&stem)
                ),
            ));
        }
        write(&root, &formatted(files))?;
        write_all(err, &format!("wrote {}\n", root.join(file).display()))?;
        return Ok(0);
    }
    if ext == "kicad_mod" || ext == "pretty" {
        let files: Vec<PathBuf> = if path.is_dir() {
            let mut f: Vec<PathBuf> = fs::read_dir(&path)
                .map_err(|e| CliError::at(&path, e))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "kicad_mod"))
                .collect();
            f.sort();
            f
        } else {
            vec![path.clone()]
        };
        let root = out_dir(&stem_of(&path));
        let mut out = Vec::new();
        for file in &files {
            let text = read(file)?;
            zap_io::kicad::read_footprint(&text).map_err(unreadable(file))?;
            out.push((
                format!("{}/{}.kicad_mod", zap_build::target::FOOTPRINT_DIR, stem_of(file)),
                text,
            ));
        }
        write(&root, &out)?;
        write_all(
            err,
            &format!(
                "wrote {} footprints to {}\n",
                out.len(),
                root.join(zap_build::target::FOOTPRINT_DIR).display()
            ),
        )?;
        return Ok(0);
    }
    let (stem, sch, pcb) = project_files(&path)?;
    let schematic = match &sch {
        Some(file) => {
            let dir = file
                .parent()
                .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
            let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
            let loader = |sheet: &str| fs::read_to_string(dir.join(sheet)).ok();
            Some(zap_io::kicad::load(&name, &read(file)?, &loader).map_err(unreadable(file))?)
        }
        None => None,
    };
    let board = match &pcb {
        Some(file) => Some(zap_io::kicad::read_board(&read(file)?).map_err(unreadable(file))?),
        None => None,
    };
    let root = out_dir(&stem);
    if root.join("zap.toml").exists() {
        return Err(CliError::exists(root.display().to_string()));
    }
    let output = zap_io::kicad::lift(&Input {
        name: project_name(&stem),
        schematic,
        board,
    });
    write(&root, &formatted(output.files))?;
    summary(
        &path,
        &root,
        output.stats,
        output.losses.len(),
        "kicad-import.md",
        err,
    )
}

fn summary(
    path: &Path,
    root: &Path,
    s: zap_io::kicad::Stats,
    losses: usize,
    report: &str,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    write_all(
        err,
        &format!(
            "imported {} into {}: {} components, {} instances, {} nets, {} footprints, {} tracks, {} zones; {losses} items not carried over ({report})\n",
            path.display(),
            root.display(),
            s.components,
            s.instances,
            s.nets,
            s.footprints,
            s.tracks,
            s.zones,
        ),
    )?;
    Ok(0)
}

/// A file as Windows finds it: by its name in any case.
fn any_case(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut path = dir.to_path_buf();
    for part in name.split('/') {
        let exact = path.join(part);
        path = if exact.exists() {
            exact
        } else {
            let entries = fs::read_dir(&path).ok()?.filter_map(Result::ok);
            let mut found: Vec<PathBuf> = entries
                .filter(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(part))
                .map(|e| e.path())
                .collect();
            found.sort();
            found.into_iter().next()?
        };
    }
    path.is_file().then_some(path)
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension().is_some_and(|x| x.eq_ignore_ascii_case(wanted))
}

pub fn altium(args: &AltiumImportArgs, env: &Env, err: &mut dyn Write) -> Result<u8, CliError> {
    let given = env.resolve(Some(&args.path));
    let none = || CliError::altium_project(given.display().to_string());
    let path = if given.is_dir() {
        let entries = fs::read_dir(&given).map_err(|e| CliError::at(&given, e))?;
        let files: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
        let with = |wanted: &str| files.iter().filter(|p| has_extension(p, wanted)).min().cloned();
        with("PrjPcb").or_else(|| with("PcbDoc")).ok_or_else(none)?
    } else {
        given.clone()
    };
    let bytes = fs::read(&path).map_err(|e| CliError::at(&path, e))?;
    let dir = path
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let load = |name: &str| any_case(&dir, name).and_then(|p| fs::read(p).ok());
    let unreadable = |path: &Path, e| CliError::altium(path.display().to_string(), e);
    let mut input = zap_io::altium::Input {
        name: project_name(&stem_of(&path)),
        file: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        ..Default::default()
    };
    let mut others = Vec::new();
    if has_extension(&path, "PcbDoc") {
        input.board = Some(zap_io::altium::pcb::Board::parse(&bytes).map_err(|e| unreadable(&path, e))?);
    } else if has_extension(&path, "SchDoc") {
        let design =
            zap_io::altium::connect::load_sheet(&input.file, &load).map_err(|e| unreadable(&path, e))?;
        input.design = Some(design);
    } else if has_extension(&path, "PrjPcb") {
        let project = zap_io::altium::Project::parse(&bytes);
        let of = |wanted: &'static str| {
            project
                .documents
                .iter()
                .filter(move |d| has_extension(Path::new(d), wanted))
                .cloned()
        };
        if of("SchDoc").next().is_some() {
            input.design = Some(zap_io::altium::load(&bytes, &load).map_err(|e| unreadable(&path, e))?);
        }
        let mut boards: Vec<String> = of("PcbDoc").filter(|d| any_case(&dir, d).is_some()).collect();
        if let Some(wanted) = &args.board {
            boards.retain(|b| {
                b.rsplit('/')
                    .next()
                    .is_some_and(|b| b.eq_ignore_ascii_case(wanted))
            });
            if boards.is_empty() {
                return Err(CliError::altium_board(wanted.clone()));
            }
        }
        let mut boards = boards.into_iter();
        if let Some(name) = boards.next()
            && let Some(file) = any_case(&dir, &name)
        {
            let bytes = fs::read(&file).map_err(|e| CliError::at(&file, e))?;
            input.board = Some(zap_io::altium::pcb::Board::parse(&bytes).map_err(|e| unreadable(&file, e))?);
        }
        others.extend(boards);
        if input.design.is_none() && input.board.is_none() {
            return Err(none());
        }
    } else {
        return Err(none());
    }
    let root = args
        .out
        .as_ref()
        .map_or_else(|| env.cwd.join(stem_of(&path)), |o| env.cwd.join(o));
    if root.join(MANIFEST).exists() {
        return Err(CliError::exists(root.display().to_string()));
    }
    let output = zap_io::altium::lift(&input);
    write(&root, &formatted(output.files))?;
    if !others.is_empty() {
        let others = others.join(", ");
        write_all(
            err,
            &format!("the project has other boards: {others}; name one with --board\n"),
        )?;
    }
    summary(
        &path,
        &root,
        output.stats,
        output.losses.len(),
        "altium-import.md",
        err,
    )
}
