// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Multi-channel design through the `zap` command (docs/21-pro.typ): eight copies of a channel on a lattice, laid
//! out once in the module. All have the same places and wires, also after a change of the module.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use zap_solvers::board::tracks::Wire;
use zap_solvers::solver::{PinFile, Pins};

use crate::common::{project, zap};

const CHANNEL: &str = "\
/// One input of 0 V to 10 V: terminal, divider and filter.
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}
use std::connector::PinHeader
use std::package::*

module Channel() {
  port out: Net
  port gnd: Net
  net input

  let j = PinHeader(n: 2, i_rated: 1A) { pin: [input, gnd] }
  let r_high = Resistor(value: 100kΩ ± 1%, package: Chip(I0603)) { a: input, b: out }
  let r_low = Resistor(value: 47kΩ ± 1%, package: Chip(I0603)) { a: out, b: gnd }
  let c = Capacitor(value: 100nF ± 10%, v_rated: >= 16V, dielectric: X7R, package: ChipCap(I0603)) { a: out, b: gnd }
}
";

const LAYOUT: &str = "\
place(j, at: (0mm, 14mm))
place(r_high, at: (0mm, 6mm), rot: 90deg)
place(r_low, at: (-2mm, 0mm), rot: 90deg)
place(c, at: (2mm, 0mm), rot: 90deg)
";

const MAIN: &str = "\
use std::units::*
use std::electrical::*
use std::connector::PinHeader
use ./channel::Channel

board Main() {
  net gnd
  net out: [Net; 8]
  let ch: [Channel; 8] = Channel() { out: out, gnd: gnd }
  let j_out = PinHeader(n: 9, i_rated: 1A) { pin: out + [gnd] }
}
";

const BOARD: &str = "\
board_outline(rect(100mm, 40mm, at: (50mm, 20mm)), radius: 2mm)
place(ch, at: axis(n: 8, pitch: 12mm, origin: (8mm, 17mm)))
room(ch[0])
place(j_out, at: (50mm, 5mm), rot: 90deg)
let gnd_bottom = zone(gnd, on: bottom)
route(all, width: 0.2mm, clearance: 0.2mm)
";

/// The pinned wires with both ends in one channel, by channel and name, as `j` channels to the left.
fn channels(dir: &Path) -> Vec<BTreeMap<String, Vec<String>>> {
    let file =
        PinFile::from_text(&fs::read_to_string(dir.join("zap.lock/route/Main.toml")).unwrap()).unwrap();
    let pins: Pins<Wire> = file.claims()[0].read().unwrap();
    let of = |i: usize| {
        let own = format!("ch[{i}].");
        let inside = pins.items.iter().filter(|(name, _)| {
            let ends = name.trim_start_matches("fan ").split(" -> ");
            ends.into_iter().all(|end| end.starts_with(&own))
        });
        let wires = inside.map(|(name, pin)| {
            let wire: Vec<String> = pin.result.clone().expect("a wire").into();
            let wire = wire.iter().map(|run| moved(run, i)).collect();
            (name.replace(&own, ""), wire)
        });
        wires.collect()
    };
    (0..8).map(of).collect()
}

/// `L1: 0.2 22,16.2 18,16.2` with every point moved to the first channel.
fn moved(run: &str, channel: usize) -> String {
    let word = |word: &str| match word.split_once(',') {
        Some((x, y)) => {
            let x: f64 = x.parse().unwrap();
            format!("{:.4},{y}", x - 12.0 * channel as f64)
        }
        None => word.to_owned(),
    };
    run.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

fn done(dir: &Path, args: &[&str]) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let run = zap(dir, &args);
    assert_eq!(run.code, 0, "{args:?}: {}{}", run.out, run.err);
}

#[test]
fn eight_channels_follow_the_layout_of_their_module() {
    let files = [
        ("zap.toml", "[package]\nname = \"input-card\"\n"),
        ("src/channel.zap", CHANNEL),
        ("src/channel.pcb.zap", LAYOUT),
        ("src/main.zap", MAIN),
        ("src/main.pcb.zap", BOARD),
    ];
    let dir = project("eight_channels", &files);
    let mut seen = Vec::new();
    for layout in [LAYOUT, &LAYOUT.replace("(2mm, 0mm)", "(2.5mm, 1mm)")] {
        fs::write(dir.join("src/channel.pcb.zap"), layout).unwrap();
        done(&dir, &["solve"]);
        done(&dir, &["drc"]);
        let all = channels(&dir);
        assert_eq!(all[0].len(), 5, "{:#?}", all[0]);
        for (i, channel) in all.iter().enumerate() {
            assert_eq!(channel, &all[0], "channel {i}");
        }
        seen.push(all);
    }
    assert_ne!(seen[0], seen[1], "the filter moved");
}
