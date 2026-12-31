// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! One analysis pipeline (R checkpoint P1 1, 3): `zap check`, the editor (and so MCP, which drives it) and a
//! `zap_build::Build` report the same findings, lock and design rules included; and the examples are clean under
//! `zap check`.

use std::fs;
use std::path::{Path, PathBuf};

use zap::cli::{Env, run};
use zap_base::diag::Report;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn env(cwd: &Path) -> Env {
    Env {
        cwd: cwd.to_path_buf(),
        zap_std: None,
        source_date: None,
    }
}

/// A finding as all front ends must agree on it.
type Key = (String, String, Option<String>, Option<String>, Option<u32>);

fn key(severity: &str, code: &str, path: Option<&str>, file: Option<&str>, start: Option<u32>) -> Key {
    (
        severity.to_owned(),
        code.to_owned(),
        path.map(str::to_owned),
        file.map(str::to_owned),
        start,
    )
}

fn of_report(r: &Report) -> Key {
    let severity = serde_json::to_value(r.severity).unwrap();
    key(
        severity.as_str().unwrap(),
        &r.code,
        r.path.as_deref(),
        r.location.as_ref().map(|l| l.file.as_str()),
        r.location.as_ref().map(|l| l.start_byte),
    )
}

/// `zap check --message-format json` in `dir`: the exit code and the findings in order.
fn cli(dir: &Path) -> (u8, Vec<Key>) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(
        ["zap", "check", "--message-format", "json"],
        &env(dir),
        &mut out,
        &mut err,
    );
    let out = String::from_utf8(out).unwrap();
    let keys = out
        .lines()
        .map(|line| {
            let r: Report = serde_json::from_str(line).unwrap();
            of_report(&r)
        })
        .collect();
    (code, keys)
}

/// The findings of an editor session opened on `dir` as `zap edit` and `zap mcp` open it.
fn editor(dir: &Path) -> Vec<Key> {
    let project = zap::server::open(dir).unwrap();
    let files = zap::server::project_files(&project, None).unwrap();
    let mut editor = zap_session::editor::Editor::open(files).unwrap();
    // The design rules come with the board the editor lays out off the edit path.
    editor.settle();
    editor.findings().iter().map(of_report).collect()
}

/// The build with all checks.
/// The build with all checks: with `pinned` the board as it is pinned, else with what the router finds for the rest.
fn analyze(dir: &Path, pinned: bool) -> Vec<Key> {
    let project = zap::server::open(dir).unwrap();
    let run = zap::cli::commands::open(project, &env(dir), None, zap::code::for_build([])).unwrap();
    let build = run.rebuilt(|options| options.solve.read = pinned);
    let analysis = build.analysis(zap_build::Checks::All);
    analysis.reports.iter().map(of_report).collect()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if name == "out" {
            continue;
        }
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&path, &to.join(&name));
        } else {
            fs::copy(&path, to.join(&name)).unwrap();
        }
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("zap-agree")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// Asserts that the three front ends agree on `dir` and returns the findings (the editor's once its board
/// job, which checks the design rules, has run).
fn assert_agree(dir: &Path) -> Vec<Key> {
    let (_, cli) = cli(dir);
    let editor = editor(dir);
    // A check shows what is pinned, the editor what the router finds: each is its build.
    assert_eq!(cli, analyze(dir, true), "zap check and the build");
    assert_eq!(editor, analyze(dir, false), "the editor and the build");
    cli
}

#[test]
fn check_the_editor_and_analyze_agree_on_the_sensor_node() {
    {
        let example = repo().join("examples/sensor-node");
        assert_agree(&example);

        // The example has nothing to find; a copy that opens a part, which has no sheet, has.
        let dir = scratch("sensor-node-open-part");
        copy_dir(&example, &dir);
        let sheet = dir.join("src/main.sch.zap");
        let text = fs::read_to_string(&sheet).unwrap();
        fs::write(&sheet, format!("{text}expand(sensor)\n")).unwrap();
        assert!(!assert_agree(&dir).is_empty());
    }
}

