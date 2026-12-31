// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! `zap release` on the sensor node: what it makes from a commit, who approves it, and the same files again from its tag.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Parser as _;
use zap::cli::args::{Cli, Command as Given};
use zap::cli::error::CliErrorKind;

use crate::common::{self, Run, git};

/// The command, with `answer` from the person at the terminal; `None`: nobody is there.
fn release(dir: &Path, args: &[&str], answer: Option<&str>) -> Run {
    let env = zap::cli::Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let line = ["zap", "release"].iter().chain(args);
    let Given::Release(args) = Cli::try_parse_from(line).unwrap().command else {
        panic!("another command");
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut ask = |_: &str| answer.map(str::to_owned);
    let (code, why) = match zap::cli::release::release(&args, &env, &mut ask, &mut out, &mut err) {
        Ok(code) => (code, String::new()),
        Err(error) => match error.kind() {
            CliErrorKind::Agent { code, message } => (2, format!("{message} [{code}]")),
            _ => (2, format!("{error}, {:?}", std::error::Error::source(&error))),
        },
    };
    Run {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap() + &why,
    }
}

fn done(dir: &Path, args: &[&str], answer: Option<&str>) -> String {
    let run = release(dir, args, answer);
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    run.out
}

/// It fails and says `why`.
fn fails(dir: &Path, args: &[&str], answer: Option<&str>, why: &str) {
    let run = release(dir, args, answer);
    assert_ne!(run.code, 0, "{args:?}: {}", run.out);
    let said = format!("{}{}", run.out, run.err);
    assert!(said.contains(why), "{args:?}: `{why}` in {said}");
}

fn said(dir: &Path, args: &[&str]) -> String {
    let done = Command::new("git").args(args).current_dir(dir).output().unwrap();
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

/// Who commits here, whatever the machine is set to.
fn identity(dir: &Path) {
    for (key, value) in [
        ("user.name", "Anna"),
        ("user.email", "anna@example.com"),
        ("commit.gpgsign", "false"),
        ("tag.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
        ("user.signingkey", ""),
    ] {
        git(dir, &["config", key, value]);
    }
}

/// A key without a passphrase beside the project; returns its file and its public half.
fn key(dir: &Path, name: &str) -> (PathBuf, String) {
    let file = dir.with_extension(name);
    let _ = fs::remove_file(&file);
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", name, "-f"])
        .arg(&file)
        .status()
        .unwrap();
    assert!(made.success());
    let public = fs::read_to_string(file.with_extension(format!("{name}.pub")));
    (file, public.unwrap().trim().to_owned())
}

fn repository(name: &str, settings: &str) -> PathBuf {
    let dir = common::copy_example(name);
    let toml = dir.join("zap.toml");
    let text = fs::read_to_string(&toml).unwrap();
    fs::write(&toml, format!("{text}{settings}")).unwrap();
    common::repository(&dir);
    identity(&dir);
    dir
}

/// The repository in another directory, as somebody else gets it.
fn cloned(dir: &Path) -> PathBuf {
    let to = dir.with_extension("clone");
    let _ = fs::remove_dir_all(&to);
    let (from, into) = (dir.to_str().unwrap(), to.to_str().unwrap());
    git(dir, &["clone", "-q", from, into]);
    identity(&to);
    to
}

#[test]
fn a_rebuild_from_the_tag_has_the_checksums_of_the_manifest() {
    let dir = repository("release-rebuild", "");
    let start = said(&dir, &["rev-parse", "HEAD"]);
    let out = done(&dir, &["v1", "--context", "UsbOnly"], None);
    assert!(out.contains("nothing has left this machine"), "{out}");
    assert!(out.contains("git push origin main v1"), "{out}");
    assert_eq!(said(&dir, &["cat-file", "-t", "v1"]), "tag");
    assert_eq!(
        said(&dir, &["rev-parse", "v1^{commit}"]),
        said(&dir, &["rev-parse", "HEAD"])
    );
    assert_eq!(said(&dir, &["rev-parse", "HEAD~1"]), start);
    assert_eq!(
        said(&dir, &["show", "--format=", "--name-only", "HEAD"]),
        "releases/v1.toml"
    );

    let manifest = fs::read_to_string(dir.join("releases/v1.toml")).unwrap();
    for name in [
        "context = \"UsbOnly\"",
        &format!("commit = \"{start}\""),
        "zap = \"",
        "std = \"",
        "\"src/main.zap\" = ",
        "\"zap.lock/select/Main.toml\" = ",
        "\"fab/sensor-node-F_Cu.gbr\" = ",
        "\"smt/cpl.csv\" = ",
        "\"sensor-node-fab.zip\" = ",
    ] {
        assert!(manifest.contains(name), "{name} in {manifest}");
    }

    // Later work on the project changes nothing about the release, nor does another directory.
    let main = dir.join("src/main.zap");
    fs::write(&main, "module Main() { net a }\n").unwrap();
    git(&dir, &["commit", "-q", "-a", "-m", "Later"]);
    let out = done(&dir, &["v1", "--verify"], None);
    assert!(out.contains("v1 is reproduced"), "{out}");
    let clone = cloned(&dir);
    let out = done(&clone, &["v1", "--verify"], None);
    assert!(out.contains("v1 is reproduced"), "{out}");
    fails(&dir, &["v1"], None, "there is a tag `v1` already");

    // A manifest that says something else is found out.
    let sum = manifest.lines().find(|l| l.contains("F_Cu.gbr")).unwrap();
    let forged = manifest.replace(
        sum,
        &format!("\"fab/sensor-node-F_Cu.gbr\" = \"{}\"", "0".repeat(64)),
    );
    git(&clone, &["checkout", "-q", "v1"]);
    fs::write(clone.join("releases/v1.toml"), forged).unwrap();
    git(&clone, &["commit", "-q", "-a", "-m", "Forged"]);
    git(&clone, &["tag", "-f", "v1"]);
    fails(
        &clone,
        &["v1", "--verify"],
        None,
        "outputs fab/sensor-node-F_Cu.gbr: another",
    );
}

#[test]
fn a_release_waits_for_everyone_who_has_to_approve_it() {
    let name = "release-approved";
    let dir = common::copy_example(name);
    let ((anna, public), (stranger, _)) = (key(&dir, "anna"), key(&dir, "stranger"));
    let approvers = format!("\n[approvers]\nelectrical = [\"{public}\"]\nlayout = \"{public}\"\n");
    let dir = repository(name, &approvers);

    fails(
        &dir,
        &["v2", "--approve", "layout"],
        Some("v2"),
        "there is nothing to approve",
    );
    let out = done(&dir, &["v2"], None);
    assert!(out.contains("no tag yet: `v2` waits for 2 approvals"), "{out}");
    assert_eq!(said(&dir, &["tag"]), "");

    let anna = anna.to_str().unwrap();
    let layout = ["v2", "--approve", "layout", "--key", anna];
    let before = said(&dir, &["rev-parse", "HEAD"]);
    // An agent has no terminal; what it says about itself is asked nowhere.
    fails(&dir, &layout, None, "only a person approves a release");
    fails(&dir, &layout, Some("yes"), "nothing was signed");
    fails(
        &dir,
        &["v2", "--approve", "layout"],
        Some("v2"),
        "name your SSH key",
    );
    fails(
        &dir,
        &["v2", "--approve", "boss", "--key", anna],
        Some("v2"),
        "electrical, layout",
    );
    let other = stranger.to_str().unwrap();
    fails(
        &dir,
        &["v2", "--approve", "layout", "--key", other],
        Some("v2"),
        "is no key of `layout`",
    );
    assert_eq!(said(&dir, &["rev-parse", "HEAD"]), before);

    let out = done(&dir, &layout, Some("v2"));
    assert!(
        out.contains("waits for 1 approval\n  zap release v2 --approve electrical"),
        "{out}"
    );
    // The signature of one role is none of another, also with the same key.
    let trailer = said(&dir, &["log", "-1", "--format=%B"]);
    let forged = trailer.replace("\"role\":\"layout\"", "\"role\":\"electrical\"");
    assert_ne!(forged, trailer);
    git(&dir, &["commit", "-q", "--allow-empty", "-m", &forged]);
    assert!(done(&dir, &["v2"], None).contains("--approve electrical"));
    assert_eq!(said(&dir, &["tag"]), "");

    let out = done(
        &dir,
        &["v2", "--approve", "electrical", "--key", anna],
        Some("v2"),
    );
    assert!(out.contains("tagged v2"), "{out}");
    let message = said(&dir, &["for-each-ref", "--format=%(contents)", "refs/tags/v2"]);
    assert_eq!(message.matches("\nRelease-approval: ").count(), 2, "{message}");
    let out = done(&cloned(&dir), &["v2", "--verify"], None);
    for role in ["electrical", "layout"] {
        assert!(
            out.contains(&format!("approved as {role} by Anna <anna@example.com>")),
            "{out}"
        );
    }
}

#[test]
fn only_a_committed_design_that_is_ready_is_released() {
    let dir = repository("release-refused", "");
    let main = dir.join("src/main.zap");
    let text = fs::read_to_string(&main).unwrap();
    fs::write(&main, format!("{text}// a note\n")).unwrap();
    fails(
        &dir,
        &["v3"],
        None,
        "the last commit does not have `src/main.zap` as it is",
    );
    git(&dir, &["checkout", "-q", "src/main.zap"]);

    // Without its target nothing was checked: the context can be built, and is no release.
    fails(&dir, &["v3", "--context", "Nope"], None, "Nope");
    let contexts = dir.join("src/contexts.zap");
    let text = fs::read_to_string(&contexts).unwrap();
    // A draft in a release is no more ready than a broken rule (10.8).
    let draft = text.replacen("  root: Main()\n", "  root: Main()\n  release: true\n", 1);
    fs::write(&contexts, draft).unwrap();
    let text = fs::read_to_string(&main).unwrap();
    let drafted = text.replacen("  // Rules\n", "  // Rules\n  maturity(draft)\n", 1);
    assert_ne!(drafted, text);
    fs::write(&main, format!("use std::design::maturity\n{drafted}")).unwrap();
    git(&dir, &["commit", "-q", "-a", "-m", "A draft"]);
    fails(&dir, &["v3"], None, "is not ready");
    assert!(!dir.join("releases").exists());

    git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
    fs::write(dir.join("zap.toml"), {
        let text = fs::read_to_string(dir.join("zap.toml")).unwrap();
        format!("{text}\n[approvers]\nlayout = [\"ssh-ed25519 AAAA\"]\n")
    })
    .unwrap();
    git(&dir, &["commit", "-q", "-a", "-m", "Approvers"]);
    done(&dir, &["v3"], None);
    // What was released is no longer what is there.
    let sheet = dir.join("src/main.sch.zap");
    let text = fs::read_to_string(&sheet).unwrap();
    fs::write(&sheet, format!("{text}// a note\n")).unwrap();
    git(&dir, &["commit", "-q", "-a", "-m", "Later"]);
    fails(&dir, &["v3"], None, "sources src/main.sch.zap: another");
    fails(&dir, &["--", "-v3"], None, "is no name for a tag");
}
