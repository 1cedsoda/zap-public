//! The runner with an engine that answers every request with one course for all nets: what tests, runs, samples and
//! findings make of answers. What a real circuit does is in `crates/app/zap/tests/testing.rs`, with ngspice.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::{ProjectWorld, stdlib};
use zap_solvers::sim::{
    Analysis, Axis, EngineId, Kind, Quantity, Request, Response, SimError, Simulator, Trace, Wave,
};

use super::circuit::text;
use super::{Engine, Outcome, Report, WaveKind};
use crate::{Build, BuildOptions};

const DESIGN: &str = "use std::units::*
use std::build::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}
use std::model::draws
use std::test::*

module Main() {
  net vin is Supply
  net out
  net gnd is Return
  let r1 = Resistor(value: 1kΩ ± 1%) { a: vin, b: out }
  let c1 = Capacitor(value: 100nF ± 10%) { a: out, b: gnd }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: out, b: gnd }
}
";

fn build(tests: &str) -> Build {
    let base = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"t\"\n")
        .file("src/main.zap", format!("{DESIGN}{tests}"))
        .build()
        .unwrap();
    let files = ProjectWorld::new(base, stdlib::embedded());
    let main = VPath::new("src/main.zap").unwrap();
    let root = files.resolve(&Root::Project, &main).unwrap();
    Build::new(Arc::new(files), root, BuildOptions::default())
}

fn probed(tests: &str, probes: &[&str]) -> Report {
    let engine = Engine {
        simulator: Arc::new(Line::default()),
        timeout: Duration::from_secs(1),
    };
    let probes: Vec<String> = probes.iter().map(|p| (*p).to_owned()).collect();
    let report = build(tests).test(Some(&engine), &|_| true, &probes);
    let errors: Vec<_> = report.errors.iter().map(|e| &e.message).collect();
    assert!(errors.is_empty(), "{errors:?}");
    report
}
/// Rises in a line from 0 V to the end of the first ramp over the first half of the run, times the value of `r1` in kΩ.
#[derive(Default)]
struct Line {
    asked: Mutex<Vec<Request>>,
    /// Instead of `r1` in kΩ this of `r1` and `r2` in kΩ.
    factor: Option<fn(f64, f64) -> f64>,
}

impl Simulator for Line {
    fn engine(&self) -> Result<EngineId, SimError> {
        Ok(EngineId {
            name: "line".to_owned(),
            version: "1".to_owned(),
            adapter: 1,
        })
    }

    fn simulate(&self, request: &Request, _timeout: Duration) -> Result<Response, SimError> {
        request.validate()?;
        self.asked.lock().unwrap().push(request.clone());
        let Analysis::Transient { stop, .. } = request.analysis else {
            panic!("only transients here");
        };
        let elements = &request.circuit.elements;
        let end = elements.iter().find_map(|e| match &e.kind {
            Kind::VoltageSource {
                wave: Wave::Linear { points },
                ..
            } => points.last().map(|p| p.1),
            _ => None,
        });
        let kiloohms = |name: &str| {
            let own = elements.iter().find_map(|e| match e.kind {
                Kind::Resistor { ohms } if e.name == name => Some(ohms / 1e3),
                _ => None,
            });
            own.unwrap_or(1.0)
        };
        let factor = self.factor.unwrap_or(|r1, _| r1);
        let end = end.unwrap() * factor(kiloohms("r1"), kiloohms("r2"));
        let traces = request.probes.iter().map(|probe| Trace {
            probe: probe.clone(),
            real: vec![0.0, end, end],
            imaginary: Vec::new(),
        });
        Ok(Response {
            schema: request.schema,
            engine: self.engine()?,
            axis: Some(Axis {
                quantity: Quantity::Time,
                values: vec![0.0, stop / 2.0, stop],
            }),
            traces: traces.collect(),
            notes: Vec::new(),
        })
    }
}

fn run(tests: &str) -> (Report, Vec<Request>) {
    run_as(None, tests)
}

fn run_as(factor: Option<fn(f64, f64) -> f64>, tests: &str) -> (Report, Vec<Request>) {
    let line = Arc::new(Line {
        factor,
        ..Line::default()
    });
    let engine = Engine {
        simulator: line.clone(),
        timeout: Duration::from_secs(1),
    };
    let report = build(tests).test(Some(&engine), &|_| true, &[]);
    let asked = line.asked.lock().unwrap().clone();
    (report, asked)
}

