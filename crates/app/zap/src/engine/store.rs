//! Results on disk, in the project's state (`crate::server::state`): they are believed, so none come with a repository.
//! One file per cache key. A cache, not a record: any file may be missing, damaged or deleted at
//! any time and is computed again.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// The directory of the results of one kind of engine for a project; `None` where there is no place for them.
pub fn dir(project: &Path, kind: &str) -> Option<std::path::PathBuf> {
    crate::server::state::make(project)
        .ok()
        .map(|state| state.join("cache").join(kind))
}

pub fn read(file: &Path) -> Option<Vec<u8>> {
    fs::read(file).ok()
}

/// Keeps `bytes` in `file` and deletes the oldest files beside it beyond `limit`. A result that cannot be kept is
/// still a result, so a failure is not reported.
pub fn keep(file: &Path, bytes: &[u8], limit: usize) {
    if write(file, bytes).is_ok()
        && let Some(dir) = file.parent()
    {
        trim(dir, limit);
    }
}

/// Writes beside the file and renames, so another process never reads half a result.
fn write(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let partial = file.with_extension(format!("{}-{unique}.partial", std::process::id()));
    fs::write(&partial, bytes)?;
    fs::rename(&partial, file)
}

fn trim(dir: &Path, limit: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(limit);
    for (_, path) in files.iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}
