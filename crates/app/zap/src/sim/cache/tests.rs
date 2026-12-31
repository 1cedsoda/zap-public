use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use zap_solvers::sim::conformance::cases;
use zap_solvers::sim::{EngineId, Request, Response, SCHEMA, SimError, Simulator, Trace};

use crate::sim::cache::Cached;

/// Counts its runs; the answer carries a number that JSON must keep exactly.
struct Counting {
    version: &'static str,
    runs: AtomicU32,
}

impl Counting {
    fn new(version: &'static str) -> Counting {
        Counting {
            version,
            runs: AtomicU32::new(0),
        }
    }
}

impl Simulator for &Counting {
    fn engine(&self) -> Result<EngineId, SimError> {
        Ok(EngineId {
            name: "counting".to_owned(),
            version: self.version.to_owned(),
            adapter: 1,
        })
    }

    fn simulate(&self, request: &Request, _timeout: Duration) -> Result<Response, SimError> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        Ok(Response {
            schema: SCHEMA,
            engine: self.engine()?,
            axis: None,
            traces: vec![Trace {
                probe: request.probes[0].clone(),
                real: vec![0.1 + 0.2, 1.0 / 3.0, 5e-324],
                imaginary: Vec::new(),
            }],
            notes: Vec::new(),
        })
    }
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zap-sim-cache-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

#[test]
fn a_result_is_computed_once_per_engine_version_and_request() {
    let dir = dir("once");
    let request = cases().remove(0).request;
    let old = Counting::new("1");
    let first = Cached::new(&old, &dir)
        .simulate(&request, Duration::ZERO)
        .unwrap();
    // Another instance, as another process would be.
    let second = Cached::new(&old, &dir)
        .simulate(&request, Duration::ZERO)
        .unwrap();
    assert_eq!(first, second);
    assert_eq!(old.runs.load(Ordering::Relaxed), 1);

    let new = Counting::new("2");
    Cached::new(&new, &dir)
        .simulate(&request, Duration::ZERO)
        .unwrap();
    assert_eq!(new.runs.load(Ordering::Relaxed), 1);
    let mut hotter = request;
    hotter.options.temperature_celsius = 85.0;
    Cached::new(&old, &dir).simulate(&hotter, Duration::ZERO).unwrap();
    assert_eq!(old.runs.load(Ordering::Relaxed), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn damaged_results_are_computed_again_and_old_ones_deleted() {
    let dir = dir("damaged");
    let engine = Counting::new("1");
    let cached = Cached::new(&engine, &dir).with_limit(2);
    let requests: Vec<Request> = cases().into_iter().map(|c| c.request).collect();
    cached.simulate(&requests[0], Duration::ZERO).unwrap();
    for entry in fs::read_dir(&dir).unwrap() {
        fs::write(entry.unwrap().path(), "{\"schema\": 1, ").unwrap();
    }
    cached.simulate(&requests[0], Duration::ZERO).unwrap();
    assert_eq!(engine.runs.load(Ordering::Relaxed), 2);
    for request in &requests[1..4] {
        cached.simulate(request, Duration::ZERO).unwrap();
    }
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    let _ = fs::remove_dir_all(&dir);
}