fn codes(report: &Report) -> Vec<&str> {
    report.diagnostics().map(|d| d.code.as_str()).collect()
}

const RUN: &str = "let r = transient(stop: 1ms, step: 1µs, supply: [ramp(vin, from: 0V, to: 4V, in: 10µs)])";

#[test]
fn a_test_passes_or_says_what_was_measured() {
    let (report, asked) = run(&format!(
        "test Good for Main {{
  {RUN}
  assert r.v(out).reaches(3.9V .. 4.1V, by: 0.6ms)
  assert r.v(out).settled(within: 1%, by: 0.6ms)
  assert r.v(out).max <= 4.1V
  assert r.v(out).level(at: 0.25ms) >= 1.9V
}}
test Slow for Main {{
  {RUN}
  assert r.v(out).reaches(3.9V .. 4.1V, by: 0.2ms) because \"the next part waits for it\"
}}
"
    ));
    let outcomes: Vec<(&str, Outcome)> = report.tests.iter().map(|t| (&*t.name, t.outcome)).collect();
    assert_eq!(
        outcomes,
        [("Good", Outcome::Passed), ("Slow", Outcome::Failed)],
        "{report:#?}"
    );
    // The assertions of one test share the run.
    assert_eq!(asked.len(), 2);
    let found: Vec<_> = report.diagnostics().collect();
    let [failure] = found.as_slice() else {
        panic!("{found:#?}")
    };
    assert_eq!(failure.code.as_str(), "assert.failed");
    assert_eq!(
        failure.message,
        "`Slow` fails: the next part waits for it: `out` is 1.6 V at 200 µs and stays inside 3.9 V to 4.1 V from 500 µs \
         on"
    );
    let waves = &report.tests[0].runs[0].waves;
    assert_eq!(waves.len(), 1);
    assert_eq!(waves[0].points.last(), Some(&(1e-3, 4.0)));
}

/// A variant without `r2` is a circuit without it, for the simulator and for the operating point.
#[test]
fn a_part_that_is_not_fitted_has_no_model() {
    let of = |patch: &str| {
        run(&format!(
            "context Default {{
  root: Main()
  {patch}
}}
test Loaded for Main {{
  {RUN}
  assert r.v(out).max <= 100V
}}
test Still for Main {{
  let r = operating_point(supply: [ramp(vin, from: 0V, to: 4V, in: 0s)])
  assert r.v(out).min >= 3.9V
}}
"
        ))
    };
    let names = |asked: &[Request]| -> Vec<String> {
        let elements = asked[0].circuit.elements.iter().map(|e| e.name.clone());
        elements
            .filter(|n| ["r1", "r2", "c1"].contains(&n.as_str()))
            .collect()
    };
    let (report, asked) = of("");
    assert_eq!(names(&asked).len(), 3, "{:?}", asked[0].circuit);
    assert_eq!(report.tests[1].outcome, Outcome::Failed);
    let (report, asked) = of("override r2 { fitted: false }");
    let left = names(&asked);
    assert!(left.len() == 2 && !left.contains(&"r2".to_owned()), "{left:?}");
    assert_eq!(report.tests[1].outcome, Outcome::Passed, "{report:#?}");
}

#[test]
fn without_a_simulator_nothing_that_needs_one_passes() {
    let build = build(&format!(
        "test Course for Main {{
  {RUN}
  assert r.v(out).max <= 100V
}}
test Rest for Main {{
  let r = operating_point(supply: [ramp(vin, from: 0V, to: 4V, in: 0s)])
  assert r.v(out).max <= 2.03V
  assert r.v(out).min >= 1.97V
}}
"
    ));
    let report = build.test(None, &|_| true, &[]);
    let outcomes: Vec<Outcome> = report.tests.iter().map(|t| t.outcome).collect();
    assert_eq!(outcomes, [Outcome::NotRun, Outcome::Passed], "{report:#?}");
    assert_eq!(codes(&report), ["test.no_simulator"]);
    let one = build.test(None, &|name| name == "Rest", &[]);
    assert_eq!(one.tests.len(), 1);
}

