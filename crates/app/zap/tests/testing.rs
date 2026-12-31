// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap test` with ngspice: the sensor node of `examples` starts up as its test says, a fault built into it fails
//! that test with its reason, and a session answers the query `tests` and shows the findings.
//!
//! These tests need ngspice and fail without it: `export ZAP_NGSPICE=$(tools/ngspice.sh)`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde_json::Value;
use zap::server::{Host, drain, load_dir};
use zap_client::{Client, Event};
use zap_protocol::testing::{TestOutcome, TestReport, WaveKind};
use zap_protocol::{Hello, Query, QueryResult, Role, Subscription};
use zap_session::editor::{Editor, ProjectFiles};

const WAIT: Duration = Duration::from_secs(180);
const MANIFEST: &str = "[package]\nname = \"node\"\n";

/// Fails here, with what to do, rather than as a test of the design that did not run.
fn need_ngspice() {
    let engine = zap::sim::Simulation::new(&zap::sim::Settings::from_process()).engine();
    if let Err(e) = engine {
        panic!(
            "SIMULATION ENGINE MISSING, this test cannot run: {}. Install ngspice or run \
             `export ZAP_NGSPICE=$(tools/ngspice.sh)`; tools/gates.sh does that.",
            e.detail()
        );
    }
}

fn directory(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("testing-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        // What a run wrote is not the example.
        if [".zap", "out"].iter().any(|own| entry.file_name() == *own) {
            continue;
        }
        let to = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy(&entry.path(), &to),
            false => fs::write(to, fs::read(entry.path()).unwrap()).unwrap(),
        }
    }
}

/// A copy of the sensor node, each (old, new) replaced in its main file.
fn sensor_node(name: &str, changes: &[(&str, &str)]) -> PathBuf {
    let dir = directory(name);
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    copy(&example, &dir);
    let file = dir.join("src/main.zap");
    let mut main = fs::read_to_string(&file).unwrap();
    for (old, new) in changes {
        assert_eq!(main.matches(old).count(), 1, "`{old}` is in the sensor node once");
        main = main.replace(old, new);
    }
    fs::write(file, main).unwrap();
    dir
}

fn project(name: &str, files: &[(String, String)]) -> PathBuf {
    let dir = directory(name);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("zap.toml"), MANIFEST).unwrap();
    for (path, text) in files {
        fs::write(dir.join("src").join(path), text).unwrap();
    }
    dir
}

/// Exit code, standard output and standard error of `zap test`.
fn zap_test(dir: &Path, args: &[&str], ngspice: Option<&str>) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zap"));
    command.arg("test").arg(dir).args(args).env_remove("ZAP_STD");
    if let Some(program) = ngspice {
        command.env(zap::sim::NGSPICE_VAR, program);
    }
    let done = command.output().unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        done.status.code().unwrap(),
        text(&done.stdout),
        text(&done.stderr),
    )
}

fn report(json: &str) -> TestReport {
    serde_json::from_str(json).unwrap()
}

