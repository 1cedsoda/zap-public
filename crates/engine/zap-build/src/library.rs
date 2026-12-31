//! Parts from outside: what a [`LibrarySource`](zap_solvers::library::LibrarySource) hands over, as a package of the
//! project in `lib/<source>/` (`docs/21-pro.typ`, "Libraries from outside").
//!
//! The package is an ordinary path dependency: its modules can be read, changed and compared, `zap.lock/packages.toml` has
//! its hash, and a component of the project goes before one of it (`Context.libraries`). It keeps the licence of the
//! library beside the modules, and every module says where it comes from.
//!
//! ```text
//! [kicad]   KiCad's folders of symbols, footprints and models, from anywhere   KicadLibrary::new(..)
//! [zapsourcing]  parts that are Zap source already, from ZapSourcing      ZapLibrary::open(..)
//! [adopt]   the files of one part as modules, beside those already there       adopt(&Request, &files, &existing)
//! ```

pub mod kicad;
mod translated;
pub mod zapsourcing;

use zap_base::world::{Date, MANIFEST};
use zap_io::kicad::library::{self as modules, Land, Module, Origin};
use zap_io::kicad::names::{ident, string};
use zap_io::kicad::{KicadError, Loss};
use zap_solvers::library::{Files, LibraryFile};
use zap_syntax::format::{FormatOptions, format_with};

#[cfg(test)]
mod tests;

/// Where the packages of outside parts lie in a project.
pub const LIBRARY_DIR: &str = "lib";
/// The licence of a library in its package.
const LICENCE_FILE: &str = "LICENSE.md";

/// Who asks for a part, and when.
#[derive(Clone, Debug)]
pub struct Request<'r> {
    /// The source as `provenance` names it, which is also the name of the package.
    pub source: &'r str,
    pub licence: &'r str,
    pub today: Date,
}

/// What becomes of a file of the package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    New,
    /// It is there as it would be written now.
    Same,
    /// It was taken over before; now its pins and pads are compared too.
    Raised,
    /// Somebody changed it since, or the library did: it stays as it is.
    Kept,
}

#[derive(Clone, Debug)]
pub struct AdoptedFile {
    /// Relative to the package.
    pub path: String,
    pub data: Vec<u8>,
    pub change: Change,
}

/// A part or a land pattern as modules.
#[derive(Clone, Debug)]
pub struct Adopted {
    /// The name to import: of the component, or of the `package` module where there is no part.
    pub name: String,
    pub files: Vec<AdoptedFile>,
    pub losses: Vec<Loss>,
    /// What does not fit together between pins and pads; empty where they were compared and fit.
    pub mismatches: Vec<String>,
    /// Whether there were both, a symbol and a land pattern, to compare.
    pub is_compared: bool,
    /// Files that belong to another part already: the package must not be written.
    pub taken: Vec<Taken>,
}

/// A file that another part has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub path: String,
    /// The id that the module there states.
    pub by: String,
    pub id: String,
}
/// The files of a package by path.
pub type Existing<'e> = &'e dyn Fn(&str) -> Option<Vec<u8>>;

/// The text without what says when it was taken over, how far it was checked and which file it came in: the same land pattern
/// comes in a file of its own for every part that uses it.
fn undated(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines().map(str::trim) {
        let mut words = line.split_whitespace();
        while let Some(word) = words.next() {
            match word {
                "fetched:" | "status:" | "hash:" | "url:" => drop(words.next()),
                // The formatter decides where lines end.
                _ => out.push_str(word),
            }
        }
    }
    out
}

/// The string behind `field: ` where a module states one.
fn stated<'t>(text: &'t str, field: &str) -> Option<&'t str> {
    let (_, rest) = text.split_once(&format!("{field}: \""))?;
    rest.split_once('"').map(|(value, _)| value)
}

/// Whether two modules under one name are two parts: the same number is sold by several makers, and a library may name its
/// parts by the number alone.
fn is_of_another_maker(there: &str, text: &str) -> bool {
    match (stated(there, "manufacturer"), stated(text, "manufacturer")) {
        (Some(a), Some(b)) => a != b,
        _ => false,
    }
}
struct Package<'p> {
    request: &'p Request<'p>,
    existing: Existing<'p>,
    files: Vec<AdoptedFile>,
    losses: Vec<Loss>,
    taken: Vec<Taken>,
}

