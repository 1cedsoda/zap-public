// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap export --step` on the sensor-node example: the same bytes on every run, and the file as an independent reader
//! (Open CASCADE through `tools/step_check.py`) sees it. `contexts` compares it with the file of the first order.
//!
//! The board's volume was checked by hand against the fab output: the `Edge_Cuts` outline encloses
//! 2577.326 mm², the round holes of the drill files take 38.520 mm² and the four shield slots with their round ends
//! 3.411 mm², times the 1.6 mm stackup: 4056.632 mm³. The fab gets each corner of 2 mm radius as eight chords, the STEP
//! file as an arc: four times `r²/2 (π/2 - 8 sin(π/16))` more area, 0.129 mm³.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use zap::cli::{Env, run};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("..")
}

/// Exports the example's STEP file into `dir` and returns it.
fn export(dir: &Path) -> (PathBuf, Vec<u8>) {
    let _ = fs::remove_dir_all(dir);
    let env = Env {
        cwd: repo(),
        zap_std: None,
        source_date: Some("0".to_owned()),
    };
    let step = dir.join("sensor-node.step");
    let fab = dir.join("fab");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = [
        "zap",
        "export",
        "examples/sensor-node",
        "--context",
        "Proto",
        "--fab",
        fab.to_str().unwrap(),
        "--step",
        step.to_str().unwrap(),
    ];
    let code = run(args, &env, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let bytes = fs::read(&step).unwrap();
    (step, bytes)
}

#[test]
fn sensor_node_step_is_deterministic() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap-step");
    let (_, a) = export(&scratch.join("a"));
    let (_, b) = export(&scratch.join("b"));
    assert!(a == b, "two exports differ");
}

#[test]
fn open_cascade_reads_the_sensor_node_assembly() {
    let uv = Command::new("uv").arg("--version").output();
    if !uv.is_ok_and(|o| o.status.success()) {
        return;
    }
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap-step-reader");
    let (step, _) = export(&scratch);
    let tmp = scratch.join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    let out = Command::new("uv")
        .args(["run", "--script"])
        .arg(repo().join("tools/step_check.py"))
        .arg(&step)
        .env("TMPDIR", &tmp)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(report["status"], "ok");
    let solids = report["solids"].as_array().unwrap();
    assert!(solids.iter().all(|s| s["valid"] == true));
    assert_eq!(solids[0]["product"], "sensor-node-pcb");
    let board = solids[0]["volume"].as_f64().unwrap();
    assert!((board - 4054.386).abs() < 1e-3, "{board}");
    assert!(solids.iter().all(|s| s["color"].is_array()));

    let occurrences = report["occurrences"].as_array().unwrap();
    assert_eq!(occurrences[0]["name"], "PCB");
    let mut names: Vec<&str> = occurrences.iter().map(|o| o["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), occurrences.len(), "designators repeat");
    assert!(names.contains(&"U1") && names.contains(&"J1"));
    // Every part sits on a face of the 1.6 mm board.
    for o in &occurrences[1..] {
        let z = o["at"][2].as_f64().unwrap();
        assert!(z.abs() < 1e-9 || (z - 1.6).abs() < 1e-9, "{o}");
    }
}
