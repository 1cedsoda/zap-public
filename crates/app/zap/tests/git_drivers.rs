// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap init`, `zap diff` and `zap merge` as Git runs them: real `git merge`, `git rebase`, `git cherry-pick` and
//! `git diff` in repositories under `CARGO_TARGET_TMPDIR`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common;
use zap_solvers::supply::merge::UNSETTLED;
use zap_solvers::supply::{Decimal, Lifecycle, Lock, Offer, PriceBreak, Snapshot};

const SOURCE: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  port vin: Net
  port gnd: Net
  net mid
  let r1 = Resistor(value: 10kΩ ± 1%) { a: vin, b: mid }
  let r2 = Resistor(value: 1kΩ ± 1%) { a: mid, b: gnd }
  let r3 = Resistor(value: 2kΩ ± 1%) { a: mid, b: gnd }
}
";

const PLACES: &str = "\
place(r1, at: (1mm, 2mm))
place(r2, at: (3mm, 2mm))
place(r3, at: (5mm, 2mm))
";

const MANIFEST: &str = "[package]\nname = \"x\"\n";
const MAIN: &str = "src/main.zap";
const LAYOUT: &str = "src/main.pcb.zap";

struct Run {
    code: i32,
    out: String,
    err: String,
}

/// A repository with a project in `at`, on branch `main`.
struct Repo {
    dir: PathBuf,
    at: &'static str,
    /// The only global configuration Git sees.
    global: PathBuf,
}

impl Repo {
    /// Without `zap init`.
    fn bare(name: &str, at: &'static str, files: &[(&str, &str)]) -> Repo {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("git").join(name);
        let _ = fs::remove_dir_all(&root);
        let dir = root.join("it's 100% work");
        fs::create_dir_all(&dir).unwrap();
        let global = root.join("global.gitconfig");
        fs::write(&global, "[user]\n\tname = t\n\temail = t@example.com\n").unwrap();
        let repo = Repo { dir, at, global };
        repo.done(&["init", "-q", "-b", "main"]);
        for (path, text) in files {
            repo.write(path, text);
        }
        repo
    }

    fn new(name: &str, files: &[(&str, &str)]) -> Repo {
        let repo = Repo::bare(name, "", files);
        repo.init();
        repo.commit("base");
        repo
    }

    fn of(name: &str) -> Repo {
        Repo::new(name, &[("zap.toml", MANIFEST), (MAIN, SOURCE), (LAYOUT, PLACES)])
    }

    fn init(&self) {
        let run = self.zap(&["init"]);
        assert_eq!(run.code, 0, "{}", run.err);
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.join(self.at).join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).unwrap()
    }

    fn run(&self, program: &str, dir: &Path, args: &[&str]) -> Run {
        let out = Command::new(program)
            .current_dir(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", &self.global)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_EDITOR", "true")
            .env("LC_ALL", "C")
            .env_remove("GIT_DIR")
            .env_remove("ZAP_STD")
            .output()
            .unwrap();
        Run {
            code: out.status.code().unwrap(),
            out: String::from_utf8(out.stdout).unwrap(),
            err: String::from_utf8(out.stderr).unwrap(),
        }
    }

    fn zap(&self, args: &[&str]) -> Run {
        self.run(env!("CARGO_BIN_EXE_zap"), &self.path(""), args)
    }

    fn git(&self, args: &[&str]) -> Run {
        self.run("git", &self.dir, args)
    }

    fn done(&self, args: &[&str]) -> Run {
        let run = self.git(args);
        assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
        run
    }

    fn commit(&self, message: &str) {
        self.done(&["add", "-A"]);
        self.done(&["commit", "-q", "-m", message]);
    }

    /// Commits `edits` (path, from, to) on `branch`, which starts here if it is new.
    fn change(&self, branch: &str, edits: &[(&str, &str, &str)]) {
        if self.git(&["switch", "-q", branch]).code != 0 {
            self.done(&["switch", "-q", "-c", branch]);
        }
        for (path, from, to) in edits {
            self.write(path, &edited(&self.read(path), &[(from, to)]));
        }
        self.commit(&format!("on {branch}"));
    }
}

fn edited(text: &str, edits: &[(&str, &str)]) -> String {
    let mut out = text.to_owned();
    for (from, to) in edits {
        assert!(out.contains(from), "`{from}` in\n{out}");
        out = out.replace(from, to);
    }
    out
}