#[test]
fn lists_run_in_every_combination() {
    let (report, _) = run(
        "test Sweep(to: Voltage = [2V, 5V], limit: Voltage = [3V, 6V]) for Main {
  let r = transient(stop: 1ms, step: 1µs, supply: [ramp(vin, from: 0V, to: to, in: 10µs)])
  assert r.v(out).max <= limit
}
",
    );
    let [test] = report.tests.as_slice() else {
        panic!("{report:#?}")
    };
    let runs: Vec<(String, Outcome)> = test
        .runs
        .iter()
        .map(|r| (super::named(&test.name, &r.arguments), r.outcome))
        .collect();
    let expected = [
        ("Sweep(to: 2V, limit: 3V)", Outcome::Passed),
        ("Sweep(to: 2V, limit: 6V)", Outcome::Passed),
        ("Sweep(to: 5V, limit: 3V)", Outcome::Failed),
        ("Sweep(to: 5V, limit: 6V)", Outcome::Passed),
    ];
    let expected = expected.map(|(name, outcome)| (name.to_owned(), outcome));
    assert_eq!(runs, expected, "{report:#?}");
}

#[test]
fn samples_follow_their_seed() {
    let sampled = |seed: i64, limit: &str| {
        run(&format!(
            "test Spread for Main {{
  plan(samples: 40, seed: {seed})
  {RUN}
  assert r.v(out).max <= {limit}
}}
"
        ))
    };
    let ohms = |asked: &[Request]| -> Vec<u64> {
        let r1 = |r: &Request| {
            r.circuit.elements.iter().find_map(|e| match e.kind {
                Kind::Resistor { ohms } if e.name == "r1" => Some(ohms.to_bits()),
                _ => None,
            })
        };
        asked.iter().filter_map(r1).collect()
    };
    let (wide, first) = sampled(7, "4.05V");
    assert_eq!(wide.tests[0].outcome, Outcome::Passed, "{wide:#?}");
    assert_eq!((wide.tests[0].runs[0].samples, first.len()), (40, 41));
    assert_eq!(ohms(&first), ohms(&sampled(7, "4.05V").1));
    assert_ne!(ohms(&first), ohms(&sampled(8, "4.05V").1));
    let different: BTreeSet<u64> = ohms(&first).into_iter().collect();
    assert_eq!(different.len(), 41);

    let (narrow, _) = sampled(7, "4.01V");
    assert_eq!(narrow.tests[0].outcome, Outcome::Failed);
    let causes = &narrow.tests[0].runs[0].assertions[0].causes;
    assert!(causes[0].contains("of 40 samples do not hold"), "{causes:?}");
}

#[test]
fn the_worst_case_is_at_the_ends_of_the_tolerances() {
    let (report, _) = run(&format!(
        "test Worst for Main {{
  {RUN}
  assert worst_case(r.v(out).max) <= 4.0401V
  assert worst_case(r.v(out).max) <= 4.0399V
}}
"
    ));
    let assertions = &report.tests[0].runs[0].assertions;
    let outcomes: Vec<Outcome> = assertions.iter().map(|a| a.outcome).collect();
    assert_eq!(outcomes, [Outcome::Passed, Outcome::Failed], "{assertions:#?}");
    let said = assertions[1].causes.join("; ");
    assert!(said.contains("moved most by: `r1` resistance"), "{said}");
    // Nothing but `r1` moves the line.
    let measured = "over the 2 corners of its tolerances (k = 1) the value is 3.96 V to 4.04 V";
    assert!(assertions[1].measured[0].ends_with(measured), "{assertions:#?}");
}

/// What two numbers do together is found in the corner of both, though the sum of what each does alone is another.
#[test]
fn numbers_that_change_each_others_direction_meet_in_every_corner() {
    let both = |r1: f64, r2: f64| 1.0 + 1000.0 * (r1 - 1.0) * (r2 - 1.0) + 0.1 * (r1 + r2 - 2.0);
    let (report, _) = run_as(
        Some(both),
        &format!(
            "test Worst for Main {{\n  {RUN}\n  assert worst_case(r.v(out).max) in 3.59V .. 4.41V\n}}\n"
        ),
    );
    let assertion = &report.tests[0].runs[0].assertions[0];
    let measured = "over the 4 corners of its tolerances (k = 2) the value is 3.6 V to 4.408 V";
    assert!(assertion.measured[0].ends_with(measured), "{assertion:#?}");
    assert_eq!(assertion.outcome, Outcome::Passed);
}