/// A project with a dependency (used, with a layout file of its own), one that is missing and a nested project.
fn linked_projects(name: &str) -> PathBuf {
    let dir = scratch(name);
    for (path, text) in [
        (
            "board/zap.toml",
            "[package]\n\n[dependencies]\nblocks = { path = \"../blocks\" }\ngone = { path = \"../gone\" }\n",
        ),
        (
            "board/src/main.zap",
            "use std::electrical::Net\nuse blocks::filter::LowPass\n\nmodule Main() {\n  port a: Net\n  port b: Net\n  \
             port gnd: Net\n  let f = LowPass() { input: a, output: b, gnd: gnd }\n}\n",
        ),
        ("board/other/zap.toml", ""),
        ("board/other/src/main.zap", "this is no Zap ("),
        ("blocks/zap.toml", "[package]\nname = \"blocks\"\n"),
        (
            "blocks/src/filter.zap",
            "use std::units::*\nuse std::electrical::Net\nuse std::passive::{Resistor, Capacitor}\nuse \
             project::values::r_val\n\nmodule LowPass() {\n  port input: Net\n  port output: Net\n  port gnd: Net\n  \
             let r = Resistor(value: r_val) { a: input, b: output }\n  \
             let c = Capacitor(value: 100nF ± 10%) { a: output, b: gnd }\n  assert r.value > 1MΩ\n}\n",
        ),
        ("blocks/src/filter.pcb.zap", "place(r, at: (1mm, 2mm))\n"),
        (
            "blocks/src/values.zap",
            "use std::units::*\nlet r_val = 1.6kΩ ± 1%\n",
        ),
    ] {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    dir.join("board")
}

#[test]
fn check_the_editor_and_analyze_agree_on_projects_around_a_project() {
    let dir = linked_projects("linked");
    // Opened from below, as from a shell in `src/`.
    let found = assert_agree(&dir.join("src"));
    let has = |code: &str, file: &str| {
        assert!(
            found
                .iter()
                .any(|(_, c, _, f, _)| c == code && f.as_deref() == Some(file)),
            "{code} in {file}: {found:?}"
        );
    };
    has("project.nested", "zap.toml");
    has("project.dependency", "zap.toml");
    has("assert.failed", "../blocks/src/filter.zap");
    let run = zap::cli::commands::open(
        zap::server::open(&dir).unwrap(),
        &env(&dir),
        None,
        zap::code::for_build([]),
    )
    .unwrap();
    let placements = zap_lang::outcome::placements_text(&run.build.elaborated().placements);
    assert!(
        placements.contains("f.r"),
        "the block brings its layout: {placements}"
    );
    assert!(
        !found
            .iter()
            .any(|(_, c, ..)| c.starts_with("syntax.") || c.starts_with("name.")),
        "nothing of the nested project is read: {found:?}"
    );
}

#[test]
fn the_language_server_finds_the_project_and_its_dependencies() {
    let dir = linked_projects("linked-lsp");
    let loaded = zap::lsp::project::open(&dir.join("src"), None).unwrap();
    assert_eq!(loaded.dir, dir.canonicalize().unwrap());
    let root = zap::lsp::project::uri_of_dir(&loaded.dir);
    let ws = zap::lsp::Workspace::with_std(&root, loaded.files, loaded.std.files, loaded.std.uri)
        .map(|ws| ws.with_dependencies(loaded.dependencies))
        .unwrap();
    let main = format!("{root}/src/main.zap").parse().unwrap();
    let analysis = ws.analyze(ws.file_of(&main).unwrap(), false).unwrap().project;
    let failed = analysis
        .diagnostics
        .iter()
        .find(|d| d.code.as_str() == "assert.failed")
        .expect("the dependency's assertion fails");
    let there = dir
        .parent()
        .unwrap()
        .canonicalize()
        .unwrap()
        .join("blocks/src/filter.zap");
    assert_eq!(
        ws.uri_of(failed.span.file).unwrap().as_str(),
        format!("file://{}", there.display())
    );
}
#[test]
fn check_the_editor_and_analyze_agree_with_a_target_and_a_lock() {
    let dir = scratch("target-and-lock");
    copy_dir(&repo().join("examples/sensor-node"), &dir);
    // The example is clean under its target; without `route(..)` the rules find what is left unrouted.
    let layout = fs::read_to_string(dir.join("src/main.pcb.zap")).unwrap();
    let unrouted: String = layout
        .lines()
        .filter(|l| !l.starts_with("route("))
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(dir.join("src/main.pcb.zap"), unrouted).unwrap();
    // One part pinned for other inputs, in every context: `lock.stale` at that instance.
    let pins = dir.join("zap.lock/select/Main.toml");
    let entry = "\"r_cc1\" = { asked = \"";
    let lock = fs::read_to_string(&pins).unwrap();
    let mut changed = String::new();
    for line in lock.lines() {
        changed += &match line.strip_prefix(entry).and_then(|rest| rest.split_once('"')) {
            Some((_, rest)) => format!("{entry}fnv1a64:0000000000000000\"{rest}\n"),
            None => format!("{line}\n"),
        };
    }
    assert_ne!(changed, lock, "r_cc1 is locked");
    fs::write(&pins, changed).unwrap();

    let found = assert_agree(&dir);
    let codes: Vec<&str> = found.iter().map(|k| k.1.as_str()).collect();
    assert!(
        found
            .iter()
            .any(|k| k.1 == "lock.stale" && k.2.as_deref() == Some("r_cc1")),
        "{codes:?}"
    );
    assert_eq!(
        codes.iter().filter(|c| c.starts_with("lock.")).count(),
        1,
        "{codes:?}"
    );
    assert!(codes.iter().any(|c| c.starts_with("drc.")), "{codes:?}");
}

/// Warnings an example may report, each with the reason it is there: (example, code, instance path).
const EXPLAINED: &[(&str, &str, &str, &str)] = &[
    ("sensor-node", "drc.hole_clearance", "j_usb", PEGS),
    ("panel", "drc.hole_clearance", "board[(0, 0)].j_usb", PEGS),
    ("divider", "spacing.unknown", "gnd", UNKNOWN),
    ("hdi-flex", "spacing.unknown", "uart.rx", UNKNOWN),
    ("sensor-node", "spacing.unknown", "cc1", UNKNOWN),
    ("panel", "spacing.unknown", "board[(0, 0)].cc1", UNKNOWN),
    (
        "sensor-node",
        "assembly.spacing",
        "mcu",
        "a decoupling capacitor stands 0.4 mm from the QFN; JLCPCB recommends 1 mm and takes it",
    ),
    (
        "panel",
        "assembly.spacing",
        "board[(0, 0)].mcu",
        "the same as on the node",
    ),
    (
        "panel",
        "assembly.break_line",
        "board[(0, 0)]",
        "the zones of the node end 0.3 mm from its edge, which is enough for a routed board; JLCPCB recommends 0.4 mm in a panel",
    ),
    (
        "hdi-flex",
        "fab.unverified",
        "",
        "nobody has compared all limits of the rigid-flex profile: `zap ready` says no",
    ),
];
/// Said of every board with the USB receptacle.
const PEGS: &str =
    "GCT's drawing puts two pads 0.175 mm from the pegs, and JLCPCB says 0.2 mm: a strip of the pad may go";
/// Said of every board with such nets, as no distance is judged for them (spec section 12.10).
const UNKNOWN: &str = "signals of a few volts that leave the board, whose voltage nobody states";

/// Every example is clean under `zap check`: no errors, and nothing else outside [`EXPLAINED`].
#[test]
fn the_examples_are_clean_under_check() {
    let mut examples: Vec<PathBuf> = ["examples"]
        .iter()
        .flat_map(|dir| fs::read_dir(repo().join(dir)).unwrap())
        .map(|e| e.unwrap().path())
        .filter(|p| p.join("zap.toml").exists())
        .collect();
    examples.sort();
    assert!(examples.len() >= 4, "{examples:?}");
    let mut unexplained = Vec::new();
    for dir in &examples {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let (code, found) = cli(dir);
        for k in &found {
            let explained = k.0 != "error"
                && EXPLAINED
                    .iter()
                    .any(|(e, c, p, _)| *e == name && *c == k.1 && *p == k.2.as_deref().unwrap_or_default());
            if !explained {
                unexplained.push((name.clone(), k.clone()));
            }
        }
        assert_eq!(code, 0, "{name}: {found:?}");
    }
    assert!(
        unexplained.is_empty(),
        "unexplained findings (fix them, `zap lock` for lock.stale, or explain them in EXPLAINED): {unexplained:#?}"
    );
}

/// `zap select` keeps money and the selection's penalties apart (R checkpoint P2 7): a part that cannot
/// be bought costs its price, and the `unavailable` weight shows as a penalty, not as dollars.
#[test]
fn select_reports_cost_and_penalties_apart() {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let dir = repo().join("examples/sensor-node");
    let code = run(["zap", "select"], &env(&dir), &mut out, &mut err);
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    assert!(out.contains("cost   penalty"), "{out}");
    let total = out.lines().find(|l| l.contains("distinct parts;")).unwrap();
    assert!(total.contains(" USD for 10 boards; penalties "), "{total}");
    for line in out.lines().filter(|l| l.contains(" USD ")) {
        let cost: f64 = line
            .split(" USD")
            .next()
            .and_then(|s| s.split_whitespace().last())
            .and_then(|v| v.parse().ok())
            .unwrap();
        assert!(cost < 100.0, "a part's cost is money, not the objective: {line}");
    }
}