#[test]
fn init_registers_the_drivers_in_this_repository_only() {
    let repo = Repo::bare("init", "boards/a", &[("zap.toml", MANIFEST), (MAIN, SOURCE)]);
    repo.write(".gitattributes", "*.png binary");
    let global = fs::read_to_string(&repo.global).unwrap();
    repo.init();
    let attributes = repo.read(".gitattributes");
    assert_eq!(
        attributes,
        "*.png binary\n*.zap diff=zap merge=zap\nzap.lock/** diff=zap merge=zap\n"
    );
    let config = repo.done(&["config", "--local", "--list"]).out;
    repo.init();
    assert_eq!(repo.read(".gitattributes"), attributes);
    assert_eq!(repo.done(&["config", "--local", "--list"]).out, config);
    assert!(
        config.contains("merge.zap.driver=") && config.contains("diff.zap.command="),
        "{config}"
    );
    assert_eq!(fs::read_to_string(&repo.global).unwrap(), global);
    let of = repo
        .done(&[
            "check-attr",
            "merge",
            "boards/a/src/main.zap",
            "boards/a/zap.lock/parts.toml",
        ])
        .out;
    assert_eq!(of.matches("merge: zap").count(), 2, "{of}");
}

#[test]
fn init_needs_a_repository() {
    // Git must not find this repository around the directory.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR"));
    let dir = root.join("git-none");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("zap.toml"), MANIFEST).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_zap"))
        .current_dir(&dir)
        .env("GIT_CEILING_DIRECTORIES", root)
        .arg("init")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("git init"));
}

#[test]
fn branches_that_edit_one_module_merge_by_statement() {
    let repo = Repo::of("merge");
    // The same line and the lines next to it: a merge by lines cannot do this.
    repo.change(
        "a",
        &[
            (MAIN, "10kΩ", "12kΩ"),
            (MAIN, "value: 2kΩ", "value: 3kΩ"),
            (LAYOUT, "(1mm, 2mm)", "(4mm, 2mm)"),
        ],
    );
    repo.done(&["switch", "-q", "main"]);
    repo.change(
        "b",
        &[
            (MAIN, "a: vin, b: mid", "a: mid, b: vin"),
            (MAIN, "value: 1kΩ", "value: 1.5kΩ"),
            (LAYOUT, "(3mm, 2mm)", "(3mm, 9mm)"),
        ],
    );
    let run = repo.done(&["merge", "a", "-m", "merge"]);
    assert!(!run.out.contains("CONFLICT"), "{}", run.out);
    let (main, layout) = (SOURCE, PLACES);
    assert_eq!(
        repo.read(MAIN),
        edited(
            main,
            &[
                ("10kΩ", "12kΩ"),
                ("value: 2kΩ", "value: 3kΩ"),
                ("a: vin, b: mid", "a: mid, b: vin"),
                ("value: 1kΩ", "value: 1.5kΩ"),
            ]
        )
    );
    assert_eq!(
        repo.read(LAYOUT),
        edited(
            layout,
            &[("(1mm, 2mm)", "(4mm, 2mm)"), ("(3mm, 2mm)", "(3mm, 9mm)")]
        )
    );
    assert_eq!(repo.done(&["status", "--porcelain"]).out, "");

    // The control: Git's own merge of the same commits conflicts.
    repo.done(&["reset", "-q", "--hard", "HEAD^1"]);
    repo.done(&["config", "--remove-section", "merge.zap"]);
    assert_eq!(repo.git(&["merge", "a"]).code, 1);
}

