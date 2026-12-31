//! Runs the tests of a program (spec section 11.3): every `assert` of every run, answered from the operating point of
//! the core or from the simulator that the caller hands in ([`Engine`]).
//!
//! - [`circuit`]: the design as a circuit for the simulator
//! - [`measure`]: what a condition reads of a run

mod circuit;
mod measure;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use zap_base::diag::{Code, Diagnostic, FileId, Severity, Span};
use zap_base::num::hash::fnv1a64_parts;
use zap_lang::DefId;
use zap_lang::incr::KeyedProgram;
use zap_lang::query::codes::{ASSERT_FAILED, ASSERT_UNDECIDED};
use zap_lang::query::fragment::Assertion;
use zap_lang::query::settle::Chosen;
use zap_lang::query::testing::{self, Case, MAX_CASES, Test};
use zap_lang::query::world::World;
use zap_solvers::sim::Simulator;

use self::circuit::At;
use self::measure::{Measure, Seen, Stopped};
use crate::Build;

pub const INVALID: Code = Code("test.invalid");
pub const NO_SIMULATOR: Code = Code("test.no_simulator");
/// An answer needs a model or a bound that a part does not state.
pub const NO_MODEL: Code = Code("test.no_model");
/// The pins of a maker's model are not those that are stated.
pub const MODEL_PINS: Code = Code("model.pins");

/// The most samples one `plan(samples:)` may ask for.
pub const MAX_SAMPLES: i64 = 1000;

/// What runs the circuits.
#[derive(Clone)]
pub struct Engine {
    pub simulator: Arc<dyn Simulator>,
    /// The longest that one simulation may take.
    pub timeout: Duration,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

/// How a test, a run or an assertion ended, the better first: a whole ends as its worst part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Passed,
    /// It holds for some values only.
    Undecided,
    /// It could not be asked; never a pass.
    NotRun,
    Failed,
}

/// Which numbers a [`Wave`] was simulated with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WaveKind {
    /// Every number at its nominal.
    Nominal,
    /// The corner in which what a `worst_case` asks for is greatest.
    Highest,
    /// The corner in which it is least.
    Lowest,
    /// The least voltage of all samples at each time: no single sample has this course.
    SamplesLow,
    SamplesHigh,
    /// The first sample in which an assertion does not hold.
    Sample,
}

/// The course of a net.
#[derive(Clone, Debug, PartialEq)]
pub struct Wave {
    pub kind: WaveKind,
    /// Which of the simulated runs of the test.
    pub run: usize,
    pub net: String,
    /// Its name on the sheets and in the netlist, which may be that of a pin or port.
    pub drawn: String,
    pub stop: f64,
    /// Times and volts, with straight lines between them.
    pub points: Vec<(f64, f64)>,
}

/// Where an assertion is seen on the course of a net: between two times it has to stay between two voltages.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// As in [`Wave::run`].
    pub run: usize,
    pub net: String,
    pub from: f64,
    /// As `from` for the value at one time.
    pub until: f64,
    pub low: Option<f64>,
    pub high: Option<f64>,
    /// It is about the corners of the tolerances, and the course is that of the nominal values.
    pub corners: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asserted {
    /// The statement as written.
    pub text: String,
    pub span: Span,
    pub outcome: Outcome,
    /// What was measured, for people.
    pub measured: Vec<String>,
    /// What stands behind a failure, or why there is no answer.
    pub causes: Vec<String>,
    pub marks: Vec<Mark>,
}

/// One combination of the parameters of a test.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    /// The parameters that differ between the runs, as written.
    pub arguments: Vec<(String, String)>,
    pub outcome: Outcome,
    pub assertions: Vec<Asserted>,
    /// What the simulation takes for granted.
    pub notes: Vec<String>,
    pub waves: Vec<Wave>,
    /// Why a net that somebody wants to see has no course.
    pub unseen: Vec<String>,
    /// The seeded samples besides the nominal run.
    pub samples: usize,
    /// How many different circuits the engine was asked for.
    pub simulations: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tested {
    pub name: String,
    /// The module it is about.
    pub subject: String,
    /// Its declaration.
    pub span: Span,
    pub outcome: Outcome,
    pub runs: Vec<Run>,
    pub findings: Vec<Diagnostic>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub tests: Vec<Tested>,
    /// Those of the names and types of a program that therefore runs no test.
    pub errors: Vec<Diagnostic>,
}

impl Report {
    pub fn diagnostics(&self) -> impl Iterator<Item = &Diagnostic> {
        self.errors
            .iter()
            .chain(self.tests.iter().flat_map(|t| &t.findings))
    }
}

