//! `zap export --fixture`: where needles can touch the nets of the sensor node, and that the fab's netlist names the same.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::common::{Run, copy_example};

fn zap(dir: &Path, args: &[&str]) -> Run {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    crate::common::zap(dir, &args)
}

/// The rows of a CSV file without quoted commas, by the names of the first line.
fn rows(path: &Path) -> Vec<BTreeMap<String, String>> {
    let text = fs::read_to_string(path).unwrap();
    let mut lines = text
        .lines()
        .map(|l| l.split(',').map(|f| f.trim_matches('"').to_owned()));
    let head: Vec<String> = lines.next().unwrap().collect();
    lines.map(|row| head.iter().cloned().zip(row).collect()).collect()
}

/// A record of an IPC-D-356A netlist: net, reference, pad, access, x, y and size in micrometres, the mask code.
fn netlist(path: &Path) -> Vec<(String, String, String, u32, [i64; 4], u32)> {
    let text = fs::read_to_string(path).unwrap();
    let names: BTreeMap<&str, &str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("P  NNAME"))
        .filter_map(|l| l.split_once(' '))
        .collect();
    let records = text
        .lines()
        .filter(|l| l.starts_with("317") || l.starts_with("327"));
    records
        .map(|l| {
            let at = |from: usize, to: usize| l[from..to].trim();
            let number = |from: usize, to: usize| at(from, to).parse::<i64>().unwrap();
            let net = at(3, 17);
            let net = net
                .strip_prefix("NNAME")
                .and_then(|n| names.get(n))
                .map_or(net, |n| n.trim());
            let pad = if &l[26..27] == "-" { at(27, 31) } else { "" };
            let size = [number(42, 49), number(50, 57), number(58, 62), number(63, 67)];
            let mask = l.rsplit('S').next().unwrap().trim().parse().unwrap();
            let access = at(39, 41).parse().unwrap();
            (
                net.to_owned(),
                at(20, 26).to_owned(),
                pad.to_owned(),
                access,
                size,
                mask,
            )
        })
        .collect()
}

fn um(row: &BTreeMap<String, String>, name: &str) -> i64 {
    (row[name].parse::<f64>().unwrap() * 1e3).round() as i64
}

#[test]
fn the_sensor_node_has_a_coverage_and_a_fixture_that_agree_with_the_netlist() {
    let dir = copy_example("fixture");
    // A context with two test stages: the bare board, and the finished one with needles from both sides.
    let contexts = dir.join("src/contexts.zap");
    let mut text = fs::read_to_string(&contexts).unwrap();
    text.push_str(
        "\ncontext Bench extends Proto {\n  stages: [\n    fab(Jlcpcb),\n    test(Jlcpcb),\n    \
         smt(Jlcpcb, side: top, parts: all - [j_uart]),\n    hand(InHouse, parts: [j_uart]),\n    \
         test(InHouse, probes: [vcore, sda], min_pad: 0.5mm),\n  ]\n}\n",
    );
    fs::write(&contexts, text).unwrap();

    let run = zap(&dir, &["export", "--context", "Proto", "--fixture"]);
    assert_eq!(run.code, 0, "{}", run.err);
    let finished = dir.join("out/Proto/test");
    let coverage = rows(&finished.join("coverage.csv"));
    let needles = rows(&finished.join("fixture.csv"));
    let of = |net: &str| {
        coverage
            .iter()
            .find(|r| r["net"] == net)
            .unwrap_or_else(|| panic!("no `{net}`"))
    };
    // The header stands on the top and is soldered from below.
    for net in ["gnd", "rail.vcc", "uart.tx", "uart.rx"] {
        assert_eq!(of(net)["bottom"], "joint", "{net}");
        assert!(
            needles.iter().any(|n| n["net"] == net && n["side"] == "bottom"),
            "{net}"
        );
    }
    // Only pads under parts: that is said, and what helps.
    let core = of("vcore");
    assert_eq!((&*core["top"], &*core["bottom"], &*core["probe"]), ("", "", ""));
    assert!(core["without a probe"].contains("add a `TestPoint`"), "{core:?}");
    let without = coverage.iter().filter(|r| r["probe"].is_empty()).count();
    assert_eq!(coverage.len() - without, needles.len());
    let said = format!("test: a needle for {} of {} nets", needles.len(), coverage.len());
    assert!(run.err.contains(&said), "{}", run.err);

    let run = zap(
        &dir,
        &[
            "export",
            "--context",
            "Bench",
            "--fab",
            "--fixture",
            "--with-errors",
        ],
    );
    assert_eq!(run.code, 0, "{}", run.err);
    let out = dir.join("out/Bench");
    let known = netlist(&out.join("fab/sensor-node-netlist.ipc"));
    let layers = 2;
    let bare = rows(&out.join("test/fixture.csv"));
    let named = rows(&out.join("test-2/fixture.csv"));
    assert!(bare.len() > 2 * needles.len(), "{} {}", bare.len(), needles.len());
    let terminals: Vec<&str> = named
        .iter()
        .filter(|n| n["kind"] == "terminal")
        .map(|n| &*n["net"])
        .collect();
    assert_eq!(terminals, ["bus.sda", "vcore"], "the nets the stage names");
    for needle in bare.iter().chain(&named) {
        let size = ["x_mm", "y_mm", "width_mm", "height_mm"].map(|name| um(needle, name));
        let agrees = known.iter().any(|(net, reference, pad, access, at, mask)| {
            let (from, covered) = if needle["side"] == "top" {
                (1, 1)
            } else {
                (layers, 2)
            };
            *net == needle["net"]
                && *reference == needle["reference"]
                && *pad == needle["pad"]
                && (*access == 0 || *access == from)
                && *at == size
                && mask & covered == 0
        });
        assert!(agrees, "not in the netlist: {needle:?}");
    }
    // No two needles of a side are closer than the usual pitch.
    for (i, a) in bare.iter().enumerate() {
        for b in bare[..i].iter().filter(|b| b["side"] == a["side"]) {
            let (dx, dy) = (um(a, "x_mm") - um(b, "x_mm"), um(a, "y_mm") - um(b, "y_mm"));
            assert!(dx * dx + dy * dy >= 1270 * 1270 - 4000, "{a:?} {b:?}");
        }
    }
}
