//! `zap library sources`, `fetch`, `search` and `add` (docs/21, "Libraries from outside"): parts from KiCad's official
//! libraries, from ZapSourcing, or from a folder with files in KiCad's format, as modules in `lib/<source>/` of the project. Only `fetch`
//! goes to the network, and `search` and `add` where the library is not on this machine yet.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use zap_base::world::{CommitId, Date, GitUrl, MANIFEST, VPath};
use zap_build::library::kicad::{Index, KicadLibrary, OFFICIAL, OFFICIAL_RELEASE, Pinned, Tree};
use zap_build::library::zapsourcing::{self, ZapLibrary};
use zap_build::library::{Adopted, AdoptedFile, Change, LIBRARY_DIR, Request, adopt, depending};
use zap_fs::{LibraryFolder, LibraryRepository, library_cache_dir, parts_library_dir};
use zap_solvers::library::{Access, Files, Kind, Libraries, LibraryError, LibrarySource, SOURCES, named};

use crate::cli::args::{DepsUpdateArgs, LibraryAddArgs, LibraryFetchArgs, LibraryFrom, LibrarySearchArgs};
use crate::cli::error::CliError;
use crate::cli::report::write_all;
use crate::cli::{Env, deps, project};

#[derive(Debug)]
pub(crate) struct Repository(pub(crate) LibraryRepository);

impl Tree for Repository {
    fn paths(&self) -> Vec<String> {
        self.0.paths().cloned().collect()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0.read(path)
    }
}

#[derive(Debug)]
pub(crate) struct Folder(pub(crate) LibraryFolder);