/// `k` bounds the corners: the numbers of least influence stand together.
#[test]
fn many_tolerances_have_no_more_corners() {
    let loads: String = (0..8)
        .map(|i| format!("  draws(out, gnd, Range {{ min: 0A, max: 1mA, nominal: 0.{i}mA }})\n"))
        .collect();
    let (report, asked) = run(&format!(
        "test Worst for Main {{\n{loads}  {RUN}\n  assert worst_case(r.v(out).max) <= 5V\n}}\n"
    ));
    let run = &report.tests[0].runs[0];
    assert_eq!(run.outcome, Outcome::Passed, "{report:#?}");
    assert!(asked.len() <= 1 + 2 * 11 + 32, "{}", asked.len());
}

#[test]
fn the_worst_corner_and_the_samples_have_curves() {
    let (report, _) = run(&format!(
        "test Spread for Main {{
  plan(samples: 40, seed: 7)
  {RUN}
  assert worst_case(r.v(out).max) <= 4.0399V
  assert r.v(out).max <= 4.01V
}}
"
    ));
    let waves = &report.tests[0].runs[0].waves;
    let end = |kind| {
        let mut ends = waves.iter().filter(|w| w.kind == kind);
        let end = ends.next().and_then(|w| w.points.last()).unwrap().1;
        assert_eq!(ends.next(), None, "{kind:?}");
        end
    };
    assert!((end(WaveKind::Nominal) - 4.0).abs() < 1e-9);
    assert!((end(WaveKind::Highest) - 4.04).abs() < 1e-9);
    let (low, high) = (end(WaveKind::SamplesLow), end(WaveKind::SamplesHigh));
    assert!(
        (3.96..3.98).contains(&low) && (4.02..4.04).contains(&high),
        "{low} {high}"
    );
    assert!((4.01..=high).contains(&end(WaveKind::Sample)));
    // The least greatest value is no worst case of a greatest one.
    assert_eq!(waves.len(), 5);
}

#[test]
fn a_typical_value_leaves_the_worst_case_open() {
    let (report, _) = run(&format!(
        "test Worst for Main {{
  draws(out, gnd, Range {{ nominal: 0A }})
  {RUN}
  assert r.v(out).max <= 4.0401V
  assert worst_case(r.v(out).max) <= 4.0401V
  assert worst_case(r.v(out).max) <= 4.0399V
}}
"
    ));
    let run = &report.tests[0].runs[0];
    let outcomes: Vec<Outcome> = run.assertions.iter().map(|a| a.outcome).collect();
    assert_eq!(
        outcomes,
        [Outcome::Passed, Outcome::Undecided, Outcome::Failed],
        "{report:#?}"
    );
    let why = "no worst case is known of what has only a typical value: current 0 A";
    assert_eq!(run.assertions[1].causes, [why]);
    let note = "only a typical value is stated, and that is simulated: current 0 A";
    assert!(run.notes.iter().any(|n| n == note), "{:?}", run.notes);
}

#[test]
fn what_cannot_be_asked_is_said_and_never_passes() {
    for (body, message) in [
        ("draws(out, gnd, 1mA)", "it asserts nothing"),
        (
            "plan(alternates: true)
  let r = operating_point(supply: [ramp(vin, from: 0V, to: 4V, in: 0s)])
  assert r.v(out).max <= 3V",
            "no verified alternates",
        ),
        (
            "plan(samples: 1001)
  let r = operating_point(supply: [ramp(vin, from: 0V, to: 4V, in: 0s)])
  assert r.v(out).max <= 3V",
            "`samples` is 0 to 1000",
        ),
        (
            "let r = transient(stop: 1ms, step: 1µs, supply: [ramp(vin, from: 0V, to: 4V, in: 10µs)])
  assert r.v(out).level(at: 2ms) <= 9V",
            "the run ends at 1 ms",
        ),
        (
            "let r = operating_point(supply: [ramp(vin, from: 0V, to: 4V, in: 0s)])
  assert r.gain(out, frequency: 1kHz) <= 1",
            "`gain` is about a frequency response",
        ),
    ] {
        let (report, _) = run(&format!("test Odd for Main {{\n  {body}\n}}\n"));
        assert_eq!(report.tests[0].outcome, Outcome::NotRun, "{body}: {report:#?}");
        assert_eq!(codes(&report), ["test.invalid"], "{body}");
        let said = report.diagnostics().next().unwrap().message.clone();
        assert!(said.contains(message), "{body}: {said}");
    }
}