#[test]
fn a_conflict_is_marked_and_named_by_path_and_property() {
    let repo = Repo::of("conflict");
    repo.change("a", &[(MAIN, "10kΩ", "12kΩ"), (MAIN, "value: 2kΩ", "value: 3kΩ")]);
    repo.done(&["switch", "-q", "main"]);
    repo.change(
        "b",
        &[(MAIN, "10kΩ", "15kΩ"), (MAIN, "value: 1kΩ", "value: 1.5kΩ")],
    );
    let run = repo.git(&["merge", "a"]);
    assert_eq!(run.code, 1);
    let told = run.out + &run.err;
    assert!(
        told.contains("Main.r1.value: ours 15kΩ ± 1%, theirs 12kΩ ± 1%, before 10kΩ ± 1%"),
        "{told}"
    );
    assert!(!told.contains("r2") && !told.contains("r3"), "{told}");
    let text = repo.read(MAIN);
    let r1 = |v: &str| format!("  let r1 = Resistor(value: {v} ± 1%) {{ a: vin, b: mid }}\n");
    assert!(
        text.contains(&format!(
            "<<<<<<< HEAD\n{}=======\n{}>>>>>>> a\n",
            r1("15kΩ"),
            r1("12kΩ")
        )),
        "{text}"
    );
    // What did not conflict is merged.
    assert!(
        text.contains("value: 1.5kΩ") && text.contains("value: 3kΩ"),
        "{text}"
    );
    assert_eq!(repo.done(&["ls-files", "-u", MAIN]).out.lines().count(), 3);
    let run = repo.git(&["diff"]);
    assert_eq!(run.code, 0, "{}", run.err);
}

#[test]
fn a_rebase_replays_every_commit_by_statement() {
    let repo = Repo::of("rebase");
    repo.change("topic", &[(MAIN, "10kΩ", "12kΩ")]);
    repo.change(
        "topic",
        &[(MAIN, "12kΩ", "13kΩ"), (LAYOUT, "(1mm, 2mm)", "(4mm, 2mm)")],
    );
    repo.done(&["switch", "-q", "main"]);
    repo.change(
        "main",
        &[
            (MAIN, "a: vin, b: mid", "a: mid, b: vin"),
            (LAYOUT, "(3mm, 2mm)", "(3mm, 9mm)"),
        ],
    );
    repo.done(&["switch", "-q", "topic"]);
    repo.done(&["rebase", "main"]);
    let (main, layout) = (SOURCE, PLACES);
    let main = edited(main, &[("10kΩ", "13kΩ"), ("a: vin, b: mid", "a: mid, b: vin")]);
    assert_eq!(repo.read(MAIN), main);
    assert_eq!(
        repo.read(LAYOUT),
        edited(
            layout,
            &[("(1mm, 2mm)", "(4mm, 2mm)"), ("(3mm, 2mm)", "(3mm, 9mm)")]
        )
    );
    assert_eq!(repo.done(&["rev-list", "--count", "main..topic"]).out, "2\n");
    assert!(repo.done(&["show", "HEAD^:src/main.zap"]).out.contains("12kΩ"));

    repo.done(&["switch", "-q", "main"]);
    repo.change("main", &[(MAIN, "value: 1kΩ", "value: 1.5kΩ")]);
    repo.change("topic", &[(MAIN, "value: 2kΩ", "value: 3kΩ")]);
    repo.done(&["switch", "-q", "main"]);
    repo.done(&["cherry-pick", "topic"]);
    let text = repo.read(MAIN);
    assert!(
        text.contains("10kΩ") && text.contains("1.5kΩ") && text.contains("3kΩ"),
        "{text}"
    );
}

#[test]
fn a_rename_on_one_branch_reaches_the_layout_edited_on_the_other() {
    for (how, onto) in [
        ("merge", "layout"),
        ("merge", "rename"),
        ("rebase", "layout"),
        ("rebase", "rename"),
    ] {
        let repo = Repo::of(&format!("rename-{how}-{onto}"));
        let moved = "  let r_top = Resistor(value: 10kΩ ± 1%)";
        repo.change(
            "rename",
            &[
                (MAIN, "  let r1 = Resistor(value: 10kΩ ± 1%)", moved),
                (MAIN, "\n}\n", "\n  moved r1 -> r_top\n}\n"),
                (LAYOUT, "r1", "r_top"),
            ],
        );
        repo.done(&["switch", "-q", "main"]);
        let new = ("place(r3", "let t1 = track([r1.a, r2.a], width: 0.2mm)\nplace(r3");
        repo.change(
            "layout",
            &[(LAYOUT, "(1mm, 2mm)", "(7mm, 2mm)"), (LAYOUT, new.0, new.1)],
        );
        repo.done(&["switch", "-q", onto]);
        let other = if onto == "layout" { "rename" } else { "layout" };
        repo.done(&[how, other]);
        let (_, layout) = (SOURCE, PLACES);
        assert_eq!(
            repo.read(LAYOUT),
            edited(layout, &[("(1mm, 2mm)", "(7mm, 2mm)"), new, ("r1", "r_top")]),
            "{how} onto {onto}"
        );
    }
}

