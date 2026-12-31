use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use zap_base::world::ContentHash;

use crate::cad::{CadError, CadKernel, EngineId, Model, Tessellation, check_request};

/// The model of one file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recording {
    /// The file's hash as [`ContentHash`] displays it.
    pub file: String,
    pub tessellation: Tessellation,
    pub model: Model,
}

impl Recording {
    pub fn new(step: &[u8], tessellation: Tessellation, model: Model) -> Recording {
        Recording {
            file: ContentHash::of(step).to_string(),
            tessellation,
            model,
        }
    }
}

/// The adapter without a kernel: answers for the files it holds models of, for tests and for machines that
/// cannot run one. Another file is `cad.engine_missing`.
#[derive(Clone, Debug)]
pub struct Recorded {
    engine: EngineId,
    models: BTreeMap<(String, i64, i64), Model>,
}

impl Recorded {
    /// The recordings of one `engine`.
    pub fn new(engine: EngineId, recordings: Vec<Recording>) -> Recorded {
        let models = recordings
            .into_iter()
            .map(|r| ((r.file, r.tessellation.chord.0, r.tessellation.angle.0), r.model))
            .collect();
        Recorded { engine, models }
    }
}

impl CadKernel for Recorded {
    fn engine(&self) -> Result<EngineId, CadError> {
        Ok(self.engine.clone())
    }

    fn import(&self, step: &[u8], tessellation: &Tessellation, _: Duration) -> Result<Model, CadError> {
        check_request(step, tessellation)?;
        let file = ContentHash::of(step).to_string();
        self.models
            .get(&(file, tessellation.chord.0, tessellation.angle.0))
            .cloned()
            .ok_or_else(|| {
                CadError::engine_missing(self.engine.name.clone(), "no recording of this file".to_owned())
            })
    }
}
