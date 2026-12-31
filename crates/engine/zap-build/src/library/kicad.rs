//! Libraries in KiCad's format, or in one that is translated into it: folders `<Lib>.kicad_symdir` or files `<Lib>.kicad_sym` with symbols, `<Lib>.pretty` with
//! footprints, `<Lib>.3dshapes` with models. Where the files lie, on a disk or in a Git repository at one commit, is a
//! [`Tree`]'s business.
//!
//! The official libraries (<https://gitlab.com/kicad/libraries>) are three repositories; [`OFFICIAL`] pins the release
//! that Zap reads. They are fetched by the user's Zap and never part of a Zap binary.

use std::collections::BTreeMap;

use super::translated::Translated;
use zap_io::kicad::library::{listed, model, parent};
use zap_solvers::library::{Entry, Files, Kind, LibraryError, LibraryFile, LibrarySource, Terms, named};

/// A repository of the official libraries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub name: &'static str,
    pub url: &'static str,
    pub tag: &'static str,
    /// The commit of the tag. A tag that moved is not followed.
    pub commit: &'static str,
}

impl Pinned {
    /// The page of a file at the pinned commit.
    fn page(&self) -> String {
        format!("{}/-/blob/{}/", self.url.trim_end_matches(".git"), self.commit)
    }
}

/// The release of the official libraries that Zap reads.
pub const OFFICIAL_RELEASE: &str = "10.0.9";
/// Symbols, footprints and 3D models. The last one is large (500 MB) and only read where somebody asked for it.
pub const OFFICIAL: [Pinned; 3] = [
    Pinned {
        name: "kicad-symbols",
        url: "https://gitlab.com/kicad/libraries/kicad-symbols.git",
        tag: OFFICIAL_RELEASE,
        commit: "63659d9742145fe38f5a04081971d3ca3944c313",
    },
    Pinned {
        name: "kicad-footprints",
        url: "https://gitlab.com/kicad/libraries/kicad-footprints.git",
        tag: OFFICIAL_RELEASE,
        commit: "eccfd9e53926f0d28096f0b80a9e49ecb21f19f5",
    },
    Pinned {
        name: "kicad-packages3D",
        url: "https://gitlab.com/kicad/libraries/kicad-packages3D.git",
        tag: OFFICIAL_RELEASE,
        commit: "706ebf838bc436fbfd8ff19ad9da44e89574bc11",
    },
];

/// Files by path, `/` between the names, that do not change while they are read.
pub trait Tree: std::fmt::Debug {
    fn paths(&self) -> Vec<String>;
    /// # Errors
    /// Why the file cannot be read.
    fn read(&self, path: &str) -> Result<Vec<u8>, String>;
    /// The path of the file that `path` is made from, where it is no file itself.
    fn from(&self, _path: &str) -> Option<String> {
        None
    }
    /// What a file that is made from another lacks of it, a sentence each.
    fn left_out(&self, _path: &str) -> Vec<String> {
        Vec::new()
    }
}

/// A tree and the address of its files.
#[derive(Debug)]
pub struct Shelf {
    pub tree: Box<dyn Tree>,
    /// What comes before a path in the address of a file.
    pub page: String,
}

impl Shelf {
    pub fn official(which: &Pinned, tree: Box<dyn Tree>) -> Shelf {
        Shelf {
            tree,
            page: which.page(),
        }
    }
}

/// Where each entry of an index lies.
type Paths = BTreeMap<(Kind, String), String>;

/// What a library has. Making it reads every file, so it is kept beside a library that does not change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    entries: Vec<Entry>,
    paths: Paths,
}

const INDEX_VERSION: &str = "zap library index 2";

