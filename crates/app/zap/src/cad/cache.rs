//! Imported models on disk, one JSON file per [`zap_geom::cad::key`], which holds the hash of the STEP file.

use std::path::{Path, PathBuf};
use std::time::Duration;

use zap_geom::cad::{CadError, CadKernel, EngineId, Model, Tessellation, check_request, key};

use crate::engine::store;

#[cfg(test)]
mod tests;

/// The models kept; storing one more deletes the oldest. A connector takes some hundred kilobytes.
pub const MAX_MODELS: usize = 256;

/// A kernel that asks `inner` only for files it has no model of. Failures are not kept.
#[derive(Debug)]
pub struct Cached<K> {
    inner: K,
    dir: PathBuf,
    limit: usize,
}

impl<K: CadKernel> Cached<K> {
    pub fn new(inner: K, dir: &Path) -> Cached<K> {
        Cached {
            inner,
            dir: dir.to_path_buf(),
            limit: MAX_MODELS,
        }
    }

    /// Keeps at most `limit` models.
    pub fn with_limit(self, limit: usize) -> Cached<K> {
        Cached { limit, ..self }
    }
}

impl<K: CadKernel> CadKernel for Cached<K> {
    fn engine(&self) -> Result<EngineId, CadError> {
        self.inner.engine()
    }

    fn import(&self, step: &[u8], tessellation: &Tessellation, timeout: Duration) -> Result<Model, CadError> {
        check_request(step, tessellation)?;
        let engine = self.inner.engine()?;
        let file = self
            .dir
            .join(format!("{}.json", key(&engine, step, tessellation)?));
        let kept = store::read(&file).and_then(|bytes| Model::from_json(&bytes).ok());
        if let Some(model) = kept.filter(|m| m.engine == engine) {
            return Ok(model);
        }
        let model = self.inner.import(step, tessellation, timeout)?;
        if let Ok(bytes) = serde_json::to_vec(&model) {
            store::keep(&file, &bytes, self.limit);
        }
        Ok(model)
    }
}
