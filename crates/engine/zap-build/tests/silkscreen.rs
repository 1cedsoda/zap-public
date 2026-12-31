// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The silkscreen of the std packages beside other parts: their lines give way to the pads, and a mark at pin 1 that is not
//! printed is a finding.

use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::project::{ProjectWorld, stdlib};

/// `u` in `package` at the origin and `c`, a 1206 whose left pad has its middle at `x`, `y`.
fn build(package: &str, (x, y): (f64, f64)) -> Build {
    let main = format!(
        "use std::units::*
use std::electrical::Net
use std::package::*
use std::passive::Capacitor

component Part(package: Package = {package}, pads: {{Pin: PadId}} = {{ a: 1, b: 2 }}) {{
  port a: Net
  port b: Net
}}

board Main() {{
  net a
  net b
  let u = Part() {{ a: a, b: b }}
  let c = Capacitor(value: 100nF, package: Chip(I1206)) {{ a: a, b: b }}
}}
"
    );
    let layout = format!(
        "board_outline(rect(30mm, 20mm))\nplace(u, at: (0mm, 0mm))\nplace(c, at: ({:.2}mm, {y:.2}mm))\n",
        x + 1.5
    );
    let world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"case\"\n")
        .file("src/main.zap", main)
        .file("src/main.pcb.zap", layout);
    let world = ProjectWorld::new(world.build().unwrap(), stdlib::embedded());
    let root = VPath::new("src/main.zap").unwrap();
    let root = world.resolve(&Root::Project, &root).unwrap();
    let options = BuildOptions {
        fallback_target: Some(&JLCPCB_STANDARD_2L),
        ..BuildOptions::default()
    };
    Build::new(Arc::new(world), root, options)
}

/// How many marks are lost, and how many times silkscreen lies too close to a pad.
fn found(package: &str, at: (f64, f64)) -> (usize, usize) {
    let build = build(package, at);
    let errors: Vec<_> = build.elaborated().diagnostics.errors().collect();
    assert!(errors.is_empty(), "{errors:?}");
    let lost = &build.layout().solution.diagnostics;
    let lost = lost
        .iter()
        .filter(|d| d.code.as_str() == "board.pin_mark_cut")
        .count();
    let drc = build.drc().expect("a target");
    let close = drc
        .violations
        .iter()
        .filter(|v| v.code.as_str() == "drc.silk_over_pad");
    (lost, close.count())
}

#[test]
fn a_pad_over_the_mark_at_pin_1_is_a_finding_and_elsewhere_none() {
    for (package, (x, y)) in [
        ("Soic(8)", (-2.7, 2.6)),
        ("Tssop(16)", (-2.9, 2.6)),
        ("Sot23(5)", (-1.3, 1.6)),
        (
            "Qfn { pins: 16, body: 4mm, pitch: 0.65mm, ep: 2.4mm }",
            (-2.2, 2.2),
        ),
    ] {
        assert_eq!(found(package, (x, y)), (1, 0), "{package}");
        // Below pin 1's column there are lines, but no mark.
        assert_eq!(found(package, (x, -y)), (0, 0), "{package}");
    }
}
