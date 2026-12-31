//! The loop is the test (`docs/parts/17-model-v2.typ`): sync every source, ask for every artifact of every part,
//! write the reports, and reduce the result to [`Metrics`] that two versions of the code can be compared by.
//! It uses only the engine's public calls, so it survives a change of what lies below them.

mod compare;
mod metrics;
mod record;
mod replay;

pub use compare::{Accepted, Comparison, Finding, Rules, Verdict, compare};
pub use metrics::{Agreement, Answered, Metrics, Mirror, PartMetrics, Tally};
pub use record::{import_store, recording_engine};
pub use replay::replay_engine;

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;
use zs_engine::Engine;
use zs_engine::view::SearchQuery;
use zs_model::ArtifactKind;

/// What a design needs of a part; the loop asks for each of them for every part.
pub const KINDS: [ArtifactKind; 6] = [
    ArtifactKind::Footprint,
    ArtifactKind::Symbol,
    ArtifactKind::Body,
    ArtifactKind::Document,
    ArtifactKind::PinTable,
    ArtifactKind::Report,
];

/// Two datasheets that name one number make it a part while the jobs run, and it wants answers too. Real
/// data settles after two rounds; the limit only stops a rule that keeps inventing parts.
const MAX_ROUNDS: usize = 5;

fn all_parts() -> SearchQuery {
    SearchQuery {
        limit: usize::MAX,
        ..Default::default()
    }
}

/// Run the loop on an engine and write the mirror to `mirror`. A failed sync is an error: every number
/// after it would describe the outage and not the code. So is a cache that does not hold what it promises
/// ([`check_cache`]).
pub fn run(engine: &mut Engine, mirror: &Path, log: &dyn Fn(&str)) -> Result<Metrics, String> {
    let mut m = Metrics::default();
    let mut clock = Clock::start(log);

    // The seeded source first: the others list what the store already knows.
    let connections: Vec<String> = engine.sources().into_iter().map(|s| s.id).collect();
    for c in &connections {
        engine.sync(c).map_err(|e| format!("sync {c}: {e}"))?;
        clock.lap(&format!("sync.{c}"));
    }
    // The datasheets name numbers the first sync did not know of; a library may have them.
    engine.need_all(&KINDS, true, |_, _, _| {});
    clock.lap("need_all.0");
    for c in connections.iter().skip(1) {
        engine.sync(c).map_err(|e| format!("sync {c}: {e}"))?;
        clock.lap(&format!("sync.{c}"));
    }
    measure(engine, mirror, &mut m, &mut clock, "")?;
    check_cache(engine, mirror, &m, &mut clock)?;
    m.timings = std::mem::take(&mut clock.laps);
    m.timings.insert("total".into(), rounded(clock.begun));
    Ok(m)
}

fn rounded(since: Instant) -> f64 {
    (since.elapsed().as_secs_f64() * 1000.0).round() / 1000.0
}

struct Clock<'a> {
    begun: Instant,
    last: Instant,
    laps: BTreeMap<String, f64>,
    log: &'a dyn Fn(&str),
}

impl<'a> Clock<'a> {
    fn start(log: &'a dyn Fn(&str)) -> Clock<'a> {
        let now = Instant::now();
        Clock {
            begun: now,
            last: now,
            laps: BTreeMap::new(),
            log,
        }
    }

    fn lap(&mut self, stage: &str) {
        let secs = rounded(self.last);
        (self.log)(&format!("{stage}: {secs:.1} s"));
        *self.laps.entry(stage.to_owned()).or_default() += secs;
        self.last = Instant::now();
    }
}

/// Asks for everything, writes the reports and the mirror, and takes the numbers.
fn measure(
    engine: &mut Engine,
    mirror: &Path,
    m: &mut Metrics,
    clock: &mut Clock,
    prefix: &str,
) -> Result<(), String> {
    let mut parts = engine.search(&all_parts()).len();
    for round in 1..=MAX_ROUNDS {
        let report = engine.need_all(&KINDS, true, |_, _, _| {});
        clock.lap(&format!("{prefix}need_all.{round}"));
        (clock.log)(&format!(
            "round {round}: {} parts asked, {} jobs run, {} failed",
            report.parts, report.jobs_run, report.jobs_failed
        ));
        let now = engine.search(&all_parts()).len();
        if now == parts {
            break;
        }
        parts = now;
    }
    let footprints = engine.report_footprints();
    let conflicts = engine.report_conflicts();
    clock.lap(&format!("{prefix}reports"));
    let published = engine.publish(mirror, "loop")?;
    clock.lap(&format!("{prefix}publish"));
    m.collect(engine, &footprints, &conflicts, &published);
    clock.lap(&format!("{prefix}metrics"));
    Ok(())
}

/// Two promises of the cache (`docs/parts/17-model-v2.typ`): asking for everything again does no work, and
/// without the cache the same facts give the same numbers. A download would be a new fact, so a log that
/// stands still proves that no source was asked.
fn check_cache(engine: &mut Engine, mirror: &Path, m: &Metrics, clock: &mut Clock) -> Result<(), String> {
    let state = |e: &Engine| (e.store.head(), e.store.generation());
    // Publishing wrote its activity to the log, so what rests on nothing else is verified once more here.
    let before = state(engine);
    let again = engine.need_all(&KINDS, true, |_, _, _| {});
    clock.lap("again.need_all");
    if again.jobs_run > 0 || state(engine) != before {
        return Err(format!(
            "asking for everything a second time did work: {} jobs, (facts, cache) {before:?} → {:?}",
            again.jobs_run,
            state(engine)
        ));
    }

    engine.store.clear_cache().map_err(|e| e.to_string())?;
    let head = engine.store.head();
    let mut fresh = Metrics::default();
    engine.need_all(&KINDS, true, |_, _, _| {});
    clock.lap("cleared.need_all");
    if engine.store.head() != head {
        let log = engine.store.facts().since(head).map_err(|e| e.to_string())?;
        let said: Vec<String> = log.iter().take(5).map(|e| format!("{:?}", e.event)).collect();
        return Err(format!(
            "deriving again without the cache recorded {} new facts, first {}",
            log.len(),
            said.join("; ")
        ));
    }
    // Beside the first one, so that a difference can be looked at.
    measure(
        engine,
        &mirror.with_extension("cleared"),
        &mut fresh,
        clock,
        "cleared.",
    )?;
    let differences = m.differences(&fresh);
    if differences.is_empty() {
        return Ok(());
    }
    Err(format!(
        "without the cache the same facts give other numbers ({}): {}",
        differences.len(),
        differences[..differences.len().min(10)].join("; ")
    ))
}
