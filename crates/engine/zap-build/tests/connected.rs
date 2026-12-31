// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Copper alone joins a net: every pad of a pin is led to, an exposed pad reaches the plane through vias of its own, and
//! a pour is what its pieces are.

use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::Board;
use zap_geom::board::copper::{CopperItem, Via};
use zap_geom::board::joins::{Group, copper_groups};
use zap_lang::project::{ProjectWorld, stdlib};

/// A chip with its supply on a pad of every side and its ground on the exposed pad alone, a capacitor and a header.
const MAIN: &str = "use std::units::*
use std::electrical::Net
use std::package::*
use std::passive::Capacitor

component Chip(
  package: Package = Qfn { pins: 16, body: 4mm, pitch: 0.65mm, ep: 2.4mm },
  pads: {Pin: PadId} = { vcc: [1, 5, 9, 13], gnd: 17, x: 3, y: 11 },
) {
  port vcc: Net
  port gnd: Net
  port x: Net
  port y: Net
}

board Main() {
  net vcc
  net gnd
  net sig
  let u = Chip() { vcc: vcc, gnd: gnd, x: sig, y: sig }
  let c = Capacitor(value: 100nF) { a: vcc, b: gnd }
  let d = Capacitor(value: 100nF) { a: sig, b: gnd }
}
";

const LAYOUT: &str = "board_outline(rect(30mm, 20mm))
place(u, at: (0mm, 0mm))
place(c, at: (-8mm, 0mm))
place(d, at: (8mm, 0mm))
route(all, width: 0.2mm, clearance: 0.15mm)
";

fn build(zones: &str) -> Build {
    build_of(MAIN, &format!("{LAYOUT}{zones}"))
}

fn build_of(main: &str, layout: &str) -> Build {
    build_with(main, layout, BuildOptions::default())
}

fn build_with(main: &str, layout: &str, options: BuildOptions) -> Build {
    let world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"case\"\n")
        .file("src/main.zap", main)
        .file("src/main.pcb.zap", layout);
    let world = ProjectWorld::new(world.build().unwrap(), stdlib::embedded());
    let root = VPath::new("src/main.zap").unwrap();
    let root = world.resolve(&Root::Project, &root).unwrap();
    Build::new(Arc::new(world), root, options)
}

/// The pieces of copper of a net.
fn pieces(build: &Build, net: &str) -> Vec<Group> {
    let e = build.elaborated();
    let errors: Vec<_> = e.diagnostics.errors().collect();
    assert!(errors.is_empty(), "{errors:?}");
    let groups = copper_groups(&e.design, &build.layout().board, &build.setup().footprints);
    groups.get(net).cloned().unwrap_or_default()
}

fn whole(build: &Build, net: &str, pads: usize) {
    let pieces = pieces(build, net);
    let [piece] = &pieces[..] else {
        panic!("{net}: {pieces:?}");
    };
    assert_eq!(piece.terminals.len(), pads, "{net}: {piece:?}");
}

/// The vias of `gnd` in the exposed pad, which is 2.4 mm wide around the origin.
fn in_the_pad(board: &Board) -> usize {
    let inside = |v: i64| v.abs() < 1_200_000;
    let vias = board.vias.iter().filter(|v| v.net.as_deref() == Some("gnd"));
    vias.filter(|v| inside(v.at.x.0) && inside(v.at.y.0)).count()
}

#[test]
fn every_pad_of_a_pin_is_led_to() {
    let build = build("");
    whole(&build, "vcc", 5);
    whole(&build, "gnd", 3);
    whole(&build, "sig", 3);
    assert_eq!(in_the_pad(&build.layout().board), 0, "there is no plane to reach");
}

#[test]
fn an_exposed_pad_reaches_the_plane_through_vias_of_its_own() {
    let build = build("zone(gnd, on: bottom)\n");
    assert_eq!(in_the_pad(&build.layout().board), 4);
    for (net, pads) in [("vcc", 5), ("gnd", 3), ("sig", 3)] {
        whole(&build, net, pads);
    }
}

#[test]
fn a_pour_on_both_sides_is_one_piece_without_islands() {
    let build = build("zone(gnd, on: top)\nzone(gnd, on: bottom)\n");
    whole(&build, "gnd", 3);
}

#[test]
fn the_vias_of_an_exposed_pad_keep_clear_of_stated_ones() {
    let build = build(
        "zone(gnd, on: bottom)\nlet own = track([u.gnd], path: [via(id: \"v\", at: (0.5mm, 0.5mm))])\n",
    );
    let board = &build.layout().board;
    let stated = Point2::new(Nm(500_000), Nm(500_000));
    let others: Vec<_> = board.vias.iter().filter(|v| v.at != stated).collect();
    assert_eq!(others.len() + 1, board.vias.len());
    assert!(in_the_pad(board) > 1);
    // Two holes of 0.3 mm and the 0.2 mm that fabs ask for between them.
    let apart =
        |v: &&Via| (v.at.x.0 - stated.x.0).pow(2) + (v.at.y.0 - stated.y.0).pow(2) >= 500_000_i64.pow(2);
    assert!(others.iter().all(apart), "{others:?}");
}