impl Package<'_> {
    fn origin(&self, id: &str, file: &LibraryFile) -> Origin {
        Origin {
            source: self.request.source.to_owned(),
            id: id.to_owned(),
            url: file.url.clone(),
            licence: self.request.licence.to_owned(),
            fetched: self.request.today,
            hash: file.hash.clone(),
        }
    }

    /// `name` for the definition `id`, or a longer one where another definition has it.
    fn name(&self, name: String, id: &str) -> String {
        let is_free = |name: &str| {
            let there = (self.existing)(&format!("src/{}.zap", modules::file_name(name)));
            there.is_none_or(|text| String::from_utf8_lossy(&text).contains(&format!("id: {},", string(id))))
        };
        match id.split_once(':') {
            Some((library, _)) if !is_free(&name) => modules::type_name(&format!(
                "{}_{}",
                ident(library, false),
                name.trim_start_matches('_')
            )),
            _ => name,
        }
    }

    fn there(&self, name: &str) -> Option<String> {
        let data = (self.existing)(&format!("src/{}.zap", modules::file_name(name)))?;
        Some(String::from_utf8_lossy(&data).into_owned())
    }

    /// The name of the land pattern of a part that is not here yet: `X_Package`, or `X_2_Package` where another shape has it.
    /// One that a person changed since is no other shape.
    fn land_name(
        &self,
        name: String,
        module: impl Fn(&str) -> Result<Module, KicadError>,
    ) -> Result<String, KicadError> {
        let stem = name.trim_end_matches("_Package").to_owned();
        let mut candidate = name;
        for n in 2_u32.. {
            let Some(there) = self.there(&candidate) else {
                break;
            };
            let text = module(&candidate)?.text;
            let text = format_with(&text, &FormatOptions::default()).unwrap_or(text);
            if undated(&there) == undated(&text) || stated(&there, "hash") == stated(&text, "hash") {
                break;
            }
            candidate = format!("{stem}_{n}_Package");
        }
        Ok(candidate)
    }
    fn module(&mut self, module: Module) {
        let text = format_with(&module.text, &FormatOptions::default()).unwrap_or(module.text);
        self.losses.extend(module.losses);
        self.written(format!("src/{}.zap", modules::file_name(&module.name)), text);
    }

    /// A module as text, formatted.
    fn written(&mut self, path: String, text: String) {
        let there = (self.existing)(&path).map(|t| String::from_utf8_lossy(&t).into_owned());
        if let Some((by, id)) = there
            .as_deref()
            .and_then(|t| Some((stated(t, "id")?, stated(&text, "id")?)))
            && by != id
        {
            self.taken.push(Taken {
                path: path.clone(),
                by: by.to_owned(),
                id: id.to_owned(),
            });
        }
        let change = match there {
            None => Change::New,
            Some(there) if undated(&there) != undated(&text) => Change::Kept,
            Some(there) if there.contains("status: imported") && text.contains("status: checked") => {
                Change::Raised
            }
            Some(_) => Change::Same,
        };
        self.files.push(AdoptedFile {
            path,
            data: text.into_bytes(),
            change,
        });
    }

    fn plain(&mut self, path: String, data: Vec<u8>) {
        let change = match (self.existing)(&path) {
            None => Change::New,
            Some(there) if there == data => Change::Same,
            Some(_) => Change::Kept,
        };
        self.files.push(AdoptedFile { path, data, change });
    }
}

fn text(file: &LibraryFile) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(&file.data)
}

