//! What libraries are on this machine, for searches: KiCad's in the user's cache, where `zap library fetch` puts them, and
//! the parts of ZapSourcing, which `zs library` writes. Nothing here goes to the network.
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use zap_base::world::{CommitId, GitUrl};
use zap_build::library::kicad::{Index, KicadLibrary, OFFICIAL, OFFICIAL_RELEASE, Pinned, Tree};
use zap_build::library::zapsourcing::{self, ZapLibrary};
use zap_fs::{LibraryFolder, LibraryRepository, library_cache_dir, parts_library_dir};
use zap_solvers::library::{Entry, Files, Here, Libraries, LibraryError, LibrarySource as _, named};

use crate::cli::library::{Folder, Repository};

/// When the index of KiCad's library and that of ZapSourcing were written; `None` where there is none.
type Written = [Option<SystemTime>; 2];
/// What the cache of this user has.
#[derive(Debug, Default)]
pub struct KeptLibraries {
    /// As read from the file of that time: a fetch in another process shows at the next search.
    read: Mutex<Option<(Written, Arc<Here>)>>,
}

/// The file of the index.
pub fn index_file() -> Option<PathBuf> {
    Some(library_cache_dir()?.join(format!("kicad-{OFFICIAL_RELEASE}.index")))
}

impl KeptLibraries {
    pub fn new() -> Arc<KeptLibraries> {
        Arc::new(KeptLibraries::default())
    }
}

/// The parts of ZapSourcing on this machine.
fn ours() -> Option<Vec<Entry>> {
    let index = parts_library_dir()?.join(zapsourcing::INDEX);
    let mut entries = zapsourcing::entries(&fs::read_to_string(index).ok()?).ok()?;
    // The parts view shows those of std already.
    entries.retain(|e| zapsourcing::in_std(e).is_none());
    Some(entries)
}

impl Libraries for KeptLibraries {
    fn here(&self) -> Arc<Here> {
        let changed = |file: Option<PathBuf>| fs::metadata(file?).and_then(|m| m.modified()).ok();
        let now = [
            changed(index_file()),
            changed(parts_library_dir().map(|dir| dir.join(zapsourcing::INDEX))),
        ];
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((at, here)) = &*read
            && *at == now
        {
            return Arc::clone(here);
        }
        let mut here = Here::default();
        // What we have ourselves comes first: it has limits, KiCad's library has none.
        if let Some(entries) = ours() {
            here.shelves
                .push((zapsourcing::SOURCE.to_owned(), entries.into()));
        }
        let kicad = index_file().and_then(|file| fs::read_to_string(file).ok());
        match kicad.and_then(|text| Index::from_text(&text)) {
            Some(index) => here.shelves.push(("kicad".to_owned(), index.entries().into())),
            None => here.missing.push("kicad".to_owned()),
        }
        let here = Arc::new(here);
        *read = Some((now, Arc::clone(&here)));
        here
    }

    fn fetch(&self, source: &str, id: &str) -> Result<(Files, String), LibraryError> {
        if source == zapsourcing::SOURCE {
            let missing = |why: String| LibraryError::unreadable(source.to_owned(), why);
            let dir = parts_library_dir().ok_or_else(|| missing("this user has no home".to_owned()))?;
            let tree =
                LibraryFolder::open(&dir).map_err(|e| missing(format!("{e}: `zs library` writes it")))?;
            let library = ZapLibrary::open(Box::new(Folder(tree)))?;
            let entry = named(library.entries(), id)?;
            if let Some(component) = zapsourcing::in_std(entry) {
                return Err(LibraryError::in_std(entry.id.clone(), component));
            }
            return Ok((library.fetch(id)?, library.licence().to_owned()));
        }
        let library = kept(source)?;
        Ok((library.fetch(id)?, library.licence().to_owned()))
    }
}

/// The library `source` as it is on this machine; nothing is fetched.
pub(crate) fn kept(source: &str) -> Result<KicadLibrary, LibraryError> {
    let unreadable = |why: String| LibraryError::unreadable(source.to_owned(), why);
    if source != "kicad" {
        return Err(unreadable("there is no library of this name".to_owned()));
    }
    let cache = library_cache_dir().ok_or_else(|| unreadable("this user has no cache".to_owned()))?;
    let [of_symbols, of_footprints, of_models] = &OFFICIAL;
    let kept = |of: &Pinned| -> Result<Option<Box<dyn Tree>>, LibraryError> {
        let url = GitUrl::parse(of.url).map_err(|e| unreadable(e.to_string()))?;
        let commit = CommitId::new(of.commit.to_owned());
        let kept = LibraryRepository::kept(&cache, of.name, &url, &commit);
        let kept = kept.map_err(|e| unreadable(e.to_string()))?;
        Ok(kept.map(|k| Box::new(Repository(k)) as Box<dyn Tree>))
    };
    let missing = || unreadable("it is not on this machine: `zap library fetch` gets it".to_owned());
    let index = index_file().and_then(|file| fs::read_to_string(file).ok());
    let index = index
        .and_then(|text| Index::from_text(&text))
        .ok_or_else(missing)?;
    Ok(KicadLibrary::official(
        kept(of_symbols)?.ok_or_else(missing)?,
        kept(of_footprints)?.ok_or_else(missing)?,
        kept(of_models)?,
        index,
    ))
}
