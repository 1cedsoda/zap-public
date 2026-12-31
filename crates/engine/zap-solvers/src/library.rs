//! The library port (`docs/21-pro.typ`, "Libraries from outside"): an adapter searches a library of parts and hands over
//! the files of one of them, as the library has them. What becomes of the files is `zap_build::library`'s business.
//! Adapters that read a disk or go to a network live outside the pure core.
//!
//! Every source we know has a record of its terms ([`Terms::of`]), so that nothing fetches what it may not.

use std::sync::Arc;
use zap_base::world::ContentHash;

#[cfg(test)]
mod tests;

/// Whether a program may fetch from a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Allowed,
    /// The terms forbid it: a person downloads the files, and Zap reads those.
    Forbidden,
    /// Nobody could read the terms: treated as [`Access::Forbidden`].
    Unknown,
}

/// What a source asks of those who use it, and when somebody last read that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Terms {
    /// The source as `provenance` names it.
    pub source: &'static str,
    pub title: &'static str,
    /// The licence of the files, as an SPDX name where there is one.
    pub licence: &'static str,
    /// Where the terms stand.
    pub url: &'static str,
    pub access: Access,
    pub note: &'static str,
    /// `YYYY-MM-DD`.
    pub checked: &'static str,
}

/// The sources somebody has looked at.
pub const SOURCES: &[Terms] = &[
    Terms {
        source: "kicad",
        title: "KiCad libraries",
        licence: "CC-BY-SA-4.0 WITH KiCad-libraries-exception",
        url: "https://www.kicad.org/libraries/license/",
        access: Access::Allowed,
        note: "a design made with them is free; the parts themselves, passed on as a collection, keep the licence and the attribution",
        checked: "2026-12-28",
    },
    Terms {
        source: "zapsourcing",
        title: "ZapSourcing, our own library of parts",
        licence: "as each part states it",
        url: "https://github.com/1cedsoda/zap",
        access: Access::Allowed,
        note: "`zs library` writes it on this machine; much of it rests on datasheets and distributors whose terms forbid passing it on",
        checked: "2026-12-29",
    },
    Terms {
        source: "snapmagic",
        title: "SnapMagic Search (SnapEDA)",
        licence: "CC-BY-SA-4.0 with Design Exception 1.0",
        url: "https://www.snapeda.com/about/terms/",
        access: Access::Forbidden,
        note: "no automated means without written permission, no aggregating of files",
        checked: "2026-12-28",
    },
    Terms {
        source: "ultralibrarian",
        title: "Ultra Librarian",
        licence: "unknown",
        url: "https://www.ultralibrarian.com/legal",
        access: Access::Forbidden,
        note: "no robot or other automated means",
        checked: "2026-12-28",
    },
    Terms {
        source: "easyeda",
        title: "EasyEDA and LCSC",
        licence: "unknown",
        url: "https://easyeda.com/page/legal",
        access: Access::Unknown,
        note: "the page answers programs with 403; files of its official library say that they are for circuits designed in EasyEDA, so ask before you use one here",
        checked: "2026-12-28",
    },
];

impl Terms {
    pub fn of(source: &str) -> Option<&'static Terms> {
        SOURCES.iter().find(|t| t.source == source)
    }
}

/// What a library has under one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A symbol with its pins, and the land pattern it names.
    Part,
    /// A land pattern alone.
    Package,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Part => "part",
            Kind::Package => "package",
        }
    }
}

/// One line of the index of a library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    /// `Regulator_Linear:AP2112K-3.3`.
    pub id: String,
    pub description: String,
    pub keywords: String,
    /// The id of the land pattern that a part names; empty without one.
    pub package: String,
    /// What the library writes beside it on a sheet (`10k`, or the name of the part).
    pub value: String,
    /// The pads that its pins name; the numbered pads of a land pattern.
    pub pins: u32,
}

/// A file as the library has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryFile {
    /// Its path in the library.
    pub path: String,
    pub url: String,
    /// Of the file as it came, which `data` is made from.
    pub hash: String,
    pub data: Vec<u8>,
}

impl LibraryFile {
    /// `sha256:` and the hash, as `provenance` has it.
    pub fn checksum(data: &[u8]) -> String {
        format!("sha256:{}", ContentHash::of(data))
    }
}

/// The files of one part or land pattern.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    /// The part as Zap source already, where the library has it so: its module, and behind it the files that names, all by
    /// their path in a package. Then there is nothing else here.
    pub modules: Vec<LibraryFile>,
    /// The symbol by its id, and behind it those it extends, the nearest first.
    pub symbols: Vec<(String, LibraryFile)>,
    /// The land pattern by its id.
    pub package: Option<(String, LibraryFile)>,
    /// The 3D model that the land pattern names.
    pub model: Option<LibraryFile>,
    /// What the files name and the library does not have, or does not have here.
    pub missing: Vec<String>,
    /// What the library has and these files do not, because they are made from files of another program.
    pub left_out: Vec<String>,
    /// The licence as it comes with the library, to be kept with the files.
    pub licence: Option<LibraryFile>,
}