/// The name behind the last colon.
fn own(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// The manifest of the package, where it has none.
fn manifest(package: &mut Package<'_>) {
    let request = package.request;
    let manifest = format!(
        "# Parts from the library \"{}\", taken over by `zap library add`. Licence: {}.\n[package]\nname = \"{}\"\nkind = \"library\"\n",
        request.source, request.licence, request.source
    );
    if (package.existing)(MANIFEST).is_none() {
        package.plain(MANIFEST.to_owned(), manifest.into_bytes());
    }
}

/// A part that is Zap source already: its files go where they were.
fn adopt_modules(mut package: Package<'_>, files: &[LibraryFile]) -> Adopted {
    let first = files.first().map(text).unwrap_or_default();
    let name = first
        .lines()
        .find_map(|l| l.strip_prefix("component ")?.split_once('('))
        .map_or_else(String::new, |(name, _)| name.trim().to_owned());
    let is_compared = first.contains("status: checked");
    for file in files {
        if file.path.ends_with(".zap") {
            package.written(file.path.clone(), text(file).into_owned());
        } else {
            package.plain(file.path.clone(), file.data.clone());
        }
    }
    manifest(&mut package);
    Adopted {
        name,
        files: package.files,
        losses: package.losses,
        mismatches: Vec::new(),
        is_compared,
        taken: package.taken,
    }
}
/// The files of a part or land pattern as modules of the package, beside what `existing` has of it.
pub fn adopt(request: &Request<'_>, files: &Files, existing: Existing<'_>) -> Result<Adopted, KicadError> {
    let left_out = files.left_out.iter();
    let mut package = Package {
        request,
        existing,
        files: Vec::new(),
        losses: left_out
            .map(|what| Loss::new("library.left_out", what.clone()))
            .collect(),
        taken: Vec::new(),
    };
    if !files.modules.is_empty() {
        return Ok(adopt_modules(package, &files.modules));
    }
    let model = files.model.as_ref().map(|m| {
        let name = m.path.rsplit('/').next().unwrap_or(&m.path);
        (format!("models/{name}"), m)
    });
    let model_path = model.as_ref().map(|(path, _)| format!("/{path}"));
    let mut land = match &files.package {
        Some((id, file)) => {
            let (footprint, _) = modules::footprint(&text(file))?;
            let name = package.name(format!("{}_Package", modules::type_name(id)), id);
            Some((id, file, footprint, name))
        }
        None => None,
    };
    let mut component = None;
    if let Some((id, file)) = files.symbols.first() {
        let texts: Vec<_> = files
            .symbols
            .iter()
            .map(|(id, file)| (own(id), text(file)))
            .collect();
        let texts: Vec<(&str, &str)> = texts.iter().map(|(name, text)| (*name, &**text)).collect();
        let origin = package.origin(id, file);
        let mut name = package.name(modules::type_name(id), id);
        let first = modules::part(&name, &texts, &origin, None)?.text;
        let maker = stated(&first, "manufacturer").filter(|m| !m.is_empty());
        if let (Some(there), Some(maker)) = (package.there(&name), maker)
            && is_of_another_maker(&there, &first)
        {
            name = modules::type_name(&format!(
                "{}_{}",
                name.trim_start_matches('_'),
                ident(maker, false)
            ));
        }
        if let Some((id, file, _, land_name)) = &mut land {
            let stem = land_name.trim_end_matches("_Package").to_owned();
            let named = package.there(&name).and_then(|there| {
                let (_, rest) = there.split_once("Custom(")?;
                rest.split_once("()").map(|(land, _)| land.to_owned())
            });
            *land_name = match named {
                // A part that is here keeps the land pattern it has.
                Some(there) if there.starts_with(&stem) => there,
                Some(_) => std::mem::take(land_name),
                None => {
                    let origin = package.origin(id, file);
                    let text = text(file);
                    package.land_name(std::mem::take(land_name), |name| {
                        modules::package(name, &text, &origin, model_path.as_deref(), true)
                    })?
                }
            };
        }
        let on = land
            .as_ref()
            .map(|(_, _, footprint, name)| Land { name, footprint });
        component = Some(modules::part(&name, &texts, &origin, on)?);
    }
    let is_compared = component.is_some() && land.is_some();
    let mismatches = component.as_ref().map_or_else(Vec::new, |c| c.mismatches.clone());
    let name = match (&component, &land) {
        (Some(part), _) => part.name.clone(),
        (None, Some((_, _, _, name))) => name.clone(),
        (None, None) => String::new(),
    };
    if let Some((id, file, _, name)) = &land {
        let origin = package.origin(id, file);
        let is_checked = is_compared && mismatches.is_empty();
        let module = modules::package(name, &text(file), &origin, model_path.as_deref(), is_checked)?;
        let is_used = module.text.contains("body(step(");
        package.module(module);
        if let Some((path, model)) = model.filter(|_| is_used) {
            package.plain(path, model.data.clone());
        }
    }
    if let Some(module) = component {
        package.module(module);
    }
    if let Some(licence) = &files.licence {
        package.plain(LICENCE_FILE.to_owned(), licence.data.clone());
    }
    manifest(&mut package);
    Ok(Adopted {
        name,
        files: package.files,
        losses: package.losses,
        mismatches,
        is_compared,
        taken: package.taken,
    })
}

/// `manifest`, the text of a `zap.toml`, with the package of `source` among its dependencies. `None` when it is there
/// already.
///
/// # Errors
/// What stands in the way: the text is no TOML, or the name belongs to something else.
pub fn depending(manifest: &str, source: &str) -> Result<Option<String>, String> {
    let mut document: toml_edit::DocumentMut = manifest.parse().map_err(|e| format!("{e}"))?;
    let path = format!("{LIBRARY_DIR}/{source}");
    let table = document.entry("dependencies").or_insert_with(toml_edit::table);
    let table = table.as_table_like_mut().ok_or("`dependencies` is no table")?;
    if let Some(there) = table.get(source) {
        let is_it = there
            .as_table_like()
            .and_then(|t| t.get("path"))
            .and_then(|p| p.as_str());
        return match is_it.map(|p| p.trim_start_matches("./").trim_end_matches('/')) {
            Some(p) if p == path => Ok(None),
            _ => Err(format!("`{source}` under `[dependencies]` is something else")),
        };
    }
    let mut entry = toml_edit::InlineTable::new();
    entry.insert("path", path.into());
    table.insert(source, toml_edit::value(entry));
    Ok(Some(document.to_string()))
}