#[test]
fn several_bases_become_one_without_taking_sides() {
    let repo = Repo::of("criss-cross");
    repo.change(
        "a",
        &[(MAIN, "10kΩ", "12kΩ"), (MAIN, "value: 1kΩ", "value: 1.5kΩ")],
    );
    repo.done(&["switch", "-q", "main"]);
    repo.change("b", &[(MAIN, "value: 2kΩ", "value: 3kΩ")]);
    let (a, b) = (
        repo.done(&["rev-parse", "a"]).out.trim().to_owned(),
        repo.done(&["rev-parse", "b"]).out.trim().to_owned(),
    );
    repo.done(&["merge", "-q", &a, "-m", "a into b"]);
    repo.done(&["switch", "-q", "a"]);
    repo.done(&["merge", "-q", &b, "-m", "b into a"]);
    // One branch takes back what the other only merged: against the first base alone that would be lost.
    repo.change("a", &[(MAIN, "12kΩ", "10kΩ")]);
    repo.change("b", &[(MAIN, "value: 3kΩ", "value: 4kΩ")]);
    assert_eq!(
        repo.done(&["merge-base", "--all", "a", "b"]).out.lines().count(),
        2
    );
    repo.done(&["merge", "-q", "a", "-m", "again"]);
    let (main, _) = (SOURCE, PLACES);
    assert_eq!(
        repo.read(MAIN),
        edited(
            main,
            &[("value: 2kΩ", "value: 4kΩ"), ("value: 1kΩ", "value: 1.5kΩ")]
        )
    );
}

#[test]
fn git_diff_shows_what_changed_by_object() {
    let repo = Repo::of("diff");
    let (main, layout) = (SOURCE, PLACES);
    repo.write(
        MAIN,
        &edited(
            main,
            &[
                ("10kΩ ± 1%", "24kΩ ± 1%"),
                ("  let r3 = Resistor(value: 2kΩ ± 1%) { a: mid, b: gnd }\n", ""),
            ],
        ),
    );
    repo.write(LAYOUT, &edited(layout, &[("(1mm, 2mm)", "(2.2mm, 2mm)")]));
    let shown = repo.done(&["diff"]).out;
    assert_eq!(
        shown,
        "src/main.pcb.zap\n  ~ r1 moved by 1.2mm: (1mm, 2mm) becomes (2.2mm, 2mm)\n\
                 src/main.zap\n  ~ Main.r1.value: 10kΩ ± 1% becomes 24kΩ ± 1%\n  \
                 - Main.r3: let r3 = Resistor(value: 2kΩ ± 1%) { a: mid, b: gnd }\n"
    );
    repo.write("src/new.zap", "use std::electrical::Net\n");
    fs::remove_file(repo.path(LAYOUT)).unwrap();
    repo.done(&["add", "-A"]);
    let shown = repo.done(&["diff", "--cached"]).out;
    assert!(shown.contains("src/new.zap (new)\n  + "), "{shown}");
    assert!(shown.contains("src/main.pcb.zap (deleted)\n  - "), "{shown}");
    // The text diff stays one option away.
    assert!(
        repo.done(&["diff", "--cached", "--no-ext-diff"])
            .out
            .contains("@@")
    );

    repo.done(&["reset", "-q", "--hard"]);
    repo.write(MAIN, &main.replace("r2", "r_low"));
    let shown = repo.done(&["diff"]).out;
    assert_eq!(shown, "src/main.zap\n  ~ Main.r2 renamed to r_low\n");
    repo.write(MAIN, &main.replace("  net mid", "    net mid"));
    assert_eq!(
        repo.done(&["diff"]).out,
        "src/main.zap\n  ~ only spaces and line ends changed\n"
    );
}

#[test]
fn text_that_does_not_parse_merges_by_line() {
    let repo = Repo::of("broken");
    repo.change("main", &[(MAIN, "net mid", "net")]);
    repo.change("a", &[(MAIN, "10kΩ", "12kΩ")]);
    repo.done(&["switch", "-q", "main"]);
    repo.change("b", &[(MAIN, "value: 2kΩ", "value: 3kΩ")]);
    repo.done(&["merge", "-q", "a", "-m", "m"]);
    let text = repo.read(MAIN);
    assert!(text.contains("12kΩ") && text.contains("3kΩ"), "{text}");
}

