// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! Contexts from the command line to the files, on `examples/sensor-node`: `Proto` makes the reference
//! board, and a part that is not fitted leaves the assembly but not the board.

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Run, project, serve, zap};

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// A copy of the example without its outputs and without its wires and prices: what the router of today makes of it.
fn sensor_node(name: &str) -> PathBuf {
    copied(name, &[])
}

/// A copy of the example as it is committed, without its outputs.
fn pinned_sensor_node(name: &str) -> PathBuf {
    let more = [
        "zap.lock/route",
        "zap.lock/quote",
        "supply/jlcpcb_private/account-main",
        "supply/shelf/lab-berlin",
    ];
    copied(name, &more)
}

fn copied(name: &str, more: &[&str]) -> PathBuf {
    let from = repository().join("examples/sensor-node");
    let mut files = Vec::new();
    let dirs = [
        "",
        "src",
        "supply/jlcpcb",
        "zap.lock",
        "zap.lock/designators",
        "zap.lock/select",
        "zap.lock/arrange",
        "zap.lock/place",
    ];
    for dir in dirs.iter().chain(more) {
        for entry in fs::read_dir(from.join(dir)).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let name = path.strip_prefix(&from).unwrap().to_str().unwrap().to_owned();
                files.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
    project(name, &files)
}

fn run(dir: &Path, args: &[&str]) -> Run {
    zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>())
}