#[test]
fn a_program_with_errors_runs_no_test() {
    let (report, asked) = run("test T for Main {
  let r = operating_point(supply: [])
  assert r.v(nowhere).max <= 3V
}
");
    assert_eq!((report.tests[0].outcome, asked.len()), (Outcome::NotRun, 0));
    assert_eq!(codes(&report), ["name.unresolved"]);
}

#[test]
fn numbers_read_well() {
    for (value, unit, expected) in [
        (3.3, "V", "3.3 V"),
        (0.000_412_34, "s", "412.3 µs"),
        (0.999_96, "V", "1 V"),
        (-0.002, "A", "-2 mA"),
        (0.0, "V", "0 V"),
        (12_000.0, "", "12000"),
        (1.0, "%", "1%"),
    ] {
        assert_eq!(text(value, unit), expected);
    }
}

/// The design with these declarations before the tests, and `inside` in the body of `Main`.
fn run_with(files: &[(&str, &str)], declared: &str, inside: &str, tests: &str) -> (Report, Vec<Request>) {
    let main = DESIGN.replace("  net out\n", &format!("  net out\n{inside}"));
    run_in(files, &main, &format!("{declared}{tests}"))
}

const REST: &str = "let r = operating_point(supply: [ramp(vin, from: 0V, to: 4V, in: 0s)])";

#[test]
fn an_answer_that_needs_a_part_without_a_model_fails() {
    let blob = "component Blob() {\n  port a: Net\n  port b: Net\n}\n";
    let on_out = "  let blob = Blob() { a: out, b: gnd }\n";
    for run in [RUN, REST] {
        let tests = format!("test T for Main {{\n  {run}\n  assert r.v(out).max <= 9V\n}}\n");
        let (report, asked) = run_with(&[], blob, on_out, &tests);
        assert_eq!(codes(&report), ["test.no_model"], "{report:#?}");
        assert_eq!((report.tests[0].outcome, asked.len()), (Outcome::NotRun, 0));
        let said = &report.tests[0].findings[0].message;
        assert!(
            said.contains("no model: the voltage of `out` depends on `blob`"),
            "{said}"
        );

        // Beside the ramp, which holds its net whatever flows, it changes nothing.
        let (report, _) = run_with(&[], blob, "  let blob = Blob() { a: vin, b: gnd }\n", &tests);
        assert_eq!(report.tests[0].outcome, Outcome::Passed, "{report:#?}");

        // A model without a number is none.
        let open = "component Blob() {\n  port a: Net\n  port b: Net\n  draws(a, b, >= 1mA)\n}\n";
        let (report, _) = run_with(&[], open, on_out, &tests);
        assert_eq!(codes(&report), ["test.no_model"], "{report:#?}");
        let said = &report.tests[0].findings[0].message;
        assert!(said.contains("`blob` (its current has no bounds)"), "{said}");

        // A contact leads out of the design.
        let plug = "component Blob() {\n  port a: Net\n  port b: Net\n  contacts(a)\n  contacts(b)\n}\n";
        let (report, _) = run_with(&[], plug, on_out, &tests);
        assert_eq!(report.tests[0].outcome, Outcome::Passed, "{report:#?}");
    }
}

#[test]
fn a_typical_value_feeds_a_run_and_bounds_nothing() {
    let chip =
        "component Chip() {\n  port a: Net\n  port b: Net\n  draws(a, b, Range { nominal: 10µA })\n}\n";
    let on_out = "  let chip = Chip() { a: out, b: gnd }\n";
    let tests = format!(
        "test Course for Main {{
  {RUN}
  assert worst_case(r.v(out).max) <= 9V
}}
test Rest for Main {{
  {REST}
  assert r.v(out).max <= 9V
}}
"
    );
    let (report, _) = run_with(&[], chip, on_out, &tests);
    let outcomes: Vec<Outcome> = report.tests.iter().map(|t| t.outcome).collect();
    assert_eq!(outcomes, [Outcome::Undecided, Outcome::NotRun], "{report:#?}");
    assert_eq!(codes(&report), ["assert.undecided", "test.no_model"]);
    let notes = &report.tests[0].runs[0].notes;
    let said = "only a typical value is stated, and that is simulated: `chip` current 10 µA";
    assert!(notes.iter().any(|n| n == said), "{notes:?}");
}