impl Files {
    /// Whether they are those of a part and not of a land pattern alone.
    pub fn is_part(&self) -> bool {
        !(self.symbols.is_empty() && self.modules.is_empty())
    }
}
/// What the libraries on this machine have, by the name of the library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here {
    pub shelves: Vec<(String, Arc<[Entry]>)>,
    /// Those that could be here and are not.
    pub missing: Vec<String>,
}

/// The libraries on this machine, for a search that waits for nothing: it fetches none.
pub trait Libraries: std::fmt::Debug + Send + Sync {
    fn here(&self) -> Arc<Here>;
    /// The files of the part or land pattern `id` of the library `source`, and the licence they are under.
    ///
    /// # Errors
    /// The library is not here, does not have it, or cannot be read.
    fn fetch(&self, source: &str, id: &str) -> Result<(Files, String), LibraryError>;
}
/// Why a library could not answer.
#[inception::error]
pub enum LibraryError {
    #[code("library.unknown_part")]
    #[description("The library has nothing of this name.")]
    UnknownPart {
        id: String,
        /// Names that are like it, for people.
        close: String,
    },
    #[code("library.unreadable")]
    #[description("The library could not be read.")]
    Unreadable { path: String, reason: String },
    #[code("library.in_std")]
    #[description("The standard library has this part, checked by hand.")]
    InStd { id: String, component: String },
}

/// A library of parts (the port of `docs/11-architecture.typ`).
pub trait LibrarySource {
    /// The source as `provenance` names it.
    fn name(&self) -> &str;
    /// The licence of its files.
    fn licence(&self) -> &str;
    /// The terms it is used under; `None` for files somebody has on disk.
    fn terms(&self) -> Option<&'static Terms>;
    /// Everything it has, by kind and id.
    fn entries(&self) -> &[Entry];
    /// What fits the words, the best first.
    fn search(&self, query: &str, limit: usize) -> Vec<&Entry> {
        search(self.entries(), query, limit)
    }
    fn fetch(&self, id: &str) -> Result<Files, LibraryError>;
}

/// How well `word` fits an entry that is bought as `number`: in its name or number before its keywords and those before its
/// description. `None`: not at all.
fn fit(entry: &[String; 3], number: &str, word: &str) -> Option<u32> {
    let [name, keywords, description] = entry;
    let own = name.rsplit(':').next().unwrap_or(name);
    if own == word || number == word {
        return Some(100);
    }
    if own.starts_with(word) || number.starts_with(word) {
        return Some(60);
    }
    if name.contains(word) {
        return Some(30);
    }
    if keywords.split_whitespace().any(|k| k == word) {
        return Some(20);
    }
    if keywords.contains(word) {
        return Some(10);
    }
    description.contains(word).then_some(5)
}

/// How well `words` fit an entry that is bought as `number`; `None` where it lacks one of them, in any case of letters.
/// Without words everything fits alike.
pub fn fits(entry: &Entry, number: &str, words: &str) -> Option<u32> {
    let keywords = format!("{} {} {number}", entry.keywords, entry.value);
    let texts = [&entry.id, &keywords, &entry.description].map(|t| t.to_lowercase());
    let number = number.to_lowercase();
    words
        .split_whitespace()
        .map(|w| fit(&texts, &number, &w.to_lowercase()))
        .sum()
}
/// The entries that have every word of `query`, in any case of letters: the best first, then parts before packages, then
/// the shorter name.
pub fn search<'e>(entries: &'e [Entry], query: &str, limit: usize) -> Vec<&'e Entry> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u32, &Entry)> = Vec::new();
    for entry in entries {
        let fits = fits(entry, "", query);
        if let Some(fits) = fits {
            found.push((fits, entry));
        }
    }
    found.sort_by_key(|(fits, e)| (std::cmp::Reverse(*fits), e.kind, e.id.len(), &e.id));
    found.into_iter().take(limit).map(|(_, e)| e).collect()
}

/// The entry called `id`, whole or, where only one is, by the part behind the colon.
pub fn named<'e>(entries: &'e [Entry], id: &str) -> Result<&'e Entry, LibraryError> {
    if let Some(exact) = entries.iter().find(|e| e.id == id) {
        return Ok(exact);
    }
    let own = |e: &Entry| e.id.rsplit(':').next().unwrap_or(&e.id).to_owned();
    let mut same = entries
        .iter()
        .filter(|e| own(e).eq_ignore_ascii_case(id) || e.id.eq_ignore_ascii_case(id));
    if let (Some(one), None) = (same.next(), same.next()) {
        return Ok(one);
    }
    let words = id.replace(':', " ");
    let close: Vec<&str> = search(entries, &words, 5).iter().map(|e| e.id.as_str()).collect();
    Err(LibraryError::unknown_part(id.to_owned(), close.join(", ")))
}
