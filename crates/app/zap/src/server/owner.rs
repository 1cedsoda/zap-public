//! Who writes `zap.lock` (docs 20, "One lock writer"): the one process that holds the advisory lock on `.zap/lock`. The
//! editor server takes it when it starts and keeps it, a command takes it while it writes. The system gives it back when
//! a process ends, however it ends.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

/// Below the project's directory.
const FILE: &str = ".zap/lock";

/// The right to write the project's `zap.lock`, while it lives.
#[derive(Clone, Debug)]
pub struct LockOwner {
    _file: Arc<File>,
}

/// What this process holds: the system counts per opened file, so a second one here would wait for the first.
static HELD: Mutex<BTreeMap<PathBuf, Weak<File>>> = Mutex::new(BTreeMap::new());

/// Becomes the owner for the project in `dir`; `None` when another process still is after `wait`.
pub fn own(dir: &Path, wait: Duration) -> io::Result<Option<LockOwner>> {
    let dir = dir.canonicalize()?;
    let path = dir.join(FILE);
    let deadline = Instant::now() + wait;
    loop {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(file) = held.get(&dir).and_then(Weak::upgrade) {
            return Ok(Some(LockOwner { _file: file }));
        }
        // It gives nobody rights, so it may be in the project; but a link there must not lead to another file.
        super::keep_out_of_git(&dir)?;
        if path.is_symlink() {
            return Err(io::Error::other(format!("{} is a link", path.display())));
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)?;
        match file.try_lock() {
            Ok(()) => {
                let file = Arc::new(file);
                held.insert(dir, Arc::downgrade(&file));
                return Ok(Some(LockOwner { _file: file }));
            }
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) => {}
        }
        drop(held);
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
