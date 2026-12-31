use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use zap_base::world::ContentHash;

use crate::sim::{EngineId, Request, Response, SimError, Simulator, hash};

/// One answered request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub request: Request,
    pub response: Response,
}

/// The adapter without an engine: answers the requests it holds answers for, for tests and for machines
/// that cannot run one. Another request is `sim.engine_missing`.
#[derive(Clone, Debug)]
pub struct Recorded {
    engine: EngineId,
    responses: BTreeMap<ContentHash, Response>,
}

impl Recorded {
    /// The recordings of one `engine`.
    pub fn new(engine: EngineId, recordings: Vec<Recording>) -> Result<Recorded, SimError> {
        let responses = recordings
            .into_iter()
            .map(|r| Ok((hash(&r.request)?, r.response)))
            .collect::<Result<_, SimError>>()?;
        Ok(Recorded { engine, responses })
    }
}

impl Simulator for Recorded {
    fn engine(&self) -> Result<EngineId, SimError> {
        Ok(self.engine.clone())
    }

    fn simulate(&self, request: &Request, _timeout: Duration) -> Result<Response, SimError> {
        request.validate()?;
        self.responses.get(&hash(request)?).cloned().ok_or_else(|| {
            SimError::engine_missing(
                self.engine.name.clone(),
                "no recording of this request".to_owned(),
            )
        })
    }
}