impl Index {
    /// Reads the symbols of one tree and the footprints of another, which may be the same.
    ///
    /// # Errors
    /// Why a file cannot be read.
    pub fn of(symbols: &dyn Tree, footprints: &dyn Tree) -> Result<Index, LibraryError> {
        let mut index = Index::default();
        let mut extended: Vec<(usize, String)> = Vec::new();
        let read = |tree: &dyn Tree, path: &str| {
            let data = tree.read(path);
            let data = data.map_err(|e| LibraryError::unreadable(path.to_owned(), e))?;
            Ok::<_, LibraryError>(String::from_utf8_lossy(&data).into_owned())
        };
        for path in symbols.paths() {
            if let Some(library) = library_of(&path, ".kicad_sym", ".kicad_symdir") {
                for symbol in listed(&read(symbols, &path)?).into_iter().filter(|s| !s.power) {
                    let entry = Entry {
                        kind: Kind::Part,
                        id: format!("{library}:{}", symbol.name),
                        description: symbol.description,
                        keywords: symbol.keywords,
                        package: symbol.footprint,
                        value: symbol.value,
                        pins: symbol.pins,
                    };
                    if !symbol.extends.is_empty() {
                        extended.push((index.entries.len(), format!("{library}:{}", symbol.extends)));
                    }
                    index.add(entry, &path);
                }
            }
        }
        // Those that extend another have its pins; one that is extended extends none.
        let known = index.entries.iter().map(|e| (e.id.clone(), e.pins));
        let known: BTreeMap<String, u32> = known.collect();
        for (at, of) in extended {
            if let (Some(entry), Some(pins)) = (index.entries.get_mut(at), known.get(&of)) {
                entry.pins = *pins;
            }
        }
        for path in footprints.paths() {
            if let Some(library) = library_of(&path, ".kicad_mod", ".pretty") {
                for footprint in listed(&read(footprints, &path)?) {
                    // The file has the name; the text in it may be that of an older one.
                    let entry = Entry {
                        kind: Kind::Package,
                        id: format!("{library}:{}", stem(&path)),
                        description: footprint.description,
                        keywords: footprint.keywords,
                        package: String::new(),
                        value: String::new(),
                        pins: footprint.pins,
                    };
                    index.add(entry, &path);
                }
            }
        }
        Ok(index)
    }

    fn add(&mut self, entry: Entry, path: &str) {
        self.paths.insert((entry.kind, entry.id.clone()), path.to_owned());
        self.entries.push(entry);
    }

    /// The land patterns, without those that are another one with more or less solder (`SOT-L`, `SOT-M` beside `SOT`).
    fn packages(&self) -> Vec<&Entry> {
        let all = || self.entries.iter().filter(|e| e.kind == Kind::Package);
        let is_variant = |id: &str| {
            let base = ["-L", "-M", "-N"].iter().find_map(|end| id.strip_suffix(end));
            base.is_some_and(|base| all().any(|e| e.id == base))
        };
        all().filter(|e| !is_variant(&e.id)).collect()
    }

    /// Gives the only land pattern to the only part: a download often has them without a word about each other.
    fn pair(&mut self) {
        let [only] = self.packages()[..] else { return };
        let only = only.id.clone();
        let parts = self.entries.iter_mut().filter(|e| e.kind == Kind::Part);
        if let [part] = &mut parts.collect::<Vec<_>>()[..] {
            part.package = only;
        }
    }
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// One line for each entry.
    pub fn to_text(&self) -> String {
        let mut out = format!("{INDEX_VERSION}\n");
        for e in &self.entries {
            let path = self.paths.get(&(e.kind, e.id.clone())).map_or("", String::as_str);
            let pins = e.pins.to_string();
            let fields = [
                e.kind.name(),
                &e.id,
                path,
                &e.package,
                &e.value,
                &pins,
                &e.keywords,
                &e.description,
            ];
            let fields = fields.map(|f| f.replace(['\t', '\n', '\r'], " "));
            out.push_str(&fields.join("\t"));
            out.push('\n');
        }
        out
    }

    /// `None` for a text of another version.
    pub fn from_text(text: &str) -> Option<Index> {
        let mut lines = text.lines();
        if lines.next()? != INDEX_VERSION {
            return None;
        }
        let mut index = Index::default();
        for line in lines {
            let mut fields = line.split('\t');
            let mut next = || fields.next().map(str::to_owned);
            let kind = match next()?.as_str() {
                "part" => Kind::Part,
                "package" => Kind::Package,
                _ => return None,
            };
            let (id, path, package, value) = (next()?, next()?, next()?, next()?);
            let pins = next()?.parse().ok()?;
            let (keywords, description) = (next()?, next()?);
            let entry = Entry {
                kind,
                id,
                description,
                keywords,
                package,
                value,
                pins,
            };
            index.add(entry, &path);
        }
        Some(index)
    }
}

