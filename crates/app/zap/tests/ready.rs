// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap ready`: every reason alone keeps a context from being ordered and says what to do, and the export for assembly
//! refuses what has no order number.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common::{self, Run, zap};

const CONTEXTS: &str = "src/contexts.zap";
const LAYOUT: &str = "src/main.pcb.zap";
const MAIN: &str = "src/main.zap";

fn run(dir: &Path, args: &[&str]) -> Run {
    zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

/// `examples/divider` with the texts of `edits` replaced.
fn divider(name: &str, edits: &[(&str, &str, &str)]) -> PathBuf {
    let dir = common::copy("examples/divider", &format!("ready-{name}"));
    for (file, from, to) in edits {
        let text = fs::read_to_string(dir.join(file)).unwrap();
        assert!(text.contains(from), "{name}: {file} has no {from}");
        fs::write(dir.join(file), text.replace(from, to)).unwrap();
    }
    dir
}

/// The divider whose parts are placed by `stages`. It is smaller than any assembler takes, but for a panel.
fn staged(name: &str, stages: &str) -> PathBuf {
    let target = format!("target: JlcpcbStandard2L\n  stages: [fab(Jlcpcb, panel: provider), {stages}]");
    let edits = [
        (CONTEXTS, "use ./main", "use std::production::*\nuse ./main"),
        (CONTEXTS, "target: JlcpcbStandard2L", target.as_str()),
    ];
    divider(name, &edits)
}

fn verdict(dir: &Path) -> Value {
    let run = run(dir, &["ready", "--message-format", "json"]);
    let report: Value =
        serde_json::from_str(&run.out).unwrap_or_else(|e| panic!("{e}: {}{}", run.out, run.err));
    assert_eq!(run.code == 0, report["ready"] == true, "{report}");
    report
}

/// The causes that block, each once. Every reason names a thing and says why and what to do.
fn causes(report: &Value) -> BTreeSet<String> {
    let blocks = report["blocks"].as_array().unwrap();
    for reason in blocks {
        for told in ["what", "why", "todo"] {
            assert!(
                reason[told].as_str().is_some_and(|t| !t.is_empty()),
                "{told}: {reason}"
            );
        }
        assert!(
            !reason["todo"].as_str().unwrap().contains("also involves"),
            "{reason}"
        );
    }
    blocks
        .iter()
        .map(|r| r["cause"].as_str().unwrap().to_owned())
        .collect()
}

fn assert_blocked_by(dir: &Path, expected: &[&str]) {
    let report = verdict(dir);
    let expected: BTreeSet<String> = expected.iter().map(|c| (*c).to_owned()).collect();
    assert_eq!(report["ready"], false, "{report}");
    assert_eq!(causes(&report), expected, "{report:#}");
}

#[test]
fn the_divider_is_ready_and_says_that_nobody_is_named_to_assemble_it() {
    let report = verdict(&divider("as-it-is", &[]));
    assert_eq!(report["ready"], true, "{report:#}");
    // Nor does the supply data say whether its parts are still made, nor the design which voltages its nets have.
    let looks = report["looks"].as_array().unwrap().iter();
    let codes: Vec<&Value> = looks.map(|r| &r["finding"]["code"]).collect();
    let expected = [
        "fab.no_stage",
        "market.unknown",
        "spacing.source",
        "spacing.unjudged",
    ];
    assert_eq!(codes, expected, "{report:#}");
}

#[test]
fn a_part_without_a_number_blocks_unless_it_is_placed_by_hand() {
    assert_blocked_by(&staged("number", "smt(Jlcpcb)"), &["number"]);
    let by_hand = verdict(&staged("hand", "hand(InHouse, parts: all)"));
    assert_eq!(by_hand["ready"], true, "{by_hand:#}");
}

#[test]
fn a_part_without_a_package_blocks_as_it_does_the_export() {
    let open = "r_top = Resistor(value: 10kΩ ± 1%, package: Chip(I0603))";
    let dir = divider("package", &[(MAIN, open, "r_top = Resistor(value: 10kΩ ± 1%)")]);
    let report = verdict(&dir);
    let blocks = report["blocks"].as_array().unwrap();
    let mut codes = blocks.iter().map(|r| &r["finding"]["code"]);
    assert!(codes.any(|c| c == "footprint.unspecified"), "{report:#}");
}

#[test]
fn a_part_that_nobody_makes_has_a_cause_of_its_own() {
    // No family has resistors of 0.1 %.
    let edit = (
        MAIN,
        "r_top = Resistor(value: 10kΩ ± 1%",
        "r_top = Resistor(value: 10kΩ ± 0.1%",
    );
    let made = |dir: PathBuf| {
        let text = fs::read_to_string(dir.join(edit.0)).unwrap();
        fs::write(dir.join(edit.0), text.replace(edit.1, edit.2)).unwrap();
        dir
    };
    let ordered = made(staged("no-part", "smt(Jlcpcb)"));
    let report = verdict(&ordered);
    let blocks = report["blocks"].as_array().unwrap();
    let of = |cause: &str| blocks.iter().find(|r| r["cause"] == cause).unwrap();
    assert_eq!(of("no_part")["what"], "r_top", "{report:#}");
    assert_eq!(of("number")["what"], "r_bottom", "{report:#}");
    // It says what to ask for instead, the nearest first.
    let todo = of("no_part")["todo"].as_str().unwrap();
    assert!(todo.starts_with("value 10kΩ ± 1% or"), "{report:#}");
    assert!(todo.ends_with("instead of 10kΩ ± 0.1%"), "{report:#}");

    // Nobody is named to place it: worth knowing, but no reason against the board.
    let report = verdict(&made(divider("no-part-alone", &[])));
    let looks = report["looks"].as_array().unwrap().iter();
    let codes: Vec<&Value> = looks.map(|r| &r["finding"]["code"]).collect();
    assert!(codes.iter().any(|c| **c == "fab.no_part"), "{report:#}");
    assert!(!causes(&report).contains("no_part"), "{report:#}");
}

#[test]
fn a_board_the_assembler_refuses_blocks() {
    let dir = staged("refused", "smt(Jlcpcb)");
    let contexts = fs::read_to_string(dir.join(CONTEXTS)).unwrap();
    let alone = contexts.replace(", panel: provider", "");
    fs::write(dir.join(CONTEXTS), alone).unwrap();
    assert_blocked_by(&dir, &["error", "number"]);
    let blocks = verdict(&dir)["blocks"].to_string();
    assert!(blocks.contains("assembly.board"), "{blocks}");
}

#[test]
fn copper_that_is_not_there_or_not_pinned_blocks() {
    let unrouted = divider("unrouted", &[]);
    fs::remove_dir_all(unrouted.join("zap.lock/route")).unwrap();
    assert_blocked_by(&unrouted, &["unrouted"]);
    // The wires that are pinned were made with the statement.
    let open = divider("open", &[(LAYOUT, "route(all, width: 0.25mm)\n", "")]);
    assert_blocked_by(&open, &["open", "pins"]);
    let moved = divider("moved", &[(LAYOUT, "(10mm, 0mm)", "(12mm, 0mm)")]);
    assert_blocked_by(&moved, &["open", "pins"]);
}

#[test]
fn an_error_an_expired_waiver_and_a_missing_design_block() {
    let part = divider(
        "part",
        &[(
            MAIN,
            "r_top = Resistor(value: 10kΩ",
            "r_top = Resistor(value: 10.1kΩ",
        )],
    );
    assert_blocked_by(&part, &["error"]);
    let edits = [
        (
            MAIN,
            "use std::passive::Resistor",
            "use std::passive::Resistor\nuse std::design::waive",
        ),
        (
            MAIN,
            "  // Rules",
            "  waive(\"drc.clearance\", because: \"x\", until: 2020-01-01)\n  // Rules",
        ),
    ];
    assert_blocked_by(&divider("waiver", &edits), &["waiver"]);
    let edits = [(CONTEXTS, "root: Main()", "root: Mein()")];
    assert_blocked_by(&divider("nothing", &edits), &["error"]);
}

#[test]
fn a_fab_that_is_not_named_or_not_verified_blocks() {
    let none = divider("no-fab", &[(CONTEXTS, "  target: JlcpcbStandard2L\n", "")]);
    assert_blocked_by(&none, &["pins", "target"]);
    let unverified = divider("limits", &[(CONTEXTS, "JlcpcbStandard2L", "JlcpcbHdi")]);
    assert!(causes(&verdict(&unverified)).contains("limits"));
    // Somebody compared them, and says where.
    let edits = [
        (CONTEXTS, "JlcpcbStandard2L", "JlcpcbHdi"),
        (
            MAIN,
            "use std::passive::Resistor",
            "use std::passive::Resistor\nuse std::design::waive",
        ),
        (
            MAIN,
            "  // Rules",
            "  waive(\"fab.unverified\", because: \"the page of the fab\")\n  // Rules",
        ),
    ];
    assert!(!causes(&verdict(&divider("compared", &edits))).contains("limits"));
}

#[test]
fn code_nobody_trusts_blocks() {
    let dir = common::copy("examples/antenna", "ready-code");
    assert_eq!(verdict(&dir)["ready"], true);
    fs::write(dir.join("zap.toml"), "[package]\nname = \"antenna\"\n").unwrap();
    assert!(causes(&verdict(&dir)).contains("code"));
}

#[test]
fn the_export_refuses_a_part_without_a_number() {
    let dir = staged("export", "smt(Jlcpcb)");
    let refused = run(&dir, &["export", "--fab"]);
    assert_ne!(refused.code, 0);
    let said = refused.out + &refused.err;
    assert!(
        said.contains("fab.not_assembled") && said.contains("`r_top`"),
        "{said}"
    );
    assert!(!dir.join("out").exists());
    let made = run(&dir, &["export", "--fab", "--with-errors"]);
    assert_eq!(made.code, 0, "{}{}", made.out, made.err);
    assert!(dir.join("out/smt/bom.csv").is_file());
}

#[test]
fn the_query_gives_the_same_answer() {
    for dir in [staged("query", "smt(Jlcpcb)"), divider("query-ready", &[])] {
        let query = run(&dir, &["q", "ready", "--json"]);
        let answer: Value = serde_json::from_str(&query.out).unwrap_or_else(|e| panic!("{e}: {}", query.out));
        assert_eq!(answer["result"]["items"], verdict(&dir));
    }
}

#[test]
fn a_board_drawn_elsewhere_is_one_finding_for_each_part_and_the_reason_once() {
    // `at` of a rectangle is its center: the parts at the origin are on no board.
    let elsewhere = "rect(40mm, 25mm, at: (200mm, 12.5mm))";
    let dir = divider("elsewhere", &[(LAYOUT, "fits(all, margin: 1mm)", elsewhere)]);
    let report = verdict(&dir);
    let blocks = report["blocks"].as_array().unwrap();
    let outside: Vec<&Value> = blocks
        .iter()
        .filter(|r| r["finding"]["code"] == "drc.outside")
        .collect();
    let named = |name: &str| outside.iter().filter(|r| r["what"] == name).count();
    assert_eq!((named("r_top"), named("r_bottom")), (1, 1), "{report:#}");
    // The third is the track.
    assert_eq!(outside.len(), 3, "{report:#}");
    let told = outside
        .iter()
        .filter(|r| r["todo"].as_str().unwrap().contains("is its center"));
    assert_eq!(told.count(), 1, "{report:#}");
    assert!(
        !blocks
            .iter()
            .any(|r| r["finding"]["code"] == "drc.edge_clearance"),
        "{report:#}"
    );
}

#[test]
fn a_rotation_nobody_compared_is_to_be_looked_at() {
    let dir = common::copy_example("ready-rotation");
    let report = verdict(&dir);
    let looks = report["looks"].as_array().unwrap();
    let guessed: Vec<&str> = looks
        .iter()
        .filter(|r| r["finding"]["code"] == "fab.rotation")
        .filter_map(|r| r["what"].as_str())
        .collect();
    assert_eq!(guessed, ["y1", "j_usb"], "{report:#}");
}

/// The verdict names the tables behind a clean board and where they were read; a check does not repeat it.
#[test]
fn the_tables_of_the_spacing_are_named() {
    let told = |dir: &Path| {
        let report = verdict(dir);
        let looks = report["looks"].as_array().unwrap().iter();
        let source = looks.filter(|r| r["finding"]["code"] == "spacing.source");
        let source: Vec<String> = source
            .map(|r| r["finding"]["message"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(source.len(), 1, "{report:#}");
        assert!(source[0].contains("read from public copies"), "{source:?}");
        source[0].clone()
    };
    let as_it_is = divider("spacing-tables", &[]);
    assert!(told(&as_it_is).contains("the stricter of revisions B and C"));
    let checked = run(&as_it_is, &["check"]);
    assert!(!checked.err.contains("spacing.source") && !checked.err.contains("spacing.unjudged"));
    let named = "target: JlcpcbStandard2L\n  environment: Environment { ipc_2221: revision_c }";
    let edits = [
        (CONTEXTS, "use ./main", "use std::insulation::*\nuse ./main"),
        (CONTEXTS, "target: JlcpcbStandard2L", named),
    ];
    let by_c = told(&divider("spacing-revision", &edits));
    assert!(
        by_c.contains("revision C") && !by_c.contains("stricter"),
        "{by_c}"
    );
}
/// Limits of another fab say nothing about the board, so nothing is ordered with them.
#[test]
fn a_board_that_is_checked_against_another_fab_is_not_ordered() {
    let other = staged("other-fab", "hand(InHouse, parts: all)");
    let contexts = fs::read_to_string(other.join(CONTEXTS)).unwrap();
    fs::write(other.join(CONTEXTS), contexts.replace("fab(Jlcpcb", "fab(Pcbway")).unwrap();
    assert_blocked_by(&other, &["error"]);
    let refused = run(&other, &["export", "--fab"]);
    assert_ne!(refused.code, 0);
    assert!(refused.err.contains("stage.target"), "{}", refused.err);
    assert!(!other.join("out").exists());
    // Without a target the profile follows from who makes the boards.
    let follows = contexts.replace("  target: JlcpcbStandard2L\n", "");
    fs::write(other.join(CONTEXTS), &follows).unwrap();
    assert_eq!(verdict(&other)["ready"], true);
    fs::write(other.join(CONTEXTS), follows.replace("fab(Jlcpcb", "fab(Pcbway")).unwrap();
    let limits = verdict(&other)["blocks"].to_string();
    assert!(
        limits.contains("`PcbwayStandard`") && !limits.contains("stage.target"),
        "{limits}"
    );
}