impl Build {
    /// Runs the tests whose name `wanted` accepts, in the context in force. Without an engine, what needs a simulator is
    /// not run. A program with errors in its names or types runs no test, and the report has the errors.
    ///
    /// The report has the courses of the nets that the assertions read, and of those named in `probes`.
    pub fn test(&self, engine: Option<&Engine>, wanted: &dyn Fn(&str) -> bool, probes: &[String]) -> Report {
        let mut report = Report::default();
        let program = self.checked();
        let w = program.values(self.outside());
        let errors = program.checked.diagnostics.iter().filter(|d| d.is_error());
        report.errors.extend(errors.cloned());
        let context = match self.module() {
            // A module that is looked at on its own is in no context.
            Some(_) => None,
            None => self.context().unwrap_or_else(|problem| {
                report.errors.push(problem);
                None
            }),
        };
        let bench = Bench {
            build: self,
            program,
            context,
            engine,
            probes,
        };
        for test in testing::tests(&w) {
            let of = w.program.def(test.def);
            if !wanted(&of.name) {
                continue;
            }
            let mut tested = Tested {
                name: of.name.clone(),
                subject: w.name(test.subject).to_owned(),
                span: of.span,
                outcome: Outcome::NotRun,
                runs: Vec::new(),
                findings: Vec::new(),
            };
            if report.errors.is_empty() {
                let mut findings = Findings::default();
                run(&bench, &test, &mut tested, &mut findings);
                tested.findings = findings.finish(tested.runs.len()).collect();
            }
            report.tests.push(tested);
        }
        report
    }
}

/// The findings of one test: the same thing at the same place in several runs is one, as the first run says it.
#[derive(Default)]
struct Findings {
    /// With the runs that have it.
    found: Vec<(Diagnostic, Vec<usize>)>,
    run: usize,
}

impl Findings {
    fn add(&mut self, finding: Diagnostic) {
        let same = |(d, _): &&mut (Diagnostic, Vec<usize>)| d.code == finding.code && d.span == finding.span;
        match self.found.iter_mut().find(same) {
            Some((_, runs)) if runs.last() == Some(&self.run) => {}
            Some((_, runs)) => runs.push(self.run),
            None => self.found.push((finding, vec![self.run])),
        }
    }

    fn asserted(&mut self, tested: &Tested, name: &str, done: &Done, because: Option<&str>) {
        let Some(code) = done.code else { return };
        let Asserted {
            span,
            outcome,
            measured,
            causes,
            ..
        } = &done.asserted;
        let measured = measured.join("; ");
        // The first cause belongs into the message: not every list of findings shows hints.
        let (first, rest) = match causes.split_first() {
            Some((first, rest)) => (first.as_str(), rest.join("; ")),
            None => ("", String::new()),
        };
        if code == NO_SIMULATOR {
            let hint = "install ngspice, or name the program in `ZAP_NGSPICE`";
            let message = format!("`{name}` did not run: {first}");
            self.add(Diagnostic::error(code, tested.span, message).with_hint(hint));
            return;
        }
        let mut message = match (outcome, because) {
            (Outcome::NotRun, _) => format!("`{name}` did not run: {first}"),
            (Outcome::Undecided, _) => format!("`{name}`: this holds for some values only: {measured}"),
            (_, Some(why)) => format!("`{name}` fails: {why}: {measured}"),
            (_, None) => format!("`{name}` fails: {measured}"),
        };
        if *outcome != Outcome::NotRun && !first.is_empty() {
            message.push_str(&format!("; {first}"));
        }
        let mut finding = Diagnostic::error(code, done.at.unwrap_or(*span), message);
        if *outcome == Outcome::Undecided {
            finding.severity = Severity::Warning;
        }
        if !rest.is_empty() {
            finding = finding.with_hint(rest);
        }
        self.add(finding);
    }

    fn finish(self, runs: usize) -> impl Iterator<Item = Diagnostic> {
        self.found.into_iter().map(move |(mut d, of)| {
            if of.len() > 1 {
                d.message
                    .push_str(&format!(" (likewise in {} of {runs} runs)", of.len()));
            }
            d
        })
    }
}

