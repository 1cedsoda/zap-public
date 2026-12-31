//! The tests of the project (spec section 11.3) in the editor. They run when somebody asks for them
//! ([`Query::Tests`]), as a [`TestJob`] that the adapter runs off the editor's thread, because a simulation takes long
//! and needs an engine that only the adapter has. From then on every change of the text runs the same tests again, so
//! that their findings stay true; what did not change is in the cache of the engine.
//!
//! [`Query::Tests`]: zap_protocol::Query::Tests

use std::sync::Arc;

use zap_base::diag::{Diagnostic, Span, locate, report_all};
use zap_build::Build;
use zap_build::testing::{Engine, Mark, Outcome, Report, WaveKind as Kind};
use zap_lang::project::Sources;
use zap_protocol::RequestId;
use zap_protocol::testing::{
    AssertionInfo, MarkInfo, TestInfo, TestOutcome, TestReport, TestRun, TestSummary, WaveInfo, WaveKind,
};

use super::ClientId;

/// Which tests, and what they show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Only those whose name contains this.
    pub name: Option<String>,
    /// Nets whose courses are wanted besides those that the tests read.
    pub probes: Vec<String>,
}

impl Wanted {
    pub fn of(name: &Option<String>, probes: &Option<Vec<String>>) -> Wanted {
        Wanted {
            name: name.clone(),
            probes: probes.clone().unwrap_or_default(),
        }
    }
}
/// The tests of one state of the text, to run anywhere.
#[derive(Clone, Debug)]
pub struct TestJob {
    generation: u64,
    build: Arc<Build>,
    wanted: Wanted,
}

impl TestJob {
    /// Runs the tests (slow: simulations). Without an engine those that need one say so.
    pub fn run(&self, engine: Option<&Engine>) -> TestsDone {
        TestsDone {
            generation: self.generation,
            wanted: self.wanted.clone(),
            report: Arc::new(run(&self.build, engine, &self.wanted)),
            build: Arc::clone(&self.build),
        }
    }
}

/// A finished [`TestJob`], for [`super::Input::Tests`].
#[derive(Clone, Debug)]
pub struct TestsDone {
    generation: u64,
    wanted: Wanted,
    report: Arc<Report>,
    build: Arc<Build>,
}

impl PartialEq for TestsDone {
    fn eq(&self, other: &TestsDone) -> bool {
        self.generation == other.generation && self.wanted == other.wanted && self.report == other.report
    }
}

impl Eq for TestsDone {}

impl TestsDone {
    /// The findings and the sources they point into.
    pub(super) fn add_to(&self, diagnostics: &mut Vec<Diagnostic>, sources: &mut Sources) {
        let own: Vec<Diagnostic> = self
            .report
            .tests
            .iter()
            .flat_map(|t| t.findings.clone())
            .collect();
        sources.add(self.build.world(), &own);
        diagnostics.extend(own);
    }

    pub(super) fn answer(&self) -> TestReport {
        describe(&self.build, &self.report)
    }
}

/// Who asked for which tests.
#[derive(Clone, Debug)]
struct Asked {
    client: ClientId,
    id: RequestId,
    wanted: Wanted,
}

#[derive(Debug, Default)]
pub(super) struct Tests {
    waiting: Vec<Asked>,
    /// The tests that run again after a change: what was asked for last.
    followed: Option<Wanted>,
    /// The generation and tests of the job that runs.
    running: Option<(u64, Wanted)>,
    done: Option<TestsDone>,
}

impl Tests {
    pub fn ask(&mut self, client: ClientId, id: RequestId, wanted: Wanted) {
        self.followed = Some(wanted.clone());
        self.waiting.push(Asked { client, id, wanted });
    }

    /// The next job, handed out once. A job that runs for an older text goes on; its result is dropped.
    pub fn take_job(&mut self, build: &Arc<Build>, generation: u64) -> Option<TestJob> {
        let wanted = match self.waiting.first() {
            Some(asked) => asked.wanted.clone(),
            None => {
                let wanted = self.followed.clone()?;
                if self.known(generation, &wanted).is_some() {
                    return None;
                }
                wanted
            }
        };
        let next = (generation, wanted.clone());
        if self.running.as_ref() == Some(&next) {
            return None;
        }
        self.running = Some(next);
        Some(TestJob {
            generation,
            build: Arc::clone(build),
            wanted,
        })
    }

    /// The last result, which may be of an older text.
    pub fn last(&self) -> Option<&TestsDone> {
        self.done.as_ref()
    }

    /// The result for this state of the text.
    pub fn known(&self, generation: u64, wanted: &Wanted) -> Option<&TestsDone> {
        let done = self.done.as_ref();
        done.filter(|d| d.generation == generation && d.wanted == *wanted)
    }