#[test]
fn the_commands_work_on_given_files() {
    let repo = Repo::of("files");
    repo.write("a.zap", &edited(SOURCE, &[("10kΩ", "12kΩ")]));
    repo.write("b.zap", &edited(SOURCE, &[("a: vin, b: mid", "a: mid, b: vin")]));
    let run = repo.zap(&["merge", MAIN, "a.zap", "b.zap"]);
    assert_eq!((run.code, run.err.as_str()), (0, ""));
    assert_eq!(
        run.out,
        edited(SOURCE, &[("10kΩ", "12kΩ"), ("a: vin, b: mid", "a: mid, b: vin")])
    );
    let run = repo.zap(&["diff", MAIN, "a.zap"]);
    assert!(
        run.out
            .ends_with("  ~ Main.r1.value: 10kΩ ± 1% becomes 12kΩ ± 1%\n"),
        "{}",
        run.out
    );
    assert_eq!(repo.zap(&["merge", MAIN, "a.zap"]).code, 2);
}

// ---- zap.lock ------------------------------------------------------------------------------------------------------

fn offer(sku: &str, mpn: &str, price: &str) -> Offer {
    Offer {
        layer: String::new(),
        distributor: "JLCPCB".to_owned(),
        sku: sku.to_owned(),
        manufacturer: "YAGEO".to_owned(),
        mpn: mpn.to_owned(),
        stock: 100_000,
        moq: 1,
        currency: "USD".to_owned(),
        price_breaks: vec![PriceBreak {
            quantity: 1,
            unit_price: Decimal::parse(price).unwrap(),
        }],
        lifecycle: Lifecycle::Active,
        package: String::new(),
        attributes: Default::default(),
    }
}

/// A project whose lock pins `r1`, `r2` and `r3`.
fn locked(name: &str) -> Repo {
    let mut snapshot = Snapshot::new("2026-12-16");
    for (sku, mpn, price) in [
        ("C1", "RC0402FR-0710KL", "0.0005"),
        ("C2", "RC0402FR-0712KL", "0.001"),
        ("C3", "RC0402FR-0715KL", "0.002"),
        ("C4", "RC0402FR-071KL", "0.001"),
        ("C5", "RC0402FR-072KL", "0.001"),
    ] {
        snapshot.insert(mpn, vec![offer(sku, mpn, price)]);
    }
    let main = SOURCE
        .replace(
            "use std::passive::Resistor",
            "use std::passive::Resistor\nuse std::package::*",
        )
        .replace("± 1%)", "± 1%, package: Chip(I0402))");
    let repo = Repo::bare(
        name,
        "",
        &[
            ("zap.toml", MANIFEST),
            (
                "src/contexts.zap",
                "use std::supply::*\nuse ./main::Main\n\ncontext Default {\n  root: Main()\n  \
                 supply: [distributors([Jlcpcb])]\n}\n",
            ),
            ("supply/distributors/2026-12-16.json", &snapshot.to_json()),
            (MAIN, &main),
        ],
    );
    repo.init();
    lock(&repo);
    repo.commit("base");
    repo
}

const SELECT: &str = "zap.lock/select/Main.toml";

fn parts(repo: &Repo) -> Lock {
    common::locked(&repo.path(""), "Default")
}
fn lock(repo: &Repo) {
    let run = repo.zap(&["lock"]);
    assert_eq!(run.code, 0, "{}", run.err);
}

/// Changes the source on `branch` and locks it there.
fn relocked(repo: &Repo, branch: &str, edits: &[(&str, &str)]) {
    repo.done(&["switch", "-q", "main"]);
    repo.done(&["switch", "-q", "-c", branch]);
    repo.write(MAIN, &edited(&repo.read(MAIN), edits));
    lock(repo);
    repo.commit(branch);
}

