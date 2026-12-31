#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The date of a build: where it comes from, what it says about waivers, and that the outputs state it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use zap::cli::Env;
use zap::date::{of_build, today};
use zap_base::world::Date;

use crate::common::MANIFEST;

const MAIN: &str = "use std::electrical::Net\nuse std::design::waive\n\nmodule Main {\n  port a: Net\n  \
                   waive(\"erc.single_pin\", at: a, because: \"later\", until: 2027-03-01)\n}\n";
/// 2027-03-01 and the day after.
const LAST_DAY: &str = "1803859200";
const DAY_AFTER: &str = "1803945600";

/// A new directory; outside of every repository unless `TMPDIR` lies in one, as `tools/gates.sh` sets it.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zap-date-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    dir
}

fn project(name: &str, main: &str) -> PathBuf {
    let dir = scratch(name);
    fs::write(dir.join("zap.toml"), MANIFEST).unwrap();
    fs::write(dir.join("src/main.zap"), main).unwrap();
    dir
}

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false", "-c", "core.hooksPath=/dev/null"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_COMMITTER_DATE", "2026-03-01T12:00:00Z")
        .status()
        .unwrap();
    assert!(done.success(), "git {args:?}");
}

fn zap(dir: &Path, date: Option<&str>, args: &[&str]) -> (u8, String) {
    let env = Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: date.map(str::to_owned),
    };
    let args = std::iter::once("zap").chain(args.iter().copied());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = zap::cli::run(args, &env, &mut out, &mut err);
    (code, String::from_utf8([out, err].concat()).unwrap())
}

#[test]
fn the_variable_comes_before_the_commit_and_the_commit_before_today() {
    let dir = project("order", MAIN);
    let before = today();
    // In a repository the project has the date of its last commit.
    if !dir.ancestors().any(|d| d.join(".git").exists()) {
        let found = of_build(&dir, None).unwrap();
        assert!(found == before || found == today(), "no repository: {found:?}");
    }
    git(&dir, &["init", "-q", "-b", "main"]);
    let found = of_build(&dir, None).unwrap();
    assert!(found == before || found == today(), "no commit: {found:?}");
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-q", "-m", "start"]);
    assert_eq!(of_build(&dir, None).unwrap(), Date::new(2026, 3, 1).ok());
    assert_eq!(
        of_build(&dir, Some(LAST_DAY)).unwrap(),
        Date::new(2027, 3, 1).ok()
    );
    for bad in ["", "yesterday", "1.5", "99999999999999"] {
        let error = of_build(&dir, Some(bad)).unwrap_err();
        assert_eq!(error.code(), "date.source_date_epoch", "`{bad}`");
    }
    let (code, said) = zap(&dir, Some("yesterday"), &["check"]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("SOURCE_DATE_EPOCH"), "{said}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_waiver_expires_the_day_after_its_date() {
    let dir = project("expires", MAIN);
    let (_, said) = zap(&dir, Some(LAST_DAY), &["check"]);
    assert!(!said.contains("waive.expired"), "{said}");
    let (_, said) = zap(&dir, Some(DAY_AFTER), &["check"]);
    assert!(said.contains("waive.expired"), "{said}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn the_typst_data_states_the_date() {
    let dir = project("typst", "module Main() { }\n");
    let (code, said) = zap(&dir, Some(LAST_DAY), &["export", "--typst", "data"]);
    assert_eq!(code, 0, "{said}");
    let manifest = fs::read_to_string(dir.join("data/zap.json")).unwrap();
    let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    assert_eq!(manifest["date"], "2027-03-01");
    let _ = fs::remove_dir_all(dir);
}
