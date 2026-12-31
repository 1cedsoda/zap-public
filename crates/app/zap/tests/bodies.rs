// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Bodies of a project on their way into the 3D view and the STEP file: an imported model on a land pattern, an
//! enclosure as a module and a bought lid as a component.
//!
//! These tests need Open CASCADE: `export ZAP_OCCT=$(tools/occt.sh)`.

use std::fs;
use std::path::{Path, PathBuf};

use zap::cad::Settings;
use zap::cad::occt::Occt;
use zap_geom::cad::CadKernel;
use zap_geom::cad::conformance::cases;

const FILES: [(&str, &str); 9] = [
    ("zap.toml", "[package]\nname = \"device\"\n"),
    (
        "src/main.zap",
        "use std::units::*
use ./pcb::Pcb
use ./case::Case
use ./lid::Lid

module Main() {
  let pcb = Pcb()
  let case = Case()
  let lid = Lid()
}
",
    ),
    (
        "src/main.mech.zap",
        "place(pcb, at: case.seat)
place(lid, at: (0mm, 0mm, 20mm), tilt: (180deg, 0deg))
",
    ),
    (
        "src/pcb.zap",
        "use std::units::*
use std::electrical::Net
use std::package::Package

package Land() -> [layout, body] {
  pad(\"1\", shape: rect(1mm, 1mm), at: (-1mm, 0mm))
  pad(\"2\", shape: rect(1mm, 1mm), at: (1mm, 0mm))
  body(step(\"../models/header.step\"), tilt: (90deg, 0deg))
}
component Header(package: Package = Custom(Land())) {
  port a: Net
  port b: Net
}
board Pcb() {
  net x
  net y
  let j = Header() { a: x, b: y }
  let k = Header() { a: x, b: y }
}
",
    ),
    (
        "src/pcb.pcb.zap",
        "place(j, at: (10mm, 10mm))
place(k, at: (30mm, 10mm), rot: 90deg)
board_outline(rect(40mm, 20mm, at: (20mm, 10mm)))
",
    ),
    (
        "src/case.zap",
        "use std::units::*
use std::geometry::Point3

module Case() {
  out seat: Point3 = (0mm, 0mm, 4mm)
}
",
    ),
    (
        "src/case.mech.zap",
        "body(cuboid(from: (-2mm, -2mm, 0mm), to: (42mm, 22mm, 1mm)))
let post = body(cylinder(d: 4mm, height: 3mm), at: (20mm, 10mm, 1mm), tilt: (30deg, 0deg))
",
    ),
    ("src/lid.zap", "component Lid() {}\n"),
    ("src/lid.mech.zap", "body(step(\"../mech/lid.step\"))\n"),
];

fn device(name: &str) -> PathBuf {
    let engine = Settings::from_process().engine;
    if let Err(e) = Occt::new(&engine).engine() {
        panic!(
            "CAD KERNEL MISSING, run `export ZAP_OCCT=$(tools/occt.sh)`: {}",
            e.detail()
        );
    }
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bodies-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let write = |path: &str, bytes: &[u8]| {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    };
    for (path, text) in FILES {
        write(path, text.as_bytes());
    }
    let step = |name: &str| cases().into_iter().find(|c| c.name == name).unwrap().step;
    write("models/header.step", step("header_inch"));
    write("mech/lid.step", step("so8"));
    dir
}

fn zap(dir: &Path, args: &[&str]) -> (u8, String) {
    let env = zap::cli::Env {
        cwd: dir.to_path_buf(),
        zap_std: None,
        source_date: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = zap::cli::run(["zap"].iter().chain(args), &env, &mut out, &mut err);
    out.extend(err);
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn stated_bodies_and_enclosures_reach_the_step_file() {
    let dir = device("step");
    let (code, said) = zap(&dir, &["export", "--with-errors", "--step", "device.step"]);
    assert_eq!(code, 0, "{said}");
    assert!(!said.contains("cad.") && !said.contains("step."), "{said}");
    let step = fs::read_to_string(dir.join("device.step")).unwrap();
    // The board, one header for both parts, two solids of the case (one is tilted), the lid; and the root.
    assert_eq!(step.matches("=PRODUCT(").count(), 1 + 1 + 2 + 1 + 1, "{said}");
    assert_eq!(
        step.matches("=NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count(),
        1 + 2 + 2 + 1
    );
    assert!(!step.contains("OPEN_SHELL"), "both files hold whole solids");
    let bom = fs::read_to_string(dir.join("out/fab/device-bom.csv")).unwrap();
    assert!(bom.contains("Lid"), "a bought enclosure has a BOM line: {bom}");
    let places = fs::read_to_string(dir.join("out/fab/device-pos.csv")).unwrap_or_default();
    assert!(!places.contains("lid"), "and no place on the board: {places}");
}

#[test]
fn a_context_selects_the_enclosure_through_a_parameter_of_the_root() {
    let dir = device("select");
    let main = "use std::units::*
use std::geometry::step
use ./pcb::Pcb
use ./lid::Lid

module Shell(shape: Solid) -> [body] {
  body(shape)
}
module Main(open: Bool = true) {
  let pcb = Pcb()
  let shell = Shell(shape: step(\"../mech/lid.step\"))
  when not open {
    let lid = Lid()
  }
}
";
    fs::write(dir.join("src/main.mech.zap"), "").unwrap();
    let occurrences = |text: &str| {
        fs::write(dir.join("src/main.zap"), text).unwrap();
        let (code, said) = zap(&dir, &["export", "--step", "device.step"]);
        assert_eq!(code, 0, "{said}");
        let step = fs::read_to_string(dir.join("device.step")).unwrap();
        step.matches("=NEXT_ASSEMBLY_USAGE_OCCURRENCE(").count()
    };
    // The board, two headers, the shell.
    assert_eq!(occurrences(main), 1 + 2 + 1);
    let closed = format!("{main}context Default {{\n  root: Main(open: false)\n}}\n");
    assert_eq!(occurrences(&closed), 1 + 2 + 1 + 1);
}
#[test]
fn a_missing_file_is_an_error_and_a_file_without_a_shape_a_warning() {
    let dir = device("missing");
    fs::write(dir.join("mech/lid.step"), "ISO-10303-21;\n").unwrap();
    let (code, said) = zap(&dir, &["export", "--step", "device.step"]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("cad.engine_failed") && said.contains("mech/lid.step"),
        "{said}"
    );
    fs::remove_file(dir.join("mech/lid.step")).unwrap();
    let (code, said) = zap(&dir, &["check"]);
    assert_eq!(code, 1, "{said}");
    assert!(said.contains("import.missing"), "{said}");
}

#[test]
fn a_session_says_which_placements_of_a_model_fit_a_part() {
    use zap::api::Session;
    use zap_protocol::query::{ModelInfo, Query, QueryResult};
    use zap_protocol::{Hello, Role};

    let dir = device("query");
    let project = zap::server::Project::discover(&zap_fs::OsDisk, &dir).unwrap();
    let files = zap::server::project_files(&project, None).unwrap();
    let host = zap::server::Host::start(zap::server::editor(files, &dir).unwrap(), Some(dir.clone()));
    let agent = Session::Local(host.handle())
        .join_as(Hello::new("test", Role::Writer))
        .unwrap();
    let ask = |path: &str, on: Option<&str>, shape| -> Result<ModelInfo, String> {
        let query = Query::Model {
            path: path.to_owned(),
            on: on.map(str::to_owned),
            shape,
        };
        match agent.lock().unwrap().query(query).map_err(|e| e.code)?.result {
            QueryResult::Model(info) => Ok(*info),
            other => panic!("{other:?}"),
        }
    };
    let alone = ask("mech/lid.step", None, Some(true)).unwrap();
    assert_eq!(
        (alone.placements.len(), alone.pins.is_none()),
        (6, true),
        "one per side"
    );
    assert_eq!(alone.shapes.len(), alone.parts as usize);
    let on = ask("models/header.step", Some("pcb.j"), None).unwrap();
    assert!(on.shapes.is_empty());
    assert!(on.placements.iter().all(|p| p.on_board.is_some()));
    assert_eq!(
        ask("../secret.step", None, None).unwrap_err(),
        "session.unreadable"
    );
    assert_eq!(
        ask("models/header.step", Some("nobody"), None).unwrap_err(),
        "session.unknown_path"
    );
    assert_eq!(ask("src/main.zap", None, None).unwrap_err(), "session.unreadable");
}

const ROUND: &str = "use std::units::*
use std::electrical::Net
use std::package::Package

package Can() -> [layout, body] {
  pad(\"1\", shape: slot(from: (-0.5mm, 0mm), to: (0.5mm, 0mm), width: 1.4mm), at: (-2.5mm, 0mm), rot: 90deg,
    layers: through, slot: (1.6mm, 0.6mm))
  pad(\"2\", shape: circle(d: 1.4mm), at: (2.5mm, 0mm), layers: through, drill: 0.8mm)
  let shell = body(cylinder(d: 10mm, height: 12mm), material: Metal, at: (0mm, 0mm, 0.5mm))
  let vent = body(cylinder(d: 2mm, height: 1mm), at: (0mm, 0mm, 12.5mm), tilt: (30deg, 0deg))
}
component Capacitor(package: Package = Custom(Can())) {
  port a: Net
  port b: Net
}
board Main() {
  net x
  net y
  let c = Capacitor() { a: x, b: y }
}
";

/// The can and the slot have no chords in the file, and the slot turns with its pad in all outputs.
#[test]
fn a_round_part_and_its_slot_are_round_in_the_step_file() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bodies-round-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("zap.toml"), FILES[0].1).unwrap();
    fs::write(dir.join("src/main.zap"), ROUND).unwrap();
    let layout = "place(c, at: (15mm, 10mm))\nboard_outline(rect(30mm, 20mm, at: (15mm, 10mm)))\n";
    fs::write(dir.join("src/main.pcb.zap"), layout).unwrap();
    let (code, said) = zap(&dir, &["export", "--step", "device.step"]);
    assert_eq!(code, 0, "{said}");
    assert!(!said.contains("step."), "{said}");
    let step = fs::read_to_string(dir.join("device.step")).unwrap();
    // The round hole, two ends of the slot, the can and the vent.
    assert_eq!(step.matches("=CYLINDRICAL_SURFACE(").count(), 1 + 2 + 2);
    // Upright beside the pad's center at (12.5, 10): 1.6 mm long, 0.6 mm wide.
    let drill = fs::read_to_string(dir.join("out/fab/device-PTH.drl")).unwrap();
    assert!(
        drill.contains("X12.5Y9.5") && drill.contains("X12.5Y10.5"),
        "{drill}"
    );

    let uv = std::process::Command::new("uv").arg("--version").output();
    if !uv.is_ok_and(|o| o.status.success()) {
        return;
    }
    let read = std::process::Command::new("uv")
        .args(["run", "--script"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/step_check.py"))
        .arg(dir.join("device.step"))
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
    assert!(read.status.success(), "{report}");
    let volumes = report["solids"].as_array().unwrap().iter();
    let volumes: Vec<f64> = volumes.map(|s| s["volume"].as_f64().unwrap()).collect();
    let pi = std::f64::consts::PI;
    let slab = (600.0 - 0.16 * pi - 0.6 - 0.09 * pi) * 1.6;
    for (volume, expected) in volumes.iter().zip([slab, 300.0 * pi, pi]) {
        assert!((volume - expected).abs() < 1e-5, "{volumes:?}");
    }
    // The tilted vent stands on the can: 12.5 mm over the board, and leans by the sine of its radius.
    let top = report["bbox"][5].as_f64().unwrap();
    let expected = 1.6 + 12.5 + 30f64.to_radians().cos() + 0.5;
    assert!((top - expected).abs() < 1e-4, "{top} {expected}");
}
