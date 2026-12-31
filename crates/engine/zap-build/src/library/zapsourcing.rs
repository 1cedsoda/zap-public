//! Parts from ZapSourcing: a folder that `zs library` wrote, with every part as Zap source already (`docs/parts/22-designer.typ`).
//! Its `index.json` is all that a search reads; a module is read when somebody takes the part.

use std::sync::OnceLock;

use serde::Deserialize;
use zap_lang::project::stdlib::EMBEDDED;
use zap_solvers::library::{Entry, Files, Kind, LibraryError, LibraryFile, LibrarySource, Terms, named};

use super::kicad::Tree;

/// The source as `provenance` names it, and the name of the package.
pub const SOURCE: &str = "zapsourcing";
pub const INDEX: &str = "index.json";
/// The form of the index that this reads.
const FORMAT: u32 = 1;

#[derive(Debug, Deserialize)]
struct Listed {
    file: String,
    mpn: String,
    manufacturer: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    keywords: String,
    #[serde(default)]
    package: String,
    #[serde(default)]
    pads: u32,
}

#[derive(Debug, Deserialize)]
struct Index {
    format: u32,
    parts: Vec<Listed>,
}

/// What `text`, an index, lists: each part with the path of its module.
fn read(text: &str) -> Result<(Vec<Entry>, Vec<String>), String> {
    let index: Index = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if index.format != FORMAT {
        return Err(format!(
            "it has the form {}, this program reads {FORMAT}",
            index.format
        ));
    }
    let parts = index.parts.into_iter();
    Ok(parts
        .map(|p| {
            let entry = Entry {
                kind: Kind::Part,
                id: format!("{}:{}", p.manufacturer, p.mpn),
                description: p.description,
                keywords: p.keywords,
                package: p.package,
                value: p.mpn,
                pins: p.pads,
            };
            (entry, p.file)
        })
        .unzip())
}

/// A part of `std::parts`: its component, maker and number.
struct Checked {
    component: String,
    manufacturer: String,
    mpn: String,
}

/// The parts of `std::parts`, read off its source once.
fn checked() -> &'static [Checked] {
    static PARTS: OnceLock<Vec<Checked>> = OnceLock::new();
    PARTS.get_or_init(|| {
        let text = EMBEDDED.iter().find(|(file, _)| *file == "parts.zap");
        let mut parts: Vec<Checked> = Vec::new();
        for line in text.map_or("", |(_, text)| text).lines() {
            let value = |field: &str| {
                line.trim()
                    .strip_prefix(field)?
                    .split('"')
                    .nth(1)
                    .map(str::to_owned)
            };
            if let Some(rest) = line.strip_prefix("component ") {
                let end = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
                parts.push(Checked {
                    component: rest.get(..end).unwrap_or(rest).to_owned(),
                    manufacturer: String::new(),
                    mpn: String::new(),
                });
            }
            let Some(part) = parts.last_mut() else { continue };
            if let Some(manufacturer) = value("manufacturer: ") {
                part.manufacturer = manufacturer;
            }
            if let Some(mpn) = value("mpn: ") {
                part.mpn = mpn;
            }
        }
        parts
    })
}

/// The component of std that is the part of an entry, `std::parts::Ap2112k33`. Somebody has read that one against its
/// datasheet, so the library does not offer a second one.
///
/// A maker is told by the first word of its name: "Winbond Elec" is "Winbond", while TECH PUBLIC sells its own regulator
/// under the number of Diodes Incorporated.
pub fn in_std(entry: &Entry) -> Option<String> {
    let maker = entry.id.strip_suffix(&entry.value)?;
    let first = |name: &str| {
        let word = name.split(|c: char| !c.is_alphanumeric() && c != '-').next();
        word.unwrap_or(name).to_lowercase()
    };
    let same = |c: &&Checked| c.mpn == entry.value && first(&c.manufacturer) == first(maker);
    let found = checked().iter().find(same)?;
    Some(format!("std::parts::{}", found.component))
}
/// The entries of an index alone, for a search.
pub fn entries(text: &str) -> Result<Vec<Entry>, String> {
    read(text).map(|(entries, _)| entries)
}

/// A folder of ZapSourcing.
#[derive(Debug)]
pub struct ZapLibrary {
    tree: Box<dyn Tree>,
    entries: Vec<Entry>,
    /// The module of each entry.
    modules: Vec<String>,
}

impl ZapLibrary {
    /// Whether the folder is one of ZapSourcing.
    pub fn is_one(tree: &dyn Tree) -> bool {
        tree.paths().iter().any(|p| p == INDEX)
    }

    pub fn open(tree: Box<dyn Tree>) -> Result<ZapLibrary, LibraryError> {
        let failed = |e| LibraryError::unreadable(INDEX.to_owned(), e);
        let text = tree.read(INDEX).map_err(failed)?;
        let (entries, modules) = read(&String::from_utf8_lossy(&text)).map_err(failed)?;
        Ok(ZapLibrary {
            tree,
            entries,
            modules,
        })
    }

    fn file(&self, path: &str) -> Result<LibraryFile, LibraryError> {
        let data = self.tree.read(path);
        let data = data.map_err(|e| LibraryError::unreadable(path.to_owned(), e))?;
        Ok(LibraryFile {
            path: path.to_owned(),
            url: String::new(),
            hash: LibraryFile::checksum(&data),
            data,
        })
    }
}

/// The files of the package that a module names: other modules of it by `use ./x::X`, models by `step("/models/x.step")`.
fn named_by(text: &str) -> Vec<String> {
    let modules = text.lines().filter_map(|l| {
        let (module, _) = l.trim().strip_prefix("use ./")?.split_once("::")?;
        Some(format!("src/{module}.zap"))
    });
    let models = text.split("step(\"/").skip(1);
    let models = models.filter_map(|rest| rest.split_once('"').map(|(path, _)| path.to_owned()));
    modules.chain(models).collect()
}

impl LibrarySource for ZapLibrary {
    fn name(&self) -> &str {
        SOURCE
    }

    fn licence(&self) -> &str {
        Terms::of(SOURCE).map_or("unknown", |t| t.licence)
    }

    fn terms(&self) -> Option<&'static Terms> {
        Terms::of(SOURCE)
    }

    fn entries(&self) -> &[Entry] {
        &self.entries
    }

    fn fetch(&self, id: &str) -> Result<Files, LibraryError> {
        let entry = named(&self.entries, id)?;
        let at = self.entries.iter().position(|e| e.id == entry.id);
        let module = at.and_then(|at| self.modules.get(at));
        let module = module.ok_or_else(|| LibraryError::unknown_part(id.to_owned(), String::new()))?;
        let mut modules: Vec<LibraryFile> = Vec::new();
        let mut next = vec![module.clone()];
        while let Some(path) = next.pop() {
            if modules.iter().any(|m| m.path == path) {
                continue;
            }
            let file = self.file(&path)?;
            if path.ends_with(".zap") {
                next.extend(named_by(&String::from_utf8_lossy(&file.data)));
            }
            modules.push(file);
        }
        Ok(Files {
            modules,
            ..Files::default()
        })
    }
}
