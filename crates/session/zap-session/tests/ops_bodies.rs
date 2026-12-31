// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `SetModel`: where the STEP file of a part is written.

use zap_base::world::VPath;
use zap_protocol::op::{ObjectPath, Operation};
use zap_session::ops::{Project, apply_transaction};

const MM: i64 = 1_000_000;

fn project(files: &[(&str, &str)]) -> Project {
    let std = zap_lang::project::stdlib::embedded();
    let std: Vec<(String, String)> = std.into_iter().map(|(p, t)| (format!("std/{p}"), t)).collect();
    let mut all: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    all.push(("zap.toml", "[package]\n"));
    all.push(("models/usb.step", "a"));
    all.push(("models/other.step", "b"));
    all.extend(files);
    Project::from_files(&all, "src/main.zap").unwrap()
}

fn set(instance: &str, file: &str, at: [i64; 3], rot: [i64; 3]) -> Operation {
    Operation::SetModel {
        instance: ObjectPath::parse(instance),
        path: file.to_owned(),
        at_nm: at.map(|v| v * MM),
        rot_udeg: rot.map(|v| v * MM),
    }
}

fn after(project: &Project, op: Operation) -> Project {
    let edits = apply_transaction(project, &[op])
        .unwrap_or_else(|d| panic!("{} {} {:?}", d.code.as_str(), d.message, d.hints));
    project.with_edits(&edits).unwrap()
}

fn text(project: &Project, path: &str) -> String {
    project.text(&VPath::new(path).unwrap()).unwrap_or_default()
}

const MAIN: &str = "\
use std::electrical::Net
use ./usb::Usb

module Main() {
  net x
  let j = Usb() { a: x }
}
";

#[test]
fn a_component_states_its_model_in_its_mech_file() {
    let usb = "\
use std::electrical::Net
use std::package::Package

component Usb(package: Package = PinHeader { n: 1 }) {
  port a: Net
}
";
    let old = project(&[("src/main.zap", MAIN), ("src/usb.zap", usb)]);
    let new = after(&old, set("Main.j", "models/usb.step", [0, 0, 0], [90, 0, 0]));
    assert_eq!(text(&new, "src/usb.zap"), usb);
    assert_eq!(
        text(&new, "src/usb.mech.zap"),
        "body(step(\"../models/usb.step\"), tilt: (90deg, 0deg))\n"
    );
    // The next placement changes that statement: nothing piles up.
    let again = after(&new, set("j", "models/other.step", [1, 0, 2], [0, 0, 180]));
    assert_eq!(
        text(&again, "src/usb.mech.zap"),
        "body(step(\"../models/other.step\"), at: (1mm, 0mm, 2mm), rot: 180deg)\n"
    );
}

#[test]
fn a_land_pattern_of_the_project_states_the_model() {
    let usb = "\
use std::units::*
use std::electrical::Net
use std::package::Package

package Land() -> [layout, body] {
  pad(\"1\", shape: rect(1mm, 1mm), at: (0mm, 0mm))
  body(cuboid(from: (0mm, 0mm, 0mm), to: (1mm, 1mm, 1mm)))
}
component Usb(package: Package = Custom(Land())) {
  port a: Net
}
";
    let old = project(&[("src/main.zap", MAIN), ("src/usb.zap", usb)]);
    let new = after(&old, set("j", "models/usb.step", [0, 0, 1], [0, 0, 0]));
    let cuboid = "body(cuboid(from: (0mm, 0mm, 0mm), to: (1mm, 1mm, 1mm)))";
    let model = "body(step(\"../models/usb.step\"), at: (0mm, 0mm, 1mm))";
    assert_eq!(text(&new, "src/usb.zap"), usb.replace(cuboid, model));
    // A body with a name is a shape of its own and stays.
    let named = usb.replace(cuboid, &format!("let shield = {cuboid}"));
    let old = project(&[("src/main.zap", MAIN), ("src/usb.zap", &named)]);
    let new = after(&old, set("j", "models/usb.step", [0, 0, 1], [0, 0, 0]));
    let both = format!("let shield = {cuboid}\n  {model}");
    assert_eq!(text(&new, "src/usb.zap"), usb.replace(cuboid, &both));
}

#[test]
fn a_component_of_the_library_is_not_changed() {
    let main = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

module Main() {
  net x
  net y
  let r = Resistor(value: 1kΩ) { a: x, b: y }
}
";
    let old = project(&[("src/main.zap", main)]);
    let refused = |op| apply_transaction(&old, &[op]).unwrap_err().code.as_str();
    assert_eq!(
        refused(set("r", "models/usb.step", [0; 3], [0; 3])),
        "ops.read_only"
    );
    assert_eq!(
        refused(set("q", "models/usb.step", [0; 3], [0; 3])),
        "ops.unknown_path"
    );
}