#[test]
fn a_model_of_the_maker_is_joined_by_the_names_of_its_pins() {
    let library = "* AMP1\n.subckt amp1 VEE out\n+ IN gain=2\ne1 OUT VEE IN VEE {gain}\n.ends\n";
    let amplifier = |pins: &str| {
        format!(
            "component Amp() {{
  port a: Net
  port y: Net
  port gnd: Net
  provide(y, voltage: 1V)
  resists(a, gnd, 1kΩ)
  simulates(\"../models/amp.lib\", name: \"AMP1\", pins: {{{pins}}}, origin: \"example.com\", licence: \"MIT\")
}}
"
        )
    };
    let inside = "  net y\n  let amp = Amp() { a: out, y: y, gnd: gnd }\n";
    let tests = format!("test T for Main {{\n  {RUN}\n  assert r.v(y).max <= 9V\n}}\n");
    let files = [("models/amp.lib", library)];
    let good = amplifier("\"IN\": a, \"OUT\": y, \"VEE\": gnd");
    let (report, asked) = run_with(&files, &good, inside, &tests);
    assert_eq!(report.tests[0].outcome, Outcome::Passed, "{report:#?}");
    let circuit = &asked[0].circuit;
    assert_eq!(circuit.models, [library]);
    let of_part: Vec<_> = circuit.elements.iter().filter(|e| e.name == "amp").collect();
    assert_eq!(
        of_part.len(),
        1,
        "it takes the place of all other models: {of_part:?}"
    );
    assert_eq!(of_part[0].nodes, ["gnd", "y", "out"]);
    let notes = report.tests[0].runs[0].notes.join("\n");
    assert!(
        notes.contains("`amp` has the model `AMP1` of its maker from example.com"),
        "{notes}"
    );

    for (pins, name, code, said) in [
        (
            "\"IN\": a, \"VEE\": gnd",
            "amp.lib",
            "model.pins",
            "no net is stated for its pin `out`",
        ),
        (
            "\"IN\": a, \"OUT\": y, \"VEE\": gnd, \"EN\": a",
            "amp.lib",
            "model.pins",
            "it has no pin `EN`",
        ),
        (
            "\"IN\": a, \"OUT\": y, \"VEE\": gnd",
            "other.lib",
            "import.missing",
            "there is no file",
        ),
    ] {
        let declared = amplifier(pins).replace("amp.lib", name);
        let (report, asked) = run_with(&files, &declared, inside, &tests);
        assert_eq!((codes(&report), asked.len()), (vec![code], 0), "{report:#?}");
        let finding = &report.tests[0].findings[0];
        assert!(finding.message.contains(said), "{}", finding.message);
    }
}

fn run_in(files: &[(&str, &str)], main: &str, tests: &str) -> (Report, Vec<Request>) {
    let main = main.replace("use std::model::draws", "use std::model::*");
    let mut world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"t\"\n")
        .file("src/main.zap", format!("{main}{tests}"));
    for (path, text) in files {
        world = world.file((*path).to_owned(), (*text).to_owned());
    }
    let files = ProjectWorld::new(world.build().unwrap(), stdlib::embedded());
    let root = files
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let line = Arc::new(Line::default());
    let engine = Engine {
        simulator: line.clone(),
        timeout: Duration::from_secs(1),
    };
    let report =
        Build::new(Arc::new(files), root, BuildOptions::default()).test(Some(&engine), &|_| true, &[]);
    let asked = line.asked.lock().unwrap().clone();
    (report, asked)
}