#[test]
fn the_sensor_node_starts_up() {
    need_ngspice();
    let dir = sensor_node("startup", &[]);
    let (code, out, err) = zap_test(&dir, &["--message-format", "json"], None);
    assert_eq!((code, &*err), (0, ""), "{out}");
    let report = report(&out);
    assert_eq!((report.summary.passed, report.findings.len()), (1, 0));
    let test = &report.tests[0];
    assert_eq!(
        (&*test.name, &*test.subject, test.runs.len()),
        ("Startup", "Main", 2)
    );
    let location = test.location.as_ref().unwrap();
    assert_eq!(location.file, "src/main.zap");
    for run in &test.runs {
        assert_eq!(run.assertions.len(), 3);
        assert!(
            run.simulations > 10,
            "corners were simulated: {}",
            run.simulations
        );
        // 3.3 V at the end, and on the way never more than the flash takes.
        let wave = run.waves.iter().find(|w| w.net == "v3").unwrap();
        assert_eq!(
            (wave.stop_ps, wave.times_ps.last()),
            (6_000_000_000, Some(&6_000_000_000))
        );
        assert_eq!(wave.times_ps.len(), wave.microvolts.len());
        assert!(
            (3..500).contains(&wave.microvolts.len()),
            "{}",
            wave.microvolts.len()
        );
        let end = *wave.microvolts.last().unwrap();
        assert!((3_290_000..=3_310_000).contains(&end), "{end}");
        assert!(wave.microvolts.iter().all(|v| *v < 3_600_000));
        let marks = run.assertions.iter().map(|a| {
            let [mark] = &a.marks[..] else { panic!("{a:?}") };
            assert_eq!((mark.run, &*mark.net), (0, "v3"));
            (
                mark.from_ps,
                mark.until_ps,
                mark.low_uv,
                mark.high_uv,
                mark.corners,
            )
        });
        let (at, end) = (3_000_000_000, 6_000_000_000);
        let expected = [
            (at, end, Some(3_135_000), Some(3_600_000), false),
            (at, at, Some(3_135_000), None, true),
            (0, end, None, Some(3_600_000), true),
        ];
        assert_eq!(marks.collect::<Vec<_>>(), expected);
    }
    // What no assertion reads is there when it is probed, and what has no curve says why.
    let probed = ["--message-format", "json", "--probe", "usb.vcc", "--probe", "v9"];
    let (code, out, _) = zap_test(&dir, &probed, None);
    assert_eq!(code, 0);
    for run in &self::report(&out).tests[0].runs {
        let (nominal, corners): (Vec<_>, Vec<_>) = run.waves.iter().partition(|w| w.kind.is_nominal());
        let nets: Vec<&str> = nominal.iter().map(|w| &*w.net).collect();
        assert_eq!(nets, ["v3", "usb.vcc"]);
        // The sheet calls it after the port of the rail.
        assert_eq!(nominal[0].drawn.as_deref(), Some("rail.vcc"));
        assert_eq!(nominal[1].microvolts.last(), Some(&5_000_000));
        // The end of the rail in its worst corners is above and below the nominal one.
        let end = |kind| {
            let wave = corners.iter().find(|w| w.kind == kind).unwrap();
            *wave.microvolts.last().unwrap()
        };
        assert!(end(WaveKind::Lowest) < 3_300_000 && end(WaveKind::Highest) > 3_300_000);
        assert_eq!(run.unseen, ["`v9` is no net of what is tested"]);
    }
    // The second time everything is in the cache of the project, for people.
    let (code, out, _) = zap_test(&dir, &["--name", "Start"], None);
    assert_eq!(code, 0);
    assert!(out.starts_with("Startup for Main: passed\n"), "{out}");
    assert!(out.ends_with("1 passed\n"), "{out}");
    assert_eq!(zap_test(&dir, &["--name", "Nothing"], None).0, 2);
}

#[test]
fn a_fault_fails_with_its_reason() {
    need_ngspice();
    // A charger that gives too little: the regulator has no headroom behind the diode.
    let low = sensor_node("low", &[("to: 5V ± 5%, in: rise", "to: 3.6V ± 5%, in: rise")]);
    let (code, out, err) = zap_test(&low, &[], None);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("Startup for Main: FAILED"), "{out}");
    for part in [
        "error[assert.failed]: `Startup(rise: 500µs)` fails: the USB of the RP2040 needs 3.135 V, 3 ms after the plug: `v3` is ",
        "at 3 ms the regulator `ldo` has ",
        " at its input `vin` and needs ",
        "(likewise in 2 of 2 runs)",
    ] {
        assert!(err.contains(part), "no `{part}` in {err}");
    }

    // An output capacitor a thousand times too large, which the current limit fills too slowly.
    let slow = sensor_node(
        "slow",
        &[(
            "let c_out = Capacitor(value: 1µF ± 10%",
            "let c_out = Capacitor(value: 1mF ± 10%",
        )],
    );
    // The reason is in the message itself: the list of the editor shows no hints.
    let message = err.lines().next().unwrap();
    assert!(message.contains("the regulator `ldo` has"), "{message}");
    let (code, _, err) = zap_test(&slow, &[], None);
    assert_eq!(code, 1, "{err}");
    let reason = "the regulator `ldo` gives its limit of 600 mA and that is not enough yet";
    assert!(err.contains(reason), "{err}");
}

#[test]
fn without_ngspice_the_test_did_not_run() {
    let dir = sensor_node("engine", &[]);
    let missing = Some("/nonexistent/ngspice");
    let (code, out, _) = zap_test(&dir, &["--message-format", "json"], missing);
    assert_eq!(code, 1);
    let report = report(&out);
    assert_eq!((report.summary.passed, report.summary.not_run), (0, 1));
    let codes: Vec<&str> = report.findings.iter().map(|f| &*f.code).collect();
    assert_eq!(codes, ["test.no_simulator"]);
}

