//! The files of the project's directory that are no sources (`zap_session::editor` calls them documents):
//! which there are, and the text of one someone opened.

use std::fs;
use std::path::Path;

use zap_base::world::MANIFEST;
use zap_lang::project::discover;
use zap_session::editor::DocumentChange;

use crate::server::confined::Confined;

/// More documents than this are not listed: a directory of generated data is for a file manager.
pub const MAX_LISTED: usize = 10_000;

/// The documents under `dir`, in path order. What cannot be read is left out.
pub fn list(dir: &Path) -> Vec<DocumentChange> {
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The documents in the directory `prefix` (relative, empty for the project's) at `dir`.
pub(super) fn walk(dir: &Path, prefix: &str, out: &mut Vec<DocumentChange>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_LISTED {
            return;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str().filter(|n| !n.contains('\\')) else {
            continue;
        };
        let relative = if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        // Links are not followed: one may lead out of the project.
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            if discover::lists_dir(name, || path.join(MANIFEST).is_file()) {
                walk(&path, &relative, out);
            }
        } else if meta.is_file() && discover::is_document(&relative) {
            out.push(DocumentChange {
                path: relative,
                bytes: Some(meta.len()),
            });
        }
    }
}

/// The text of the document at `path` of the project in `dir`, or why it cannot be shown.
pub fn read(dir: &Path, path: &str) -> Result<String, String> {
    let read = Confined::open(dir)
        .and_then(|dir| dir.read(path))
        .map_err(|e| e.to_string())?;
    read.ok_or_else(|| "there is no such file".to_owned())
}

/// A STEP file that a question names may be this large; a detailed enclosure is tens of megabytes.
pub const MAX_MODEL_BYTES: u64 = 64 * 1024 * 1024;

/// The content of the document at `path`, of at most `limit` bytes, or why it cannot be read.
pub fn bytes(dir: &Path, path: &str, limit: u64) -> Result<Vec<u8>, String> {
    let read = Confined::open(dir)
        .and_then(|dir| dir.read_bytes(path, limit))
        .map_err(|e| e.to_string())?;
    read.ok_or_else(|| "there is no such file".to_owned())
}
