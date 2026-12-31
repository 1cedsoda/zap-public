//! STEP import of the application: Open CASCADE in a process of its own ([`occt`]) behind the port
//! [`zap_geom::cad::CadKernel`], with the models cached on disk by the file's hash ([`cache`]).
//!
//! The engine is a separate program; nothing of it is linked or shipped (it is LGPL; docs 17, the license
//! decision). `ZAP_OCCT` names it, else `zap-occt` is looked up on `PATH`; `tools/occt.sh` gets a copy without
//! root.

pub mod cache;
pub mod occt;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use zap_base::world::ContentHash;
use zap_build::{ImportedModel, ModelSource};
use zap_geom::cad::{CadError, CadKernel, EngineId, Model, PlacedModel, Pose, Tessellation, key};

use crate::cad::cache::Cached;
use crate::cad::occt::Occt;

/// The environment variable that names the Open CASCADE program.
pub const OCCT_VAR: &str = "ZAP_OCCT";

/// How long one import may take unless the caller says otherwise. A large enclosure takes a minute.
pub const TIMEOUT: Duration = Duration::from_secs(180);

/// Which engine runs and where models are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The engine: a path, or a name looked up on `PATH`.
    pub engine: PathBuf,
    /// The directory of cached models; `None` runs the engine every time.
    pub cache: Option<PathBuf>,
    pub timeout: Duration,
    pub tessellation: Tessellation,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            engine: PathBuf::from("zap-occt"),
            cache: None,
            timeout: TIMEOUT,
            tessellation: Tessellation::default(),
        }
    }
}

impl Settings {
    /// The engine this process' environment names, without a cache.
    pub fn from_process() -> Settings {
        match std::env::var_os(OCCT_VAR).filter(|v| !v.is_empty()) {
            Some(engine) => Settings {
                engine: PathBuf::from(engine),
                ..Settings::default()
            },
            None => Settings::default(),
        }
    }

    /// These settings with the cache of the project in `dir` (`cache/cad` in its state).
    pub fn in_project(self, dir: &Path) -> Settings {
        Settings {
            cache: crate::engine::store::dir(dir, "cad"),
            ..self
        }
    }
}

/// An imported file.
#[derive(Clone, Debug)]
pub struct Imported {
    /// The key it is cached by; it stands for the model wherever models are compared.
    pub source: ContentHash,
    pub model: Arc<Model>,
}

impl Imported {
    /// The model as a body; `None` when it has no vertex, which no kernel answers with.
    pub fn placed(&self, pose: Pose) -> Option<PlacedModel> {
        PlacedModel::new(self.source, Arc::clone(&self.model), pose)
    }
}

/// The configured kernel, shared between threads.
#[derive(Clone)]
pub struct Importer {
    kernel: Arc<dyn CadKernel>,
    timeout: Duration,
    tessellation: Tessellation,
    /// The files imported so far, by their hash. An import holds only its own entry, so two of one file run once.
    known: Arc<Mutex<BTreeMap<ContentHash, Arc<OnceLock<ImportedModel>>>>>,
}

impl std::fmt::Debug for Importer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Importer")
            .field("timeout", &self.timeout)
            .field("tessellation", &self.tessellation)
            .finish_non_exhaustive()
    }
}

impl Importer {
    /// Finds nothing out yet: a missing engine shows with the first file.
    pub fn new(settings: &Settings) -> Importer {
        let engine = Occt::new(&settings.engine);
        let kernel: Arc<dyn CadKernel> = match &settings.cache {
            Some(dir) => Arc::new(Cached::new(engine, dir)),
            None => Arc::new(engine),
        };
        Importer {
            kernel,
            timeout: settings.timeout,
            tessellation: settings.tessellation,
            known: Arc::default(),
        }
    }

    fn entry(&self, content: ContentHash) -> Arc<OnceLock<ImportedModel>> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(known.entry(content).or_default())
    }
    pub fn engine(&self) -> Result<EngineId, CadError> {
        self.kernel.engine()
    }

    /// Imports the bytes of a STEP file within the configured time.
    pub fn import(&self, step: &[u8]) -> Result<Imported, CadError> {
        let model = self.kernel.import(step, &self.tessellation, self.timeout)?;
        Ok(Imported {
            source: key(&model.engine, step, &self.tessellation)?,
            model: Arc::new(model),
        })
    }
}

impl ModelSource for Importer {
    fn import(&self, content: ContentHash, step: &[u8]) -> ImportedModel {
        let import = || {
            let imported = Importer::import(self, step).map_err(Arc::new)?;
            Ok((imported.source, imported.model))
        };
        self.entry(content).get_or_init(import).clone()
    }

    fn ready(&self, content: ContentHash) -> Option<ImportedModel> {
        self.entry(content).get().cloned()
    }
}