#[test]
fn locks_of_two_branches_merge_by_section() {
    let repo = locked("lock");
    relocked(&repo, "a", &[("10kΩ", "12kΩ")]);
    relocked(&repo, "b", &[("value: 1kΩ", "value: 2kΩ")]);
    let shown = repo.done(&["diff", "main", "b", "--", SELECT]).out;
    assert!(
        shown.contains("  ~ r2: ") && shown.contains("becomes") && !shown.contains("~ r1"),
        "{shown}"
    );
    let told = repo.done(&["merge", "a", "-m", "m"]);
    let told = told.out + &told.err;
    assert!(told.contains("Default: solved on both sides"), "{told}");
    let merged = parts(&repo);
    let chosen = ["r1", "r2", "r3"].map(|r| merged.parts[r].mpn.clone());
    assert_eq!(chosen, ["RC0402FR-0712KL", "RC0402FR-072KL", "RC0402FR-072KL"]);
    // Every part fits; that nobody weighed them together is said until somebody does.
    let run = repo.zap(&["check"]);
    assert!(
        run.code == 0 && run.err.contains("pin.stale") && !run.err.contains("lock."),
        "{}",
        run.err
    );
    lock(&repo);
    assert_eq!(parts(&repo).parts, merged.parts);
    let run = repo.zap(&["check"]);
    assert_eq!((run.code, run.err.as_str()), (0, ""));
}

#[test]
fn a_conflict_in_the_lock_is_solved_again() {
    let repo = locked("lock-conflict");
    // Looser than before on both branches, each with a part of its own.
    relocked(&repo, "a", &[("10kΩ", "12kΩ")]);
    relocked(&repo, "b", &[("10kΩ", "15kΩ")]);
    let run = repo.git(&["merge", "a", "-m", "m"]);
    assert_eq!(run.code, 1, "the source conflicts");
    let told = run.out + &run.err;
    assert!(told.contains("Default: r1"), "{told}");
    assert!(
        told.contains("CONFLICT (content): Merge conflict in src/main.zap"),
        "{told}"
    );
    assert!(!told.contains("Merge conflict in zap.lock"), "{told}");
    let merged = parts(&repo);
    assert_eq!(merged.parts["r1"].mpn, "RC0402FR-0710KL");
    let open = format!("inputs = \"{UNSETTLED}\"");
    assert!(repo.read(SELECT).contains(&open));

    // The person decides the source for a value the base's part fits: only the mark says that nobody chose it.
    let base = repo.done(&["show", "main:src/main.zap"]).out;
    repo.write(MAIN, &base);
    let run = repo.zap(&["check"]);
    assert!(run.err.contains("pin.stale"), "{}", run.err);
    // For another value the lock is solved again.
    repo.write(MAIN, &edited(&base, &[("10kΩ", "15kΩ")]));
    let run = repo.zap(&["check"]);
    assert!(run.code == 1 && run.err.contains("lock.violated"), "{}", run.err);
    lock(&repo);
    let solved = parts(&repo);
    assert_eq!(solved.parts["r1"].mpn, "RC0402FR-0715KL");
    assert_eq!(solved.parts["r2"], merged.parts["r2"]);
    let run = repo.zap(&["check"]);
    assert!(run.code == 0 && !run.err.contains("lock."), "{}", run.err);
}

#[test]
fn a_lock_this_build_cannot_read_merges_as_text() {
    let repo = locked("lock-newer");
    let newer = |text: &str, by: &str| format!("{text}\n[packages.{by}]\nversion = \"1.0.0\"\n");
    let text = repo.read(SELECT);
    for branch in ["a", "b"] {
        repo.done(&["switch", "-q", "main"]);
        repo.done(&["switch", "-q", "-c", branch]);
        repo.write(SELECT, &newer(&text, branch));
        repo.commit(branch);
    }
    assert_eq!(repo.git(&["merge", "a"]).code, 1);
    let merged = repo.read(SELECT);
    assert!(
        merged.contains("[packages.a]") && merged.contains("[packages.b]") && merged.contains("<<<<<<< HEAD")
    );
}

const PINS: [&str; 2] = ["zap.lock/place/Main.toml", "zap.lock/route/Main.toml"];