    /// Takes in a result: whom it answers. A result for an older text answers nobody.
    pub fn finish(&mut self, done: TestsDone, generation: u64) -> Vec<(ClientId, RequestId)> {
        self.running = None;
        if done.generation != generation {
            return Vec::new();
        }
        let (now, later) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|a| a.wanted == done.wanted);
        self.waiting = later;
        self.done = Some(done);
        now.into_iter().map(|a: Asked| (a.client, a.id)).collect()
    }

    /// Nobody waits any more: the adapter could not run them.
    pub fn give_up(&mut self) -> Vec<(ClientId, RequestId)> {
        self.running = None;
        self.followed = None;
        let waiting = std::mem::take(&mut self.waiting);
        waiting.into_iter().map(|a| (a.client, a.id)).collect()
    }
}

fn run(build: &Build, engine: Option<&Engine>, wanted: &Wanted) -> Report {
    let part = wanted.name.as_deref();
    build.test(
        engine,
        &|name| part.is_none_or(|part| name.contains(part)),
        &wanted.probes,
    )
}
/// Runs the wanted tests of `build`, here and now.
pub fn test(build: &Build, engine: Option<&Engine>, wanted: &Wanted) -> TestReport {
    describe(build, &run(build, engine, wanted))
}

/// The result of [`Build::test`] as data, with its places resolved.
pub fn describe(build: &Build, report: &Report) -> TestReport {
    let diagnostics: Vec<Diagnostic> = report.diagnostics().cloned().collect();
    let mut sources = Sources::new();
    sources.add(build.world(), &diagnostics);
    for test in &report.tests {
        sources.add_file(build.world(), test.span.file);
    }
    let at = |span: Span| locate(span, &sources);
    let tests = report.tests.iter().map(|test| TestInfo {
        name: test.name.clone(),
        subject: test.subject.clone(),
        location: at(test.span),
        outcome: outcome(test.outcome),
        runs: test.runs.iter().map(|run| described(run, &at)).collect(),
    });
    let tests: Vec<TestInfo> = tests.collect();
    TestReport {
        summary: TestSummary::of(&tests),
        tests,
        findings: report_all(&diagnostics, &sources),
    }
}

fn described(
    run: &zap_build::testing::Run,
    at: &dyn Fn(Span) -> Option<zap_base::diag::Location>,
) -> TestRun {
    let assertions = run.assertions.iter().map(|a| AssertionInfo {
        text: a.text.clone(),
        location: at(a.span),
        outcome: outcome(a.outcome),
        measured: a.measured.clone(),
        causes: a.causes.clone(),
        marks: a.marks.iter().map(marked).collect(),
    });
    let waves = run.waves.iter().map(|w| WaveInfo {
        kind: kind(w.kind),
        run: w.run,
        net: w.net.clone(),
        drawn: (w.drawn != w.net).then(|| w.drawn.clone()),
        stop_ps: picoseconds(w.stop),
        times_ps: w.points.iter().map(|p| picoseconds(p.0)).collect(),
        microvolts: w.points.iter().map(|p| microvolts(p.1)).collect(),
    });
    TestRun {
        arguments: run.arguments.clone(),
        outcome: outcome(run.outcome),
        assertions: assertions.collect(),
        notes: run.notes.clone(),
        waves: waves.collect(),
        unseen: run.unseen.clone(),
        samples: run.samples,
        simulations: run.simulations,
    }
}

fn kind(kind: Kind) -> WaveKind {
    match kind {
        Kind::Nominal => WaveKind::Nominal,
        Kind::Highest => WaveKind::Highest,
        Kind::Lowest => WaveKind::Lowest,
        Kind::SamplesLow => WaveKind::SamplesLow,
        Kind::SamplesHigh => WaveKind::SamplesHigh,
        Kind::Sample => WaveKind::Sample,
    }
}

fn marked(mark: &Mark) -> MarkInfo {
    MarkInfo {
        run: mark.run,
        net: mark.net.clone(),
        from_ps: picoseconds(mark.from),
        until_ps: picoseconds(mark.until),
        low_uv: mark.low.map(microvolts),
        high_uv: mark.high.map(microvolts),
        corners: mark.corners,
    }
}

fn picoseconds(seconds: f64) -> i64 {
    (seconds * 1e12).round() as i64
}

fn microvolts(volts: f64) -> i64 {
    (volts * 1e6).round() as i64
}

fn outcome(outcome: Outcome) -> TestOutcome {
    match outcome {
        Outcome::Passed => TestOutcome::Passed,
        Outcome::Undecided => TestOutcome::Undecided,
        Outcome::NotRun => TestOutcome::NotRun,
        Outcome::Failed => TestOutcome::Failed,
    }
}
