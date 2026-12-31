// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic, clippy::print_stdout)]
//! The simulation engine as the application runs it: the port's conformance suite, the same circuits given to
//! ngspice directly, a hung engine, and the way through the command line and the editor server.
//!
//! These tests need ngspice and fail without it: `export ZAP_NGSPICE=$(tools/ngspice.sh)`.
//! `ZAP_BLESS=1` rewrites the recordings `zap_solvers::sim::Recorded` is tested with.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{Method, StatusCode, header};
use tower::ServiceExt as _;

use zap::sim::ngspice::Ngspice;
use zap::sim::{Settings, Simulation};
use zap_solvers::sim::conformance::{cases, check, check_refusals};
use zap_solvers::sim::{
    Analysis, Circuit, Element, Kind, Probe, Recording, Request, Response, Simulator, Wave,
};

const TIMEOUT: Duration = Duration::from_secs(120);

/// The engine program, after making sure that it runs.
fn program() -> PathBuf {
    let program = Settings::from_process().engine;
    if let Err(e) = Ngspice::new(&program).engine() {
        panic!(
            "SIMULATION ENGINE MISSING, this test cannot run: {}. Install ngspice or run \
             `export ZAP_NGSPICE=$(tools/ngspice.sh)`; tools/gates.sh does that.",
            e.detail()
        );
    }
    program
}

fn engine() -> Ngspice {
    Ngspice::new(&program())
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("sim-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn element(name: &str, nodes: &[&str], kind: Kind) -> Element {
    Element {
        name: name.to_owned(),
        nodes: nodes.iter().map(|n| (*n).to_owned()).collect(),
        kind,
    }
}

fn dc(value: f64) -> Kind {
    Kind::VoltageSource {
        wave: Wave::Dc { value },
        ac: 0.0,
    }
}

fn ohms(ohms: f64) -> Kind {
    Kind::Resistor { ohms }
}

#[test]
fn ngspice_conforms() {
    let engine = engine();
    let mut failures = Vec::new();
    let mut recordings = Vec::new();
    for case in cases() {
        match check(&engine, &case, TIMEOUT) {
            Ok(response) => recordings.push(Recording {
                request: case.request,
                response,
            }),
            Err(e) => failures.push(e),
        }
    }
    failures.extend(check_refusals(&engine, TIMEOUT).err());
    assert!(failures.is_empty(), "{failures:#?}");
    if std::env::var("ZAP_BLESS").is_ok_and(|v| v == "1") {
        let lines: Vec<String> = recordings
            .iter()
            .map(|r| serde_json::to_string(r).unwrap())
            .collect();
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../engine/zap-solvers/tests/fixtures/sim-conformance.json");
        fs::write(file, format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
    }
}

/// Runs a hand-written netlist in ngspice's batch mode, without our adapter, and returns the points it
/// writes for `vector`.
fn direct(name: &str, netlist: &str, vector: &str) -> Vec<(f64, f64)> {
    let dir = scratch(name);
    let text = format!("{name}\n{netlist}.control\nrun\nwrdata out.txt {vector}\n.endc\n.end\n");
    fs::write(dir.join("direct.cir"), text).unwrap();
    let run = Command::new(program())
        .args(["-n", "-b", "direct.cir"])
        .current_dir(&dir)
        .output()
        .unwrap();
    let table = fs::read_to_string(dir.join("out.txt"))
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&run.stderr)));
    let points: Vec<(f64, f64)> = table
        .lines()
        .map(|l| {
            let mut numbers = l.split_whitespace().map(|n| n.parse().unwrap());
            (numbers.next().unwrap(), numbers.next().unwrap())
        })
        .collect();
    assert!(points.len() > 100, "only {} points", points.len());
    points
}

/// The largest difference between our trace and the direct one, at the points of the direct one.
fn difference(response: &Response, probe: &Probe, direct: &[(f64, f64)]) -> f64 {
    let end = *response.axis.as_ref().unwrap().values.last().unwrap();
    direct
        .iter()
        .map(|(x, y)| (response.value_at(probe, x.min(end)).unwrap().0 - y).abs())
        .fold(0.0, f64::max)
}