/// Every part of `std::parts` states a model, or a test that needs one says that it has none.
#[test]
fn every_curated_part_has_a_model_or_the_test_fails() {
    // Two pins of each on `out` and ground: a part is simulated as a whole or not at all.
    let parts = [
        ("Abm8Crystal12mhz", "a: out, b: gnd"),
        ("Ap2112k33", "vin: out, gnd: gnd"),
        ("Ap2112k33TechPublic", "vin: out, gnd: gnd"),
        ("Blm18kg601", "a: out, b: gnd"),
        ("Bzx84c3v3", "cathode: out, anode: gnd"),
        ("Esda6v1l", "cathode: out, anode: gnd"),
        ("LtstC191kgkt", "anode: out, cathode: gnd"),
        ("Rp2040", "pwr.vcc: out, pwr.gnd: gnd"),
        ("Sdfl2012s100k", "a: out, b: gnd"),
        ("Tmp1075", "pwr.vcc: out, pwr.gnd: gnd"),
        ("Tps563201", "vin: out, gnd: gnd"),
        ("Usb4105", "pin[Vbus]: out, pin[Gnd]: gnd"),
        ("Usb4105Stake060", "pin[Vbus]: out, pin[Gnd]: gnd"),
        ("Usb4105Stake120", "pin[Vbus]: out, pin[Gnd]: gnd"),
        ("Usblc62sc6", "vbus: out, gnd: gnd"),
        ("W25q16jv", "pwr.vcc: out, pwr.gnd: gnd"),
        ("Zhcs1000", "anode: out, cathode: gnd"),
    ];
    let std = include_str!("../../../../../spec/std/parts.zap");
    let mut declared: Vec<&str> = std
        .lines()
        .filter_map(|l| l.strip_prefix("component ")?.split(['(', ' ']).next())
        .collect();
    declared.sort_unstable();
    assert_eq!(
        declared,
        parts.map(|(name, _)| name),
        "a new part belongs in this list"
    );
    let mut without = Vec::new();
    for (name, pins) in parts {
        let tests = format!(
            "use std::parts::{name}\nuse std::connector::UsbCPin\n\
             test T for Main {{\n  {RUN}\n  assert r.v(out).max <= 9V\n}}\n"
        );
        let inside = format!("  let part = {name}() {{ {pins}, _: nc }}\n");
        let (report, _) = run_with(&[], "", &inside, &tests);
        match codes(&report).as_slice() {
            [] => assert_eq!(report.tests[0].outcome, Outcome::Passed, "{name}"),
            ["test.no_model"] => without.push(name),
            _ => panic!("{name}: {report:#?}"),
        }
    }
    assert_eq!(
        without,
        ["Tps563201"],
        "`std::model` has no converter that switches"
    );
}

#[test]
fn a_limit_is_marked_on_the_curve_it_is_about() {
    let report = probed(
        &format!(
            "test Limits for Main {{
  {RUN}
  assert r.v(out).max <= 5V
  assert r.v(out).min >= -1V and r.v(out).level(at: 600µs) in 3V .. 5V
  assert worst_case(r.v(out).max) <= 5V
  assert r.v(out).reaches(3V .. 5V, by: 800µs)
  assert r.v(out).max >= 3V
}}
"
        ),
        &[],
    );
    assert!(
        report.tests[0].findings.is_empty(),
        "{:?}",
        report.tests[0].findings
    );
    let run = &report.tests[0].runs[0];
    let marks = |i: usize| -> Vec<_> {
        let marks = run.assertions[i].marks.iter();
        marks
            .map(|m| (&*m.net, m.from, m.until, m.low, m.high, m.corners))
            .collect()
    };
    let whole = |low, high, corners| ("out", 0.0, 1e-3, low, high, corners);
    assert_eq!(marks(0), [whole(None, Some(5.0), false)]);
    let level = ("out", 600e-6, 600e-6, Some(3.0), Some(5.0), false);
    assert_eq!(marks(1), [whole(Some(-1.0), None, false), level]);
    assert_eq!(marks(2), [whole(None, Some(5.0), true)]);
    assert_eq!(marks(3), [("out", 800e-6, 1e-3, Some(3.0), Some(5.0), false)]);
    // That the greatest value is above something is no limit for the whole curve.
    assert_eq!(marks(4), []);
}

#[test]
fn a_probe_shows_a_net_that_nothing_asserts() {
    let good = format!("test Good for Main {{\n  {RUN}\n  assert r.v(out).max <= 5V\n}}\n");
    let rest = "test Rest for Main {
  let r = operating_point(supply: [ramp(vin, from: 0V, to: 4V, in: 0s)])
  assert r.v(vin).max <= 5V
}
";
    let report = probed(&format!("{good}{rest}"), &["vin", "out", "nowhere"]);
    let [good, rest] = &report.tests[..] else {
        panic!("{report:?}")
    };
    let nets: Vec<&str> = good.runs[0].waves.iter().map(|w| &*w.net).collect();
    assert_eq!(nets, ["out", "vin"]);
    // The bend and the ends say all of a line that rises and stays.
    assert_eq!(
        good.runs[0].waves[1].points,
        [(0.0, 0.0), (5e-4, 4.0), (1e-3, 4.0)]
    );
    assert_eq!(good.runs[0].unseen, ["`nowhere` is no net of what is tested"]);
    let expected = "`vin` has no curve: nothing is simulated over time here";
    assert_eq!(rest.runs[0].unseen[0], expected);
    assert_eq!(good.outcome, Outcome::Passed);
}