#[test]
fn a_route_between_holes_does_not_run_through_a_plane() {
    let main = "use std::units::*
use std::electrical::Net
use std::connector::PinHeader

board Main() {
  net gnd
  net vcc
  net sig
  let a = PinHeader(n: 3) { pin: [sig, gnd, vcc] }
  let b = PinHeader(n: 3) { pin: [sig, gnd, vcc] }
}
";
    // Walls on both sides: straight on is only the way of the plane.
    let layout = "use std::layers::Jlc04161H_7628
board_outline(rect(30mm, 20mm))
stackup_region(Jlc04161H_7628, area: rect(30mm, 20mm))
place(a, at: (-10mm, 0mm))
place(b, at: (10mm, 0mm))
copper(gnd, on: top, shape: rect(1mm, 14mm))
copper(gnd, on: bottom, shape: rect(1mm, 14mm))
zone(gnd, on: inner(1))
route(all, width: 0.2mm, clearance: 0.15mm)
";
    let build = build_of(main, layout);
    for net in ["sig", "vcc"] {
        whole(&build, net, 2);
    }
    let board = &build.layout().board;
    let plane = board.stackup.copper()[1];
    let on_plane = |c: &&CopperItem| c.layer == plane && c.net.as_deref() != Some("gnd");
    assert_eq!(board.copper.iter().filter(on_plane).count(), 0);
}

/// The straight way of `sig` goes over the via of `gnd`, and the wall sends it to the other side close by.
#[test]
fn a_route_keeps_clear_of_a_stated_via() {
    let main = "use std::units::*
use std::electrical::Net
use std::passive::TestPoint

board Main() {
  net gnd
  net sig
  let g = TestPoint() { p: gnd }
  let t: [TestPoint; 2] = TestPoint() { p: sig }
}
";
    let layout = "board_outline(rect(30mm, 20mm))
place(g, at: (0mm, -4mm))
place(t, at: [(-8mm, 0mm), (8mm, 0mm)])
let down = track([g.p], width: 0.2mm, path: [via(id: \"v\", at: (0mm, 0mm))])
copper(gnd, on: top, shape: rect(0.2mm, 14mm, at: (0.6mm, 0mm)))
route(sig, width: 0.2mm, clearance: 0.15mm)
";
    let options = BuildOptions {
        fallback_target: Some(&zap_geom::layers::fab::JLCPCB_STANDARD_2L),
        ..BuildOptions::default()
    };
    let build = build_with(main, layout, options);
    whole(&build, "sig", 2);
    let broken = &build.drc().expect("a target").violations;
    let broken: Vec<_> = broken
        .iter()
        .filter(|v| v.nets.iter().any(|n| n == "sig"))
        .collect();
    assert!(broken.is_empty(), "{broken:?}");
}
/// Between the two pads of the pair is the supply pin of the first part, and between those of the second less room than
/// the pair takes.
#[test]
fn a_bundle_leaves_pads_that_lie_apart() {
    let main = "use std::units::*
use std::electrical::Net
use std::package::*
use std::parts::Usblc62sc6

component Chip(package: Package = Soic(16), pads: {Pin: PadId} = { dp: 5, dm: 6 }) {
  port dp: Net
  port dm: Net
}

board Main() {
  net dp
  net dm
  net vbus
  net gnd
  let esd = Usblc62sc6() { io1: dp, io2: dm, vbus: vbus, gnd: gnd }
  let u = Chip() { dp: dp, dm: dm }
}
";
    let layout = "board_outline(rect(40mm, 24mm))
place(esd, at: (-6mm, 0mm), rot: 270deg)
place(u, at: (6mm, 0mm), rot: 90deg)
let p = track([esd.io1, u.dp], width: 0.2mm, clearance: 0.15mm)
let m = track([esd.io2, u.dm], width: 0.2mm, clearance: 0.15mm)
bundle([p, m], spacing: 0.2mm)
";
    let options = BuildOptions {
        fallback_target: Some(&zap_geom::layers::fab::JLCPCB_STANDARD_2L),
        ..BuildOptions::default()
    };
    let build = build_with(main, layout, options);
    let e = build.elaborated();
    assert!(!e.diagnostics.has_errors(), "{:?}", e.diagnostics);
    let said = &build.layout().solution.diagnostics;
    let open: Vec<_> = said
        .iter()
        .filter(|d| d.code.as_str() == "route.unrouted")
        .collect();
    assert!(open.is_empty(), "{open:?}");
    let broken = &build.drc().expect("a target").violations;
    let broken: Vec<_> = broken
        .iter()
        .filter(|v| v.nets.iter().any(|n| n == "dp" || n == "dm"))
        .collect();
    let shorts: Vec<_> = broken
        .iter()
        .filter(|v| v.code.as_str() != "drc.unrouted")
        .collect();
    assert!(shorts.is_empty(), "{shorts:?}");
}