impl Tree for Folder {
    fn paths(&self) -> Vec<String> {
        self.0.paths().to_vec()
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, String> {
        self.0.read(path)
    }
}

/// `zap library sources`: every source with its terms.
pub fn sources(out: &mut dyn Write) -> Result<u8, CliError> {
    for terms in SOURCES {
        let access = match terms.access {
            Access::Allowed => "zap fetches it",
            Access::Forbidden => {
                "its terms forbid programs: download the files, then `zap library add --from FOLDER`"
            }
            Access::Unknown => {
                "its terms could not be read: download the files, then `zap library add --from FOLDER`"
            }
        };
        write_all(
            out,
            &format!(
                "{} ({})\n  licence  {}\n  access   {access}\n  note     {}\n  terms    {} (read {})\n",
                terms.source, terms.title, terms.licence, terms.note, terms.url, terms.checked
            ),
        )?;
    }
    Ok(0)
}

fn cache() -> Result<PathBuf, CliError> {
    library_cache_dir().ok_or_else(|| CliError::no_cache())
}

/// A repository of the official libraries: the kept one, else, where `fetches`, a new one.
fn repository(
    cache: &Path,
    of: &Pinned,
    fetches: bool,
    err: &mut dyn Write,
) -> Result<Option<LibraryRepository>, CliError> {
    let failed = |e| CliError::remote(e);
    let url = GitUrl::parse(of.url).map_err(|e| CliError::library_url(of.url.to_owned(), e.to_string()))?;
    let commit = CommitId::new(of.commit.to_owned());
    if let Some(kept) = LibraryRepository::kept(cache, of.name, &url, &commit).map_err(failed)? {
        return Ok(Some(kept));
    }
    if !fetches {
        return Ok(None);
    }
    write_all(err, &format!("fetching {} {} ..\n", of.name, of.tag))?;
    LibraryRepository::fetch(cache, of.name, &url, of.tag, &commit)
        .map(Some)
        .map_err(failed)
}

/// The official libraries, fetched where they are not here; the 3D models only if `models`.
fn official(models: bool, err: &mut dyn Write) -> Result<KicadLibrary, CliError> {
    let cache = cache()?;
    let [of_symbols, of_footprints, of_models] = &OFFICIAL;
    let mut get = |of, fetches| Ok::<_, CliError>(repository(&cache, of, fetches, err)?.map(Repository));
    let missing = |of: &Pinned| CliError::library_url(of.url.to_owned(), "it was not fetched".to_owned());
    let symbols = get(of_symbols, true)?.ok_or_else(|| missing(of_symbols))?;
    let footprints = get(of_footprints, true)?.ok_or_else(|| missing(of_footprints))?;
    let models = get(of_models, models)?;
    let file = crate::libraries::index_file().ok_or_else(|| CliError::no_cache())?;
    let kept = fs::read_to_string(&file)
        .ok()
        .and_then(|text| Index::from_text(&text));
    let index = match kept {
        Some(index) => index,
        None => {
            let index = Index::of(&symbols, &footprints).map_err(|e| CliError::library(e))?;
            let new = cache.join(format!(".index-{}", std::process::id()));
            fs::write(&new, index.to_text()).map_err(|e| CliError::at(&new, e))?;
            fs::rename(&new, &file).map_err(|e| CliError::at(&file, e))?;
            index
        }
    };
    let models = models.map(|m| Box::new(m) as Box<dyn Tree>);
    Ok(KicadLibrary::official(
        Box::new(symbols),
        Box::new(footprints),
        models,
        index,
    ))
}

fn open(
    from: &LibraryFrom,
    models: bool,
    env: &Env,
    err: &mut dyn Write,
) -> Result<Box<dyn LibrarySource>, CliError> {
    let ours = |path: &Path| {
        let tree = LibraryFolder::open(path).map_err(|e| CliError::at(path, e))?;
        let library = ZapLibrary::open(Box::new(Folder(tree))).map_err(|e| CliError::library(e))?;
        Ok::<_, CliError>(Box::new(library) as Box<dyn LibrarySource>)
    };
    let Some(folder) = &from.from else {
        return match from.source.as_deref() {
            None | Some("kicad") => Ok(Box::new(official(models, err)?)),
            Some(zapsourcing::SOURCE) => ours(&parts_library_dir().ok_or_else(|| CliError::no_cache())?),
            Some(other) => Err(CliError::library_unknown(other.to_owned())),
        };
    };
    let path = env.cwd.join(folder);
    let tree = LibraryFolder::open(&path).map_err(|e| CliError::at(&path, e))?;
    if from.source.as_deref().is_none_or(|s| s == zapsourcing::SOURCE)
        && ZapLibrary::is_one(&Folder(tree.clone()))
    {
        return ours(&path);
    }
    let is_name = |source: &str| {
        !source.is_empty()
            && source
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            && !source.starts_with(|c: char| c.is_ascii_digit())
            && !matches!(source, "std" | "project" | "kicad" | zapsourcing::SOURCE)
    };
    if let Some(source) = from.source.as_ref().filter(|s| !is_name(s)) {
        return Err(CliError::library_name(source.to_owned()));
    }
    let (source, licence) = (from.source.as_deref(), from.licence.as_deref());
    let library = KicadLibrary::folder(source, licence, Box::new(Folder(tree)));
    Ok(Box::new(library.map_err(|e| CliError::library(e))?))
}

/// The official libraries without their models, if they were fetched.
pub(crate) fn here(err: &mut dyn Write) -> Result<Option<KicadLibrary>, CliError> {
    let cache = cache()?;
    for of in &OFFICIAL[..2] {
        if repository(&cache, of, false, err)?.is_none() {
            return Ok(None);
        }
    }
    official(false, err).map(Some)
}

/// `zap library fetch`: the official libraries, for work without a network.
pub fn fetch(args: &LibraryFetchArgs, out: &mut dyn Write, err: &mut dyn Write) -> Result<u8, CliError> {
    let library = official(args.models, err)?;
    let count = |kind| library.entries().iter().filter(|e| e.kind == kind).count();
    let models = if library.models.is_some() {
        "with"
    } else {
        "without"
    };
    write_all(
        out,
        &format!(
            "KiCad libraries {OFFICIAL_RELEASE}: {} parts, {} land patterns, {models} 3D models\n",
            count(Kind::Part),
            count(Kind::Package)
        ),
    )?;
    Ok(0)
}

/// `zap library search`.
pub fn search(
    args: &LibrarySearchArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let library = open(&args.from, false, env, err)?;
    let found = library.search(&args.words.join(" "), args.limit);
    for entry in &found {
        let on = match entry.package.as_str() {
            "" => String::new(),
            package => format!("\n    on {package}"),
        };
        write_all(
            out,
            &format!(
                "{} ({})\n    {}{on}\n",
                entry.id,
                entry.kind.name(),
                entry.description
            ),
        )?;
        if args.from.from.is_none()
            && library.name() == zapsourcing::SOURCE
            && let Some(component) = zapsourcing::in_std(entry)
        {
            write_all(
                out,
                &format!("    std has it, checked by hand: use {component}\n"),
            )?;
        }
    }
    if found.is_empty() {
        write_all(err, "nothing has all of these words\n")?;
    }
    Ok(u8::from(found.is_empty()))
}

/// Whether a file is written: what is new, and, where somebody asks for an update, what differs. The manifest is the project's.
fn is_written(file: &AdoptedFile, updates: bool) -> bool {
    match file.change {
        Change::New | Change::Raised => true,
        Change::Same => false,
        Change::Kept => updates && file.path != MANIFEST,
    }
}

/// Writes what is new into the package.
fn write(package: &Path, adopted: &Adopted, updates: bool) -> Result<(), CliError> {
    for file in &adopted.files {
        if !is_written(file, updates) {
            continue;
        }
        let path = package.join(&file.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| CliError::at(parent, e))?;
        }
        fs::write(&path, &file.data).map_err(|e| CliError::at(&path, e))?;
    }
    Ok(())
}

