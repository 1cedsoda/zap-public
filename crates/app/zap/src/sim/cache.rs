//! Simulation results on disk, one JSON file per [`zap_solvers::sim::key`]. A cache, not a record: any file
//! may be missing, unreadable or deleted at any time and is computed again.

use std::path::{Path, PathBuf};
use std::time::Duration;

use zap_solvers::sim::{EngineId, Request, Response, SimError, Simulator, key};

use crate::engine::store;

#[cfg(test)]
mod tests;

/// The results kept; storing one more deletes the oldest.
pub const MAX_RESULTS: usize = 512;

/// A simulator that asks `inner` only for requests it has no result of. Failures are not kept.
#[derive(Debug)]
pub struct Cached<S> {
    inner: S,
    dir: PathBuf,
    limit: usize,
}

impl<S: Simulator> Cached<S> {
    pub fn new(inner: S, dir: &Path) -> Cached<S> {
        Cached {
            inner,
            dir: dir.to_path_buf(),
            limit: MAX_RESULTS,
        }
    }

    /// Keeps at most `limit` results.
    pub fn with_limit(self, limit: usize) -> Cached<S> {
        Cached { limit, ..self }
    }
}

impl<S: Simulator> Simulator for Cached<S> {
    fn engine(&self) -> Result<EngineId, SimError> {
        self.inner.engine()
    }

    fn simulate(&self, request: &Request, timeout: Duration) -> Result<Response, SimError> {
        request.validate()?;
        let engine = self.inner.engine()?;
        let file = self.dir.join(format!("{}.json", key(&engine, request)?));
        if let Some(response) = read(&file).filter(|r| r.engine == engine) {
            return Ok(response);
        }
        let response = self.inner.simulate(request, timeout)?;
        if let Ok(bytes) = serde_json::to_vec(&response) {
            store::keep(&file, &bytes, self.limit);
        }
        Ok(response)
    }
}

fn read(file: &Path) -> Option<Response> {
    let bytes = store::read(file)?;
    Response::from_json(serde_json::from_slice(&bytes).ok()?).ok()
}
