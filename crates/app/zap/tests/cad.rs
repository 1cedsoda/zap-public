// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! STEP import as the application runs it: the port's conformance suite on Open CASCADE, files it cannot read, a
//! hung engine, and the way through the command line onto the pads of a board.
//!
//! These tests need the engine and fail without it: `export ZAP_OCCT=$(tools/occt.sh)`. `ZAP_BLESS=1` rewrites
//! the models `zap_geom::cad::Recorded` is tested with. Models of manufacturers: `tools/step_models.py`.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use zap::cad::Settings;
use zap::cad::occt::Occt;
use zap_geom::cad::conformance::{cases, check, check_refusals};
use zap_geom::cad::{CadKernel, Model, Recording, Tessellation};

const TIMEOUT: Duration = Duration::from_secs(120);

/// The engine program, after making sure that it runs.
fn program() -> PathBuf {
    let program = Settings::from_process().engine;
    if let Err(e) = Occt::new(&program).engine() {
        panic!(
            "CAD KERNEL MISSING, this test cannot run: {}. Run `export ZAP_OCCT=$(tools/occt.sh)`; tools/gates.sh \
             does that.",
            e.detail()
        );
    }
    program
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("cad-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn open_cascade_conforms() {
    let engine = Occt::new(&program());
    let mut failures = Vec::new();
    let mut recordings = Vec::new();
    for case in cases() {
        match check(&engine, &case, TIMEOUT) {
            Ok(model) => recordings.push(Recording::new(case.step, Tessellation::default(), model)),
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
            .join("../../geom/zap-geom/tests/fixtures/cad-conformance.json");
        fs::write(file, format!("[\n{}\n]\n", lines.join(",\n"))).unwrap();
    }
}

#[test]
fn a_damaged_file_is_an_error_with_a_reason() {
    let engine = Occt::new(&program());
    let so8 = cases()[0].step;
    let empty = b"ISO-10303-21;\nHEADER;\nENDSEC;\nDATA;\nENDSEC;\nEND-ISO-10303-21;\n";
    for (name, step) in [("half a file", &so8[..so8.len() / 8]), ("no shape", &empty[..])] {
        let error = engine
            .import(step, &Tessellation::default(), TIMEOUT)
            .unwrap_err();
        assert_eq!(error.code(), "cad.engine_failed", "{name}: {}", error.detail());
        assert!(
            error.detail().contains("zap-occt: the file"),
            "{name}: {}",
            error.detail()
        );
    }
}

#[cfg(unix)]
#[test]
fn a_hung_engine_is_stopped_and_a_foreign_answer_refused() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = scratch("engines");
    let script = |name: &str, body: &str| {
        let file = dir.join(name);
        let version = r#"{"name": "fake", "version": "1", "adapter": 1}"#;
        let text = format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo '{version}'; exit; fi\n{body}\n");
        fs::write(&file, text).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        Occt::new(&file)
    };
    let import = |engine: Occt, timeout| engine.import(cases()[0].step, &Tessellation::default(), timeout);

    let start = Instant::now();
    let error = import(script("hung", "sleep 600"), Duration::from_millis(500)).unwrap_err();
    assert_eq!(error.code(), "cad.timeout");
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());

    let error = import(script("silent", "cat >/dev/null"), TIMEOUT).unwrap_err();
    assert_eq!(error.code(), "cad.bad_output");
    let error = import(script("newer", "cat >/dev/null; echo '{\"schema\": 2}'"), TIMEOUT).unwrap_err();
    assert_eq!(error.code(), "cad.schema");
    let error = import(script("broken", "echo no license >&2; exit 3"), TIMEOUT).unwrap_err();
    assert_eq!(
        (error.code(), error.detail().as_str()),
        ("cad.engine_failed", "no license")
    );
    let error = import(Occt::new(Path::new("/nowhere/zap-occt")), TIMEOUT).unwrap_err();
    assert_eq!(error.code(), "cad.engine_missing");
    assert!(error.detail().contains("ZAP_OCCT"), "{}", error.detail());
}

/// Runs `zap model` in `dir`; the exit code and both outputs.
fn model(dir: &Path, args: &[&str]) -> (u8, String, String) {
    let env = zap::cli::Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = zap::cli::run(["zap", "model"].iter().chain(args), &env, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn the_command_line_seats_a_model_and_caches_it() {
    let dir = scratch("cli");
    let program = program();
    let case = cases().into_iter().find(|c| c.name == "header_inch").unwrap();
    fs::write(dir.join("header.step"), case.step).unwrap();
    let engine = program.to_str().unwrap();
    let args = [
        "header.step",
        "--up",
        "+y",
        "--json",
        "--mesh",
        "mesh.json",
        "--cache",
        "models",
        "--occt",
        engine,
    ];
    let (code, first, err) = model(&dir, &args);
    assert_eq!(code, 0, "{err}");
    let summary: serde_json::Value = serde_json::from_str(&first).unwrap();
    assert_eq!(summary["units"], serde_json::json!(["inch"]));
    assert_eq!(summary["rests_on"], "housing");
    assert_eq!(summary["pose"]["rot"], serde_json::json!([90_000_000, 0, 0]));
    assert_eq!(
        summary["size"],
        serde_json::json!([10_160_000, 2_540_000, 11_540_000])
    );
    assert_eq!(model(&dir, &args).1, first);
    assert_eq!(fs::read_dir(dir.join("models")).unwrap().count(), 1);
    Model::from_json(&fs::read(dir.join("mesh.json")).unwrap()).unwrap();

    let (code, out, err) = model(&dir, &["header.step", "--occt", "/nowhere/zap-occt"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.contains("cad.engine_missing") && err.contains("ZAP_OCCT"),
        "{err}"
    );
}

#[test]
fn a_model_lies_on_the_pads_of_a_part_of_the_board() {
    let dir = common::copy_example("model-on-pads");
    let program = program();
    let case = cases().into_iter().find(|c| c.name == "header_inch").unwrap();
    fs::write(dir.join("header.step"), case.step).unwrap();
    let engine = program.to_str().unwrap();
    let args = [
        "header.step",
        "--on",
        "j_uart",
        "--json",
        "--png",
        "board.png",
        "--size",
        "400x300",
        "--occt",
        engine,
    ];
    let (code, out, err) = model(&dir, &args);
    assert_eq!(code, 0, "{err}");
    let summary: serde_json::Value = serde_json::from_str(&out).unwrap();
    let pins = &summary["pins"];
    assert_eq!(
        (&pins["matched"], &pins["pads"], &pins["extra"]),
        (&4.into(), &4.into(), &0.into()),
        "{out}"
    );
    assert_eq!(summary["up"], "+y");
    assert_eq!(
        fs::read_dir(zap::server::state::file(&dir, "cache/cad").unwrap())
            .unwrap()
            .count(),
        1
    );
    assert!(fs::read(dir.join("board.png")).unwrap().starts_with(b"\x89PNG"));

    let (code, _, err) = model(&dir, &["header.step", "--on", "nobody", "--occt", engine]);
    assert_eq!(code, 2, "{err}");
}
