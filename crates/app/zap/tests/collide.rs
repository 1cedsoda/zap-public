// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Collisions of the bodies of a project: a rigid-flex board in its enclosure, flat and folded, height
//! limits and stated clearances. An enclosure from a STEP file needs Open CASCADE: `export ZAP_OCCT=$(tools/occt.sh)`.

use std::fs;
use std::path::{Path, PathBuf};

use zap_geom::cad::conformance::cases;

const PCB: &str = "use std::units::*
use std::electrical::Net
use std::layers::*
use std::package::Package

/// 3 mm x 3 mm and 2 mm high.
package Block() -> [layout, body] {
  pad(\"1\", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  marking(courtyard(near), shape: rect(4mm, 4mm))
  body(cuboid(from: (-1.5mm, -1.5mm, 0mm), to: (1.5mm, 1.5mm, 2mm)))
}
component Chip(package: Package = Custom(Block())) {
  port a: Net
}
board Pcb() {
  net x
  let u = Chip() { a: x }
  let under = Chip() { a: x }
  let sensor = Chip() { a: x }
}
";

const LAYOUT: &str = "let main = rect(40mm, 30mm, at: (20mm, 15mm))
let tail = rect(20mm, 10mm, at: (50mm, 15mm))
board_outline(main + tail)
let rigid = stackup_region(RigidFlex6(), area: main)
let flex = stackup_region(Flex2(), area: tail, layers: {\"L1\": \"L3\", \"L2\": \"L4\"},
  stiffeners: [Stiffener { area: rect(6mm, 10mm, at: (57mm, 15mm)), thickness: 0.3mm }])
let elbow = bend(from: (45mm, 10mm), to: (45mm, 20mm), radius: 2mm, angle: 90deg)
fold_state(\"half\", angles: {\"elbow\": 45deg})
place(u, at: (10mm, 10mm))
place(under, at: (30mm, 20mm), side: bottom)
place(sensor, at: (57mm, 15mm))
route(all)
";

/// The board in a case. `mech` is what the root says about them, `case` the bodies of the case.
fn main(modules: &str) -> String {
    format!(
        "use std::units::*
use std::fab::*
use std::geometry::*
use std::mech::*
use ./pcb::Pcb

{modules}
context Default {{
  root: Main()
  target: MulticbRigidFlex
}}
"
    )
}

fn shell(name: &str, solid: &str) -> String {
    format!("module {name}() -> [body] {{\n  body({solid})\n}}\n")
}

fn project(name: &str, main: &str, mech: &str, layout: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("collide-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    let write = |path: &str, text: &str| fs::write(dir.join(path), text).unwrap();
    write("zap.toml", "[package]\nname = \"device\"\n");
    write("src/main.zap", main);
    write("src/main.mech.zap", mech);
    write("src/pcb.zap", PCB);
    write("src/pcb.pcb.zap", layout);
    dir
}

/// The findings about bodies, one per line.
fn check(dir: &Path) -> Vec<String> {
    let env = zap::cli::Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args = ["zap", "check", "--message-format", "json"];
    zap::cli::run(args, &env, &mut out, &mut err);
    let said = String::from_utf8(out).unwrap();
    let of_bodies = ["mech.", "layout.relation", "layout.keepout", "cad."];
    let broken = [
        "type.", "syntax.", "name.", "elab.", "fact.d", "fact.c", "kind.", "import.", "geom.",
    ];
    let mut found = Vec::new();
    for line in said.lines() {
        let report: serde_json::Value = serde_json::from_str(line).unwrap();
        let Some(code) = report["code"].as_str() else {
            continue;
        };
        assert!(!broken.iter().any(|b| code.starts_with(b)), "{line}");
        if of_bodies.iter().any(|c| code.starts_with(c)) {
            let at = &report["location"];
            let line = at["start"]["line"].as_u64().map_or(0, |l| l + 1);
            let file = at["file"].as_str().unwrap_or("-");
            // Findings of one statement are reported together, the others as hints.
            let hints = report["hints"].as_array().into_iter().flatten();
            let more = hints.filter_map(|h| h.as_str()?.strip_prefix("also here: "));
            for message in report["message"].as_str().into_iter().chain(more) {
                found.push(format!("{code} {file}:{line} {message}"));
            }
        }
    }
    found
}

#[test]
fn a_collision_names_both_bodies_and_the_states_it_happens_in() {
    // The roof is over the rigid part: the sensor reaches it once the tail stands up. The jig is where it lies flat.
    let modules = [
        shell("Case", "cuboid(from: (0mm, 0mm, 11mm), to: (44.5mm, 30mm, 12mm))"),
        shell("Jig", "cuboid(from: (56mm, 14mm, 0.5mm), to: (58mm, 16mm, 4mm))"),
        "module Main() {\n  let pcb = Pcb()\n  let case = Case()\n  let jig = Jig()\n}\n".to_owned(),
    ];
    let found = check(&project("states", &main(&modules.concat()), "", LAYOUT));
    let has = |a: &str, b: &str, states: &str| {
        let has = |l: &&String| {
            l.contains("mech.collision") && l.contains(a) && l.contains(b) && l.contains(states)
        };
        found.iter().filter(has).count()
    };
    assert_eq!(has("`pcb.sensor`", "`case`", "(bent)"), 1, "{found:#?}");
    assert_eq!(has("`pcb.sensor`", "`jig`", "(flat)"), 1, "{found:#?}");
    // The jig goes through the tail as well.
    assert_eq!(has("`jig`", "the board", "(flat)"), 1, "{found:#?}");
    assert_eq!(found.len(), 3, "{found:#?}");
}

#[test]
fn what_only_touches_or_is_clear_is_no_finding() {
    let modules = [
        // The floor carries the part under the board, and the roof is just high enough.
        shell("Case", "cuboid(from: (0mm, 0mm, -4mm), to: (40mm, 30mm, -2mm))"),
        "module Main() {\n  let pcb = Pcb()\n  let case = Case()\n}\n".to_owned(),
    ];
    let found = check(&project("clear", &main(&modules.concat()), "", LAYOUT));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_stated_clearance_is_measured_between_bodies() {
    let modules = [
        shell("Case", "cuboid(from: (0mm, 0mm, -4mm), to: (40mm, 30mm, -2.3mm))"),
        "module Main() {\n  let pcb = Pcb()\n  let case = Case()\n}\n".to_owned(),
    ];
    let main = main(&modules.concat());
    let stated = |min: &str| format!("use std::relations::clearance\nclearance(pcb, case, min: {min})\n");
    let found = check(&project("gap", &main, &stated("0.5mm"), LAYOUT));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains("layout.relation"), "{found:#?}");
    assert!(
        found[0].contains("`pcb.under`") && found[0].contains("`case`"),
        "{found:#?}"
    );
    assert!(found[0].contains("main.mech.zap:2"), "{found:#?}");
    let found = check(&project("kept", &main, &stated("0.25mm"), LAYOUT));
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_part_above_a_keepin_is_found_on_either_side() {
    let main = main("module Main() {\n  let pcb = Pcb()\n}\n");
    let keepin =
        |at: &str, height: &str| format!("{LAYOUT}keepin(rect(4mm, 4mm, at: {at}), height: {height})\n");
    for (at, part) in [("(10mm, 10mm)", "u"), ("(30mm, 20mm)", "under")] {
        let found = check(&project("tall", &main, "", &keepin(at, "1.5mm")));
        assert_eq!(found.len(), 1, "{found:#?}");
        assert!(found[0].contains("layout.keepout") && found[0].contains(&format!("`pcb.{part}`")));
        let found = check(&project("low", &main, "", &keepin(at, "2mm")));
        assert!(found.is_empty(), "{found:#?}");
    }
}

/// Neither example has a body in the way of another.
#[test]
fn the_examples_are_free_of_collisions() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples");
    for name in ["hdi-flex", "sensor-node"] {
        let found = check(&examples.join(name));
        let about = |l: &&String| l.contains("mech.") || l.contains("layout.keepout");
        assert_eq!(found.iter().filter(about).count(), 0, "{name}: {found:#?}");
    }
}

#[test]
fn an_enclosure_from_a_step_file_is_in_the_way_as_well() {
    let modules = "module Case() -> [body] {
  body(step(\"case.step\"), at: (0mm, 10mm, 1.5mm))
}
module Main() {
  let pcb = Pcb()
  let case = Case()
}
";
    let dir = project("step", &main(modules), "", LAYOUT);
    // Its middle is 10 mm from its origin, so it comes to stand where `pcb.u` is.
    let step = cases().into_iter().find(|c| c.name == "so8").unwrap().step;
    fs::write(dir.join("src/case.step"), step).unwrap();
    let found = check(&dir);
    let is_hit = |l: &String| l.contains("mech.collision") && l.contains("`pcb.u`") && l.contains("`case`");
    assert!(
        found.iter().any(is_hit),
        "needs `export ZAP_OCCT=$(tools/occt.sh)`: {found:#?}"
    );
}