fn done(dir: &Path, args: &[&str]) -> Run {
    let run = run(dir, args);
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    run
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Everything the reference has, written by the commands of its README.
fn outputs(dir: &Path, context: &str) -> PathBuf {
    let out = dir.join("out").join(context);
    fs::create_dir_all(out.join("findings")).unwrap();
    done(dir, &["build", "--context", context]);
    let json = ["--context", context, "--message-format", "json"];
    let commands: [(&str, &[&str]); 3] = [
        ("check", &[]),
        ("drc", &[]),
        ("export", &["--fab", "--assembly", "jlcpcb", "--step"]),
    ];
    for (command, more) in commands {
        let args: Vec<&str> = [command].iter().chain(&json).chain(more).copied().collect();
        let said = done(dir, &args).out;
        let findings: String = said
            .lines()
            .filter(|l| l.starts_with('{'))
            .map(|l| format!("{l}\n"))
            .collect();
        fs::write(out.join("findings").join(format!("{command}.jsonl")), findings).unwrap();
    }
    out
}

/// What is ordered does not hang on the version of the router: the pins of the example are the board by themselves, and every
/// output is the one of the reference. Without them the router of today may find other wires, which move names on the legend;
/// nothing else differs.
#[test]
fn proto_makes_the_reference_board() {
    assert_eq!(different(&pinned_sensor_node("ctx-pinned")), [""; 0]);
    let routed = sensor_node("ctx-parity");
    assert!(!routed.join("zap.lock/route").exists());
    let copper = [
        "gerber Copper,L2,Bot",
        "gerber Copper,L1,Top",
        "gerber Legend,Top",
        "drill Plated,1,2,PTH",
        "ipc-d-356",
        "step",
        "findings check",
        "findings drc",
        "findings export",
    ];
    let others = different(&routed);
    assert!(others.iter().all(|o| copper.contains(&o.as_str())), "{others:?}");
}

/// Every context of the example has its parts, wires and prices pinned, and they fit.
#[test]
fn no_context_of_the_example_has_a_finding_to_act_on() {
    let dir = pinned_sensor_node("ctx-clean");
    for context in [
        "Default",
        "Proto",
        "Pilot",
        "UsbOnly",
        "BoardsJlcpcb",
        "BoardsPcbway",
        "AllPcbway",
    ] {
        for command in ["check", "drc"] {
            let args = [command, "--context", context, "--message-format", "json"];
            let said = done(&dir, &args).out;
            let findings = said.lines().filter(|l| l.starts_with('{'));
            // The decoupling capacitor stands nearer to the microcontroller than JLCPCB recommends, as it has to.
            // Nobody states the voltage of the signals at the USB connector, whose maker draws two pads near its pegs.
            let known = |line: &str| {
                let has = |text: &str| line.contains(text);
                has("assembly.spacing")
                    || has("spacing.unknown")
                    || has("\"code\":\"drc.hole_clearance\"") && has("\"severity\":\"info\"")
            };
            let others: Vec<&str> = findings.filter(|l| !known(l)).collect();
            if !["Pilot", "BoardsPcbway", "AllPcbway"].contains(&context) {
                assert!(others.is_empty(), "{context}, {command}: {others:#?}");
                continue;
            }
            // The board was laid out for JLCPCB. PCBWay asks for 1.6 µm more solder mask between the pads of the USB
            // connector and of the microcontroller, and publishes no distance of silkscreen to pads.
            let count = |code: &str| others.iter().filter(|l| l.contains(code)).count();
            assert_eq!(count("drc.mask_sliver"), 2, "{context}, {command}: {others:#?}");
            assert_eq!(
                others.len() - 2,
                count("fab.unverified"),
                "{context}, {command}: {others:#?}"
            );
        }
    }
}

/// The outputs of `Proto` that are not those of `spec/boards/sensor-node`. A change that is meant: `tools/bless_board.sh`.
fn different(dir: &Path) -> Vec<String> {
    let out = outputs(dir, "Proto");
    let compared = Command::new("python3")
        .arg(repository().join("tools/board_compare.py"))
        .arg(repository().join("spec/boards/sensor-node"))
        .arg(&out)
        .output()
        .expect("python3");
    let text = String::from_utf8(compared.stdout).unwrap();
    assert!(text.contains("netlist: equal"), "{text}");
    let changed = text
        .lines()
        .filter(|l| !l.starts_with([' ']) && !l.starts_with("board_compare") && l.ends_with(" differences"));
    let changed: Vec<String> = changed
        .map(|l| l.split(": ").next().unwrap().to_owned())
        .collect();

    changed
}

/// Path and designator of every part as the example pins them.
fn ordered_numbers() -> BTreeMap<String, String> {
    let file = read(repository().join("examples/sensor-node/zap.lock/designators/Main.print.toml"));
    let file = zap_solvers::solver::PinFile::from_text(&file).unwrap();
    let pins = file.claims()[0].read::<String>().unwrap();
    pins.results().map(|(p, t)| (p.to_owned(), t.clone())).collect()
}

/// The first column of a list of an export with every designator in it by itself.
fn listed(file: &Path, column: &str) -> BTreeSet<String> {
    let text = read(file.to_owned());
    let mut rows = text.lines().map(|line| {
        let mut cells = vec![String::new()];
        let mut quoted = false;
        for c in line.chars() {
            match c {
                '"' => quoted = !quoted,
                ',' if !quoted => cells.push(String::new()),
                c => cells.last_mut().unwrap().push(c),
            }
        }
        cells
    });
    let at = rows.next().unwrap().iter().position(|c| c == column).unwrap();
    let cells: Vec<String> = rows.map(|r| r[at].clone()).collect();
    let words = cells.iter().flat_map(|c| c.split([' ', ',']));
    words.filter(|w| !w.is_empty()).map(str::to_owned).collect()
}

#[test]
fn the_designators_are_those_of_the_reference() {
    let reference = repository().join("spec/boards/sensor-node/fab");
    let want = ordered_numbers();
    assert_eq!(want.len(), 38);
    // From the pins, and numbered from nothing.
    for pinned in [true, false] {
        let dir = sensor_node(&format!("ctx-numbers-{pinned}"));
        if !pinned {
            fs::remove_dir_all(dir.join("zap.lock/designators")).unwrap();
        }
        done(
            &dir,
            &["export", "--context", "Proto", "--fab", "--assembly", "jlcpcb"],
        );
        let out = dir.join("out/Proto");
        for (file, column) in [
            ("sensor-node-jlcpcb-bom.csv", "Designator"),
            ("sensor-node-jlcpcb-cpl.csv", "Designator"),
        ] {
            let made = listed(&out.join("fab").join(file), column);
            assert_eq!(made, listed(&reference.join(file), column), "{file}");
            assert!(
                made.iter().all(|d| want.values().any(|w| w == d)),
                "{file}: {made:?}"
            );
        }
        assert!(!out.join("designators.csv").exists(), "both roles have the same");
        done(&dir, &["solve", "designators", "--context", "Proto"]);
        assert!(
            !dir.join("zap.lock/route").exists(),
            "only the numbers were asked for"
        );
        let file = read(dir.join("zap.lock/designators/Main.print.toml"));
        let file = zap_solvers::solver::PinFile::from_text(&file).unwrap();
        let pins = file.claims()[0].read::<String>().unwrap();
        let made: BTreeMap<String, String> = pins.results().map(|(p, t)| (p.to_owned(), t.clone())).collect();
        assert_eq!(made, want);
    }
}

#[test]
fn a_production_run_of_a_panel_numbers_for_its_assembler() {
    let dir = project(
        "ctx-panel",
        &[
            ("zap.toml", "[package]\nname = \"run\"\n"),
            ("src/main.zap", PANEL),
            ("src/contexts.zap", PANEL_CONTEXTS),
        ],
    );
    let refused = run(&dir, &["export", "--context", "Plain", "--fab"]);
    assert_ne!(refused.code, 0);
    assert!(
        refused.err.contains("designator.duplicate") && refused.err.contains("prefix_board"),
        "{}",
        refused.err
    );

    done(&dir, &["solve", "designators", "--context", "Run"]);
    // No part of this board is chosen, and JLCPCB would have nothing to order.
    let export = ["export", "--context", "Run", "--fab", "--assembly", "jlcpcb"];
    let refused = run(&dir, &export);
    assert_ne!(refused.code, 0);
    assert!(refused.err.contains("fab.not_assembled"), "{}", refused.err);
    let made: Vec<&str> = export.into_iter().chain(["--with-errors"]).collect();
    done(&dir, &made);
    let out = dir.join("out/Run");
    let want: BTreeSet<String> = ["A1-R1", "A2-R1", "B1-R1", "B2-R1"].map(str::to_owned).into();
    assert_eq!(listed(&out.join("fab/run-bom.csv"), "References"), want);
    assert_eq!(listed(&out.join("fab/run-pos.csv"), "Ref"), want);
    let references = read(out.join("designators.csv"));
    assert!(
        references.contains("\"board[(1, 1)].r\",Tag,2,R1,B2-R1\n"),
        "{references}"
    );

    let printed = read_view(&dir, "print");
    assert_ne!(printed, read_view(&dir, "assembly"));
    let sheet = |role: &str| {
        let args = [
            "view",
            "--context",
            "Run",
            "--schematic",
            "--sheet",
            "board[(1, 1)]",
            "--svg",
            "-",
            "--designators",
            role,
        ];
        done(&dir, &args).out
    };
    assert_ne!(sheet("print"), sheet("assembly"));
    // A board by itself as it is in the run: the printed numbers are the same, the others tell the copies apart.
    let alone = |of: &str, role: &str| {
        done(
            &dir,
            &[
                "view",
                "--svg",
                "-",
                "--designators",
                role,
                "--designators-of",
                of,
            ],
        )
        .out
    };
    let own = done(&dir, &["view", "--svg", "-"]).out;
    assert_eq!(alone("Run", "print"), own);
    assert_ne!(alone("Run", "assembly"), own);
    assert_ne!(alone("Run", "assembly"), alone("Run:board[(0, 1)]", "assembly"));
    let refused = run(
        &dir,
        &["view", "--svg", "-", "--designators-of", "Run:board[(1, 1)]"],
    );
    assert_eq!(refused.code, 2, "{}", refused.err);
}

fn read_view(dir: &Path, role: &str) -> String {
    done(
        dir,
        &["view", "--context", "Run", "--svg", "-", "--designators", role],
    )
    .out
}

const PANEL: &str = "use std::units::*
use std::geometry::grid
use std::package::*
use std::passive::Resistor

board Main() {
  net a
  net b
  let r = Resistor(value: 1kΩ, package: Chip(I0603)) { a: a, b: b }
}
board Tag() {
  net a
  net b
  let r = Resistor(value: 2kΩ, package: Chip(I0603)) { a: a, b: b }
}
panel Array(of: [module], array: (Int, Int)) {
  let board: {keys(grid(pitch: (1mm, 1mm), n: array)): module} = of[rem(index[0], of.len)]()
}
";

const PANEL_CONTEXTS: &str = "use std::build::*
use ./main::{Main, Tag, Array}
context Default { root: Main() }
context Plain extends Default { root: Array(of: [Main, Tag], array: (2, 2)) }
context Run extends Plain {
  designators: Designators {
    print: scope(of: board),
    assembly: scope(of: panel, policy: prefix_board(\"{board}{copy}-{print}\")),
  }
}
";

#[test]
fn a_part_that_is_not_fitted_is_on_the_board_and_not_in_the_assembly() {
    let dir = sensor_node("ctx-dnp");
    let (all, less) = (outputs(&dir, "Proto"), outputs(&dir, "UsbOnly"));
    let both = |file: &str| [&all, &less].map(|out| read(out.join(file)));
    let same = |file: &str| {
        let [a, b] = both(file);
        assert!(a == b, "{file} differs");
    };
    same("sensor-node.netlist");
    for layer in [
        "F_Cu",
        "B_Cu",
        "F_Mask",
        "B_Mask",
        "F_Paste",
        "F_Silkscreen",
        "Edge_Cuts",
    ] {
        same(&format!("fab/sensor-node-{layer}.gbr"));
    }
    same("fab/sensor-node-PTH.drl");
    same("fab/sensor-node-netlist.ipc");
    same("findings/drc.jsonl");

    let lists = ["bom.csv", "jlcpcb-bom.csv", "pos.csv", "jlcpcb-cpl.csv"];
    for list in lists {
        let [a, b] = both(&format!("fab/sensor-node-{list}"));
        let has = |text: &str| text.split(['\n', ',', '"']).any(|cell| cell.trim() == "J1");
        assert!(!has(&b), "{list} lists the part");
        // The assembler's list has no part without a number to order.
        assert!(has(&a) || list.starts_with("jlcpcb"), "{list}: {a}");
    }
    let [a, b] = both("sensor-node.step");
    let bodies = |text: &str| text.matches("NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count();
    assert_eq!(bodies(&a), bodies(&b) + 1);
    let [a, b] = both("fab/sensor-node-assembly-top.svg");
    // The text is drawn as strokes; zap-scene tests what it says.
    assert_ne!(a, b, "the drawing says so");
}

/// The two variants compared: one part is not fitted, one line of the parts list is gone, and the board is the same.
#[test]
fn two_variants_differ_in_what_is_fitted() {
    let dir = pinned_sensor_node("ctx-variant-diff");
    let sides = ["--from-context", "Proto", "--to-context", "UsbOnly"];
    let said = done(
        &dir,
        &[&["diff", "--view", "--out", "pictures"], &sides[..]].concat(),
    )
    .out;
    let heads: Vec<&str> = said.lines().skip(1).filter(|l| !l.starts_with(' ')).collect();
    assert_eq!(heads, ["Parts", "BOM"], "{said}");
    assert!(
        said.contains("~ j_uart (J1)\n      fitted: true becomes false"),
        "{said}"
    );
    assert!(said.contains("- J1\n"), "{said}");
    for view in ["schematic", "board", "bom"] {
        assert!(
            dir.join(format!("pictures/sensor-node.{view}.svg")).is_file(),
            "{view}"
        );
    }

    // Another number of a part would be a change of it.
    assert_eq!(
        said.matches("\n  ~ ").count(),
        1,
        "nobody is numbered anew: {said}"
    );
    let marks = |context: &str| {
        let file = format!("{context}.kicad_pcb");
        done(&dir, &["export", "--context", context, "--kicad", &file]);
        read(dir.join(file))
            .matches("(attr exclude_from_pos_files exclude_from_bom dnp)")
            .count()
    };
    assert_eq!((marks("Proto"), marks("UsbOnly")), (0, 1));
}
const MANIFEST: &str = "default_context = \"Proto\"\n[package]\nname = \"divider\"\n";
const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::package::*

module Main(low: Resistance = 10kΩ) {
  net vin
  net mid
  net gnd
  let r1 = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: vin, b: mid }
  let r2 = Resistor(value: low ± 1%, package: Chip(I0402)) { a: mid, b: gnd }
}
";
const CONTEXTS: &str = "use std::units::*
use std::build::*
use std::supply::*
use std::fab::*
use ./main::Main

context Default { root: Main() }
context Proto extends Default {
  target: JlcpcbStandard2L
  plan_quantity: 25
  selection: Selection { distributors: [Jlcpcb], rate: 0.2USD }
}
context Series extends Proto {
  root: Main(low: 20kΩ)
  target: JlcpcbStandard4L
  quantity: 1000
  plan_quantity: 1000
}
let both = campaign([Proto, Series])
";

fn divider(name: &str) -> PathBuf {
    let files = [
        ("zap.toml", MANIFEST),
        ("src/main.zap", MAIN),
        ("src/contexts.zap", CONTEXTS),
    ];
    project(name, &files)
}

#[test]
fn the_command_line_chooses_the_context() {
    let dir = divider("ctx-choice");
    let target = |args: &[&str]| done(&dir, &[&["drc"], args].concat()).out;
    assert!(target(&[]).contains("JlcpcbStandard2L"), "`default_context`");
    assert!(target(&["--context", "Series"]).contains("JlcpcbStandard4L"));
    assert!(target(&["--context", "Default"]).contains("the project states no target"));

    let unknown = run(&dir, &["check", "--context", "Nope"]);
    assert_eq!(unknown.code, 1);
    assert!(unknown.err.contains("project.unknown_context"), "{}", unknown.err);
    assert!(
        unknown.err.contains("known: Default, Proto, Series"),
        "{}",
        unknown.err
    );

    let bom = done(&dir, &["q", "bom", "--context", "Series"]).out;
    assert!(bom.contains("20 kΩ") || bom.contains("20kΩ"), "{bom}");
    let list = done(&dir, &["q", "contexts", "--json"]).out;
    let list: serde_json::Value = serde_json::from_str(&list).unwrap();
    assert_eq!(list["result"]["items"]["context"], "Proto");
    assert_eq!(list["result"]["items"]["campaigns"][0]["name"], "both");
}

#[test]
fn a_check_goes_through_all_variants() {
    let main = "use std::electrical::*
use std::units::*
use std::design::purpose
use std::passive::Resistor

component Dev() { port d: Net is OpenDrain }
module Main() {
  net v is Supply
  net d
  let a = Dev() { d: d }
  let b = Dev() { d: d }
  let r = Resistor(value: 10kΩ) { a: v, b: d }
  purpose(r, PullUp(d))
}
";
    let contexts = "use std::units::*
use std::build::*
use ./main::Main
context Default { root: Main() }
context Bare extends Default { override r { fitted: false } }
context Strong extends Default { override r { value: 1kΩ } }
let sold = campaign([Default, Strong])
";
    let files = [
        ("zap.toml", "[package]\nname = \"bus\"\n"),
        ("src/main.zap", main),
        ("src/contexts.zap", contexts),
    ];
    let dir = project("ctx-variants", &files);
    let missing = |args: &[&str]| -> Vec<serde_json::Value> {
        let args = [&["check", "--message-format", "json"], args].concat();
        let said = done(&dir, &args).out;
        let all = said
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap());
        all.filter(|f| f["code"] == "erc.obligation").collect()
    };
    assert!(missing(&[]).is_empty());
    assert_eq!(missing(&["--context", "Bare"]).len(), 1);
    assert!(missing(&["--context", "sold"]).is_empty());
    let found = missing(&["--all-contexts"]);
    assert_eq!(found.len(), 1);
    let text = found[0]["rendered"].as_str().unwrap();
    assert!(text.contains("only in the context `Bare`"), "{text}");
    let both = run(&dir, &["check", "--all-contexts", "--context", "Bare"]);
    assert_ne!(both.code, 0);
}

#[test]
fn a_campaign_exports_each_of_its_contexts() {
    let dir = divider("ctx-campaign");
    fs::write(dir.join("src/main.pcb.zap"), "route(all, width: 0.25mm)\n").unwrap();
    done(&dir, &["export", "--context", "both"]);
    let bom = |context: &str| read(dir.join("out").join(context).join("fab/divider-bom.csv"));
    assert_ne!(bom("Proto"), bom("Series"));
    assert!(dir.join("out/Series/divider-fab.zip").is_file());
    done(
        &dir,
        &[
            "export",
            "--context",
            "both",
            "--fab",
            "made",
            "--kicad",
            "board.kicad_pcb",
        ],
    );
    assert!(dir.join("Proto/made/divider-bom.csv").is_file());
    assert!(dir.join("Series/board.kicad_pcb").is_file());
}

#[test]
fn the_context_says_how_parts_are_selected() {
    let dir = divider("ctx-lock");
    done(&dir, &["lock"]);
    let pins = dir.join("zap.lock/select/Main.toml");
    let chosen = read(pins.clone());
    for said in [
        "used_by = [\"Proto\", \"Series\"]",
        "boards = \"Proto 25, Series 1000\"",
        "profile = \"Proto\"",
    ] {
        assert!(chosen.contains(said), "{said}: {chosen}");
    }
    // The campaign has chosen for both, whichever is asked for next, and other processes find it.
    done(&dir, &["lock", "--context", "Series"]);
    assert_eq!(read(pins), chosen);
    assert!(!done(&dir, &["check"]).err.contains("pin."));
    let boards = run(&dir, &["lock", "--boards", "7"]);
    assert!(
        boards.code != 0 && boards.err.contains("plan_quantity"),
        "{}",
        boards.err
    );
}

#[test]
fn a_context_beside_a_running_editor_is_built_from_its_texts() {
    let dir = divider("ctx-attached");
    let _server = serve(&dir);
    done(&dir, &["check"]);
    let unknown = run(&dir, &["check", "--context", "Nope"]);
    assert_eq!(unknown.code, 1);
    let bom = done(&dir, &["q", "bom", "--context", "Series"]).out;
    assert_ne!(bom, done(&dir, &["q", "bom"]).out);
}
