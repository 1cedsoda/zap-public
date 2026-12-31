// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The services of the assemblers over the boards of `examples/boards`: each accepts and refuses what its published limits
//! say, the usual one follows from the stages, and only a refusal keeps a board from being ordered (spec section 12.9).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::common::{self, zap};

const CONTEXTS: &str = "src/contexts.zap";
const ECONOMIC: &str = "JLCPCB economic assembly";
const STANDARD: &str = "JLCPCB standard assembly";

/// The shorter side of each board in mm and whether parts sit on both sides, read from its layout. All are ordered ten
/// times, on two or four layers of 1.6 mm, and have no fiducials of their own.
const BOARDS: [(&str, u32, bool); 12] = [
    ("analog-in", 46, true),
    ("audio-amp", 40, false),
    ("buck", 34, false),
    ("can-isolated", 36, false),
    ("led-driver", 52, false),
    ("li-charger", 28, false),
    ("mains-relay", 56, false),
    ("motor-driver", 52, false),
    ("radio-node", 34, false),
    ("rs485-io", 40, false),
    ("usb-uart", 18, false),
    ("wifi-sensor", 36, false),
];

fn ready(dir: &Path) -> Value {
    let args = ["ready", "--context", "Series", "--message-format", "json"];
    let run = zap(dir, &args.map(str::to_owned));
    serde_json::from_str(&run.out).unwrap_or_else(|e| panic!("{e}: {}{}", run.out, run.err))
}

/// The findings of the assembler among `reasons`, each code once.
fn codes(reasons: &Value) -> BTreeSet<&str> {
    let codes = reasons.as_array().unwrap().iter();
    let codes = codes.filter_map(|r| r["finding"]["code"].as_str());
    codes
        .filter(|c| c.starts_with("assembly.") || c.starts_with("stage."))
        .collect()
}

/// Every board with `edits` in its contexts: `expected` gives what the service refuses it for, and who is asked.
fn assert_verdicts(
    name: &str,
    edits: &[(&str, &str)],
    expected: impl Fn(u32, bool) -> (&'static str, Vec<&'static str>),
) {
    let boards = common::copy("examples/boards", &format!("assembly-{name}"));
    for (board, short, both) in BOARDS {
        let dir = boards.join(board);
        // `analog-in` is ordered in a panel, for the reason that is tested here.
        let text = fs::read_to_string(dir.join(CONTEXTS)).unwrap();
        let mut text = text.replace("fab(Jlcpcb, panel: provider)", "fab(Jlcpcb)");
        for (from, to) in edits {
            assert!(text.contains(from), "{board}: no {from}");
            text = text.replace(from, to);
        }
        fs::write(dir.join(CONTEXTS), text).unwrap();
        let report = ready(&dir);
        let (service, refused) = expected(short, both);
        assert_eq!(
            codes(&report["blocks"]),
            refused.into_iter().collect(),
            "{name} {board}: {report:#}"
        );
        // The limits nobody read are named with the service, also where it takes the board.
        let looks = report["looks"].as_array().unwrap();
        let unread = looks
            .iter()
            .find(|r| r["finding"]["code"] == "assembly.unverified");
        let unread = unread.unwrap_or_else(|| panic!("{name} {board}: {report:#}"));
        assert!(
            unread["finding"]["message"].as_str().unwrap().contains(service),
            "{name} {board}: {unread}"
        );
    }
    let listed = fs::read_dir(&boards).unwrap().map(|e| e.unwrap().path());
    let contexts = listed.filter(|p| p.join(CONTEXTS).is_file()).count();
    assert_eq!(contexts, BOARDS.len(), "a board without a verdict");
}

/// What the standard service says to a board that comes alone.
fn alone(short: u32) -> Vec<&'static str> {
    let small = (short < 70).then_some("assembly.board");
    small.into_iter().chain(["assembly.fiducials"]).collect()
}

/// Ten boards with parts on one side go to the economic service, with parts on both to the standard one.
#[test]
fn the_usual_service_follows_from_the_stages() {
    assert_verdicts("usual", &[], |short, both| match both {
        true => (STANDARD, alone(short)),
        false => (ECONOMIC, Vec::new()),
    });
}

#[test]
fn the_economic_service_refuses_parts_on_both_sides() {
    let edits = [
        (
            "use std::fab::",
            "use std::fab::JlcpcbEconomicAssembly\nuse std::fab::",
        ),
        ("smt(Jlcpcb,", "smt(Jlcpcb, service: JlcpcbEconomicAssembly,"),
    ];
    assert_verdicts("economic", &edits, |_, both| {
        (ECONOMIC, both.then_some("assembly.sides").into_iter().collect())
    });
}

const TO_STANDARD: [(&str, &str); 2] = [
    (
        "use std::fab::",
        "use std::fab::JlcpcbStandardAssembly\nuse std::fab::",
    ),
    ("smt(Jlcpcb,", "smt(Jlcpcb, service: JlcpcbStandardAssembly,"),
];

#[test]
fn the_standard_service_refuses_a_small_board_without_rails() {
    assert_verdicts("standard", &TO_STANDARD, |short, _| (STANDARD, alone(short)));
}

#[test]
fn the_standard_service_takes_every_board_in_a_panel_of_its_own() {
    let panel = ("fab(Jlcpcb)", "fab(Jlcpcb, panel: provider)");
    let edits = [TO_STANDARD[0], TO_STANDARD[1], panel];
    assert_verdicts("panel", &edits, |_, _| (STANDARD, Vec::new()));
}

/// A limit is either read from a page that is named with the day, or counts as unverified: a misspelt field in `sources`
/// would make a read limit an estimate and hide nothing, but tell the user something false.
#[test]
fn the_sources_of_a_service_name_its_limits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let text = fs::read_to_string(root.join("spec/std/fab.zap")).unwrap();
    let (_, assembly) = text.split_once("struct LimitSource").unwrap();
    let (_, fields) = assembly.split_once("struct AssemblyService {").unwrap();
    let (fields, values) = fields.split_once("\n}").unwrap();
    let fields: BTreeSet<&str> = fields
        .lines()
        .filter(|l| !l.trim_start().starts_with("///"))
        .filter_map(|l| l.trim().split_once(':').map(|(name, _)| name))
        .collect();
    let (_, panels) = values.split_once("struct PanelRules {").unwrap();
    let of_panels = panels.split_once("\n}").unwrap().0.lines();
    let fields: BTreeSet<&str> = of_panels
        .filter(|l| !l.trim_start().starts_with("///"))
        .filter_map(|l| l.trim().split_once(':').map(|(name, _)| name))
        .chain(fields)
        .collect();
    let mut sources = 0;
    for line in values.lines().map(str::trim).filter(|l| l.starts_with('"')) {
        let name = line.trim_start_matches('"').split('"').next().unwrap();
        assert!(fields.contains(name), "{name} is no limit");
        sources += 1;
    }
    assert!(sources > 20, "only {sources}");
    let pages: Vec<&str> = values.split("url: \"").skip(1).collect();
    for page in &pages {
        let (url, rest) = page.split_once('"').unwrap();
        assert!(
            url.starts_with("https://") && rest.starts_with(", read: 20"),
            "{url}"
        );
    }
    assert!(pages.len() >= 8);
}
