// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The exchange with mechanical design on the command line: `zap export --idx`, `--since` and `--idf`, and
//! `zap import idx`, whose proposal waits for the editor.

use crate::common;

use std::fs;
use std::path::Path;

use common::{project, zap};

const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::fab::*
use std::mech::MountingHole
use std::package::*
use std::passive::Resistor

board Main() {
  net gnd
  net x
  let t = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: x, b: gnd }
  let u = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: x, b: gnd }
  let screw = MountingHole()
}

context Default {
  root: Main()
  target: JlcpcbStandard2L
}
";
const LAYOUT: &str = "board_outline(rect(40mm, 30mm))
keepout(rect(10mm, 5mm, at: (-10mm, 0mm)), of: vias)
place(t, at: (5mm, 5mm))
place(u, at: (5mm, -5mm))
place(screw, at: (16mm, 11mm))
route(all)
";

fn run(dir: &Path, args: &[&str]) -> (i32, String) {
    let run = zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
    (i32::from(run.code), format!("{}{}", run.out, run.err))
}

#[test]
fn a_board_goes_out_and_a_change_of_its_outline_comes_back_as_a_proposal() {
    let files = [
        ("zap.toml", "[package]\nname = \"node\"\n"),
        ("src/main.zap", MAIN),
        ("src/main.pcb.zap", LAYOUT),
    ];
    let dir = project("exchange", &files);
    let (code, said) = run(&dir, &["export", "--idx", "mech/board.idx", "--idf"]);
    assert_eq!(code, 0, "{said}");
    let board = fs::read_to_string(dir.join("mech/board.idx")).unwrap();
    let found = zap_io::idx::read(board.as_bytes()).unwrap().board;
    assert_eq!(
        (found.parts.len(), found.holes.len(), found.limits.len()),
        (2, 1, 1)
    );
    let old = fs::read_to_string(dir.join("out/node.emn")).unwrap();
    assert!(old.contains("BOARD_FILE 3.0"), "{old}");
    assert!(dir.join("out/node.emp").is_file());

    // Nothing changed, so there is nothing to send.
    let args = ["export", "--idx", "out/changes.idx", "--since", "mech/board.idx"];
    let (code, said) = run(&dir, &args);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("nothing changed since "), "{said}");
    assert!(!dir.join("out/changes.idx").exists());

    let wider = LAYOUT.replace("rect(40mm, 30mm)", "rect(50mm, 30mm)");
    fs::write(dir.join("src/main.pcb.zap"), &wider).unwrap();
    let (code, said) = run(&dir, &args);
    assert_eq!(code, 0, "{said}");
    fs::write(dir.join("src/main.pcb.zap"), LAYOUT).unwrap();

    // The change is one the other side could have made.
    let (code, said) = run(&dir, &["import", "idx", "out/changes.idx"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("proposed as 1: mechanical design (changes.idx) changes the outline\n"),
        "{said}"
    );
    assert_eq!(fs::read_to_string(dir.join("src/main.pcb.zap")).unwrap(), LAYOUT);
    assert_eq!(fs::read_to_string(dir.join("mech/board.idx")).unwrap(), board);
    let kept = zap::server::state::file(&dir, "proposals.json").unwrap();
    assert!(fs::read_to_string(kept).unwrap().contains("rect(50mm, 30mm)"));

    let (code, said) = run(&dir, &["import", "idx", "src/main.zap"]);
    assert_eq!(code, 2, "{said}");
    assert!(said.contains("sound XML"), "{said}");
}