fn run(bench: &Bench<'_>, test: &Test, tested: &mut Tested, findings: &mut Findings) {
    // Which components stand in the design is part of what is tested, for the module the parts are chosen for.
    let w = bench.world(&[]);
    let is_root = testing::is_root(&w, test.subject, bench.context);
    let w = bench.world(if is_root { bench.build.components() } else { &[] });
    let mut invalid = |message: String| findings.add(Diagnostic::error(INVALID, tested.span, message));
    let cases = match testing::cases(&w, test, bench.context) {
        Ok(cases) if cases.is_empty() => {
            return invalid("a list of its parameters is empty, so it never runs".to_owned());
        }
        Ok(cases) => cases,
        Err(count) => {
            return invalid(format!(
                "its lists ask for {count} runs, at most {MAX_CASES} are possible"
            ));
        }
    };
    let mut keep = |w: &World<'_>, case: &Case| {
        findings.run = tested.runs.len();
        let run = run_case(w, case, bench, tested, findings);
        tested.runs.push(run);
    };
    let of_alternates = |case: &Case| case.plan.is_some_and(|p| p.alternates);
    let (varied, plain): (Vec<usize>, Vec<usize>) = (0..cases.len()).partition(|i| of_alternates(&cases[*i]));
    for i in plain {
        keep(&w, &cases[i]);
    }
    if let Some(first) = varied.first() {
        match bench.parts(&w, test, varied.len()) {
            Ok(boards) => {
                for parts in boards {
                    let w = bench.world(&parts.chosen);
                    // As many as before: the chosen parts are no part of what a test asks for.
                    let mut cases = testing::cases(&w, test, bench.context).unwrap_or_default();
                    for i in &varied {
                        let Some(case) = cases.get_mut(*i) else { continue };
                        let other = parts.other.iter();
                        case.arguments
                            .extend(other.map(|(path, mpn)| (path.as_str().into(), mpn.clone())));
                        keep(&w, case);
                    }
                }
            }
            Err((message, hint)) => {
                let at = cases[*first].plan.map_or(tested.span, |p| p.loc.span(w.program));
                findings.run = tested.runs.len();
                findings.add(Diagnostic::error(INVALID, at, message).with_hint(hint));
                tested.runs.extend(varied.iter().map(|i| Run::of(&cases[*i])));
            }
        }
    }
    let worst = tested.runs.iter().map(|r| r.outcome).max();
    tested.outcome = worst.unwrap_or(Outcome::NotRun);
}

/// What the tests of a build run in.
struct Bench<'b> {
    build: &'b Build,
    program: &'b KeyedProgram,
    context: Option<DefId>,
    engine: Option<&'b Engine>,
    probes: &'b [String],
}

/// The parts that a run of a test has on the board.
struct Parts {
    chosen: Vec<Chosen>,
    /// The instance with an alternate and its part number; `None` where all have the chosen part.
    other: Option<(String, String)>,
}

impl<'b> Bench<'b> {
    fn world<'a>(&'a self, chosen: &'a [Chosen]) -> World<'a>
    where
        'b: 'a,
    {
        self.program.values(self.build.outside()).with_chosen(chosen)
    }

    /// The parts of `plan(alternates: true)`: the chosen ones, then every verified alternate in its place, one at a
    /// time. Without one why, and what to do; `cases` is how often each is run.
    fn parts(&self, w: &World<'_>, test: &Test, cases: usize) -> Result<Vec<Parts>, (String, String)> {
        if !testing::is_root(w, test.subject, self.context) {
            let message = format!(
                "there are no verified alternates to run it for: parts are chosen for the design that the context \
                 builds, not for `{}` alone",
                w.name(test.subject)
            );
            return Err((
                message,
                "test the module that is the root of the context".to_owned(),
            ));
        }
        if let Some(Err(problem)) = self.build.selection() {
            return Err((
                format!(
                    "there are no verified alternates to run it for: {}",
                    problem.message
                ),
                "choose the parts again: `zap lock`".to_owned(),
            ));
        }
        let alternates = self.build.alternate_values();
        if alternates.is_empty() {
            return Err((
                "there are no verified alternates to run it for: no part of this context has one".to_owned(),
                "`zap lock` chooses the parts and verifies their alternates".to_owned(),
            ));
        }
        let count = 1 + alternates.values().map(Vec::len).sum::<usize>();
        let runs = count.saturating_mul(cases);
        if runs > MAX_CASES {
            return Err((
                format!("its lists and the alternates ask for {runs} runs, at most {MAX_CASES} are possible"),
                "ask for the alternates in a test with fewer runs".to_owned(),
            ));
        }
        let chosen = self.build.chosen_values();
        let mut out = vec![Parts {
            chosen: chosen.clone(),
            other: None,
        }];
        for (path, parts) in alternates {
            for (mpn, values) in parts {
                let kept = chosen.iter().filter(|c| c.instance != path).cloned();
                out.push(Parts {
                    chosen: kept.chain(values).collect(),
                    other: Some((path.clone(), mpn)),
                });
            }
        }
        Ok(out)
    }
}

