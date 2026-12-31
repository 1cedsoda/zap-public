// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The commands run in process against projects in directories under `CARGO_TARGET_TMPDIR`.

use std::fs;
use std::path::{Path, PathBuf};

use zap::cli::{Env, run};

use crate::common::locked;

struct Run {
    code: u8,
    out: String,
    err: String,
}

/// A fresh, empty directory for one test.
fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("zap").join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn zap_with(env: &Env, args: &[&str]) -> Run {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run(
        std::iter::once("zap").chain(args.iter().copied()),
        env,
        &mut out,
        &mut err,
    );
    Run {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn zap(cwd: &Path, args: &[&str]) -> Run {
    let env = Env {
        cwd: cwd.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    zap_with(&env, args)
}

/// A manifest with the project's `name`.
fn manifest(name: &str) -> String {
    format!("[package]\nname = \"{name}\"\n")
}
/// A new project `name` in a fresh scratch directory; returns the project directory.
fn new_project(test: &str, name: &str) -> PathBuf {
    let base = scratch(test);
    let run = zap(&base, &["new", name]);
    assert_eq!(run.code, 0, "zap new failed: {}", run.err);
    base.join(name)
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// Parentheses outside strings balance and never close more than were opened.
fn balanced(text: &str) -> bool {
    let mut depth = 0i64;
    let mut in_string = false;
    let mut escaped = false;
    for c in text.chars() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && !in_string
}

#[test]
fn help_and_usage() {
    let dir = scratch("help");
    let help = zap(&dir, &["--help"]);
    assert_eq!(help.code, 0);
    for command in ["check", "build", "fmt", "lint", "new"] {
        assert!(help.out.contains(command), "{command} missing in {}", help.out);
    }
    let bad = zap(&dir, &["frobnicate"]);
    assert_eq!(bad.code, 2);
    assert!(!bad.err.is_empty());
}

#[test]
fn new_scaffolds_a_project_that_checks() {
    let project = new_project("new", "divider");
    let manifest = read(&project.join("zap.toml"));
    assert!(
        manifest.starts_with("[package]\nname = \"divider\"\n"),
        "{manifest}"
    );
    assert!(manifest.contains("[style]\nspelling = \"keep\""), "{manifest}");
    let main = read(&project.join("src/main.zap"));
    assert!(main.contains("use std::passive::Resistor"));
    assert!(main.contains("board Main()"));

    let check = zap(&project, &["check"]);
    assert_eq!(check.code, 0, "{}", check.err);
    // From a subdirectory the project is found upward.
    let check = zap(&project.join("src"), &["check"]);
    assert_eq!(check.code, 0, "{}", check.err);
    // The scaffold is formatted.
    let fmt = zap(&project, &["fmt", "--check"]);
    assert_eq!(fmt.code, 0, "{}{}", fmt.out, fmt.err);
}

/// The guide for agents tells no form of the language that does not exist: its blocks are the three files of a project.
#[test]
fn the_guide_of_a_new_project_shows_a_design_that_checks() {
    let project = new_project("new_guide", "guided");
    assert_eq!(read(&project.join("CLAUDE.md")), "@AGENTS.md\n");
    let guide = read(&project.join("AGENTS.md"));
    let blocks: Vec<&str> = guide
        .split("```zap\n")
        .skip(1)
        .filter_map(|rest| rest.split("```").next())
        .collect();
    let files = ["src/main.zap", "src/main.pcb.zap", "src/contexts.zap"];
    assert_eq!(blocks.len(), files.len());
    for (file, text) in files.iter().zip(blocks) {
        write(&project.join(file), text);
    }
    // The offers, which a person fetches with `zap supply fetch`.
    let offers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node/supply/jlcpcb");
    fs::create_dir_all(project.join("supply/jlcpcb")).unwrap();
    for offer in fs::read_dir(offers).unwrap().flatten() {
        fs::copy(
            offer.path(),
            project.join("supply/jlcpcb").join(offer.file_name()),
        )
        .unwrap();
    }
    let manifest = read(&project.join("zap.toml"));
    write(
        &project.join("zap.toml"),
        &format!("default_context = \"Series\"\n\n{manifest}"),
    );
    for context in ["Series", "Plain"] {
        let solved = zap(&project, &["solve", "--context", context]);
        assert_eq!(solved.code, 0, "{context}: {}{}", solved.out, solved.err);
        let check = zap(&project, &["check", "--context", context]);
        assert_eq!(check.code, 0, "{context}: {}", check.err);
    }
}

#[test]
fn new_refuses_bad_names_and_existing_directories() {
    let base = scratch("new_refuses");
    assert_eq!(zap(&base, &["new", "a/b"]).code, 2);
    assert_eq!(zap(&base, &["new", ""]).code, 2);
    assert_eq!(zap(&base, &["new", "p"]).code, 0);
    let again = zap(&base, &["new", "p"]);
    assert_eq!(again.code, 2);
    assert!(again.err.starts_with("zap: "), "{}", again.err);
}

#[test]
fn check_without_project() {
    let dir = scratch("no_project");
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 2);
    assert!(run.err.starts_with("zap: "), "{}", run.err);
    assert!(run.err.contains("No `zap.toml` was found"), "{}", run.err);
}

#[test]
fn a_project_without_its_root_file_says_which_and_how_to_name_another() {
    let dir = scratch("no_main");
    write(&dir.join("zap.toml"), &manifest("p"));
    write(&dir.join("src/other.zap"), "board Main() {}\n");
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 2);
    assert!(run.err.contains("`src/main.zap`: "), "{}", run.err);
    assert!(run.err.contains("under `[package]`"), "{}", run.err);
}

#[test]
fn check_reports_errors_rendered_and_as_json() {
    let dir = scratch("errors");
    write(&dir.join("zap.toml"), &manifest("broken"));
    write(&dir.join("src/main.zap"), "module Main() {\n  port a:\n}\n");

    let human = zap(&dir, &["check"]);
    assert_eq!(human.code, 1);
    assert!(human.err.contains("error"), "{}", human.err);
    assert!(human.err.contains("src/main.zap"), "{}", human.err);
    assert!(human.out.is_empty());

    let json = zap(&dir, &["check", "--message-format", "json"]);
    assert_eq!(json.code, 1);
    assert!(json.err.is_empty(), "{}", json.err);
    let objects: Vec<serde_json::Value> = json
        .out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(!objects.is_empty());
    let error = objects
        .iter()
        .find(|o| o["severity"] == "error")
        .expect("an error");
    assert_eq!(error["location"]["file"], "src/main.zap");
    assert!(error["location"]["start"]["line"].as_u64().is_some());
    assert!(error["location"]["start_byte"].as_u64().is_some());
    assert!(error["code"].as_str().is_some_and(|c| !c.is_empty()));
    assert!(
        error["rendered"]
            .as_str()
            .is_some_and(|r| r.contains("src/main.zap"))
    );
}

#[test]
fn a_root_file_path_and_the_manifest_main() {
    let dir = scratch("main");
    write(
        &dir.join("zap.toml"),
        &format!("{}main = \"src/top.zap\"\n", manifest("m")),
    );
    write(&dir.join("src/top.zap"), "module Main() {\n  port a:\n}\n");
    write(&dir.join("src/ok.zap"), "module Main() {\n}\n");
    assert_eq!(zap(&dir, &["check"]).code, 1);
    let ok = zap(&dir, &["check", "src/ok.zap"]);
    assert_eq!(ok.code, 0, "{}", ok.err);
}

#[test]
fn deny_warnings() {
    let project = new_project("deny", "d");
    let manifest = project.join("zap.toml");
    write(
        &manifest,
        &format!("{}\n[lints]\nno_such_lint = \"warn\"\n", read(&manifest)),
    );
    let plain = zap(&project, &["check"]);
    assert_eq!(plain.code, 0, "{}", plain.err);
    assert!(plain.err.contains("lint.config"), "{}", plain.err);
    assert_eq!(zap(&project, &["check", "--deny-warnings"]).code, 1);
}

#[test]
fn build_writes_the_netlist() {
    let project = new_project("build", "divider");
    let run = zap(&project, &["build"]);
    assert_eq!(run.code, 0, "{}", run.err);
    let netlist = read(&project.join("out/divider.netlist"));
    assert!(netlist.contains("r_top.a"), "{netlist}");
    assert!(netlist.contains("r_bottom.b"), "{netlist}");
    for line in netlist.lines() {
        assert!(line.contains(": "), "{line}");
    }

    let stdout = zap(&project, &["build", "--netlist", "-"]);
    assert_eq!(stdout.code, 0, "{}", stdout.err);
    assert_eq!(stdout.out, netlist);
}

#[test]
fn build_kicad_netlist() {
    let project = new_project("kicad", "divider");
    let run = zap(
        &project,
        &["build", "--format", "kicad", "--netlist", "board.net"],
    );
    assert_eq!(run.code, 0, "{}", run.err);
    let net = read(&project.join("board.net"));
    assert!(net.starts_with("(export (version \"E\")\n"), "{net}");
    assert!(net.contains("(source \"src/main.zap\")"), "{net}");
    assert!(net.contains("(components"), "{net}");
    assert!(net.contains("(comp (ref \"r_top\")"), "{net}");
    assert!(net.contains("(comp (ref \"r_bottom\")"), "{net}");
    assert!(
        net.contains("(libsource (lib \"zap\") (part \"Resistor\")"),
        "{net}"
    );
    // The value in declared units, quoted once (`10kΩ ± 1%` in ASCII spelling).
    assert!(net.contains("(value \"10kOhm"), "{net}");
    assert!(!net.contains("(value \"\\\""), "{net}");
    assert!(net.contains("(nets"), "{net}");
    assert!(net.contains("(node (ref \"r_top\") (pin \"1\"))"), "{net}");
    assert!(net.contains("(node (ref \"r_bottom\") (pin \"2\"))"), "{net}");
    assert!(net.contains("(net (code \"1\")"), "{net}");
    assert!(balanced(&net), "{net}");
    // Exactly the two resistors are parts.
    assert_eq!(net.matches("(comp ").count(), 2, "{net}");

    let default = zap(&project, &["build", "--format", "kicad"]);
    assert_eq!(default.code, 0, "{}", default.err);
    assert_eq!(read(&project.join("out/divider.net")), net);
}

/// The KiCad value is printed around the nominal of the part's `value`, also where the shortest value
/// inside the range is not the nominal.
#[test]
fn kicad_value_uses_the_nominal() {
    let project = new_project("kicad_nominal", "divider");
    let main = project.join("src/main.zap");
    let text = read(&main)
        .replace(
            "Resistor(value: 10kΩ ± 1%, package: Chip(I0603)) { a: supply.vcc",
            "Resistor(value: Range { min: 10kΩ, max: 11kΩ, nominal: 10kΩ }) { a: supply.vcc",
        )
        .lines()
        .filter(|line| !line.trim_start().starts_with("assert"))
        .collect::<Vec<_>>()
        .join("\n");
    write(&main, &format!("{text}\n"));
    let run = zap(
        &project,
        &["build", "--format", "kicad", "--netlist", "board.net"],
    );
    assert_eq!(run.code, 0, "{}", run.err);
    let net = read(&project.join("board.net"));
    assert!(net.contains("(value \"10kOhm +10% -0%\")"), "{net}");
}

#[test]
fn build_does_not_write_on_errors() {
    let dir = scratch("build_errors");
    write(&dir.join("zap.toml"), &manifest("b"));
    write(&dir.join("src/main.zap"), "module Main() {\n  port a:\n}\n");
    assert_eq!(zap(&dir, &["build"]).code, 1);
    assert!(!dir.join("out").exists());
}

#[test]
fn fmt_check_and_write() {
    let dir = scratch("fmt");
    write(&dir.join("zap.toml"), &manifest("f"));
    let file = dir.join("src/a.zap");
    write(&file, "component  A() {\n      port p: Net\n}\n");

    let check = zap(&dir, &["fmt", "--check"]);
    assert_eq!(check.code, 1);
    assert!(check.out.contains("a.zap"), "{}", check.out);
    assert_eq!(read(&file), "component  A() {\n      port p: Net\n}\n");

    let fmt = zap(&dir, &["fmt"]);
    assert_eq!(fmt.code, 0, "{}", fmt.err);
    assert_eq!(read(&file), "component A() {\n  port p: Net\n}\n");
    assert_eq!(zap(&dir, &["fmt", "--check"]).code, 0);
}

#[test]
fn a_project_is_checked_formatted_and_built() {
    let dir = scratch("whole");
    write(&dir.join("zap.toml"), &manifest("n"));
    let main = dir.join("src/main.zap");
    let source = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n\nmodule  Main() {\n  port a: Net\n  \
                  port b: Net\n  let r = Resistor(value: 10kΩ) { a: a, b: b }\n}\n";
    write(&main, source);
    let check = zap(&dir, &["check"]);
    assert_eq!(check.code, 0, "{}", check.err);
    let fmt = zap(&dir, &["fmt"]);
    assert_eq!(fmt.code, 0, "{}", fmt.err);
    assert_eq!(read(&main), source.replace("module  Main", "module Main"));
    let build = zap(&dir, &["build", "--format", "kicad"]);
    assert_eq!(build.code, 0, "{}", build.err);
    let net = read(&dir.join("out/n.net"));
    assert!(net.contains("(value \"10kOhm\")"), "{net}");

    write(&main, &source.replace("10kΩ", "10V"));
    let check = zap(&dir, &["check"]);
    assert_eq!(check.code, 1);
    assert!(check.err.contains("units.mismatch"), "{}", check.err);
    let build = zap(&dir, &["build"]);
    assert_eq!(build.code, 1);
    assert!(build.err.contains("units.mismatch"), "{}", build.err);
    assert!(!build.err.contains("syntax."), "{}", build.err);
}

#[test]
fn fmt_spelling_from_flag_and_manifest() {
    let dir = scratch("fmt_spelling");
    write(
        &dir.join("zap.toml"),
        &format!("{}\n[style]\nspelling = \"ascii\"\n", manifest("s")),
    );
    let file = dir.join("src/a.zap");
    let source = "module A() {\n  let r = 10kΩ ± 1%\n}\n";
    write(&file, source);

    // Explicit file argument, spelling from the flag.
    let keep = zap(&dir, &["fmt", "--spelling", "keep", "src/a.zap"]);
    assert_eq!(keep.code, 0, "{}", keep.err);
    assert_eq!(read(&file), source);

    // Spelling from the manifest.
    let ascii = zap(&dir, &["fmt", "src/a.zap"]);
    assert_eq!(ascii.code, 0, "{}", ascii.err);
    assert_eq!(read(&file), "module A() {\n  let r = 10kOhm +- 1%\n}\n");

    let unicode = zap(&dir, &["fmt", "--spelling", "unicode", "src"]);
    assert_eq!(unicode.code, 0, "{}", unicode.err);
    assert!(read(&file).contains("10kΩ ± 1%"), "{}", read(&file));
}

#[test]
fn fmt_reports_syntax_errors_and_leaves_the_file() {
    let dir = scratch("fmt_errors");
    let file = dir.join("bad.zap");
    write(&dir.join("zap.toml"), &manifest("e"));
    let source = "component A() {\n  port p:\n}\n";
    write(&file, source);
    let run = zap(&dir, &["fmt", "bad.zap"]);
    assert_eq!(run.code, 1);
    assert!(run.err.contains("error"), "{}", run.err);
    assert!(run.err.contains("bad.zap"), "{}", run.err);
    assert_eq!(read(&file), source);
}

#[test]
fn lint_and_fix() {
    let project = new_project("lint", "l");
    write(
        &project.join("zap.toml"),
        &format!("{}\n[style]\nspelling = \"ascii\"\n", manifest("l")),
    );
    let main = project.join("src/main.zap");
    assert!(!read(&main).is_ascii());

    let lint = zap(&project, &["lint", "--message-format", "json"]);
    assert_eq!(lint.code, 0, "{}", lint.err);
    assert!(lint.out.contains("style.non_ascii"), "{}", lint.out);

    let fix = zap(&project, &["lint", "--fix"]);
    assert_eq!(fix.code, 0, "{}", fix.err);
    assert!(fix.err.contains("fixed"), "{}", fix.err);
    let text = read(&main);
    assert!(text.is_ascii(), "{text}");
    assert!(text.contains("10kOhm"), "{text}");

    let after = zap(&project, &["lint", "--message-format", "json"]);
    assert!(!after.out.contains("style.non_ascii"), "{}", after.out);
    assert_eq!(zap(&project, &["check"]).code, 0);
}

#[test]
fn lint_fix_states_a_purpose_and_deletes_a_stale_move() {
    let dir = scratch("lint_purpose");
    write(&dir.join("zap.toml"), &manifest("n"));
    let main = dir.join("src/main.zap");
    let source = "use std::units::*
use std::electrical::*
use std::passive::Resistor

component Dev() { port d: Net is OpenDrain }

module Main() {
  net v is Supply
  net bus
  let a = Dev() { d: bus }
  let b = Dev() { d: bus }
  let r = Resistor(value: 10kΩ) { a: v, b: bus }
  moved old_r -> r
}
";
    write(&main, source);
    let fix = zap(&dir, &["lint", "--fix"]);
    assert!(fix.err.contains("fixed 2 findings"), "{}", fix.err);
    let fixed = source
        .replace(
            "b: bus }\n  moved old_r -> r\n",
            "b: bus }\n  purpose(r, PullUp(bus))\n",
        )
        .replace("use std::units", "use std::design::purpose\nuse std::units");
    assert_eq!(read(&main), fixed);
    let again = zap(&dir, &["lint", "--fix"]);
    assert!(!again.err.contains("fixed"), "{}", again.err);
    assert_eq!(read(&main), fixed);
}

#[test]
fn std_from_manifest_and_environment() {
    let project = new_project("std_source", "s");
    let repo_std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/std");
    let empty = scratch("std_source_empty");

    // An empty std directory: the imports fail.
    let env = Env {
        cwd: project.clone(),
        zap_std: Some(empty.clone()),
        source_date: None,
    };
    let missing = zap_with(&env, &["check"]);
    assert_eq!(missing.code, 1, "{}", missing.err);
    assert!(missing.err.contains("std"), "{}", missing.err);

    // `[std] path` wins over the environment.
    let manifest = project.join("zap.toml");
    write(
        &manifest,
        // A literal string: Windows paths hold backslashes.
        &format!("{}\n[std]\npath = '{}'\n", read(&manifest), repo_std.display()),
    );
    let found = zap_with(&env, &["check"]);
    assert_eq!(found.code, 0, "{}", found.err);
}

/// The new divider with `r_top` placed and `r_bottom` left to the auto-placement.
fn placed_divider(test: &str) -> PathBuf {
    let project = new_project(test, "divider");
    write(
        &project.join("src/main.pcb.zap"),
        "place(r_top, at: (10mm, 10mm))\n",
    );

    project
}

/// The text of the layer group `id` (from its `<g` to its `</g>`).
fn group(svg: &str, id: u32) -> &str {
    let start = svg
        .find(&format!("<g id=\"layer-{id}\""))
        .unwrap_or_else(|| panic!("no group layer-{id} in {svg}"));
    let end = start + svg[start..].find("</g>").unwrap();
    &svg[start..end]
}

#[test]
fn view_board_svg() {
    let project = placed_divider("view_board");
    let run = zap(&project, &["view", "--svg", "board.svg"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.err.contains("board.auto_placed"), "{}", run.err);
    assert!(run.err.contains("r_bottom"), "{}", run.err);
    let svg = read(&project.join("board.svg"));
    assert!(
        svg.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""),
        "{svg}"
    );
    assert!(svg.ends_with("</svg>\n"));
    // A group per layer: top copper (stackup layer 0), the outline and the ratsnest.
    for id in [1000, 10, 1] {
        group(&svg, id);
    }
    assert!(group(&svg, 1).contains("data-name=\"Ratsnest\""));
    assert!(group(&svg, 1).contains("<polyline"), "no ratsnest line: {svg}");
    assert!(group(&svg, 10).contains("<polygon"), "no outline: {svg}");
    // Both parts are drawn, placed and auto-placed.
    for part in ["r_top", "r_bottom"] {
        let pick = zap_scene::board::Pick::Instance(zap_model::Path::parse(part).unwrap()).id();
        assert!(
            svg.contains(&format!("data-pick=\"{:016x}\"", pick.0)),
            "{part} missing: {svg}"
        );
    }
    // Deterministic: a second run writes the same text.
    let again = zap(&project, &["view", "--board", "--svg", "again.svg"]);
    assert_eq!(again.code, 0, "{}", again.err);
    assert_eq!(read(&project.join("again.svg")), svg);
}

/// Nobody stated where `r_bottom` lies, but the lock does: that is no guess of this run.
#[test]
fn view_does_not_warn_of_a_place_the_lock_holds() {
    let project = placed_divider("view_pinned");
    let before = zap(&project, &["view", "--svg", "before.svg"]);
    assert!(before.err.contains("board.auto_placed"), "{}", before.err);
    let solve = zap(&project, &["solve", "place"]);
    assert_eq!(solve.code, 0, "{}", solve.err);
    let run = zap(&project, &["view", "--svg", "board.svg"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("board.auto_placed"), "{}", run.err);
}

/// The divider with `r_bottom` placed by constraint in the layout file and an explicit outline.
fn constrained_divider(test: &str) -> PathBuf {
    let project = placed_divider(test);
    write(
        &project.join("src/main.pcb.zap"),
        "place(r_top, at: (10mm, 10mm))\nplace(r_bottom, rot: 90deg)\nnear(r_bottom, r_top.b, max: 3mm)\nboard_outline(rect(30mm, 20mm, at: (10mm, 10mm), radius: 2mm))\n",
    );
    project
}

#[test]
fn view_board_places_by_constraint_and_draws_the_stated_outline() {
    let project = constrained_divider("view_constrained");
    let run = zap(&project, &["view", "--svg", "board.svg"]);
    assert_eq!(run.code, 0, "{}", run.err);
    // Placed by the solver, not on the auto-placement grid.
    assert!(!run.err.contains("board.auto_placed"), "{}", run.err);
    let svg = read(&project.join("board.svg"));
    let pick = zap_scene::board::Pick::Instance(zap_model::Path::parse("r_bottom").unwrap()).id();
    assert!(svg.contains(&format!("data-pick=\"{:016x}\"", pick.0)), "{svg}");
    // The rounded outline has more than four corners.
    let outline = group(&svg, 10);
    let points = outline
        .split("points=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_default();
    assert!(points.split(' ').count() > 4, "{outline}");
}

#[test]
#[ignore = "needs a GPU adapter (a software one is enough)"]
fn view_board_renders_2d_and_3d_png() {
    let project = constrained_divider("view_png");
    for (args, file) in [
        (
            vec!["view", "--board", "--png", "b2.png", "--size", "320x200"],
            "b2.png",
        ),
        (
            vec!["view", "--board", "--3d", "--png", "b3.png", "--size", "320x200"],
            "b3.png",
        ),
    ] {
        let run = zap(&project, &args);
        assert_eq!(run.code, 0, "{}", run.err);
        let bytes = fs::read(project.join(file)).unwrap();
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{file} is no PNG");
    }
    let run = zap(&project, &["view", "--3d", "--svg", "x.svg"]);
    assert_eq!(run.code, 2, "`--3d` needs `--png`: {}", run.err);
}

#[test]
fn view_writes_to_out_by_default() {
    let project = placed_divider("view_default");
    let run = zap(&project, &["view"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(project.join("out/divider.board.svg").exists(), "{}", run.err);
}

#[test]
fn view_schematic_svg() {
    let project = placed_divider("view_schematic");
    let run = zap(&project, &["view", "--schematic", "--svg", "-"]);
    assert_eq!(run.code, 0, "{}", run.err);
    // Symbols, pins and wires or labels are layers 1 to 5 of a sheet.
    group(&run.out, 1);
    group(&run.out, 2);
    assert!(run.out.contains(">r_top</text>"), "{}", run.out);
    let again = zap(&project, &["view", "--schematic", "--svg", "-"]);
    assert_eq!(again.out, run.out);
}

/// With the artifact on standard output, JSON diagnostics go to standard error: stdout is only the SVG.
#[test]
fn view_to_stdout_keeps_json_diagnostics_on_stderr() {
    let project = placed_divider("view_json");
    let run = zap(&project, &["view", "--svg", "-", "--message-format", "json"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.starts_with("<svg "), "{}", run.out);
    assert!(run.out.ends_with("</svg>\n"));
    assert!(run.err.contains("board.auto_placed"), "{}", run.err);
}

#[test]
fn build_netlist_to_stdout_keeps_json_off_stdout() {
    let project = placed_divider("build_json");
    // Whatever diagnostics the run has stay off stdout, which holds exactly the netlist.
    let run = zap(&project, &["build", "--netlist", "-", "--message-format", "json"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.out.contains('{'), "{}", run.out);
    let file = zap(&project, &["build", "--netlist", "n.netlist"]);
    assert_eq!(file.code, 0, "{}", file.err);
    assert_eq!(read(&project.join("n.netlist")), run.out);
}

#[test]
fn view_board_and_schematic_conflict() {
    let project = placed_divider("view_conflict");
    let run = zap(&project, &["view", "--board", "--schematic"]);
    assert_eq!(run.code, 2, "{}", run.err);
}

#[test]
fn the_sensor_node_example_passes_the_electrical_rule_checks() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let run = zap(&repo, &["check", "examples/sensor-node"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("erc."), "{}", run.err);
}

/// The text way of the three ways: the divider as written is canonical and clean; the
/// hand and agent ways must reproduce it byte for byte (`zap::api`'s `three_ways` test).
#[test]
fn the_divider_example_is_formatted_and_clean() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let run = zap(&repo, &["fmt", "--check", "examples/divider"]);
    assert_eq!(run.code, 0, "{}{}", run.out, run.err);
    let run = zap(&repo, &["check", "examples/divider"]);
    assert_eq!(run.code, 0, "{}", run.err);
    // It states no voltage, which is worth an information.
    assert!(!run.err.contains("warning["), "{}", run.err);
}

#[test]
fn parts_shows_a_curated_part_with_its_pads() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let run = zap(&repo, &["parts", "mcu", "examples/sensor-node"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.starts_with("mcu: Rp2040\n"), "{}", run.out);
    assert!(run.out.contains("part       Raspberry Pi RP2040"), "{}", run.out);
    assert!(run.out.contains("checked against the datasheet"), "{}", run.out);
    assert!(run.out.contains("_Z7.75-G6-X0.2)"), "{}", run.out);
    assert!(run.out.contains("\n       2  gpio0\n"), "{}", run.out);
    assert!(run.out.contains("\n      57  pwr.gnd\n"), "{}", run.out);
    assert!(!run.out.contains("pin_map"), "{}", run.out);
    assert!(run.err.is_empty(), "warnings are `zap check`'s: {}", run.err);
}

#[test]
fn parts_lists_the_family_parts_that_satisfy_an_instance() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let run = zap(&repo, &["parts", "r_cc1", "examples/sensor-node"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(
        run.out
            .contains("2 of 6 candidates satisfy it (Yageo RC, Uniroyal UniOhm, FOJAN FRL)"),
        "{}",
        run.out
    );
    assert!(run.out.contains("RC0402FR-075K1L"), "{}", run.out);
    assert!(run.out.contains("0402WGF5101T*"), "{}", run.out);
    let run = zap(&repo, &["parts", "c_out", "examples/sensor-node"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("v_bias 3.3V"), "{}", run.out);
    assert!(run.out.contains("GRM21?R71C105K*"), "{}", run.out);
    let run = zap(&repo, &["parts", "r_sda", "examples/sensor-node", "--limit", "2"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("more (--limit)"), "{}", run.out);

    // With the output of the regulator that is bought fewer fit than with that of the named one.
    let run = zap(&repo, &["parts", "bar.r[0]", "examples/sensor-node"]);
    assert!(run.out.contains("2 of 6 candidates satisfy it"), "{}", run.out);
    let run = zap(&repo, &["parts", "ldo", "examples/sensor-node"]);
    assert!(run.out.starts_with("ldo: Ap2112k33TechPublic\n"), "{}", run.out);
    assert!(
        run.out.contains("\n    Ap2112k33: Diodes Incorporated"),
        "{}",
        run.out
    );
    assert!(
        run.out.contains("\n  * Ap2112k33TechPublic: TECH PUBLIC"),
        "{}",
        run.out
    );
}

#[test]
fn parts_of_an_unknown_instance_cannot_run() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let run = zap(&repo, &["parts", "nope", "examples/sensor-node"]);
    assert_eq!(run.code, 2, "{}", run.out);
    let run = zap(&repo, &["parts", "j_uart", "examples/sensor-node"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("no manufacturer part"), "{}", run.out);
}

#[test]
fn erc_findings_are_reported_and_levelled_in_lints() {
    let dir = scratch("erc");
    let settings = dir.join("zap.toml");
    write(&settings, &manifest("erc"));
    write(
        &dir.join("src/main.zap"),
        "use std::units::*
    use std::electrical::*

    component Chip() {
      port vdd: Net is Supply
      port gnd: Net is Return

      require(vdd, voltage: 3.0V..3.6V)
    }

    module Main() {
      port v5: Net is Supply { voltage: 5V ± 5% }
      port gnd: Net is Return

      let u1 = Chip() { vdd: v5, gnd: gnd }
    }
    ",
    );
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 1, "{}", run.err);
    assert!(run.err.contains("error[erc.range]"), "{}", run.err);
    assert!(run.err.contains("requires voltage `3V .. 3.6V`"), "{}", run.err);

    let allowed = "\n[lints]\n\"erc.range\" = { level = \"allow\", reason = \"bench supply only\" }\n";
    write(&settings, &(manifest("erc") + allowed));
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("erc.range"), "{}", run.err);
}

#[test]
fn lint_fix_declares_implicit_purposes_and_check_measures_relations() {
    let dir = scratch("purpose");
    write(&dir.join("zap.toml"), &manifest("purpose"));
    let main = dir.join("src/main.zap");
    write(
        &main,
        "use std::units::*
use std::electrical::*
use std::passive::Resistor

component Chip() {
  port vdd: Net is Supply
  port gnd: Net is Return
  port sda: Net is OpenDrain
}

module Main() {
  net v3 is Supply
  net gnd is Return
  net sda

  let u1 = Chip() { vdd: v3, gnd: gnd, sda: sda }
  let u2 = Chip() { vdd: v3, gnd: gnd, sda: sda }
  let r1 = Resistor(value: 4.7kΩ) { a: v3, b: sda }
}
",
    );
    write(
        &dir.join("src/main.pcb.zap"),
        "place(u1, at: (0mm, 0mm))\nplace(u2, at: (0mm, 10mm))\nplace(r1, at: (40mm, 0mm))\nnear(r1, u1, max: 5mm)\n",
    );
    let check = zap(&dir, &["check"]);
    assert!(check.err.contains("erc.obligation_implicit"), "{}", check.err);
    assert!(check.err.contains("error[layout.relation]"), "{}", check.err);
    assert_eq!(check.code, 1, "{}", check.err);

    let fix = zap(&dir, &["lint", "--fix"]);
    assert!(fix.err.contains("fixed"), "{}", fix.err);
    let text = read(&main);
    assert!(
        text.contains("{ a: v3, b: sda }\n  purpose(r1, PullUp(sda))\n"),
        "{text}"
    );

    let again = zap(&dir, &["check"]);
    assert!(!again.err.contains("erc.obligation_implicit"), "{}", again.err);
    assert!(again.err.contains("layout.relation"), "{}", again.err);
}

/// The sensor-node example in a scratch directory.
fn sensor_node(test: &str) -> PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let dir = scratch(test);
    fs::copy(example.join("zap.toml"), dir.join("zap.toml")).unwrap();
    for entry in fs::read_dir(example.join("src")).unwrap() {
        let path = entry.unwrap().path();
        write(
            &dir.join("src").join(path.file_name().unwrap()),
            &fs::read_to_string(&path).unwrap(),
        );
    }
    dir
}

/// Offers recorded from JLCPCB for the sensor node on 2026-12-16.
fn recorded_supply() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sensor-node-supply-2026-12-16.json")
        .display()
        .to_string()
}

#[test]
fn a_source_with_a_key_says_which_one_is_missing() {
    let dir = new_project("supply_key", "keyless");
    for (source, missing) in [
        ("mouser", "MOUSER_API_KEY"),
        ("digikey", "DIGIKEY_CLIENT_ID, DIGIKEY_CLIENT_SECRET"),
        ("nexar", "NEXAR_CLIENT_ID, NEXAR_CLIENT_SECRET"),
        (
            "jlcpcb-api",
            "JLCPCB_APP_ID, JLCPCB_ACCESS_KEY, JLCPCB_SECRET_KEY",
        ),
    ] {
        let run = zap(&dir, &["supply", "fetch", "--source", source]);
        let named = format!("`{source}` misses {missing}.");
        assert!(run.code == 2 && run.err.contains(&named), "{}", run.err);
    }
    assert!(!dir.join("supply").exists());
}

#[test]
fn nobody_is_asked_without_a_key_and_the_shop_of_jlcpcb_never() {
    let dir = new_project("supply_paused", "paused");
    let run = zap(&dir, &["supply", "fetch"]);
    assert!(run.code == 2 && run.err.contains("MOUSER_API_KEY"), "{}", run.err);
    let run = zap(&dir, &["supply", "fetch", "--source", "jlcpcb"]);
    assert!(
        run.code == 2 && run.err.contains("allow no commercial use"),
        "{}",
        run.err
    );
    assert!(!dir.join("supply").exists());
}

#[test]
fn supply_fetch_lock_check_and_price() {
    let dir = sensor_node("supply");
    let source = format!("snapshot:{}", recorded_supply());
    let run = zap(
        &dir,
        &["supply", "fetch", "--source", &source, "--date", "2026-12-16"],
    );
    assert_eq!(run.code, 0, "{}", run.err);
    let fetched = zap_solvers::supply::Snapshot::from_json(
        &fs::read_to_string(dir.join("supply/jlcpcb/2026-12-16.json")).unwrap(),
    )
    .unwrap();
    let recorded =
        zap_solvers::supply::Snapshot::from_json(&fs::read_to_string(recorded_supply()).unwrap()).unwrap();
    // Every part the recording has is served as recorded (the example may since want a part more).
    for (mpn, offers) in &fetched.parts {
        if let Some(rec) = recorded.parts.get(mpn) {
            assert_eq!(offers, rec, "{mpn}");
        }
    }
    assert!(fetched.parts.values().filter(|o| !o.is_empty()).count() >= 20);
    assert_eq!(fetched.sources, ["snapshot"]);

    let run = zap(&dir, &["lock", "--boards", "10"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.err.contains("USD for 10 boards"), "{}", run.err);
    let pins = dir.join("zap.lock/select/Main.toml");
    let text = read(&pins);
    assert!(text.contains("supply/jlcpcb/2026-12-16.json"), "{text}");
    let lock = locked(&dir, "Proto");
    assert_eq!(lock.parts["r_cc1"].mpn, "RC0402FR-075K1L");
    assert_eq!(
        lock.parts["r_cc1"].offer.as_ref().map(|o| o.sku.as_str()),
        Some("C105872")
    );
    assert_eq!(lock.parts["r_cc1"].footprint, "R_0402_1005Metric_N");
    // A family number with codes left open is locked as the orderable number of the chosen offer.
    assert_eq!(lock.parts["c_core"].mpn, "GRM155R60J105KE19D");
    assert_eq!(lock.parts["mcu"].mpn, "RP2040");
    // Locking again changes nothing.
    assert_eq!(zap(&dir, &["lock"]).code, 0);
    assert_eq!(read(&pins), text);

    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("lock."), "{}", run.err);

    let run = zap(&dir, &["supply", "price", "--csv", "-"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(
        run.out.starts_with("Manufacturer,MPN,Distributor,SKU"),
        "{}",
        run.out
    );
    assert!(
        run.out
            .contains("RC0402FR-075K1L,JLCPCB,C105872,r_cc1 r_cc2,20,20,USD"),
        "{}",
        run.out
    );

    // The recorded offers have no part for the resistors of the LED bar, which JLCPCB is to place.
    let run = zap(&dir, &["export", "--fab"]);
    assert_eq!(run.code, 1, "{}", run.err);
    assert!(run.err.contains("(`bar.r[0]`) has no LCSC number"), "{}", run.err);
    // The fab BOM takes MPN, SKU and prices from the lock.
    let run = zap(&dir, &["export", "--fab", "--with-errors"]);
    assert_eq!(run.code, 0, "{}", run.err);
    let bom = fs::read_to_string(dir.join("out/fab/sensor-node-bom.csv")).unwrap();
    assert!(
        bom.lines()
            .next()
            .is_some_and(|h| h.ends_with(",Extended price,Alternates")),
        "{bom}"
    );
    assert!(
        bom.contains(r#""JLCPCB","C105872",20,"USD","0.0010","0.0200""#),
        "{bom}"
    );
    assert!(bom.contains(r#""Yageo","RC0402FR-075K1L""#), "{bom}");
}

#[test]
fn check_reports_a_stale_and_a_violated_lock() {
    let dir = sensor_node("lock-stale");
    let source = format!("snapshot:{}", recorded_supply());
    assert_eq!(
        zap(
            &dir,
            &["supply", "fetch", "--source", &source, "--date", "2026-12-16"]
        )
        .code,
        0
    );
    assert_eq!(zap(&dir, &["lock"]).code, 0);
    let main = dir.join("src/main.zap");
    let source_text = fs::read_to_string(&main).unwrap();
    // 5 % is looser: the locked 1 % part still fits, the lock is only stale.
    let looser = source_text.replace(
        "Resistor(value: 5.1kΩ ± 1%, package: Chip(I0402)) { a: cc1",
        "Resistor(value: 5.1kΩ ± 5%, package: Chip(I0402)) { a: cc1",
    );
    assert_ne!(looser, source_text);
    write(&main, &looser);
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.err.contains("warning[lock.stale]"), "{}", run.err);
    assert!(
        run.err.contains("`r_cc1` changed since it was locked"),
        "{}",
        run.err
    );
    // Another value: the locked part violates the instance.
    let other = looser.replace(
        "Resistor(value: 1kΩ ± 1%, package: Chip(I0603))",
        "Resistor(value: 4.7kΩ ± 1%, package: Chip(I0603))",
    );
    assert_ne!(other, looser);
    write(&main, &other);
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 1, "{}", run.err);
    assert!(run.err.contains("error[lock.violated]"), "{}", run.err);
    assert!(run.err.contains("r_in"), "{}", run.err);

    // A hand-pinned entry is honoured by `zap lock` until `--update` names it.
    assert_eq!(zap(&dir, &["lock"]).code, 0);
    let lock = locked(&dir, "Proto");
    assert_eq!(lock.parts["r_in"].mpn, "RC0603FR-074K7L");
    let pins = dir.join("zap.lock/select/Main.toml");
    let text = read(&pins);
    let at = text.find("\"r_cc1\" = ").unwrap();
    let (before, entry) = text.split_at(at);
    let said = format!("reason = \"{}\"", lock.parts["r_cc1"].reason);
    assert!(entry.contains(&said), "{entry}");
    write(
        &pins,
        &format!(
            "{before}{}",
            entry.replacen(&said, "reason = \"pinned by hand\"", 1)
        ),
    );
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("lock."), "{}", run.err);
    assert_eq!(zap(&dir, &["lock"]).code, 0);
    assert!(read(&pins).contains("pinned by hand"));
    assert_eq!(zap(&dir, &["lock", "--update", "r_cc1"]).code, 0);
    assert!(!read(&pins).contains("pinned by hand"));
}

/// A JLCPCB offer of a Yageo part for a hand-written snapshot.
fn yageo_offer(sku: &str, mpn: &str, price: &str) -> zap_solvers::supply::Offer {
    zap_solvers::supply::Offer {
        layer: String::new(),
        distributor: "JLCPCB".to_owned(),
        sku: sku.to_owned(),
        manufacturer: "YAGEO".to_owned(),
        mpn: mpn.to_owned(),
        stock: 100_000,
        moq: 1,
        currency: "USD".to_owned(),
        price_breaks: vec![zap_solvers::supply::PriceBreak {
            quantity: 1,
            unit_price: zap_solvers::supply::Decimal::parse(price).unwrap(),
        }],
        lifecycle: zap_solvers::supply::Lifecycle::Active,
        package: String::new(),
        attributes: Default::default(),
    }
}

#[test]
fn selection_feeds_back_into_the_checks_and_reports_change_classes() {
    let dir = scratch("select-feedback");
    write(&dir.join("zap.toml"), &manifest("feedback"));
    write(
        &dir.join("src/main.zap"),
        "use std::units::*
    use std::design::waive
    use std::electrical::Net
    use std::package::*
    use std::passive::Resistor

    module Main() {
      port a: Net
      port b: Net

      let r = Resistor(value: 1kΩ..11kΩ, package: Chip(I0402)) { a: a, b: b }

      out i: Current = 3.3V / r.value
      assert i >= 0.5mA
      waive(\"assert.undecided\", because: \"selection decides\")
    }
    ",
    );
    write(
        &dir.join("src/contexts.zap"),
        "use std::build::*
    use std::supply::*
    use ./main::Main

    context Default {
      root: Main()
      supply: [shelf(\"desk\"), distributors([Jlcpcb])]
    }
    ",
    );
    let mut snap = zap_solvers::supply::Snapshot::new("2026-12-16");
    for (sku, mpn, price) in [
        ("C1", "RC0402JR-0710KL", "0.0005"),
        ("C2", "RC0402JR-074K7L", "0.001"),
        ("C3", "RC0402JR-075K1L", "0.002"),
        ("C4", "RC0402JR-078K2L", "0.003"),
    ] {
        snap.insert(mpn, vec![yageo_offer(sku, mpn, price)]);
    }
    write(&dir.join("supply/distributors/2026-12-16.json"), &snap.to_json());
    // Nothing useful on the desk yet.
    let stock = |lines: &str, date: &str| {
        write(
            &dir.join("stock.csv"),
            &format!("mpn,quantity,manufacturer\n{lines}\n"),
        );
        let layer = ["--layer", "shelf/desk", "--date", date];
        let run = zap(&dir, &[&["supply", "import", "stock.csv"][..], &layer].concat());
        assert_eq!(run.code, 0, "{}", run.err);
    };
    stock("RC0402JR-071ML,5,Yageo", "2026-12-16");

    // The cheapest part, 10 kΩ, leaves 0.33 mA: it breaks the assert and is not taken.
    let run = zap(&dir, &["lock"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(
        run.err
            .contains("r: RC0402JR-0710KL not taken, it breaks assert.failed"),
        "{}",
        run.err
    );
    let lock = locked(&dir, "Default");
    let r = &lock.parts["r"];
    assert_eq!(r.mpn, "RC0402JR-074K7L");
    // 5.1 kΩ passes the assert and is a verified alternate; 8.2 kΩ does not.
    let alternates: Vec<&str> = r.alternates.iter().map(|a| a.mpn.as_str()).collect();
    assert_eq!(alternates, ["RC0402JR-075K1L"]);
    let run = zap(&dir, &["select", "--explain", "r"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("chosen Yageo RC0402JR-074K7L"), "{}", run.out);
    assert!(
        run.out
            .contains("alternate rejected: Yageo RC0402JR-078K2L: assert.failed"),
        "{}",
        run.out
    );
    let run = zap(&dir, &["select"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.out.contains("1 distinct parts"), "{}", run.out);
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("lock."), "{}", run.err);

    // 5.1 kΩ on hand: the lock keeps its part until updated, and the update is a compatible change.
    stock("RC0402JR-075K1L,100,Yageo", "2026-12-17");
    assert_eq!(zap(&dir, &["lock"]).code, 0);
    assert_eq!(locked(&dir, "Default").parts["r"].mpn, "RC0402JR-074K7L");
    let pins = dir.join("zap.lock/select/Main.toml");
    let before = read(&pins);
    let run = zap(&dir, &["lock", "--update", "--allow", "drop-in"]);
    assert_eq!(run.code, 1, "{}", run.err);
    assert!(run.err.contains("beyond `drop-in`"), "{}", run.err);
    assert_eq!(read(&pins), before);
    let run = zap(&dir, &["lock", "--update", "--allow", "compatible"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(
        run.err
            .contains("r: compatible RC0402JR-074K7L → RC0402JR-075K1L"),
        "{}",
        run.err
    );
    let lock = locked(&dir, "Default");
    assert!(
        lock.parts["r"].reason.contains("1 of 1 from shelf/desk"),
        "{}",
        lock.parts["r"].reason
    );
    assert!(lock.parts["r"].offer.is_none());
}

#[test]
fn a_waiver_is_called_unused_only_where_its_rule_ran() {
    let dir = scratch("waiver-ran");
    write(&dir.join("zap.toml"), &manifest("ran"));
    let main = |target: &str, code: &str, nets: &str| {
        let text = format!(
            "use std::units::*
use std::design::waive
use std::electrical::Net
use std::fab::JlcpcbStandard2L
use std::passive::Resistor

board Main() {{
  net a: Net
  net b: Net
  let r1 = Resistor(value: 1kΩ) {{ a: a, b: b }}
  let r2 = Resistor(value: 1kΩ) {{ {nets} }}
  waive(\"{code}\", because: \"meant\")
}}
context Default {{
  root: Main()
{target}}}
"
        );
        write(&dir.join("src/main.zap"), &text);
    };
    write(
        &dir.join("src/main.pcb.zap"),
        "board_outline(rect(30mm, 20mm))\nplace(r1, at: (-8mm, 0mm))\nplace(r2, at: (8mm, 0mm))\n",
    );
    let is_told = |args: &[&str]| zap(&dir, args).err.contains("waive.unused");
    let view = ["view", "--board", "--svg", "-"];
    let target = "  target: JlcpcbStandard2L\n";

    // It covers something, and `zap view` does not know.
    main(target, "drc.unrouted", "a: a, b: b");
    assert!(!is_told(&["check"]) && !is_told(&["drc"]) && !is_told(&view));

    // It covers nothing: those say so that ran the rule.
    main(target, "drc.short", "a: a, b: b");
    assert!(is_told(&["check"]) && is_told(&["drc"]));
    assert!(!is_told(&view));
    main("", "drc.short", "a: a, b: b");
    assert!(!is_told(&["check"]), "without a target no rule of a fab runs");

    // The front end runs always, the lock is read by `zap check` alone.
    main(target, "net.merged", "a: a, b: b");
    assert!(is_told(&["check"]) && is_told(&["drc"]) && is_told(&view));
    main(target, "market.obsolete", "a: a, b: b");
    assert!(is_told(&["check"]));
    assert!(!is_told(&["drc"]) && !is_told(&view));

    // A code of nobody is one of the project, and the project has no rule that looks at the board.
    main(target, "house.typo", "a: a, b: b");
    assert!(is_told(&["check"]) && is_told(&view));
}

#[test]
fn a_fab_target_runs_the_design_rules_in_check_with_waivers_and_levels() {
    let dir = scratch("drc");
    let settings = dir.join("zap.toml");
    let main = dir.join("src/main.zap");
    let design = |waive: &str| {
        format!(
            "use std::units::*
    use std::design::waive
    use std::electrical::Net
    use std::passive::Resistor

    board Main() {{
      net a: Net
      net b: Net

      let r1 = Resistor(value: 1kΩ) {{ a: a, b: b }}
      let r2 = Resistor(value: 1kΩ) {{ a: a, b: b }}
    {waive}}}
    "
        )
    };
    write(&main, &design(""));
    write(
        &dir.join("src/main.pcb.zap"),
        "place(r1, at: (5mm, 5mm))\nplace(r2, at: (15mm, 5mm))\n",
    );
    write(&settings, &manifest("drc"));
    let plain = zap(&dir, &["check"]);
    assert!(
        !plain.err.contains("drc."),
        "no target, no design rules: {}",
        plain.err
    );

    let contexts = |target: &str| {
        write(
            &dir.join("src/contexts.zap"),
            &format!(
                "use std::fab::*\nuse ./main::Main\n\ncontext Default {{\n  root: Main()\n  target: {target}\n}}\n"
            ),
        );
    };
    contexts("JlcpcbStandard2L");
    let check = zap(&dir, &["check"]);
    assert_eq!(check.code, 0, "{}", check.err);
    assert!(check.err.contains("warning[drc.unrouted]"), "{}", check.err);
    assert!(check.err.contains("net `a` is not connected"), "{}", check.err);

    let lints = "\n[lints]\n\"drc.unrouted\" = \"deny\"\ndrc.typo = \"warn\"\n";
    write(&settings, &(manifest("drc") + lints));
    let denied = zap(&dir, &["check"]);
    assert_eq!(denied.code, 1, "{}", denied.err);
    assert!(denied.err.contains("error[drc.unrouted]"), "{}", denied.err);
    assert!(
        denied.err.contains("`drc.typo` is no design rule"),
        "{}",
        denied.err
    );

    write(
        &main,
        &design(
            "  waive(\"drc.unrouted\", at: a, because: \"routed by hand on the prototype\")
      waive(\"drc.unrouted\", at: b, because: \"routed by hand on the prototype\")\n",
        ),
    );
    let waived = zap(&dir, &["check"]);
    assert_eq!(waived.code, 0, "{}", waived.err);
    assert!(!waived.err.contains("[drc.unrouted]"), "{}", waived.err);
    assert!(!waived.err.contains("waive.unused"), "{}", waived.err);

    let drc = zap(&dir, &["drc", "--svg", "board.svg"]);
    assert_eq!(drc.code, 0, "{}", drc.err);
    assert!(
        drc.out
            .starts_with("design rules of JlcpcbStandard2L: 0 errors, 0 warnings\n"),
        "{}",
        drc.out
    );
    assert!(read(&dir.join("board.svg")).starts_with("<svg"));
    let other = zap(&dir, &["drc", "--target", "OshparkStandard"]);
    assert!(
        other.out.starts_with("design rules of OshparkStandard"),
        "{}",
        other.out
    );
    let unknown = zap(&dir, &["drc", "--target", "Nope"]);
    assert_eq!(unknown.code, 2, "{}", unknown.err);
    assert!(unknown.err.contains("known: JlcpcbStandard2L"), "{}", unknown.err);

    contexts("Jlc");
    let bad = zap(&dir, &["check"]);
    assert_eq!(bad.code, 1, "{}", bad.err);
    assert!(bad.err.contains("error[name.unresolved]"), "{}", bad.err);
}

#[test]
fn drc_finds_the_routed_sensor_node_clean_for_its_target() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let run = zap(&repo, &["drc", "examples/sensor-node"]);
    assert_eq!(run.code, 0, "{}\n{}", run.out, run.err);
    assert!(
        run.out
            .starts_with("design rules of JlcpcbStandard2L: 0 errors, 0 warnings"),
        "{}",
        run.out
    );
    assert!(run.out.contains("unverified limits:"), "{}", run.out);
}

/// A renamed instance keeps its pinned part and designator: the tools write `moved`,
/// the schematic file written before the rename still places it, nothing is stale; `zap lock` rewrites the
/// keys, and once nothing names the old path the `moved` is a `moved.stale` hint `zap lint --fix` deletes.
#[test]
fn a_rename_keeps_the_lock_through_moved() {
    let dir = sensor_node("moved");
    let source = format!("snapshot:{}", recorded_supply());
    assert_eq!(
        zap(
            &dir,
            &["supply", "fetch", "--source", &source, "--date", "2026-12-16"]
        )
        .code,
        0
    );
    assert_eq!(zap(&dir, &["lock"]).code, 0);
    let before = locked(&dir, "Proto");
    let number = |part: &str| -> Option<String> {
        let text = read(&dir.join("zap.lock/designators/Main.print.toml"));
        let line = text.lines().find(|l| l.starts_with(&format!("\"{part}\" = ")))?;
        Some(line.split("result = ").nth(1)?.to_owned())
    };
    let designator = number("r_cc1").unwrap();

    let main = dir.join("src/main.zap");
    let text = read(&main);
    let renamed = text.replace("let r_cc1 = ", "let r_cc_a = ").replace(
        "purpose(r_cc1, PullDown(cc1))",
        "purpose(r_cc_a, PullDown(cc1))\n  moved r_cc1 -> r_cc_a",
    );
    assert_eq!(renamed.matches("r_cc1").count(), 1, "the `moved` alone");
    write(&main, &renamed);
    let board = dir.join("src/main.pcb.zap");
    write(&board, &read(&board).replace("place(r_cc1,", "place(r_cc_a,"));
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("lock."), "{}", run.err);
    assert!(!run.err.contains("moved."), "{}", run.err);
    let others = run.err.replace("spacing.unknown", "");
    assert!(!others.contains("unknown"), "{}", run.err);

    assert_eq!(zap(&dir, &["lock"]).code, 0);
    let after = locked(&dir, "Proto");
    assert!(!after.parts.contains_key("r_cc1"));
    assert_eq!(after.parts["r_cc_a"].mpn, before.parts["r_cc1"].mpn);
    assert_eq!((number("r_cc_a"), number("r_cc1")), (Some(designator), None));
    // The schematic file still names `r_cc1`: the move is needed.
    let run = zap(&dir, &["check"]);
    assert!(!run.err.contains("moved."), "{}", run.err);

    let sch = dir.join("src/main.sch.zap");
    write(&sch, &read(&sch).replace("near(r_cc1,", "near(r_cc_a,"));
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(run.err.contains("[moved.stale]"), "{}", run.err);
    let run = zap(&dir, &["lint", "--fix"]);
    assert!(run.err.contains("fixed 1 finding"), "{}", run.err);
    assert!(!read(&main).contains("moved r_cc1"), "{}", read(&main));
    let run = zap(&dir, &["check"]);
    assert_eq!(run.code, 0, "{}", run.err);
    assert!(!run.err.contains("moved."), "{}", run.err);
    assert!(!run.err.contains("lock."), "{}", run.err);
}

#[test]
fn fmt_leaves_nested_projects_to_themselves() {
    let dir = scratch("fmt_nested");
    let messy = "let  a=1\n";
    write(&dir.join("zap.toml"), &manifest("outer"));
    write(&dir.join("src/main.zap"), messy);
    write(&dir.join("blocks/zap.toml"), &manifest("blocks"));
    write(&dir.join("blocks/src/main.zap"), messy);
    assert_eq!(zap(&dir, &["fmt"]).code, 0);
    assert_ne!(read(&dir.join("src/main.zap")), messy);
    assert_eq!(read(&dir.join("blocks/src/main.zap")), messy);
    // A directory above projects stands for all of them.
    fs::remove_file(dir.join("zap.toml")).unwrap();
    assert_eq!(zap(&dir, &["fmt", "."]).code, 0);
    assert_ne!(read(&dir.join("blocks/src/main.zap")), messy);
}

/// A part whose fixed footprint `footprints/Odd.kicad_mod` the project should have.
fn odd_part(test: &str) -> PathBuf {
    let dir = scratch(test);
    write(&dir.join("zap.toml"), &manifest("odd"));
    write(
        &dir.join("src/main.zap"),
        "use std::units::*
use std::package::*
use std::passive::Resistor

module Main() {
  net a
  net b
  let r = Resistor(value: 10kΩ ± 1%, package: Fixed(\"Odd\")) { a: a, b: b }
}
",
    );
    dir
}

#[test]
fn a_missing_footprint_fails_check_build_and_export() {
    let dir = odd_part("odd");
    let commands: [&[&str]; 3] = [
        &["check"],
        &["build"],
        &[
            "export",
            "--fab",
            "--kicad",
            "odd.kicad_pcb",
            "--step",
            "odd.step",
        ],
    ];
    for args in commands {
        let run = zap(&dir, args);
        assert_eq!(run.code, 1, "{args:?}: {}{}", run.out, run.err);
        let said = format!("{}{}", run.out, run.err);
        assert_eq!(
            said.matches("error[footprint.unknown_package]").count(),
            1,
            "{said}"
        );
    }
    for file in ["out", "odd.kicad_pcb", "odd.step"] {
        assert!(!dir.join(file).exists(), "{file} was written");
    }

    write(
        &dir.join("footprints/Odd.kicad_mod"),
        "(footprint \"Odd\" (layer \"F.Cu\")
      (pad \"1\" smd rect (at -1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\"))
      (pad \"2\" smd rect (at 1 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\")))\n",
    );
    for args in commands {
        let run = zap(&dir, args);
        assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    }
    assert!(read(&dir.join("odd.kicad_pcb")).contains("zap:Odd"));
}

#[test]
fn a_part_without_a_package_is_not_exported() {
    let dir = odd_part("no-package");
    let main = dir.join("src/main.zap");
    write(&main, &read(&main).replace(", package: Fixed(\"Odd\")", ""));
    assert_eq!(zap(&dir, &["check"]).code, 0);
    assert_eq!(zap(&dir, &["build", "--netlist", "-"]).code, 0);
    let run = zap(&dir, &["export", "--fab"]);
    assert_eq!(run.code, 1, "{}{}", run.out, run.err);
    assert!(format!("{}{}", run.out, run.err).contains("error[footprint.unspecified]"));
    assert!(!dir.join("out").exists());
}