#[test]
fn an_rc_gives_the_results_of_direct_ngspice() {
    let out = Probe::voltage("filter.out");
    let request = Request::new(
        Circuit {
            ground: "GND".to_owned(),
            elements: vec![
                element(
                    "src",
                    &["in", "GND"],
                    Kind::VoltageSource {
                        wave: Wave::Pulse {
                            from: 0.0,
                            to: 5.0,
                            delay: 1e-4,
                            rise: 1e-6,
                            fall: 1e-6,
                            width: 2e-3,
                            period: 1e-2,
                        },
                        ac: 0.0,
                    },
                ),
                element("filter.r", &["in", "filter.out"], ohms(1e3)),
                element(
                    "filter.c",
                    &["filter.out", "GND"],
                    Kind::Capacitor { farads: 1e-7 },
                ),
            ],
            models: Vec::new(),
        },
        Analysis::Transient {
            stop: 4e-3,
            max_step: 1e-5,
        },
        vec![out.clone()],
    );
    let ours = engine().simulate(&request, TIMEOUT).unwrap();
    let direct = direct(
        "rc",
        "V1 in 0 PULSE(0 5 100u 1u 1u 2m 10m)\nR1 in out 1k\nC1 out 0 100n\n.tran 10u 4m 0 10u\n",
        "v(out)",
    );
    let peak = direct.iter().map(|p| p.1).fold(0.0, f64::max);
    assert!((peak - 5.0).abs() < 1e-3, "the direct run charges to {peak}");
    let worst = difference(&ours, &out, &direct);
    println!("rc: {} points, largest difference {worst:e} V", direct.len());
    assert!(worst < 1e-3, "{worst} V");
}

/// A 3.3 V regulator from a PMOS pass transistor, an error amplifier and a divider, with a load step from
/// 10 mA to 200 mA after 100 us.
fn ldo() -> Request {
    let capacitor = |farads| Kind::Capacitor { farads };
    Request::new(
        Circuit {
            ground: "GND".to_owned(),
            elements: vec![
                element("supply", &["VIN", "GND"], dc(5.0)),
                element("ldo.reference", &["ldo.ref", "GND"], dc(1.2)),
                element(
                    "ldo.pass",
                    &["VOUT", "ldo.gate", "VIN", "VIN"],
                    Kind::Model {
                        model: "PASS".to_owned(),
                        params: [("w".to_owned(), 1e-3), ("l".to_owned(), 1e-6)].into(),
                    },
                ),
                element(
                    "ldo.amp",
                    &["ldo.gate", "GND", "ldo.ref", "ldo.fb"],
                    Kind::Transconductance { siemens: 1e-2 },
                ),
                element("ldo.r_gate", &["VIN", "ldo.gate"], ohms(1e4)),
                element("ldo.c_gate", &["VIN", "ldo.gate"], capacitor(1e-10)),
                element("ldo.r_top", &["VOUT", "ldo.fb"], ohms(17.5e3)),
                element("ldo.r_bottom", &["ldo.fb", "GND"], ohms(1e4)),
                element("c_out.esr", &["VOUT", "c_out.inner"], ohms(1e-2)),
                element("c_out", &["c_out.inner", "GND"], capacitor(1e-5)),
                element(
                    "load",
                    &["VOUT", "GND"],
                    Kind::CurrentSource {
                        wave: Wave::Linear {
                            points: vec![(0.0, 0.01), (1e-4, 0.01), (1.01e-4, 0.2)],
                        },
                        ac: 0.0,
                    },
                ),
            ],
            models: vec![
                "* pass transistor\n.model PASS PMOS(level=1 vto=-0.8\n+ kp=50u lambda=0.02)\n".to_owned(),
            ],
        },
        Analysis::Transient {
            stop: 5e-4,
            max_step: 5e-7,
        },
        vec![Probe::voltage("VOUT"), Probe::current("supply")],
    )
}

const LDO: &str = "\
.model PASS PMOS(level=1 vto=-0.8 kp=50u lambda=0.02)
VIN vin 0 5
VREF ref 0 1.2
M1 out gate vin vin PASS w=1m l=1u
G1 gate 0 ref fb 10m
RG vin gate 10k
CG vin gate 100p
R1 out fb 17.5k
R2 fb 0 10k
RE out ci 10m
CO ci 0 10u
IL out 0 PWL(0 10m 100u 10m 101u 200m)
.tran 0.5u 500u 0 0.5u
";

#[test]
fn an_ldo_gives_the_results_of_direct_ngspice() {
    let request = ldo();
    let ours = engine().simulate(&request, TIMEOUT).unwrap();
    let out = direct("ldo-out", LDO, "v(out)");
    // It regulates before the step and sags under it, so the comparison is about something.
    assert!((out[0].1 - 3.3).abs() < 0.05, "starts at {} V", out[0].1);
    let lowest = out.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    assert!(lowest < out[0].1 - 0.01, "never below {lowest} V");
    let worst = difference(&ours, &request.probes[0], &out);
    println!(
        "ldo: {} points from {} V, lowest {lowest} V, largest difference {worst:e} V",
        out.len(),
        out[0].1
    );
    assert!(worst < 3.3e-3, "{worst} V");
    let supply = direct("ldo-supply", LDO, "i(vin)");
    let worst = difference(&ours, &request.probes[1], &supply);
    println!("ldo: largest difference of the supply current {worst:e} A");
    assert!(worst < 2e-3, "{worst} A");
}

