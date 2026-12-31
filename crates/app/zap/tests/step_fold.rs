// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! `zap export --step --fold` on `examples/hdi-flex`: the board with its flexible tail bent and flat, read back by an
//! independent reader (Open CASCADE through `tools/step_check.py`). Without `uv` the reader is left out.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{project, zap};
use serde_json::Value;

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn hdi_flex(name: &str) -> PathBuf {
    let from = repository().join("examples/hdi-flex");
    let names = [
        "zap.toml",
        "src/main.zap",
        "src/main.pcb.zap",
        "src/contexts.zap",
        "zap.lock/arrange/Main.toml",
        "zap.lock/designators/Main.print.toml",
        "zap.lock/route/Main.toml",
    ];
    let files = names.map(|n| (n, fs::read_to_string(from.join(n)).unwrap()));
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    project(name, &files)
}

fn run(dir: &Path, args: &[&str]) -> (i32, String) {
    let run = zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
    (i32::from(run.code), format!("{}{}", run.out, run.err))
}

/// What Open CASCADE finds in a file.
fn read(file: &Path) -> Option<Value> {
    let uv = Command::new("uv").arg("--version").output();
    if !uv.is_ok_and(|o| o.status.success()) {
        return None;
    }
    let scratch = file.with_extension("tmp");
    fs::create_dir_all(&scratch).unwrap();
    let out = Command::new("uv")
        .args(["run", "--script"])
        .arg(repository().join("tools/step_check.py"))
        .arg(file)
        .env("TMPDIR", &scratch)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{said}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(serde_json::from_str(&said).unwrap())
}

/// The volume of the bare board, and the highest point of the file.
fn board_and_height(report: &Value) -> (f64, f64) {
    let solids = report["solids"].as_array().unwrap();
    assert!(solids.iter().all(|s| s["valid"] == true), "{report}");
    let of_board = solids
        .iter()
        .filter(|s| s["product"].as_str().unwrap().starts_with("hdi-flex-pcb"));
    let volume = of_board.map(|s| s["volume"].as_f64().unwrap()).sum();
    (volume, report["bbox"][5].as_f64().unwrap())
}

#[test]
fn the_flexible_tail_is_written_bent_flat_and_in_between() {
    let dir = hdi_flex("step-fold");
    let mut seen = Vec::new();
    for (fold, schema) in [("bent", "ap214"), ("flat", "ap214"), ("inserted", "ap242")] {
        let file = format!("{fold}.step");
        let args = [
            "export",
            "--context",
            "Folded",
            "--step",
            &file,
            "--fold",
            fold,
            "--step-schema",
            schema,
        ];
        let (code, said) = run(&dir, &args);
        assert_eq!(code, 0, "{fold}: {said}");
        let Some(report) = read(&dir.join(&file)) else {
            return;
        };
        let names = report["occurrences"].as_array().unwrap();
        assert_eq!(names[0]["name"], "PCB");
        seen.push((board_and_height(&report), names.len()));
    }
    let [
        ((bent, up), parts),
        ((flat, low), of_flat),
        ((between, middle), _),
    ] = seen[..]
    else {
        panic!("three files");
    };
    assert_eq!(parts, of_flat);
    // Bending keeps the length of the neutral fibre and so the volume.
    assert!((bent - flat).abs() < 1e-6 * flat, "{bent} {flat}");
    assert!((between - flat).abs() < 1e-6 * flat, "{between} {flat}");
    // The tail reaches 26 mm beyond the bend at x = 54 mm.
    assert!(low < 11.0, "the tallest part stands on the rigid board: {low}");
    assert!((26.0..29.0).contains(&up), "{up}");
    assert!(low < middle && middle < up, "{middle}");
}

#[test]
fn a_fold_state_the_board_does_not_have_is_refused_with_those_it_has() {
    let dir = hdi_flex("step-unknown-fold");
    let args = [
        "export",
        "--context",
        "Folded",
        "--step",
        "x.step",
        "--fold",
        "open",
    ];
    let (code, said) = run(&dir, &args);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("flat, bent, inserted"), "{said}");
    assert!(!dir.join("x.step").exists());
}
