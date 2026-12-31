// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What needles can touch in the test stages of a context (spec section 10.4), on a board where every kind of place is once.

use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::stages::Probing;
use zap_build::{Build, BuildOptions};
use zap_geom::layers::Side;
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_io::gerber::probe::Kind;
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;

const DESIGN: &str = "use std::units::*
use std::electrical::*
use std::layers::Side
use std::package::*
use std::package::hole::TestPad
use std::production::*
use std::passive::{Resistor, TestPoint}
use std::connector::PinHeader

board Main() {
  net a
  net b
  net c
  net d
  let j = PinHeader(n: 2, i_rated: 1A) { pin: [a, b] }
  let r1 = Resistor(value: 1kΩ, package: Chip(I0805)) { a: b, b: c }
  let r2 = Resistor(value: 1kΩ, package: Chip(I0805)) { a: c, b: d }
  let r3 = Resistor(value: 1kΩ, package: Chip(I0805)) { a: d, b: a }
  let t = TestPoint(package: Custom(TestPad())) { p: c }
}
";
const LAYOUT: &str = "use std::layers::*
board_outline(rect(40mm, 30mm))
place(j, at: (-12mm, 0mm))
place(r1, at: (0mm, 8mm))
place(r2, at: (0mm, 0mm))
place(r3, at: (0mm, -8mm))
place(t, at: (12mm, 0mm))
let way = track([r2.b, r3.a], width: 0.3mm, path: [via(id: \"x\", at: (6mm, -4mm), drill: 0.4mm, diameter: 0.8mm, tent: open)])
";

fn board(stages: &str) -> Build {
    let context = format!("context Default {{\n  root: Main()\n  stages: [{stages}]\n}}\n");
    let world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"case\"\n")
        .file("main.zap", format!("{DESIGN}{context}"))
        .file("main.pcb.zap", LAYOUT)
        .build()
        .unwrap();
    let world = ProjectWorld::new(world, embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("main.zap").unwrap())
        .unwrap();
    let options = BuildOptions {
        fallback_target: Some(&JLCPCB_STANDARD_2L),
        ..BuildOptions::default()
    };
    let build = Build::new(Arc::new(world), root, options);
    let found = build.elaborated().diagnostics.iter();
    let found = found.chain(&build.layout().solution.diagnostics);
    let errors: Vec<_> = found.filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:#?}");
    build
}

fn stages(stages: &str) -> Vec<Probing> {
    board(stages).test_stages_or_usual()
}

#[test]
fn a_test_pad_is_made_with_the_board() {
    let build = board("smt(Jlcpcb, parts: [r1, r2, r3]), hand(InHouse, parts: [j])");
    let bom = build.bom(&zap_base::units::DisplayOptions::default());
    let bought: Vec<&str> = bom.iter().map(|l| &*l.part).collect();
    assert_eq!(bought.len(), 2, "{bought:?}");
    assert!(!bought.contains(&"TestPoint"), "{bought:?}");
    let fab = build.fab(&zap_io::gerber::Options::default()).unwrap();
    let lists: Vec<_> = fab.files.iter().filter(|f| f.name.ends_with(".csv")).collect();
    assert!(lists.len() > 1, "a parts list and a placement file");
    for list in lists {
        let text = String::from_utf8_lossy(&list.bytes);
        assert!(!text.contains("TestPoint"), "{}: {text}", list.name);
    }
}

/// The needle of a net, or why there is none.
fn needle(stage: &Probing, net: &str) -> Result<(Kind, Side), &'static str> {
    let net = stage
        .nets
        .iter()
        .find(|n| n.net == net)
        .unwrap_or_else(|| panic!("no `{net}`: {:?}", stage.nets));
    net.probe()
        .map(|p| (p.kind, p.side))
        .ok_or_else(|| net.why.unwrap())
}

#[test]
fn a_finished_board_is_touched_where_no_part_stands() {
    let [stage] = stages("").try_into().unwrap();
    assert_eq!(
        (&*stage.dir, &*stage.by, stage.touched()),
        ("test", "", (4, 4)),
        "{:?}",
        stage.nets
    );
    // The header is on the top, so its joints are below.
    assert_eq!(needle(&stage, "a"), Ok((Kind::Joint, Side::Bottom)));
    assert_eq!(needle(&stage, "b"), Ok((Kind::Joint, Side::Bottom)));
    assert_eq!(needle(&stage, "c"), Ok((Kind::TestPoint, Side::Top)));
    let (kind, _) = needle(&stage, "d").unwrap();
    assert_eq!(kind, Kind::Via, "the only via without a mask");
}

#[test]
fn a_test_stage_sees_the_parts_of_the_stages_before_it() {
    let all = "fab(Jlcpcb), test(Jlcpcb), smt(Jlcpcb, parts: all - [j]), hand(InHouse, parts: [j]), \
               test(InHouse, side: top, probes: [r3.b, b])";
    let [bare, finished] = stages(all).try_into().unwrap();
    assert_eq!(
        (&*bare.dir, &*finished.dir, &*finished.by),
        ("test", "test-2", "InHouse")
    );
    // Without parts every pad is open.
    assert_eq!(bare.touched(), (4, 4));
    let pads = bare.nets.iter().flat_map(|n| &n.places);
    assert!(pads.clone().any(|p| p.reference == "R1" && p.kind == Kind::Pad));
    // From the top alone the joints are out of reach; what the stage names is not.
    assert_eq!(needle(&finished, "a"), Ok((Kind::Terminal, Side::Top)));
    assert_eq!(needle(&finished, "b"), Ok((Kind::Terminal, Side::Top)));
    assert!(finished.nets.iter().all(|n| !n.is_open_from(Side::Bottom)));
    let a = finished.nets.iter().find(|n| n.net == "a").unwrap();
    assert_eq!(
        a.places.len(),
        1,
        "one pin was named, not the header's: {:?}",
        a.places
    );
}

#[test]
fn small_and_crowded_places_are_told_apart() {
    let [small] = stages("test(InHouse, min_pad: 5mm)").try_into().unwrap();
    assert_eq!(small.touched(), (0, 4));
    assert!(needle(&small, "a").unwrap_err().contains("min_pad"));
    // The pins of the header are 2.54 mm apart: with 3 mm one of the two goes without.
    let [wide] = stages("smt(Jlcpcb), test(InHouse, pitch: 3mm)")
        .try_into()
        .unwrap();
    let both = [needle(&wide, "a"), needle(&wide, "b")];
    assert_eq!(both.iter().filter(|n| n.is_ok()).count(), 1, "{both:?}");
    assert!(both.iter().flat_map(|n| n.err()).all(|why| why.contains("pitch")));
    let coverage = wide.coverage_csv();
    assert!(
        coverage.starts_with("net,pads,top,bottom,probe,without a probe\n"),
        "{coverage}"
    );
    assert_eq!(wide.fixture_csv().lines().count(), 1 + 3);
}
