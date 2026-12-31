//! The file system behind the [`Disk`] port.

use std::fs;
use std::path::{Path, PathBuf};

use zap_base::world::{Disk, EntryKind, WorldError};

use crate::io_error;

/// The file system of this machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OsDisk;

fn kind_of(kind: fs::FileType) -> EntryKind {
    if kind.is_dir() {
        EntryKind::Directory
    } else if kind.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    }
}

impl Disk for OsDisk {
    fn canonical(&self, path: &Path) -> Result<PathBuf, WorldError> {
        fs::canonicalize(path).map_err(|e| io_error(path.display().to_string(), e))
    }

    fn kind(&self, path: &Path) -> Option<EntryKind> {
        fs::metadata(path).ok().map(|m| kind_of(m.file_type()))
    }

    fn list(&self, dir: &Path) -> Result<Vec<(String, EntryKind)>, WorldError> {
        let at = |e| io_error(dir.display().to_string(), e);
        let mut entries = Vec::new();
        for entry in fs::read_dir(dir).map_err(at)? {
            let entry = entry.map_err(at)?;
            // An entry that went away since the listing is not there.
            if let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) {
                entries.push((name, kind_of(kind)));
            }
        }
        entries.sort();
        Ok(entries)
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>, WorldError> {
        fs::read(path).map_err(|e| io_error(path.display().to_string(), e))
    }
}
