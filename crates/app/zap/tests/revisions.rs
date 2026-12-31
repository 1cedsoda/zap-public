// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `zap diff --view` on two commits of the sensor node: what moved, the nets that changed and the lines of the bill of
//! materials, in the text and in the pictures of all four views.

use std::fs;
use std::path::{Path, PathBuf};

use crate::common::{self, Run, git};
use zap_base::color::Rgba;
use zap_protocol::compare::Marks;

fn edit(dir: &Path, path: &str, edits: &[(&str, &str)]) {
    let path = dir.join(path);
    let mut text = fs::read_to_string(&path).unwrap();
    for (from, to) in edits {
        assert!(text.contains(from), "`{from}` in {}", path.display());
        text = text.replacen(from, to, 1);
    }
    fs::write(path, text).unwrap();
}

/// The sensor node as `v1`, and as `v2` with another resistor, a part less and a part more, and the sensor elsewhere.
fn two_revisions(name: &str) -> PathBuf {
    let dir = common::copy_example(name);
    common::repository(&dir);
    git(&dir, &["tag", "v1"]);
    edit(
        &dir,
        "src/main.zap",
        &[
            (
                "let r_in = Resistor(value: 1kΩ ± 1%",
                "let r_in = Resistor(value: 2.2kΩ ± 1%",
            ),
            ("  let z_in = Bzx84c3v3()\n", ""),
            (" -> (z_in.cathode, z_in.anode) -> gnd\n", "\n"),
            ("Bzx84c3v3, ", ""),
            (
                "  // The UART on a 1x4 header",
                "  let r_io = Resistor(value: 10kΩ ± 1%, package: Chip(I0402)) { a: io, b: gnd }\n  \
                 purpose(r_io, PullDown(io))\n\n  // The UART on a 1x4 header",
            ),
        ],
    );
    edit(
        &dir,
        "src/main.pcb.zap",
        &[
            (
                "place(z_in, at: (47mm, 15mm))\n",
                "place(r_io, at: (47mm, 12mm))\n",
            ),
            (
                "place(sensor, at: (51mm, 22mm))",
                "place(sensor, at: (52mm, 19mm))",
            ),
        ],
    );
    edit(
        &dir,
        "src/main.sch.zap",
        &[
            ("near(z_in, r_in.b)\n", ""),
            (
                "place(sensor, at: (235mm, 150mm))",
                // Down, not right: the sheet makes room beside the expanded `bar` and would take a step to the right back.
                "place(sensor, at: (235mm, 200mm))",
            ),
        ],
    );
    git(&dir, &["commit", "-q", "-a", "-m", "Another input"]);
    git(&dir, &["tag", "v2"]);
    dir
}

fn zap(dir: &Path, args: &[&str]) -> Run {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    common::zap(dir, &args)
}

/// The lines of the list below `head`, with their mark.
fn listed<'t>(text: &'t str, head: &str) -> Vec<&'t str> {
    let below = text.lines().skip_while(|l| *l != head).skip(1);
    let own = below.take_while(|l| l.starts_with(' '));
    own.filter(|l| !l.starts_with("      ")).map(str::trim).collect()
}

fn hex(color: Rgba) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

#[test]
fn two_revisions_of_the_sensor_node_differ_in_all_four_views() {
    let dir = two_revisions("revisions");
    let run = zap(&dir, &["diff", "--view", "v1", "v2", "--out", "pictures"]);
    assert_eq!(run.code, 0, "{}", run.err);
    let parts = listed(&run.out, "Parts");
    for (mark, name) in [("~", "r_in"), ("-", "z_in"), ("+", "r_io")] {
        let is_there = parts.iter().any(|l| l.starts_with(&format!("{mark} {name}")));
        assert!(is_there, "{mark} {name} in {parts:?}");
    }
    assert!(run.out.contains("value: 1kΩ"), "{}", run.out);
    let nets = listed(&run.out, "Nets");
    assert!(nets.iter().any(|l| l.contains("io")), "{nets:?}");
    assert!(!listed(&run.out, "BOM").is_empty(), "{}", run.out);
    for head in ["Places on the board", "Places on the sheets"] {
        let moved = listed(&run.out, head);
        assert!(
            moved.iter().any(|l| l.starts_with("> sensor")),
            "{head}: {moved:?}"
        );
    }

    let picture = |view: &str| {
        let path = dir.join(format!("pictures/sensor-node.{view}.svg"));
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    for (view, marks) in [
        ("schematic", Marks::SHEET),
        ("board", Marks::BOARD),
        ("bom", Marks::SHEET),
        ("nets", Marks::SHEET),
    ] {
        let svg = picture(view).to_lowercase();
        assert!(svg.contains(&hex(marks.changed)), "{view} marks what changed");
        if view != "nets" {
            assert!(svg.contains(&hex(marks.added)), "{view} marks what came");
            assert!(svg.contains(&hex(marks.removed)), "{view} marks what went");
        }
    }
}

#[test]
fn a_revision_is_no_different_from_itself_and_an_unknown_one_is_named() {
    let dir = two_revisions("same-revision");
    let same = zap(&dir, &["diff", "--view=nets", "v2", "--out", "pictures"]);
    assert_eq!(same.code, 0, "{}", same.err);
    assert!(same.out.ends_with("no difference\n"), "{}", same.out);
    let unknown = zap(&dir, &["diff", "--view", "v3"]);
    assert_ne!(unknown.code, 0);
    assert!(
        unknown.err.contains("there is no revision `v3`"),
        "{}",
        unknown.err
    );
}
