//! The simulation engine of the application: ngspice in a process of its own ([`ngspice`]) behind the port
//! [`zap_solvers::sim::Simulator`], with results cached on disk ([`cache`]). The command line
//! (`zap simulate`), the editor server (`POST /api/simulate`, which is how a browser gets results) and the
//! desktop program use the same [`Simulation`].
//!
//! ngspice is a separate program the user or CI installs; nothing of it is linked or shipped (docs 17, the
//! license decision). `ZAP_NGSPICE` names the program, else `ngspice` is looked up on `PATH`;
//! `tools/ngspice.sh` gets a copy without root.

pub mod cache;
pub mod ngspice;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use zap_solvers::sim::{EngineId, Request, Response, SimError, Simulator};

use crate::sim::cache::Cached;
use crate::sim::ngspice::Ngspice;

/// The environment variable that names the ngspice program.
pub const NGSPICE_VAR: &str = "ZAP_NGSPICE";

/// How long one simulation may take unless the caller says otherwise.
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// Which engine runs and where results are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The ngspice program: a path, or a name looked up on `PATH`.
    pub engine: PathBuf,
    /// The directory of cached results; `None` runs the engine every time.
    pub cache: Option<PathBuf>,
    pub timeout: Duration,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            engine: PathBuf::from("ngspice"),
            cache: None,
            timeout: TIMEOUT,
        }
    }
}

impl Settings {
    /// The engine this process' environment names, without a cache.
    pub fn from_process() -> Settings {
        match std::env::var_os(NGSPICE_VAR).filter(|v| !v.is_empty()) {
            Some(engine) => Settings {
                engine: PathBuf::from(engine),
                ..Settings::default()
            },
            None => Settings::default(),
        }
    }

    /// These settings with the cache of the project in `dir` (`cache/sim` in its state).
    pub fn in_project(self, dir: &Path) -> Settings {
        Settings {
            cache: crate::engine::store::dir(dir, "sim"),
            ..self
        }
    }
}

/// The configured simulator, shared between threads.
#[derive(Clone)]
pub struct Simulation {
    simulator: Arc<dyn Simulator>,
    timeout: Duration,
}

impl std::fmt::Debug for Simulation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Simulation")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl Simulation {
    /// Finds nothing out yet: a missing engine shows with the first request.
    pub fn new(settings: &Settings) -> Simulation {
        let engine = Ngspice::new(&settings.engine);
        let simulator: Arc<dyn Simulator> = match &settings.cache {
            Some(dir) => Arc::new(Cached::new(engine, dir)),
            None => Arc::new(engine),
        };
        Simulation {
            simulator,
            timeout: settings.timeout,
        }
    }

    /// What the tests of a project ([`zap_build::Build::test`]) simulate with.
    pub fn engine_of_tests(&self) -> zap_build::testing::Engine {
        zap_build::testing::Engine {
            simulator: Arc::clone(&self.simulator),
            timeout: self.timeout,
        }
    }
    pub fn engine(&self) -> Result<EngineId, SimError> {
        self.simulator.engine()
    }

    /// Runs the request within the configured time.
    pub fn run(&self, request: &Request) -> Result<Response, SimError> {
        self.simulator.simulate(request, self.timeout)
    }
}