fn told(source: &str, adopted: &Adopted, updates: bool) -> String {
    let mut text = String::new();
    for file in &adopted.files {
        let word = match file.change {
            Change::New => "wrote",
            Change::Raised => "checked now",
            Change::Same => continue,
            Change::Kept if is_written(file, updates) => "replaced",
            Change::Kept => "left as it is (it was changed since)",
        };
        text.push_str(&format!("{word} {LIBRARY_DIR}/{source}/{}\n", file.path));
    }
    for m in &adopted.mismatches {
        text.push_str(&format!("does not fit: {m}\n"));
    }
    for loss in &adopted.losses {
        text.push_str(&format!("not carried over: {}\n", loss.message));
    }
    let status = match (adopted.is_compared, adopted.mismatches.is_empty()) {
        (true, true) => {
            "checked: every pin has a pad and every pad a pin. Nobody has compared it with the datasheet"
        }
        (true, false) => "imported: its pins and pads do not fit, and a release does not take it",
        (false, _) => "imported: there was nothing to compare it with, and a release does not take it",
    };
    text.push_str(&format!(
        "status {status}\nuse {source}::{}::{}\n",
        zap_io::kicad::library::file_name(&adopted.name),
        adopted.name
    ));
    text
}

/// `zap library add`: a part with its land pattern as modules of the project.
pub fn add(
    args: &LibraryAddArgs,
    env: &Env,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, CliError> {
    let project = project::open(env, args.project.as_deref())?;
    let today = crate::date::today().ok_or_else(|| CliError::library_date())?;
    let library = open(&args.from, args.models, env, err)?;
    let source = library.name().to_owned();
    let package = project.dir.join(LIBRARY_DIR).join(&source);
    let manifest = project.dir.join(MANIFEST);
    let text = fs::read_to_string(&manifest).map_err(|e| CliError::at(&manifest, e))?;
    // Before anything is written: a name that is taken stops it.
    let depending = depending(&text, &source).map_err(|why| CliError::library_manifest(why))?;
    // A download of one part needs no name.
    let ids = match args.ids[..] {
        [] => {
            let parts = library.entries().iter().filter(|e| e.kind == Kind::Part);
            let all = parts.map(|e| e.id.clone()).collect::<Vec<_>>();
            let all = match all.is_empty() {
                true => library.entries().iter().map(|e| e.id.clone()).collect(),
                false => all,
            };
            if all.len() != 1 {
                let there = match all.is_empty() {
                    true => "there is no part or land pattern in a format that is read".to_owned(),
                    false => format!("name one of {}", all.join(", ")),
                };
                write_all(err, &format!("error: {there}\n"))?;
                return Ok(1);
            }
            all
        }
        _ => args.ids.clone(),
    };
    let mut is_unknown = false;
    for id in ids.iter().filter(|id| named(library.entries(), id).is_err()) {
        is_unknown = true;
        let near = library.search(&id.replace(':', " "), 5);
        let near: Vec<&str> = near.iter().map(|e| e.id.as_str()).collect();
        let hint = match near.is_empty() {
            true => "try `zap library search`".to_owned(),
            false => format!("did you mean {}", near.join(", ")),
        };
        write_all(err, &format!("error: no single part is called `{id}`; {hint}\n"))?;
    }
    if is_unknown {
        return Ok(1);
    }
    // A folder somebody names is taken as it is, and so is a part the project has already.
    if args.from.from.is_none() && source == zapsourcing::SOURCE && !args.update {
        let entries = ids.iter().filter_map(|id| named(library.entries(), id).ok());
        let in_std: Vec<_> = entries
            .filter_map(|e| Some((&e.id, zapsourcing::in_std(e)?)))
            .collect();
        for (id, component) in &in_std {
            write_all(
                err,
                &format!("error: std has `{id}`, checked by hand: `use {component}`\n"),
            )?;
        }
        if !in_std.is_empty() {
            return Ok(1);
        }
    }
    let fetch = |id: &str| Ok((library.fetch(id)?, library.licence().to_owned()));
    // Several ids are one step: what cannot be read stops all of them.
    let all = adopted(&package, &source, fetch, &ids, today)?;
    for (adopted, _) in &all {
        write(&package, adopted, args.update)?;
    }
    for (adopted, missing) in &all {
        for what in missing {
            write_all(out, &format!("not found: {what}\n"))?;
        }
        write_all(out, &told(&source, adopted, args.update))?;
    }
    if let Some(text) = depending {
        fs::write(&manifest, text).map_err(|e| CliError::at(&manifest, e))?;
        write_all(out, &format!("wrote {MANIFEST}: `{source}` is a dependency\n"))?;
    }
    let update = DepsUpdateArgs {
        names: vec![source],
        project: Some(project.dir.clone()),
    };
    deps::update(&update, env, out, err)
}

/// What [`add_here`] wrote or would write.
pub(crate) struct Added {
    /// Project-relative, without the manifest.
    pub files: Vec<String>,
    /// The entry the manifest gets for the library, where it had none.
    pub dependency: Option<String>,
}

/// `zap library add` for the editor, from the libraries on this machine; without `writes` it only says what it would write.
pub(crate) fn add_here(
    dir: &Path,
    libraries: &dyn Libraries,
    source: &str,
    id: &str,
    writes: bool,
) -> Result<Added, CliError> {
    let today = crate::date::today().ok_or_else(|| CliError::library_date())?;
    let manifest = dir.join(MANIFEST);
    let text = fs::read_to_string(&manifest).map_err(|e| CliError::at(&manifest, e))?;
    let depending = depending(&text, source).map_err(|why| CliError::library_manifest(why))?;
    let package = dir.join(LIBRARY_DIR).join(source);
    let fetch = |id: &str| libraries.fetch(source, id);
    let all = adopted(&package, source, fetch, &[id.to_owned()], today)?;
    let files = all.iter().flat_map(|(adopted, _)| &adopted.files);
    let added = Added {
        files: files
            .filter(|f| matches!(f.change, Change::New | Change::Raised))
            .map(|f| format!("{LIBRARY_DIR}/{source}/{}", f.path))
            .collect(),
        dependency: depending
            .is_some()
            .then(|| format!("{{ path = \"{LIBRARY_DIR}/{source}\" }}")),
    };
    if writes {
        for (adopted, _) in &all {
            write(&package, adopted, false)?;
        }
        if let Some(text) = depending {
            fs::write(&manifest, text).map_err(|e| CliError::at(&manifest, e))?;
        }
    }
    Ok(added)
}

/// The parts `ids` as files of the package, each with what its files name and the library does not have. Nothing is
/// written.
fn adopted(
    package: &Path,
    source: &str,
    fetch: impl Fn(&str) -> Result<(Files, String), LibraryError>,
    ids: &[String],
    today: Date,
) -> Result<Vec<(Adopted, Vec<String>)>, CliError> {
    // Several ids are one step: what cannot be read stops all of them.
    let mut made: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut all = Vec::new();
    for id in ids {
        let (files, licence) = fetch(id).map_err(|e| CliError::library(e))?;
        let request = Request {
            source,
            licence: &licence,
            today,
        };
        let existing = |path: &str| {
            let path = VPath::new(path).ok()?;
            let made = made.get(path.as_str()).cloned();
            made.or_else(|| fs::read(package.join(path.as_str())).ok())
        };
        let adopted = adopt(&request, &files, &existing).map_err(|e| CliError::kicad(id.clone(), e))?;
        if let Some(taken) = adopted.taken.first().cloned() {
            return Err(CliError::library_taken(taken.path, taken.by, taken.id));
        }
        for file in adopted
            .files
            .iter()
            .filter(|f| matches!(f.change, Change::New | Change::Raised))
        {
            made.insert(file.path.clone(), file.data.clone());
        }
        all.push((adopted, files.missing));
    }
    Ok(all)
}