impl Run {
    /// The run of `case` before anything was asked.
    fn of(case: &Case) -> Run {
        let arguments = case.arguments.iter();
        Run {
            arguments: arguments
                .map(|(name, text)| (name.to_string(), text.clone()))
                .collect(),
            outcome: Outcome::NotRun,
            assertions: Vec::new(),
            notes: Vec::new(),
            waves: Vec::new(),
            unseen: Vec::new(),
            samples: 0,
            simulations: 0,
        }
    }
}

fn run_case(w: &World<'_>, case: &Case, bench: &Bench<'_>, tested: &Tested, findings: &mut Findings) -> Run {
    let mut run = Run::of(case);
    for finding in &case.findings {
        findings.add(finding.diagnostic(w.program));
    }
    if case.findings.iter().any(|f| f.severity == Severity::Error) {
        return run;
    }
    let samples = match ready(w, case, tested) {
        Ok(samples) => samples,
        Err(finding) => {
            findings.add(*finding);
            return run;
        }
    };
    let Some(design) = &case.design else { return run };
    let asserted: Vec<&Assertion> = case
        .assertions
        .iter()
        .filter(|a| design.settled.applies(0, a.guard))
        .collect();
    let conditions = asserted.iter().map(|a| &a.condition);
    let mut measure = Measure::new(w, design, bench.engine, conditions, bench.probes);
    let mut states: Vec<State> = asserted.iter().map(|a| State::ask(&mut measure, a)).collect();
    // Now, as the samples forget the nominal run.
    run.unseen = measure.probe();
    if samples.count > 0 && states.iter().any(State::is_sampled) {
        let open = measure.open();
        for sample in 0..samples.count {
            measure.forget();
            let places = open
                .keys()
                .map(|label| (label.clone(), samples.place(sample, label)));
            measure.corner = places.collect();
            let mut is_against = false;
            for (state, assertion) in states.iter_mut().zip(&asserted) {
                if state.is_sampled() {
                    is_against |= state.sample(&mut measure, assertion, sample);
                }
            }
            measure.take_sample(is_against);
        }
        run.samples = samples.count;
        run.notes.push(format!(
            "{} samples with seed {}, each number evenly from its range",
            samples.count, samples.seed
        ));
    }
    let name = named(&tested.name, &run.arguments);
    for (state, assertion) in states.into_iter().zip(&asserted) {
        let done = state.finish(w, assertion, samples.count);
        findings.asserted(tested, &name, &done, assertion.because.as_deref());
        run.assertions.push(done.asserted);
    }
    run.simulations = measure.simulations;
    run.notes.extend(std::mem::take(&mut measure.notes));
    run.waves = measure.into_waves();
    let worst = run.assertions.iter().map(|a| a.outcome).max();
    // Every `assert` may stand in a `when` that does not hold for these arguments.
    run.outcome = worst.unwrap_or(Outcome::Passed);
    run
}

struct Samples {
    count: usize,
    seed: i64,
}

impl Samples {
    /// The place of a number in one sample. It depends on the number alone, so that another part in the design does
    /// not change what the others get.
    fn place(&self, sample: usize, label: &str) -> At {
        let (seed, sample) = (self.seed.to_le_bytes(), (sample as u64).to_le_bytes());
        // The last step of SplitMix64, as FNV leaves near inputs near.
        let mut z = fnv1a64_parts([&seed[..], &sample[..], label.as_bytes()]);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        // 53 bits are what a float holds.
        At::Between((z >> 11) as f64 / (1u64 << 53) as f64)
    }
}

