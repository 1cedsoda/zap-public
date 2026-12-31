#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The schematic connectivity of each fixture project against the nets KiCad wrote into its board: the
//! same partition of pads, pad by pad.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn dir(project: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/projects")
        .join(project)
}

fn check(project: &str, stem: &str) {
    let d = dir(project);
    let sch = fs::read_to_string(d.join(format!("{stem}.kicad_sch"))).unwrap();
    let loaded = zap_io::kicad::load(&format!("{stem}.kicad_sch"), &sch, &|f| {
        fs::read_to_string(d.join(f)).ok()
    })
    .unwrap();
    let netlist = zap_io::kicad::connect(&loaded);
    let board =
        zap_io::kicad::read_board(&fs::read_to_string(d.join(format!("{stem}.kicad_pcb"))).unwrap()).unwrap();
    let mut ours: BTreeMap<(String, String), String> = BTreeMap::new();
    for net in &netlist.nets {
        for node in &net.nodes {
            ours.insert(node.clone(), net.name.clone());
        }
    }
    let mut theirs = BTreeMap::new();
    for fp in &board.footprints {
        for pad in &fp.pads {
            if let Some(net) = pad.net.as_ref().filter(|n| !n.starts_with("unconnected-")) {
                theirs.insert((fp.reference.clone(), pad.number.clone()), net.clone());
            }
        }
    }
    let bad = zap_io::kicad::netlist::compare(&ours, &theirs);
    let detail: Vec<String> = bad
        .iter()
        .map(|k| format!("{k:?}: ours {:?}, board {:?}", ours.get(k), theirs.get(k)))
        .collect();
    assert!(bad.is_empty(), "{project}:\n{}", detail.join("\n"));
    // Every board pad with a net that joins others is on a schematic net too.
    let missing: Vec<_> = theirs.keys().filter(|k| !ours.contains_key(*k)).collect();
    let multi: Vec<_> = missing
        .iter()
        .filter(|k| theirs.values().filter(|n| **n == theirs[**k]).count() > 1)
        .collect();
    assert!(
        multi.is_empty(),
        "{project}: board pads without a schematic net: {multi:?}"
    );
}

#[test]
fn midi4mister_schematic_matches_its_board() {
    check("midi4mister", "MIDI_4_MiSTer");
}

#[test]
fn scart_schematic_matches_its_board() {
    check("scart", "scart_12v_mega2");
}

#[test]
fn stm32_schematic_matches_its_board() {
    check("stm32", "stm32_board");
}
