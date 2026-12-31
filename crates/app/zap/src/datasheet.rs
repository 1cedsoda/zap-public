//! Datasheets on this machine, and what can be said of a part that was drafted from one: the checks of
//! [`zap_build::datasheet`] against the pages, the build of the component alone, and the symbol of KiCad's library where it
//! was fetched. The command line and MCP share it.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_build::datasheet::check::{Document, Finding, Level, Report, Symbol, check};
use zap_build::datasheet::facts::{Draft, drafts, pads};
use zap_build::library::kicad::KicadLibrary;
use zap_build::library::{Request, adopt};
use zap_build::{Build, BuildOptions, Checks};
use zap_lang::project::ProjectWorld;
use zap_solvers::library::{Kind, LibrarySource as _};

pub mod pdf;
pub mod view;

use pdf::PdfDocument;

/// The PDFs people gave to Zap, by checksum: beside the packages in the cache of the user, never in a project, because
/// most makers do not allow to pass their datasheets on.
pub fn store() -> Option<PathBuf> {
    Some(zap_fs::package_cache_dir()?.parent()?.join("datasheets"))
}

/// The kept PDF with this SHA-256.
///
/// # Errors
/// What to do about it.
pub fn kept(hash: &str) -> Result<PdfDocument, String> {
    let hash = hash.trim_start_matches("sha256:").to_ascii_lowercase();
    let is_hash = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    let missing = || {
        format!("no datasheet with the SHA-256 `{hash}` is kept here: `zap datasheet add <file or address>`")
    };
    if !is_hash {
        return Err(missing());
    }
    let path = store().ok_or_else(missing)?.join(format!("{hash}.pdf"));
    let data = fs::read(path).map_err(|_| missing())?;
    let document = PdfDocument::read(data)?;
    // Somebody may have changed the file.
    if document.hash() == hash {
        Ok(document)
    } else {
        Err(missing())
    }
}

/// The draft of the component `name` in `text`.
pub fn draft(text: &str, name: &str) -> Option<Draft> {
    let all = drafts(zap_base::diag::FileId(0), text);
    all.into_iter().find(|d| d.component == name)
}

const PROBE: &str = "src/zap_datasheet_probe.zap";

/// The errors of a build of nothing but the component `name` of the file `source` in `world`: pins without a pad, pads the
/// package does not have, values of the wrong kind.
///
/// # Errors
/// Why there is no such build.
pub fn built(
    mut world: ProjectWorld<MemoryWorld>,
    mut options: BuildOptions,
    source: &str,
    name: &str,
) -> Result<Vec<Finding>, String> {
    let module = source.strip_prefix("src/").unwrap_or(source);
    let module = module.strip_suffix(".zap").unwrap_or(module).replace('/', "::");
    let probe = format!(
        "use project::{module}::{name}\n\nmodule ZapDatasheetProbe() {{\n  let part = {name}()\n}}\n"
    );
    let path = VPath::new(PROBE).map_err(|e| e.to_string())?;
    world
        .base_mut()
        .set_file(Root::Project, path.clone(), probe.into_bytes())
        .map_err(|e| e.to_string())?;
    let world = Arc::new(world);
    let root = world.resolve(&Root::Project, &path).map_err(|e| e.to_string())?;
    // The root of a project is what its manifest names, whichever file is opened.
    options.module = Some((PROBE.to_owned(), "ZapDatasheetProbe".to_owned()));
    let build = Build::new(Arc::<ProjectWorld<MemoryWorld>>::clone(&world), root, options);
    let of = |file| {
        world
            .path(file)
            .is_some_and(|p| [source, PROBE].contains(&p.path.as_str()))
    };
    let analysis = build.analysis(Checks::Footprints);
    // Nothing is connected to the part here. A pad that nobody names is an error in a draft: the package or the map is wrong,
    // or a pin of the datasheet was left out.
    let is_wrong = |d: &&zap_base::diag::Diagnostic| match d.code.as_str() {
        "connect.unmatched" => false,
        "package.pad_unnamed" => true,
        _ => d.is_error(),
    };
    let errors = analysis
        .diagnostics
        .iter()
        .filter(is_wrong)
        .filter(|d| of(d.span.file));
    let finding = |d: &zap_base::diag::Diagnostic| Finding {
        level: Level::Error,
        check: "build",
        fact: None,
        message: format!("{} [{}]", d.message, d.code.as_str()),
    };
    Ok(errors.map(finding).collect())
}

/// The part's symbol in KiCad's library: the one with the longest name that the part's number begins with.
pub fn symbol(library: &KicadLibrary, draft: &Draft) -> Option<Symbol> {
    let plain = |text: &str| {
        let kept = text.chars().filter(|c| c.is_ascii_alphanumeric());
        kept.collect::<String>().to_ascii_uppercase()
    };
    let mpn = plain(&draft.mpn);
    let name = |id: &str| plain(id.rsplit(':').next().unwrap_or(id));
    let parts = library.entries().iter().filter(|e| e.kind == Kind::Part);
    let fitting = parts.filter(|e| {
        let name = name(&e.id);
        name.len() >= 4 && name.bytes().any(|b| b.is_ascii_digit()) && mpn.starts_with(&name)
    });
    let entry = fitting.max_by_key(|e| name(&e.id).len())?;
    let files = library.fetch(&entry.id).ok()?;
    let request = Request {
        source: library.name(),
        licence: library.licence(),
        today: zap_base::world::Date::parse("2000-01-01").ok()?,
    };
    let adopted = adopt(&request, &files, &|_| None).ok()?;
    let mut texts = adopted
        .files
        .iter()
        .filter_map(|f| std::str::from_utf8(&f.data).ok());
    let pins = texts.find_map(|text| Some(pads(text)).filter(|p| !p.is_empty()))?;
    Some(Symbol {
        from: format!("KiCad's `{}`", entry.id),
        pins,
    })
}

/// All that can be said of `draft` without a person. `built` are the findings of [`built`].
pub fn judge(draft: &Draft, document: &PdfDocument, symbol: Option<&Symbol>, built: Vec<Finding>) -> Report {
    let mut report = check(draft, document, symbol);
    report.findings.extend(built);
    report.findings.sort_by_key(|f| (f.level, f.fact));
    report
}