/// Whether the case can run at all, and its samples.
fn ready(w: &World<'_>, case: &Case, tested: &Tested) -> Result<Samples, Box<Diagnostic>> {
    let invalid = |span, message: String| Diagnostic::error(INVALID, span, message);
    let subject = &tested.subject;
    let Some(design) = &case.design else {
        let message = format!("`{subject}` cannot be built without arguments");
        let hint = "give its parameters defaults, or test a module that uses it";
        return Err(Box::new(invalid(tested.span, message).with_hint(hint)));
    };
    // An `assert` of the design that fails leaves its values as they are; other errors leave holes.
    let error = design
        .findings
        .iter()
        .find(|(_, f)| f.severity == Severity::Error && f.code != ASSERT_FAILED);
    if let Some((_, error)) = error {
        let message = match &*case.arguments {
            [] => format!("`{subject}` has errors, the first: {}", error.message),
            of => {
                let of: Vec<String> = of.iter().map(|(n, v)| format!("{n}: {v}")).collect();
                format!(
                    "`{subject}` has errors with {}, the first: {}",
                    of.join(", "),
                    error.message
                )
            }
        };
        let label = format!("[{}]", error.code.as_str());
        let finding = invalid(tested.span, message).with_label(error.loc.span(w.program), label);
        return Err(Box::new(finding));
    }
    if case.assertions.is_empty() {
        return Err(Box::new(invalid(tested.span, "it asserts nothing".to_owned())));
    }
    let Some(plan) = &case.plan else {
        return Ok(Samples { count: 0, seed: 0 });
    };
    let at = plan.loc.span(w.program);
    match usize::try_from(plan.samples) {
        Ok(count) if plan.samples <= MAX_SAMPLES => Ok(Samples {
            count,
            seed: plan.seed,
        }),
        _ => {
            let message = format!("`samples` is 0 to {MAX_SAMPLES}, this is {}", plan.samples);
            Err(Box::new(invalid(at, message)))
        }
    }
}

/// What is known of an assertion so far.
struct State {
    held: Result<Option<bool>, Stopped>,
    seen: Seen,
    /// Those of the nominal run, which the shown courses are of.
    marks: Vec<Mark>,
    /// The sample that `held` and `seen` are of, with its values; `None` for the nominal run.
    sample: Option<(usize, String)>,
    /// The samples that did not hold.
    against: usize,
}

/// An assertion with its answer.
struct Done {
    asserted: Asserted,
    code: Option<Code>,
    /// Where the finding belongs, if not to the assertion.
    at: Option<Span>,
}

impl State {
    fn ask(measure: &mut Measure<'_, '_>, assertion: &Assertion) -> State {
        let held = measure.holds(&assertion.condition);
        let mut seen = std::mem::take(&mut measure.seen);
        State {
            held,
            marks: std::mem::take(&mut seen.marks),
            seen,
            sample: None,
            against: 0,
        }
    }

    /// Whether samples can change the answer.
    fn is_sampled(&self) -> bool {
        self.seen.direct && self.held.is_ok()
    }

    /// Whether it is the sample that the answer is now about.
    fn sample(&mut self, measure: &mut Measure<'_, '_>, assertion: &Assertion, sample: usize) -> bool {
        let held = measure.holds(&assertion.condition);
        if held == Ok(Some(true)) {
            return false;
        }
        self.against += 1;
        // The nominal run says more than a sample, and of the samples the first is as good as any.
        if self.held != Ok(Some(true)) {
            return false;
        }
        self.held = held;
        self.seen = std::mem::take(&mut measure.seen);
        self.seen.direct = true;
        self.sample = Some((sample, measure.farthest()));
        true
    }

    fn finish(self, w: &World<'_>, assertion: &Assertion, samples: usize) -> Done {
        let span = assertion.loc.span(w.program);
        let mut causes = self.seen.causes;
        if let Some((sample, values)) = self.sample {
            causes.push(format!(
                "{} of {samples} samples do not hold; this is sample {}, in which farthest from the middle are: {values}",
                self.against,
                sample + 1,
            ));
        }
        let mut at = None;
        let (outcome, code) = match self.held {
            Ok(Some(true)) => (Outcome::Passed, None),
            Ok(Some(false)) => (Outcome::Failed, Some(ASSERT_FAILED)),
            Ok(None) => (Outcome::Undecided, Some(ASSERT_UNDECIDED)),
            Err(stopped) => {
                causes.insert(0, stopped.message);
                at = stopped.at.map(|loc| loc.span(w.program));
                (Outcome::NotRun, Some(stopped.code))
            }
        };
        if outcome == Outcome::Passed {
            causes.clear();
        }
        Done {
            asserted: Asserted {
                text: source(w, span),
                span,
                outcome,
                measured: self.seen.measured,
                marks: self.marks,
                causes,
            },
            code,
            at,
        }
    }
}

/// `Startup(rise: 100µs)`.
pub fn named(name: &str, arguments: &[(String, String)]) -> String {
    if arguments.is_empty() {
        return name.to_owned();
    }
    let all: Vec<String> = arguments.iter().map(|(n, v)| format!("{n}: {v}")).collect();
    format!("{name}({})", all.join(", "))
}

fn source(w: &World<'_>, span: Span) -> String {
    let file = |id: FileId| w.program.files.iter().find(|f| f.id == id);
    let text = file(span.file).and_then(|f| f.text.get(span.start as usize..span.end as usize));
    let words: Vec<&str> = text.unwrap_or_default().split_whitespace().collect();
    words.join(" ")
}