/// Whose files these are, by what they say. A website that passes on the files of another is the source.
fn recognised(tree: &Translated) -> &'static str {
    if tree.is_easyeda() {
        return "easyeda";
    }
    let says = |word: &str| {
        let texts = tree.paths().into_iter().filter(|p| {
            // A library of many parts in one file is somebody's collection, though a part of it came from a website.
            if tree.from(p).is_some() && !tree.is_one_part() {
                return false;
            }
            let name = name_of(p);
            name.ends_with(".kicad_sym") || name.ends_with(".kicad_mod") || name == "how-to-import.htm"
        });
        let word = word.as_bytes();
        texts
            .filter_map(|path| tree.read(&path).ok())
            .any(|text| text.windows(word.len()).any(|w| w.eq_ignore_ascii_case(word)))
    };
    if says("snapeda") {
        "snapmagic"
    } else if says("ultra librarian") {
        "ultralibrarian"
    } else {
        "local"
    }
}
fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_step(path: &str) -> bool {
    let end = path.rsplit_once('.').map_or("", |(_, end)| end);
    end.eq_ignore_ascii_case("step") || end.eq_ignore_ascii_case("stp")
}
fn stem(path: &str) -> &str {
    let name = name_of(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// The library a file with the ending `file` belongs to: the folder with the ending `folder` it lies in, else its own name
/// for symbols and that of its folder for footprints.
fn library_of(path: &str, file: &str, folder: &str) -> Option<String> {
    path.strip_suffix(file)?;
    let around = path.rsplit('/').nth(1).unwrap_or("");
    Some(match around.strip_suffix(folder) {
        Some(library) => library.to_owned(),
        None if file == ".kicad_sym" => stem(path).to_owned(),
        None if around.is_empty() => "footprints".to_owned(),
        None => around.to_owned(),
    })
}

/// A library in KiCad's format.
#[derive(Debug)]
pub struct KicadLibrary {
    pub source: String,
    pub licence: String,
    pub terms: Option<&'static Terms>,
    pub symbols: Shelf,
    /// `None`: they lie with the symbols.
    pub footprints: Option<Shelf>,
    /// `None`: they lie with the symbols, or, where the footprints have a shelf of their own, are not here.
    pub models: Option<Shelf>,
    pub index: Index,
}

impl KicadLibrary {
    /// The official libraries.
    pub fn official(
        symbols: Box<dyn Tree>,
        footprints: Box<dyn Tree>,
        models: Option<Box<dyn Tree>>,
        index: Index,
    ) -> KicadLibrary {
        let [of_symbols, of_footprints, of_models] = &OFFICIAL;
        let terms = Terms::of("kicad");
        KicadLibrary {
            source: "kicad".to_owned(),
            licence: terms.map_or("", |t| t.licence).to_owned(),
            terms,
            symbols: Shelf::official(of_symbols, symbols),
            footprints: Some(Shelf::official(of_footprints, footprints)),
            models: models.map(|tree| Shelf::official(of_models, tree)),
            index,
        }
    }

    /// Files somebody has: from a website, or a library of their own. The files of EasyEDA and the libraries of Altium are
    /// read as well. What is not given is the source as the files show it, and its licence.
    pub fn folder(
        source: Option<&str>,
        licence: Option<&str>,
        tree: Box<dyn Tree>,
    ) -> Result<KicadLibrary, LibraryError> {
        let tree = Translated::of(tree).map_err(|(path, e)| LibraryError::unreadable(path, e))?;
        let source = source.unwrap_or_else(|| recognised(&tree));
        let mut index = Index::of(&tree, &tree)?;
        index.pair();
        let terms = Terms::of(source);
        let licence = licence.or(terms.map(|t| t.licence)).unwrap_or("unknown");
        Ok(KicadLibrary {
            source: source.to_owned(),
            licence: licence.to_owned(),
            terms,
            symbols: Shelf {
                tree: Box::new(tree),
                page: String::new(),
            },
            footprints: None,
            models: None,
            index,
        })
    }

    fn footprints(&self) -> &Shelf {
        self.footprints.as_ref().unwrap_or(&self.symbols)
    }

    fn file(&self, shelf: &Shelf, path: &str) -> Result<LibraryFile, LibraryError> {
        let read = |path: &str| {
            let data = shelf.tree.read(path);
            data.map_err(|e| LibraryError::unreadable(path.to_owned(), e))
        };
        let data = read(path)?;
        let from = shelf.tree.from(path);
        let hash = match &from {
            Some(from) => LibraryFile::checksum(&read(from)?),
            None => LibraryFile::checksum(&data),
        };
        let from = from.as_deref().unwrap_or(path);
        Ok(LibraryFile {
            path: path.to_owned(),
            url: format!("{}{}", shelf.page, from.replace(' ', "%20")),
            hash,
            data,
        })
    }

    fn path(&self, kind: Kind, id: &str) -> Option<&String> {
        self.index.paths.get(&(kind, id.to_owned()))
    }

    /// The symbol `id` and those it extends.
    fn symbols(&self, id: &str) -> Result<Vec<(String, LibraryFile)>, LibraryError> {
        let mut out: Vec<(String, LibraryFile)> = Vec::new();
        let mut next = Some(id.to_owned());
        while let Some(id) = next.take() {
            if out.iter().any(|(seen, _)| *seen == id) {
                return Err(LibraryError::unreadable(id, "it extends itself".to_owned()));
            }
            let path = self.path(Kind::Part, &id);
            let path = path.ok_or_else(|| LibraryError::unknown_part(id.clone(), String::new()))?;
            let file = self.file(&self.symbols, path)?;
            let (library, name) = id.split_once(':').unwrap_or(("", &id));
            let of = parent(&String::from_utf8_lossy(&file.data), name);
            let of = of.map_err(|e| LibraryError::unreadable(path.clone(), e.to_string()))?;
            next = of.map(|name| format!("{library}:{name}"));
            out.push((id, file));
        }
        Ok(out)
    }

    /// The model a footprint names: a STEP file of that name, also where the footprint names its VRML twin.
    fn model(
        &self,
        footprint: &LibraryFile,
        missing: &mut Vec<String>,
    ) -> Result<Option<LibraryFile>, LibraryError> {
        let named = model(&String::from_utf8_lossy(&footprint.data));
        let Some(named) =
            named.map_err(|e| LibraryError::unreadable(footprint.path.clone(), e.to_string()))?
        else {
            // A download has the model beside the land pattern, which does not name it.
            let paths = self.symbols.tree.paths();
            let steps: Vec<&String> = paths.iter().filter(|p| is_step(p)).collect();
            return match steps[..] {
                [only] if self.footprints.is_none() && self.index.packages().len() == 1 => {
                    self.file(&self.symbols, only).map(Some)
                }
                _ => Ok(None),
            };
        };
        let shelf = match (&self.models, &self.footprints) {
            (Some(shelf), _) => shelf,
            (None, None) => &self.symbols,
            (None, Some(_)) => {
                missing.push(format!(
                    "the 3D model {} (its library is not here)",
                    name_of(&named)
                ));
                return Ok(None);
            }
        };
        // `${KICAD10_3DMODEL_DIR}/Package_SO.3dshapes/SOIC-8.wrl`: the folder and the name count.
        let named = named.replace('\\', "/");
        let folder = named.rsplit('/').nth(1).unwrap_or("");
        let is_it = |path: &String| is_step(path) && stem(path) == stem(&named);
        let all: Vec<String> = shelf.tree.paths().into_iter().filter(is_it).collect();
        let beside = all.iter().find(|p| p.rsplit('/').nth(1) == Some(folder));
        match beside.or(all.first()) {
            Some(path) => Ok(Some(self.file(shelf, path)?)),
            None => {
                missing.push(format!("the 3D model {}", name_of(&named)));
                Ok(None)
            }
        }
    }
}

impl LibrarySource for KicadLibrary {
    fn name(&self) -> &str {
        &self.source
    }

    fn licence(&self) -> &str {
        &self.licence
    }

    fn terms(&self) -> Option<&'static Terms> {
        self.terms
    }

    fn entries(&self) -> &[Entry] {
        &self.index.entries
    }

    fn fetch(&self, id: &str) -> Result<Files, LibraryError> {
        let entry = named(&self.index.entries, id)?;
        let mut files = Files::default();
        let package = match entry.kind {
            Kind::Part => {
                files.symbols = self.symbols(&entry.id)?;
                &entry.package
            }
            Kind::Package => &entry.id,
        };
        if !package.is_empty() {
            // A file from a website names its footprint without a library.
            let footprints = || self.index.entries.iter().filter(|e| e.kind == Kind::Package);
            let known = footprints().find(|e| e.id == *package);
            let known = known
                .or_else(|| footprints().find(|e| e.id.rsplit(':').next() == package.rsplit(':').next()));
            match known.and_then(|e| Some((e.id.clone(), self.path(Kind::Package, &e.id)?))) {
                Some((id, path)) => files.package = Some((id, self.file(self.footprints(), path)?)),
                None => files.missing.push(format!("the footprint {package}")),
            }
        }
        if package.is_empty() && self.footprints.is_none() {
            let there: Vec<String> = self
                .index
                .packages()
                .iter()
                .map(|e| format!("`{}`", e.id))
                .collect();
            if !there.is_empty() {
                let there = there.join(", ");
                files.missing.push(format!(
                    "the land pattern: the symbol names none. There are {there}: add one too, for `package: Custom(..)`"
                ));
            }
        }
        if let Some((_, footprint)) = &files.package {
            files.model = self.model(footprint, &mut files.missing)?;
        }
        for (_, file) in &files.symbols {
            files.left_out.extend(self.symbols.tree.left_out(&file.path));
        }
        if let Some((_, file)) = &files.package {
            files.left_out.extend(self.footprints().tree.left_out(&file.path));
        }
        let licences = self.symbols.tree.paths();
        let is_licence = |p: &&String| {
            let name = name_of(p).to_ascii_lowercase();
            matches!(name.as_str(), "license.md" | "license" | "license.txt")
        };
        let licence = licences.iter().filter(is_licence).min_by_key(|p| p.len());
        files.licence = licence.map(|path| self.file(&self.symbols, path)).transpose()?;
        Ok(files)
    }
}
