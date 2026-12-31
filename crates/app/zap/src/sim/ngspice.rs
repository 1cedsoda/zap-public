//! The ngspice adapter of [`Simulator`]: a request becomes a netlist ([`deck`]) on the standard input of
//! `ngspice -s` (server mode: no files, no window), its raw output ([`raw`]) becomes the response. One
//! process per request.
//!
//! ngspice runs shell commands and reads files a netlist names, and model text comes from vendors. So names
//! never reach it (elements and nodes are numbered) and model text is reduced to definitions ([`models`]).

mod deck;
mod models;
mod raw;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use zap_solvers::sim::{EngineId, Request, Response, SCHEMA, SimError, Simulator};

use crate::engine::process::{self, Finished, ProcessError, ProcessErrorKind};
use crate::sim::ngspice::deck::{Deck, Names};

/// Raised when [`deck`] or [`raw`] changes results for the same request and ngspice version.
const ADAPTER: u32 = 1;

/// How long ngspice may take to say its version.
const VERSION_TIMEOUT: Duration = Duration::from_secs(30);

/// The variables ngspice sees: where it finds its own files.
const ENVIRONMENT: [&str; 6] = [
    "SPICE_LIB_DIR",
    "SPICE_SCRIPTS",
    "LD_LIBRARY_PATH",
    "DYLD_LIBRARY_PATH",
    "PATH",
    "SystemRoot",
];
/// The most lines of ngspice's log kept in an error or as notes.
const MAX_LINES: usize = 20;

#[derive(Debug)]
pub struct Ngspice {
    program: PathBuf,
    /// Asked once; a program replaced while we run keeps its old name in the results until then.
    engine: OnceLock<EngineId>,
}

impl Ngspice {
    /// `program` is a path or a name on `PATH`; it is first run when it is needed.
    pub fn new(program: &Path) -> Ngspice {
        Ngspice {
            program: program.to_path_buf(),
            engine: OnceLock::new(),
        }
    }
}

/// The failure of a run of `program` as the port's error.
fn sim_error(program: &Path, e: &ProcessError) -> SimError {
    match e.kind() {
        ProcessErrorKind::Missing { reason } => SimError::engine_missing(
            program.display().to_string(),
            format!(
                "{reason}; install ngspice or name the program in ZAP_NGSPICE (tools/ngspice.sh gets one)"
            ),
        ),
        ProcessErrorKind::Timeout { milliseconds } => SimError::timeout(*milliseconds),
        ProcessErrorKind::Output { detail } => SimError::bad_output(detail.clone()),
        ProcessErrorKind::Lost { detail } => SimError::engine_failed(detail.clone()),
    }
}
impl Simulator for Ngspice {
    fn engine(&self) -> Result<EngineId, SimError> {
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
        .map_err(|e| sim_error(&self.program, &e))?;
        let text = String::from_utf8_lossy(&done.stdout);
        let version = version(&text).ok_or_else(|| {
            SimError::engine_missing(
                self.program.display().to_string(),
                "it does not name itself ngspice with `--version`".to_owned(),
            )
        })?;
        let engine = EngineId {
            name: "ngspice".to_owned(),
            version: version.to_owned(),
            adapter: ADAPTER,
        };
        Ok(self.engine.get_or_init(|| engine).clone())
    }

    fn simulate(&self, request: &Request, timeout: Duration) -> Result<Response, SimError> {
        request.validate()?;
        let Deck { text, names } = Deck::new(request)?;
        let engine = self.engine()?;
        // `-n`: the user's `.spiceinit` would make results depend on the machine.
        let done = process::run(
            &self.program,
            &["-n", "-s"],
            &ENVIRONMENT,
            text.into_bytes(),
            timeout,
        )
        .map_err(|e| sim_error(&self.program, &e))?;
        let log = String::from_utf8_lossy(&done.stderr);
        // Server mode reports the number of points last, and only after a complete run.
        let points = raw::points(&log).filter(|_| done.status.success());
        let Some(points) = points else {
            return Err(SimError::engine_failed(failure(&done, &log, &names)));
        };
        let table = raw::parse(&done.stdout, points)?;
        let (axis, traces) = raw::traces(&table, request, &names)?;
        Ok(Response {
            schema: SCHEMA,
            engine,
            axis,
            traces,
            notes: notes(&log, &names),
        })
    }
}

/// The `47` of `** ngspice-47 : Circuit level simulation program`.
fn version(text: &str) -> Option<&str> {
    let rest = text.split("ngspice-").nth(1)?;
    rest.split_whitespace().next()
}

/// Lines about the installation or stating what the contract already says.
fn is_noise(line: &str) -> bool {
    line.is_empty()
        || line.starts_with("Note:")
        || line.contains("spinit")
        || line.contains("transient time 0 value used")
}

fn distinct<'a>(lines: impl Iterator<Item = &'a str>, names: &Names) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let line = names.in_design_terms(line);
        if !out.contains(&line) {
            out.push(line);
        }
        if out.len() == MAX_LINES {
            break;
        }
    }
    out
}

fn notes(log: &str, names: &Names) -> Vec<String> {
    let warnings = log
        .lines()
        .map(str::trim)
        .filter(|l| !is_noise(l))
        .filter_map(|l| l.strip_prefix("Warning:"))
        .map(str::trim);
    distinct(warnings, names)
}

fn failure(done: &Finished, log: &str, names: &Names) -> String {
    let output = String::from_utf8_lossy(&done.stdout);
    let failed = output.lines().map(str::trim).filter(|l| l.contains("failed"));
    let reasons = log.lines().map(str::trim).filter(|l| !is_noise(l));
    let lines = distinct(failed.chain(reasons), names);
    if lines.is_empty() {
        format!("ngspice ended without a result ({})", done.status)
    } else {
        lines.join("\n")
    }
}