/// The rest of the rail with each part the lock has verified, solved in the core: this needs no ngspice.
#[test]
fn the_sensor_node_rests_with_every_alternate() {
    let rest = "test Rest for Main {
  plan(alternates: true)
  draws(v3, gnd, 0A .. 100mA)
  let r = operating_point(supply: [ramp(usb.vcc, from: 5V, to: 5V, in: 0s)])
  assert r.v(v3).min >= 3.135V
}
test Startup(";
    let dir = sensor_node("alternates", &[("test Startup(", rest)]);
    let (code, out, err) = zap_test(&dir, &["--name", "Rest", "--message-format", "json"], None);
    assert_eq!(code, 0, "{out}{err}");
    let runs = &report(&out).tests[0].runs;
    assert!(runs[0].arguments.is_empty(), "the chosen parts come first");
    let named = |path: &str, mpn: &str| {
        let argument = [(path.to_owned(), mpn.to_owned())];
        runs.iter().filter(|r| r.arguments == argument).count()
    };
    assert_eq!(named("c_out", "GRM21BR71H105KA12L"), 1);
    assert!(runs.len() > 20, "{}", runs.len());
}
/// A low pass of 1 kΩ and 100 nF: a time constant of 100 µs and a corner at 1592 Hz.
const FILTER: &str = "use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}
use std::test::*

module Main() {
  net vin is Supply
  net out
  net gnd is Return
  let r = Resistor(value: 1kΩ ± 1%) { a: vin, b: out }
  let c = Capacitor(value: 100nF ± 10%) { a: out, b: gnd }
}
test Charge for Main {
  let r = transient(stop: 1ms, step: 1µs, supply: [ramp(vin, from: 0V, to: 1V, in: 1ns)])
  assert r.v(out).level(at: 100µs) >= 0.630V
  assert r.v(out).level(at: 100µs) <= 0.634V
  assert r.v(out).settled(within: 1%, by: 500µs)
}
test Spread for Main {
  plan(samples: 20, seed: 1)
  let r = transient(stop: 1ms, step: 1µs, supply: [ramp(vin, from: 0V, to: 1V, in: 1ns)])
  assert r.v(out).level(at: 100µs) >= 0.59V
  assert r.v(out).level(at: 100µs) <= 0.68V
}
test Corner for Main {
  let r = ac(vin, from: 10Hz, to: 100kHz, supply: [ramp(vin, from: 0V, to: 1V, in: 1ns)])
  assert r.gain(out, frequency: 1592Hz) >= 0.705
  assert r.gain(out, frequency: 1592Hz) <= 0.709
  assert r.phase(out, frequency: 1592Hz) >= -45.2deg
  assert r.phase(out, frequency: 1592Hz) <= -44.8deg
}
";