#[test]
fn a_circuit_without_a_solution_is_an_error_in_design_names() {
    let request = Request::new(
        Circuit {
            ground: "GND".to_owned(),
            elements: vec![
                element("battery", &["rail", "GND"], dc(3.0)),
                element("charger", &["rail", "GND"], dc(5.0)),
            ],
            models: Vec::new(),
        },
        Analysis::OperatingPoint,
        vec![Probe::voltage("rail")],
    );
    let error = engine().simulate(&request, TIMEOUT).unwrap_err();
    assert_eq!(error.code(), "sim.engine_failed");
    let detail = error.detail();
    assert!(detail.contains("singular matrix"), "{detail}");
    assert!(
        detail.contains("`battery`") || detail.contains("`charger`"),
        "{detail}"
    );
}

#[test]
fn a_running_ngspice_is_stopped_on_timeout() {
    let mut request = ldo();
    request.analysis = Analysis::Transient {
        stop: 1.0,
        max_step: 1e-6,
    };
    let engine = engine();
    let start = Instant::now();
    let error = engine.simulate(&request, Duration::from_millis(300)).unwrap_err();
    assert_eq!(error.code(), "sim.timeout");
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

/// An engine that says who it is and then hangs, leaving its process number in `pid`.
#[cfg(target_os = "linux")]
#[test]
fn a_hung_engine_is_killed_on_timeout() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = scratch("hung");
    let (script, pid) = (dir.join("ngspice"), dir.join("pid"));
    fs::write(
        &script,
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo '** ngspice-0 :'; exit; }}\necho $$ > '{}'\nexec sleep 600\n",
            pid.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let error = Ngspice::new(&script)
        .simulate(&ldo(), Duration::from_secs(1))
        .unwrap_err();
    assert_eq!(error.code(), "sim.timeout");
    let pid = fs::read_to_string(&pid).unwrap();
    assert!(
        !Path::new("/proc").join(pid.trim()).exists(),
        "the engine still runs as {pid}"
    );
}

#[test]
fn the_command_line_answers_a_request_file_and_caches_it() {
    let dir = scratch("cli");
    let request = cases().remove(0).request;
    fs::write(dir.join("request.json"), serde_json::to_string(&request).unwrap()).unwrap();
    let env = zap::cli::Env {
        cwd: dir.clone(),
        zap_std: None,
        source_date: None,
    };
    let run = |program: &Path| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let program = program.to_str().unwrap();
        let args = [
            "zap",
            "simulate",
            "request.json",
            "--ngspice",
            program,
            "--cache",
            "results",
        ];
        let code = zap::cli::run(args, &env, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    };
    let (code, first, err) = run(&program());
    assert_eq!(code, 0, "{err}");
    let response = Response::from_json(serde_json::from_str(&first).unwrap()).unwrap();
    assert_eq!(response.traces.len(), request.probes.len());
    assert_eq!(run(&program()).1, first);
    assert_eq!(fs::read_dir(dir.join("results")).unwrap().count(), 1);

    let (code, out, err) = run(Path::new("/nowhere/ngspice"));
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.contains("sim.engine_missing") && err.contains("ZAP_NGSPICE"),
        "{err}"
    );
}

async fn post(app: &axum::Router, mime: &str, body: String) -> (StatusCode, serde_json::Value) {
    let request = axum::http::Request::builder()
        .method(Method::POST)
        .uri("/api/simulate")
        .header(header::CONTENT_TYPE, mime)
        .body(Body::from(body))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test(flavor = "multi_thread")]
async fn the_editor_server_simulates_for_the_browser() {
    let dir = common::copy_example("simulate");
    let host = common::host(&dir);
    let app = |engine: PathBuf| {
        let simulation = Settings {
            engine,
            ..Settings::default()
        }
        .in_project(&dir);
        let config = zap::api::Config {
            simulation,
            ..zap::api::Config::default()
        };
        zap::api::router_with(host.handle(), &config)
    };
    let request = ldo();
    let body = serde_json::to_string(&request).unwrap();
    let server = app(program());
    let (status, answer) = post(&server, "application/json", body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let response = Response::from_json(answer).unwrap();
    // The same engine called here gives the same numbers.
    let simulation = Simulation::new(&Settings {
        engine: program(),
        ..Settings::default()
    });
    assert_eq!(simulation.run(&request).unwrap().traces, response.traces);
    assert_eq!(
        fs::read_dir(zap::server::state::file(&dir, "cache/sim").unwrap())
            .unwrap()
            .count(),
        1
    );

    let (status, _) = post(&server, "text/plain", body.clone()).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let (status, answer) = post(&server, "application/json", "{\"schema\": 99}".to_owned()).await;
    assert_eq!(
        (status, answer["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("sim.schema"))
    );
    let missing = app(PathBuf::from("/nowhere/ngspice"));
    let (status, answer) = post(&missing, "application/json", body).await;
    assert_eq!(
        (status, answer["code"].as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, Some("sim.engine_missing"))
    );
}
