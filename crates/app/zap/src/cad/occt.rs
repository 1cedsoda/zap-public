//! The Open CASCADE adapter of [`CadKernel`]: one process per file, the contract of [`zap_geom::cad`] on its
//! standard input and output. The program is `tools/occt/zap_occt.py` or any other that speaks the contract.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use zap_geom::cad::{CadError, CadKernel, EngineId, Model, Tessellation, request};

use crate::engine::process::{self, ProcessError, ProcessErrorKind};

/// How long the engine may take to say its version.
const VERSION_TIMEOUT: Duration = Duration::from_secs(30);

/// The most lines of the engine's log kept in an error.
const MAX_LINES: usize = 20;

/// The variables the engine sees: where it finds its own files.
const ENVIRONMENT: [&str; 4] = ["LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH", "PATH", "SystemRoot"];

#[derive(Debug)]
pub struct Occt {
    program: PathBuf,
    /// Asked once; a program replaced while we run keeps its old name in the results until then.
    engine: OnceLock<EngineId>,
}

impl Occt {
    /// `program` is a path or a name on `PATH`; it is first run when it is needed.
    pub fn new(program: &Path) -> Occt {
        Occt {
            program: program.to_path_buf(),
            engine: OnceLock::new(),
        }
    }

    fn missing(&self, why: &str) -> CadError {
        CadError::engine_missing(
            self.program.display().to_string(),
            format!("{why}; name the program in ZAP_OCCT (tools/occt.sh gets one)"),
        )
    }

    fn error(&self, e: &ProcessError) -> CadError {
        match e.kind() {
            ProcessErrorKind::Missing { reason } => self.missing(reason),
            ProcessErrorKind::Timeout { milliseconds } => CadError::timeout(*milliseconds),
            ProcessErrorKind::Output { detail } => CadError::bad_output(detail.clone()),
            ProcessErrorKind::Lost { detail } => CadError::engine_failed(detail.clone()),
        }
    }
}

impl CadKernel for Occt {
    fn engine(&self) -> Result<EngineId, CadError> {
        if let Some(engine) = self.engine.get() {
            return Ok(engine.clone());
        }
        let done = process::run(
            &self.program,
            &["--version"],
            &ENVIRONMENT,
            Vec::new(),
            VERSION_TIMEOUT,
        )
        .map_err(|e| self.error(&e))?;
        let engine: EngineId = serde_json::from_slice(&done.stdout)
            .map_err(|_| self.missing("it does not state its name and version as JSON with `--version`"))?;
        Ok(self.engine.get_or_init(|| engine).clone())
    }

    fn import(&self, step: &[u8], tessellation: &Tessellation, timeout: Duration) -> Result<Model, CadError> {
        let message = request(step, tessellation)?;
        let engine = self.engine()?;
        let done =
            process::run(&self.program, &[], &ENVIRONMENT, message, timeout).map_err(|e| self.error(&e))?;
        if !done.status.success() {
            let log = String::from_utf8_lossy(&done.stderr);
            let mut lines: Vec<&str> = log.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            // The reason comes last, after what the kernel says about the file.
            lines.drain(..lines.len().saturating_sub(MAX_LINES));
            return Err(CadError::engine_failed(if lines.is_empty() {
                format!("the engine ended without a model ({})", done.status)
            } else {
                lines.join("\n")
            }));
        }
        let model = Model::from_json(&done.stdout)?;
        if model.engine != engine {
            return Err(CadError::bad_output(format!(
                "the model is from {} {}, not from {} {}",
                model.engine.name, model.engine.version, engine.name, engine.version
            )));
        }
        Ok(model)
    }
}
