// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap export --fab --assembly jlcpcb` on the sensor-node example: every file against a hashed golden reference
//! (`tests/fab/sensor-node.hashes`), and all of them read by an independent Gerber reader (`tools/fab_check.py`). A
//! changed output fails here with the new hash list in `tests/fab/sensor-node.hashes.actual`; after checking what
//! changed (`contexts` compares by meaning with the first order), copy it over the reference.

use std::fs;
use std::path::{Path, PathBuf};

use zap::cli::{Env, run};
use zap_test::fnv1a64;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("..")
}

/// Exports the example into `dir` and returns the files written, sorted by name, and the zip.
fn export(dir: &Path) -> (Vec<(String, Vec<u8>)>, Vec<u8>) {
    let _ = fs::remove_dir_all(dir);
    let env = Env {
        cwd: repo(),
        zap_std: None,
        source_date: Some("0".to_owned()),
    };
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
        "--assembly",
        "jlcpcb",
    ];
    let code = run(args, &env, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(&fab)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (e.file_name().into_string().unwrap(), fs::read(e.path()).unwrap())
        })
        .collect();
    files.sort();
    let zip = fs::read(dir.join("sensor-node-fab.zip")).unwrap();
    (files, zip)
}

fn hashes(files: &[(String, Vec<u8>)]) -> String {
    files
        .iter()
        .map(|(name, bytes)| format!("{name} hash:{:016x}\n", fnv1a64(bytes)))
        .collect()
}

/// The independent reader (`tools/fab_check.py`, gerbonara through uv) on a fresh export; skipped when
/// `uv` is not on PATH, as on machines without Python tooling.
#[test]
fn an_independent_reader_accepts_the_fab_output() {
    let uv = std::process::Command::new("uv").arg("--version").output();
    if !uv.is_ok_and(|o| o.status.success()) {
        return;
    }
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap-fab-reader");
    export(&scratch);
    let tmp = scratch.join("tmp");
    fs::create_dir_all(&tmp).unwrap();
    let run = std::process::Command::new("uv")
        .args(["run", "--script"])
        .arg(repo().join("tools/fab_check.py"))
        .arg(scratch.join("fab"))
        .env("TMPDIR", &tmp)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert!(stdout.ends_with("ok\n"), "{stdout}");
}

/// One file for two variants on the same board: valid under the consortium's schema, read back by a parser that is not ours
/// (the crate `ipc2581`), and the same board as the Gerbers (`tools/ipc2581_check.py`, where `uv` is on PATH).
#[test]
fn an_independent_reader_accepts_the_ipc_2581_file_of_two_variants() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap-ipc2581");
    let _ = fs::remove_dir_all(&scratch);
    let env = Env {
        cwd: repo(),
        zap_std: None,
        source_date: Some("0".to_owned()),
    };
    let (fab, file) = (scratch.join("fab"), scratch.join("product.xml"));
    let export = |variant: &str| {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let args = [
            "zap",
            "export",
            "examples/sensor-node",
            "--context",
            "Proto",
            "--fab",
            fab.to_str().unwrap(),
            "--ipc2581",
            file.to_str().unwrap(),
            "--variant",
            variant,
        ];
        let code = run(args, &env, &mut out, &mut err);
        (code, String::from_utf8_lossy(&[out, err].concat()).into_owned())
    };
    let (code, said) = export("UsbOnly");
    assert_eq!(code, 0, "{said}");
    let text = fs::read_to_string(&file).unwrap();
    ipc2581::validate(&text).unwrap();
    let read = ipc2581::Ipc2581::parse(&text).unwrap();
    let lists: Vec<&str> = read.content().bom_refs.iter().map(|b| read.resolve(*b)).collect();
    assert_eq!(lists, ["Proto", "UsbOnly"]);
    let step = &read.ecad().unwrap().cad_data.steps[0];
    let placed = fs::read_to_string(fab.join("sensor-node-pos.csv")).unwrap();
    assert_eq!(step.components.len(), placed.lines().count() - 1);
    // The header is what the second variant leaves out.
    let small = text.split("<Bom name=\"UsbOnly\">").nth(1).unwrap();
    assert_eq!(small.matches("populate=\"false\"").count(), 1);
    let uv = std::process::Command::new("uv").arg("--version").output();
    if !uv.is_ok_and(|o| o.status.success()) {
        return;
    }
    let run = std::process::Command::new("uv")
        .args(["run", "--script"])
        .arg(repo().join("tools/ipc2581_check.py"))
        .args([&fab, &file])
        .env("TMPDIR", &scratch)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.ends_with("ok\n"), "{stdout}");
}

#[test]
fn sensor_node_fab_output_matches_the_golden_hashes() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap-fab");
    let (files, zip) = export(&scratch.join("a"));
    let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fab/sensor-node.hashes");
    let actual = hashes(&files);
    let expected = fs::read_to_string(&reference).unwrap_or_default();
    if actual != expected {
        fs::write(reference.with_extension("hashes.actual"), &actual).unwrap();
        panic!("fab output differs from {}:\n{actual}", reference.display());
    }

    // Same input, same bytes: a second export, the zip included.
    let (again, zip_again) = export(&scratch.join("b"));
    assert_eq!(files, again);
    assert_eq!(zip, zip_again);
}
