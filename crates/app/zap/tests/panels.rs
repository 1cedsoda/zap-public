// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `examples/panel`: two designs on one panel, from the pins to what the fab and the assembler get.
//! `tools/fab_check.py`, `copper_check.py` and `bom_check.py` read the same files independently.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::common::{self, Run, zap};

fn done(dir: &Path, args: &[&str]) -> Run {
    let run = zap(dir, &args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
    run
}

fn rows(path: &Path) -> Vec<Vec<String>> {
    let text = fs::read_to_string(path).unwrap();
    let line = |l: &str| {
        // A key such as `board[(0, 1)]` has a comma inside its quotes.
        let mut cells = vec![String::new()];
        let mut quoted = false;
        for c in l.chars() {
            match c {
                '"' => quoted = !quoted,
                ',' if !quoted => cells.push(String::new()),
                c => cells.last_mut().unwrap().push(c),
            }
        }
        cells
    };
    text.lines().skip(1).map(line).collect()
}

#[test]
fn two_designs_on_a_panel_are_exported_with_numbers_for_the_assembler() {
    let dir = common::copy_with("examples/panel", "panels", &["sensor-node"]);

    done(&dir, &["ready", "--context", "Kit"]);
    // The boards are cut apart, so the grounds of two of them owe each other nothing.
    let checked = done(&dir, &["check", "--context", "Kit"]);
    let said = format!("{}{}", checked.out, checked.err);
    assert!(!said.contains("spacing.voltage"), "{said}");
    done(
        &dir,
        &[
            "export",
            "--context",
            "Kit",
            "--fab",
            "out/fab",
            "--assembly",
            "jlcpcb",
        ],
    );

    let places = rows(&dir.join("out/fab/panel-jlcpcb-cpl.csv"));
    let placed: BTreeSet<&str> = places.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(placed.len(), places.len(), "a number twice");
    assert!(placed.iter().all(|r| !r.contains("FID")), "{placed:?}");

    // Path, board, copy, print, assembly.
    let numbers = rows(&dir.join("out/designators.csv"));
    let boards: BTreeSet<&str> = numbers.iter().map(|r| r[1].as_str()).collect();
    assert!(["Main", "Probe"].iter().all(|b| boards.contains(b)), "{boards:?}");
    let printed: BTreeMap<&str, &str> = numbers.iter().map(|r| (r[4].as_str(), r[3].as_str())).collect();
    assert_eq!(printed.len(), numbers.len(), "a number twice");
    for number in placed {
        let print = printed[number];
        assert_eq!(number.split_once('-').map(|(_, own)| own), Some(print));
    }

    // Three marks a side, and no part of anybody's list.
    let top = fs::read_to_string(dir.join("out/fab/panel-F_Cu.gbr")).unwrap();
    assert!(top.contains("%TA.AperFunction,FiducialPad,Global*%"));
}