/// The maker's file goes through ngspice as it is, its pins joined by name whatever the case.
#[test]
fn a_model_of_the_maker_is_simulated() {
    need_ngspice();
    let main = "use std::units::*
use std::electrical::*
use std::model::simulates
use std::test::*

component Third() {
  port a: Net
  port y: Net
  port gnd: Net
  simulates(\"third.lib\", name: \"third\", pins: { \"in\": a, \"OUT\": y, \"vee\": gnd }, origin: \"this test\", licence: \"CC0\")
}
module Main() {
  net vin
  net out
  net gnd is Return
  let u = Third() { a: vin, y: out, gnd: gnd }
}
test T for Main {
  let r = transient(stop: 1ms, step: 10µs, supply: [ramp(vin, from: 0V, to: 3V, in: 100µs)])
  assert r.v(out).max in 0.999V .. 1.001V
}
";
    let library = "* a divider\n.subckt third IN OUT VEE\nr1 IN OUT 2k\nr2 OUT VEE 1k\n.ends\n";
    let files = [("main.zap", main), ("third.lib", library)];
    let dir = project(
        "maker",
        &files.map(|(name, text)| (name.to_owned(), text.to_owned())),
    );
    let (code, out, err) = zap_test(&dir, &[], None);
    assert_eq!(code, 0, "{out}{err}");
}

#[test]
fn a_filter_does_what_its_formula_says() {
    need_ngspice();
    let dir = project("filter", &[("main.zap".to_owned(), FILTER.to_owned())]);
    let (code, out, err) = zap_test(&dir, &["--message-format", "json"], None);
    assert_eq!(code, 0, "{out}{err}");
    let report = report(&out);
    assert_eq!(report.summary.passed, 3);
    let spread = &report.tests[1].runs[0];
    assert_eq!((spread.samples, spread.simulations), (20, 21));
}

/// The corners that ngspice simulates reach the bounds that the core proves.
#[test]
fn the_worst_case_of_a_divider_is_its_interval() {
    need_ngspice();
    let main = "use std::units::*
use std::electrical::*
use std::passive::Resistor
use std::test::*

module Main() {
  net vin is Supply
  net out
  net gnd is Return
  let r1 = Resistor(value: 10kΩ ± 5%) { a: vin, b: out }
  let r2 = Resistor(value: 4.7kΩ ± 1%) { a: out, b: gnd }
}
test Rest for Main {
  let r = operating_point(supply: [ramp(vin, from: 0V, to: 4.75V .. 5.25V, in: 1µs)])
  assert r.v(out).max <= 2V
}
test Corners for Main {
  let r = transient(stop: 1ms, step: 10µs, supply: [ramp(vin, from: 0V, to: 4.75V .. 5.25V, in: 1µs)])
  assert worst_case(r.v(out).level(at: 1ms)) <= 2V
}
";
    let dir = project("divider", &[("main.zap".to_owned(), main.to_owned())]);
    let (code, out, err) = zap_test(&dir, &["--message-format", "json"], None);
    assert_eq!(code, 0, "{out}{err}");
    let report = report(&out);
    let said = |test: usize| &report.tests[test].runs[0].assertions[0].measured[0];
    // 4.75 V * 4.653 / (10.5 + 4.653) and 5.25 V * 4.747 / (9.5 + 4.747)
    assert!(said(0).ends_with("(1.459 V to 1.749 V)"), "{}", said(0));
    let corners = "over the 8 corners of its tolerances (k = 3) the value is 1.459 V to 1.749 V";
    assert!(said(1).ends_with(corners), "{}", said(1));
}

/// Each time in a project of its own, so that no result comes from the cache.
#[test]
fn samples_are_the_same_by_their_seed() {
    need_ngspice();
    let ran = |name: &str, seed: &str| {
        let main = FILTER.replace("seed: 1", seed);
        let dir = project(name, &[("main.zap".to_owned(), main)]);
        let (code, out, err) = zap_test(&dir, &["--name", "Spread", "--message-format", "json"], None);
        assert_eq!(code, 0, "{out}{err}");
        report(&out).tests.remove(0).runs.remove(0)
    };
    let first = ran("seed-a", "seed: 7");
    let kinds: Vec<WaveKind> = first.waves.iter().map(|w| w.kind).collect();
    assert_eq!(
        kinds,
        [WaveKind::Nominal, WaveKind::SamplesLow, WaveKind::SamplesHigh]
    );
    assert_eq!(first, ran("seed-b", "seed: 7"));
    assert_ne!(first.waves, ran("seed-c", "seed: 8").waves);
}

#[test]
fn a_session_answers_and_shows_the_findings() {
    need_ngspice();
    let wrong = FILTER.replace(">= 0.630V", ">= 0.8V");
    let dir = project("session", &[("main.zap".to_owned(), wrong)]);
    let editor = Editor::open(ProjectFiles {
        name: "node".to_owned(),
        root: "src/main.zap".to_owned(),
        files: load_dir(&dir).unwrap(),
        std: zap_lang::project::stdlib::embedded(),
        ..ProjectFiles::default()
    })
    .unwrap();
    let host = Host::start(editor, Some(dir));
    let mut client = Client::new(host.handle().in_process());
    client.hello(Hello::new("charlie", Role::Writer)).unwrap();
    drain(&mut client, WAIT, |e| {
        e.iter().any(|e| matches!(e, Event::Joined(_)))
    });
    client.subscribe(Subscription::all(Vec::new())).unwrap();
    drain(&mut client, WAIT, |e| {
        e.iter().any(|e| matches!(e, Event::Synced(_)))
    });
    let failed = |client: &Client<zap::server::InProcess>| {
        let findings = &client.replica().findings;
        findings.iter().filter(|f| f.code == "assert.failed").count()
    };
    assert_eq!(failed(&client), 0, "nobody ran the tests yet");

    let asked = client
        .query(Query::Tests {
            name: None,
            probes: None,
        })
        .unwrap();
    let is_answer = |e: &Event| matches!(e, Event::Answered { id, .. } if *id == asked);
    let events = drain(&mut client, WAIT, |e| e.iter().any(is_answer));
    let report = events.iter().find_map(|e| match e {
        Event::Answered { answer, .. } => match &answer.result {
            QueryResult::Tests(report) => Some(report.clone()),
            _ => None,
        },
        _ => None,
    });
    let report = report.expect("an answer");
    let outcomes: Vec<TestOutcome> = report.tests.iter().map(|t| t.outcome).collect();
    let expected = [TestOutcome::Failed, TestOutcome::Passed, TestOutcome::Passed];
    assert_eq!(outcomes, expected);
    assert_eq!(failed(&client), 1, "the finding is with those of the design");

    // From now on they follow the text.
    let text = client.replica().text("src/main.zap").unwrap().to_owned();
    let start = u32::try_from(text.find("0.8V").unwrap()).unwrap();
    let edit = zap_protocol::TextRange {
        start,
        end: start + 4,
        insert: "0.63V".to_owned(),
    };
    client
        .edit_text(vec![zap_protocol::FileChange {
            path: "src/main.zap".to_owned(),
            change: zap_protocol::Change::Edit { edits: vec![edit] },
        }])
        .unwrap();
    let ran = |e: &Event| matches!(e, Event::Changed(d) if d.cause == zap_protocol::Cause::Tests);
    drain(&mut client, WAIT, |e| e.iter().any(ran));
    assert_eq!(failed(&client), 0);

    // A probe asks for the same tests with one curve more.
    let probes = Some(vec!["vin".to_owned()]);
    let asked = client.query(Query::Tests { name: None, probes }).unwrap();
    let is_answer = |e: &Event| matches!(e, Event::Answered { id, .. } if *id == asked);
    let events = drain(&mut client, WAIT, |e| e.iter().any(is_answer));
    let nets = events.iter().find_map(|e| match e {
        Event::Answered { answer, .. } => match &answer.result {
            QueryResult::Tests(report) => {
                let waves = report.tests[0].runs[0].waves.iter();
                Some(waves.map(|w| w.net.clone()).collect::<Vec<_>>())
            }
            _ => None,
        },
        _ => None,
    });
    assert_eq!(nets.unwrap(), ["out", "vin"]);
}

#[test]
fn the_language_server_answers_while_it_simulates() {
    need_ngspice();
    let dir = project("lsp", &[("main.zap".to_owned(), FILTER.to_owned())]);
    let (server, client) = lsp_server::Connection::memory();
    let uri = format!("file://{}", dir.display());
    let files = load_dir(&dir).unwrap();
    let files = files.into_iter().map(|(path, text)| (path, text.into_bytes()));
    let std = zap_lang::project::stdlib::embedded();
    let workspace = zap::lsp::Workspace::with_std(&uri, files, std, None).unwrap();
    let (_told, dependencies) = crossbeam_channel::unbounded();
    let (_showing, shown) = crossbeam_channel::unbounded();
    let serving = std::thread::spawn(move || {
        let able = lsp_types::ClientCapabilities::default();
        zap::lsp::server::run(&server, workspace, &able, &dependencies, &shown).is_ok()
    });
    let ask = |id: i32, method: &str| {
        let request =
            lsp_server::Request::new(id.into(), method.to_owned(), Value::Object(Default::default()));
        client.sender.send(request.into()).unwrap();
    };
    ask(1, "zap/query/tests");
    ask(2, "zap/query/nets");
    let mut answers = std::collections::BTreeMap::new();
    while answers.len() < 2 {
        if let lsp_server::Message::Response(r) = client.receiver.recv_timeout(WAIT).unwrap() {
            answers.insert(r.id.to_string(), r.response_result.unwrap());
        }
    }
    assert_eq!(
        answers["1"]["result"]["items"]["summary"]["passed"], 3,
        "{answers:?}"
    );
    assert_eq!(answers["2"]["result"]["kind"], "nets");
    ask(3, "shutdown");
    client.receiver.recv_timeout(WAIT).unwrap();
    let exit = lsp_server::Notification::new("exit".to_owned(), Value::Null);
    client.sender.send(exit.into()).unwrap();
    assert!(serving.join().unwrap());
}