/// Three resistors, two of them placed, everything routed and pinned.
fn pinned(name: &str) -> Repo {
    let main = "use std::units::*\nuse std::passive::Resistor\n\nboard Main() {\n  net a\n  net b\n  net c\n  \
                let r1 = Resistor(value: 1kΩ ± 1%) { a: a, b: b }\n  let r2 = Resistor(value: 1kΩ ± 1%) { a: b, b: c }\n  \
                let r3 = Resistor(value: 1kΩ ± 1%) { a: c, b: a }\n}\n";
    let layout = "board_outline(rect(40mm, 30mm))\n\nplace(r1, at: (-12mm, 0mm))\n\nplace(r2, at: (12mm, 0mm))\n\n\
                  near(r3, r1.b, max: 6mm)\n\nroute(all)\n";
    let manifest = "[package]\nname = \"x\"\n";
    let repo = Repo::bare(
        name,
        "",
        &[("zap.toml", manifest), (MAIN, main), (LAYOUT, layout)],
    );
    repo.init();
    let run = repo.zap(&["solve"]);
    assert_eq!(run.code, 0, "{}", run.err);
    repo.commit("base");
    repo
}

#[test]
fn a_conflict_in_the_pins_is_solved_again() {
    let repo = pinned("pins-conflict");
    // Each branch moves a part of its own and routes for it: the layout merges, the wires do not.
    for (branch, from, to) in [
        ("a", "(-12mm, 0mm)", "(-12mm, 6mm)"),
        ("b", "(12mm, 0mm)", "(12mm, -6mm)"),
    ] {
        repo.done(&["switch", "-q", "main"]);
        repo.done(&["switch", "-q", "-c", branch]);
        repo.write(LAYOUT, &edited(&repo.read(LAYOUT), &[(from, to)]));
        let run = repo.zap(&["solve"]);
        assert_eq!(run.code, 0, "{}", run.err);
        repo.commit(branch);
    }
    let shown = repo.done(&["diff", "main", "b", "--", PINS[1]]).out;
    assert!(shown.contains("~ ") && shown.contains("(Default)"), "{shown}");

    let run = repo.done(&["merge", "a", "-m", "m"]);
    let told = run.out + &run.err;
    assert!(told.contains("zap solve route"), "{told}");
    assert!(repo.read(PINS[1]).contains(&format!("inputs = \"{UNSETTLED}\"")));
    let run = repo.zap(&["check"]);
    assert!(run.err.contains("pin.stale"), "{}", run.err);

    let run = repo.zap(&["solve"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!repo.read(PINS[1]).contains(UNSETTLED));
    let run = repo.zap(&["check"]);
    assert!(run.code == 0 && !run.err.contains("pin."), "{}", run.err);
    let run = repo.zap(&["solve"]);
    assert!(run.out.contains("the pins are as they were"), "{}", run.out);
}

#[test]
fn a_context_is_compared_with_the_tag_of_its_release() {
    let contexts = "use std::build::*\nuse ./main::Main\ncontext Default { root: Main() }\n\
                    context Series extends Default {\n  base: release(\"v1.0\")\n  allow: Sourcing\n}\n";
    let main = SOURCE;
    // Not at the top of the repository, as the paths of a commit are.
    let repo = Repo::bare(
        "release",
        "boards/a",
        &[
            ("zap.toml", "[package]\nname = \"x\"\n"),
            (MAIN, main),
            (LAYOUT, PLACES),
            ("src/contexts.zap", contexts),
        ],
    );
    let check = |context: &str| repo.zap(&["check", "--context", context]);
    repo.commit("the first series");
    let run = check("Series");
    assert_eq!(run.code, 1, "{}{}", run.out, run.err);
    assert!(
        run.err.contains("change.no_release") && run.err.contains("`v1.0`"),
        "{}",
        run.err
    );

    repo.done(&["tag", "-a", "v1.0", "-m", "sold"]);
    let run = check("Series");
    assert_eq!(run.code, 0, "{}{}", run.out, run.err);

    // Compared is what is on disk, committed or not.
    repo.write(
        MAIN,
        &edited(
            &repo.read(MAIN),
            &[("r2 = Resistor(value: 1kΩ", "r2 = Resistor(value: 1.2kΩ")],
        ),
    );
    let run = check("Series");
    assert_eq!(run.code, 1, "{}{}", run.out, run.err);
    assert!(
        run.err.contains("change.class") && run.err.contains("`r2` differs from `v1.0`"),
        "{}",
        run.err
    );
    assert_eq!(
        check("Default").code,
        0,
        "only the context that says so is compared"
    );
}
