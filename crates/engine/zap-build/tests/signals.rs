// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The rules of signals and supplies (`std/layout/signal.zap`, spec section 12.8) over boards that are laid out, against
//! values calculated by hand. The calculations stand beside the boards; none of them
//! uses the code under test.
//!
//! All boards have the stackup JLC04161H-7628: 35 µm copper outside and 15.2 µm inside, 0.2104 mm of prepreg with er 4.4
//! between L1 and L2 and between L3 and L4, a core of 1.065 mm with er 4.6 in the middle.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use zap_base::diag::Severity;
use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_geom::board::signal::{Course, Leg, Lines, Nearness, Run, SignalMeasure, Signals, Stretch};
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_rules::drc::Violation;
use zap_rules::drc::measure::Laid;
use zap_solvers::pcb::lines::FieldLines;

fn build(design: &str, layout: &str) -> Build {
    let world = MemoryWorld::builder()
        .file("zap.toml", "[package]\nname = \"case\"\n")
        .file("main.zap", design)
        .file("main.pcb.zap", layout)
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
    let errors: Vec<String> = build
        .elaborated()
        .diagnostics
        .iter()
        .chain(&build.layout().solution.diagnostics)
        .filter(|d| d.is_error())
        .map(|d| format!("{} {}", d.code.as_str(), d.message))
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    build
}

/// What the rules of signals and supplies find, as code and message in order.
fn found(build: &Build) -> Vec<String> {
    let drc = build.drc().expect("a target");
    let ours = |v: &&Violation| ["si.", "pdn."].iter().any(|a| v.code.as_str().starts_with(a));
    let hard = |v: &&Violation| v.severity == Severity::Error && !ours(v);
    let broken: Vec<&String> = drc.violations.iter().filter(hard).map(|v| &v.message).collect();
    assert!(broken.is_empty(), "the board itself breaks rules: {broken:#?}");
    let mut out: Vec<String> = drc
        .violations
        .iter()
        .filter(ours)
        .map(|v| format!("{}: {}", v.code.as_str(), v.message.replace('`', "")))
        .collect();
    out.sort();
    out
}

fn laid(build: &Build) -> Laid<'_> {
    let e = build.elaborated();
    let (board, footprints) = (&build.layout().board, &build.setup().footprints);
    Laid::new(&e.design, board, &e.layout, footprints).with_lines(&FieldLines)
}

fn lines(pairs: &[(&str, &str)]) -> Lines {
    let both = pairs.iter().flat_map(|(a, b)| [(*a, *b), (*b, *a)]);
    Lines {
        references: ["gnd".to_owned()].into(),
        partners: both.map(|(a, b)| (a.to_owned(), b.to_owned())).collect(),
    }
}

fn run(laid: &Laid<'_>, net: &str, lines: &Lines) -> Run {
    let leg = Leg {
        net: net.to_owned(),
        from: None,
        to: None,
    };
    laid.run(&Course::Legs(vec![leg]), lines)
}

/// The longest line of a net.
fn main_line(laid: &Laid<'_>, net: &str, lines: &Lines) -> Stretch {
    let all = laid.stretches(net, lines);
    all.into_iter().max_by_key(|s| s.length).expect("a line")
}

fn is_near(value: f64, by_hand: f64, share: f64) -> bool {
    (value / by_hand - 1.0).abs() <= share
}

const HEAD: &str = "\
use std::units::*
use std::electrical::*
use std::iface::DiffPair
use std::fab::JlcpcbStandard4L
use std::package::chip::*
use std::passive::{Resistor, TestPoint}
";
const CONTEXT: &str = "context Default {\n  root: Main()\n  target: JlcpcbStandard4L\n}\n";

fn stackup(width: u32, height: u32) -> String {
    format!(
        "use std::si::*\nuse std::layers::*\nboard_outline(rect({width}mm, {height}mm))\n\
         stackup_region(Jlc04161H_7628, area: rect({width}mm, {height}mm))\n"
    )
}

// ---- USB ---------------------------------------------------------------------------------------------------------------------

/// A USB 2.0 pair on L1 over the ground on L2. The pads lie 45 mm apart in x and 0.84 mm above and below the middle, the
/// centre lines of the halves 0.24 mm.
///
/// By hand:
/// - *Lengths.* At each end a slanted 1 mm (legs 0.8 mm along and 0.6 mm across) leads to the line: `dp` has
///   45 - 2 * 0.8 + 2 * 1 = 45.4 mm. `dn` besides leaves its line twice by a triangle of legs 0.4 mm along and 0.3 mm
///   across, whose long side is 0.5 mm, up and down again: 45.4 - 4 * 0.4 + 4 * 0.5 = 45.8 mm. The skew is 0.4 mm. From
///   `tn.a` to `tn.f` it is 4 * 0.5 mm and the 4.2 mm between the triangles: 6.2 mm.
/// - *Impedance.* Hammerstad's formulas give a trace of 0.15 mm 76.6 Ω, and the coupling factor of IPC-2141A,
///   2 Z0 (1 - 0.48 exp(-0.96 s / h)), a pair of them 0.33 mm apart 137 Ω. A trace of 0.3 mm has 91 Ω with 0.2 mm between
///   the halves. Neither knows the solder mask, which takes some percent away.
/// - *Return path.* The slot in the plane from x = -1 mm to x = 1 mm leaves 2 mm of each half without a plane.
const USB: &str = "\
board Main() {
  net gnd is Return
  net dp { rise_time: 0.5ns }
  net dn { rise_time: 0.5ns }
  let usb = DiffPair() { p: dp, n: dn }
  let tg = TestPoint() { p: gnd }
  let jp = TestPoint() { p: usb.p }
  let jn = TestPoint() { p: usb.n }
  let mp = TestPoint() { p: usb.p }
  let mn = TestPoint() { p: usb.n }
}
";

fn usb(tracks: &str, slot: &str, limits: &str) -> Build {
    let head = stackup(60, 20);
    let layout = format!(
        "{head}\
place(tg, at: (-22.5mm, 5mm))
place(jp, at: (-22.5mm, 0.84mm))
place(mp, at: (22.5mm, 0.84mm))
place(jn, at: (-22.5mm, -0.84mm))
place(mn, at: (22.5mm, -0.84mm))
let g = track([tg.p], width: 0.3mm, path: [via(id: \"g\", at: (-20mm, 5mm))])
zone(gnd, on: inner(1), area: rect(58mm, 18mm){slot})
let line = impedance_profile(diff: 90Ω ± 10%, on: [top], reference: gnd, gap: 0.2mm)
{tracks}{limits}"
    );
    build(&format!("{HEAD}{USB}{CONTEXT}"), &layout)
}

fn by_hand(width: &str) -> String {
    format!(
        "\
let tp = track([jp.p, mp.p]{width}, path: [node(id: \"l\", at: (-21.7mm, 0.24mm)), node(id: \"r\", at: (21.7mm, 0.24mm))])
let tn = track([jn.p, mn.p]{width}, path: [
  node(id: \"l\", at: (-21.7mm, -0.24mm)),
  node(id: \"a\", at: (5mm, -0.24mm)), node(id: \"b\", at: (5.4mm, -0.54mm)), node(id: \"c\", at: (5.8mm, -0.24mm)),
  node(id: \"d\", at: (10mm, -0.24mm)), node(id: \"e\", at: (10.4mm, -0.54mm)), node(id: \"f\", at: (10.8mm, -0.24mm)),
  node(id: \"r\", at: (21.7mm, -0.24mm)),
])
profile([tp, tn], to: line)
"
    )
}

const PAIR: &[(&str, &str)] = &[("dp", "dn")];

#[test]
fn a_usb_pair_gets_the_findings_calculated_by_hand() {
    let limits = "\
max_length(usb, 45.6mm)
match_length([usb.p, usb.n], within: 0.3mm)
path_length(tn.a, tn.f, max: 6mm)
";
    let build = usb(
        &by_hand(", width: 0.15mm"),
        " - rect(2mm, 6mm, at: (0mm, 0mm))",
        limits,
    );
    let (laid, lines) = (laid(&build), lines(PAIR));
    assert_eq!(run(&laid, "dp", &lines).length, Nm(45_400_000));
    assert_eq!(run(&laid, "dn", &lines).length, Nm(45_800_000));
    let line = main_line(&laid, "dp", &lines);
    assert_eq!((line.width, line.gap), (Nm(150_000), Some(Nm(330_000))));
    let ohms = line.impedance.expect("a plane").nominal;
    assert!(is_near(ohms, 137.0, 0.1) && ohms < 137.0, "{ohms}");

    let found = found(&build);
    let (impedance, others): (Vec<String>, Vec<String>) =
        found.into_iter().partition(|f| f.starts_with("si.impedance"));
    assert_eq!(impedance.len(), 2, "{impedance:#?}");
    assert_eq!(
        others,
        [
            "si.length: dn runs 45.8mm from pin to pin, more than 45.6mm",
            "si.length: this piece of tn measures 6.2mm",
            "si.return_gap: dn runs 2mm without a plane under or over it",
            "si.return_gap: dp runs 2mm without a plane under or over it",
            "si.skew: dp runs 45.4mm and dn 45.8mm: more than 300µm apart",
        ]
    );
}

#[test]
fn a_usb_pair_with_the_width_of_its_profile_is_clean() {
    let limits = "\
max_length(usb, 45.9mm)
match_length([usb.p, usb.n], within: 0.5mm)
path_length(tn.a, tn.f, max: 6.3mm)
";
    let build = usb(&by_hand(""), "", limits);
    assert_eq!(found(&build), Vec::<String>::new());
    let line = main_line(&laid(&build), "dp", &lines(PAIR));
    assert!(is_near(line.width.0 as f64, 300_000.0, 0.1), "{line:?}");
    assert!(
        is_near(line.impedance.expect("a plane").nominal, 90.0, 0.02),
        "{line:?}"
    );
}

/// Nothing states where `a` and `b` lie: the router cuts its straight run of 45 mm into three equal pieces.
#[test]
fn a_stretch_between_nodes_that_the_router_places_is_measured() {
    let tracks = "\
let tp = track([jp.p, mp.p], width: 0.3mm, path: [auto(), node(id: \"a\"), auto(), node(id: \"b\"), auto()])
let tn = track([jn.p, mn.p], width: 0.3mm)
";
    let of_length = |max: &str| {
        let build = usb(tracks, "", &format!("path_length(tp.a, tp.b, max: {max})\n"));
        let mut found = found(&build);
        found.retain(|f| f.starts_with("si.length"));
        found
    };
    assert_eq!(of_length("14mm"), ["si.length: this piece of tp measures 15mm"]);
    assert_eq!(of_length("15.1mm"), Vec::<String>::new());
}

/// By hand: `tp` turns twice by atan(0.6 / 0.8) = 0.6435. An arc of 1 mm replaces 2 tan(0.6435 / 2) = 0.6667 mm by
/// 0.6435 mm, so the 45.4 mm become 45.3537 mm.
#[test]
fn a_bend_radius_makes_the_corners_of_the_copper_round() {
    let build = usb(&by_hand(", width: 0.15mm"), "", "bend_radius(tp, min: 1mm)\n");
    let length = run(&laid(&build), "dp", &lines(PAIR)).length;
    assert!((length.0 - 45_353_700).abs() < 3_000, "{length:?}");
    let analysis = build.analysis(Checks::All);
    let unmet = analysis
        .diagnostics
        .iter()
        .find(|d| d.code.as_str() == "layout.relation");
    assert!(unmet.is_none(), "{unmet:?}");
    // What an editor shows and moves is the course as it is stated.
    let corner = Point2::new(Nm(-21_700_000), Nm(240_000));
    let board = &build.layout().board;
    assert!(board.untuned.values().any(|course| course.contains(&corner)));
}

#[test]
fn a_profile_gives_routes_and_bundles_their_width() {
    let routed = usb("route([usb.p, usb.n], profile: line)\n", "", "");
    let bundled = usb(
        "let tp = track([jp.p, mp.p])\nlet tn = track([jn.p, mn.p])\nbundle([tp, tn])\nprofile([tp, tn], to: line)\n",
        "",
        "",
    );
    for (name, build) in [("route", &routed), ("bundle", &bundled)] {
        let laid = laid(build);
        for net in ["dp", "dn"] {
            let line = main_line(&laid, net, &lines(PAIR));
            assert!(
                is_near(line.width.0 as f64, 300_000.0, 0.1),
                "{name} {net}: {line:?}"
            );
        }
    }
    let line = main_line(&laid(&bundled), "dp", &lines(PAIR));
    assert_eq!(line.gap, Some(Nm(200_000)), "{line:?}");
}

// ---- a memory bus ------------------------------------------------------------------------------------------------------------

/// A byte lane and a clock like those of a DDR memory, 40 mm from pin to pin, traces of 0.2 mm on L1 over the ground on L2.
///
/// By hand:
/// - *Lengths.* `dqs` runs straight: 40 mm. `dq0` leaves its line by a triangle of legs 0.6 mm and 0.8 mm (long side 1 mm):
///   40 - 1.2 + 2 = 40.8 mm. `dq1` by one twice as big: 40 - 2.4 + 4 = 41.6 mm. `dq2` runs 20 mm of its way on L4; a barrel
///   from the middle of L1 to the middle of L4 is 35 + 2 * 210.4 + 2 * 15.2 + 1065 = 1551.2 µm, so it has 43.1024 mm.
/// - *xSignal.* The clock goes through a 0402 resistor whose pads lie 0.455 mm beside its middle: 2 * 19.545 = 39.09 mm.
/// - *Delay.* Hammerstad's effective permittivity of the trace is 3.07, or 5.85 ps/mm: 234 ps over 40 mm, some percent
///   more under solder mask.
/// - *Crosstalk.* `dq0` lies 3 mm beside `dqs`, 2.8 mm between the copper, but for the 1.2 mm of the triangle: 38.8 mm.
///   `dq1` is 5.8 mm away.
/// - *Return path.* `dq2` goes from L2 to L3 as its reference and back. The ground via at (-10, 13) is 1 mm from the first
///   change, 20 mm from the second.
const LANE: &str = "\
board Main() {
  net gnd is Return
  net dqs { rise_time: 0.3ns }
  net dq0 { rise_time: 0.3ns }
  net dq1 { rise_time: 0.3ns }
  net dq2 { rise_time: 0.3ns }
  net ck
  net ck_far
  let tg = TestPoint() { p: gnd }
  let us = TestPoint() { p: dqs }
  let ms = TestPoint() { p: dqs }
  let u: [TestPoint; 3] = TestPoint() { p: [dq0, dq1, dq2] }
  let m: [TestPoint; 3] = TestPoint() { p: [dq0, dq1, dq2] }
  let uc = TestPoint() { p: ck }
  let mc = TestPoint() { p: ck_far }
  let r = Resistor(value: 33Ω, package: Chip(I0402)) { a: ck, b: ck_far }
}
";
const LANE_LAYOUT: &str = "\
place(tg, at: (-14mm, 16mm))
place(us, at: (-20mm, 0mm))
place(ms, at: (20mm, 0mm))
place(u[0], at: (-20mm, 3mm))
place(m[0], at: (20mm, 3mm))
place(u[1], at: (-20mm, 6mm))
place(m[1], at: (20mm, 6mm))
place(u[2], at: (-20mm, 12mm))
place(m[2], at: (20mm, 12mm))
place(uc, at: (-20mm, -5mm))
place(mc, at: (20mm, -5mm))
place(r, at: (0mm, -5mm))
let g1 = track([tg.p], width: 0.3mm, path: [via(id: \"g\", at: (-10mm, 13mm))])
let z1 = zone(gnd, on: inner(1), area: rect(58mm, 38mm))
let z2 = zone(gnd, on: inner(2), area: rect(58mm, 38mm))
let ts = track([us.p, ms.p], width: 0.2mm, path: [manual])
let t0 = track([u[0].p, m[0].p], width: 0.2mm, path: [
  node(id: \"a\", at: (0mm, 3mm)), node(id: \"b\", at: (0.6mm, 3.8mm)), node(id: \"c\", at: (1.2mm, 3mm)),
])
let t1 = track([u[1].p, m[1].p], width: 0.2mm, path: [
  node(id: \"a\", at: (0mm, 6mm)), node(id: \"b\", at: (1.2mm, 7.6mm)), node(id: \"c\", at: (2.4mm, 6mm)),
])
let t2 = track([u[2].p, m[2].p], width: 0.2mm, path: [
  via(id: \"a\", at: (-10mm, 12mm)), via(id: \"b\", at: (10mm, 12mm), span: (bottom, top)),
])
let k1 = track([uc.p, r.a], width: 0.2mm, path: [manual])
let k2 = track([r.b, mc.p], width: 0.2mm, path: [manual])
let clock = xsignal(\"clock\", from: uc.p, to: mc.p)
";

fn lane(limits: &str) -> Build {
    let layout = format!("{}{LANE_LAYOUT}{limits}", stackup(60, 40));
    build(&format!("{HEAD}{LANE}{CONTEXT}"), &layout)
}

#[test]
fn a_memory_bus_gets_the_findings_calculated_by_hand() {
    let build = lane(
        "\
match_length([dq0, dq1, dq2], within: 1mm, to: dqs)
max_vias(t2, 1)
max_delay(dqs, 200ps)
max_length(clock, 39mm)
max_length(xsignal(\"inline\", from: uc.p, to: mc.p), 38mm)
max_parallel(dqs, length: 30mm, gap: 3mm)
",
    );
    let (laid, lines) = (laid(&build), lines(&[]));
    let length = |net: &str| run(&laid, net, &lines).length;
    assert_eq!(length("dqs"), Nm(40_000_000));
    assert_eq!(length("dq0"), Nm(40_800_000));
    assert_eq!(length("dq1"), Nm(41_600_000));
    assert_eq!(length("dq2"), Nm(43_102_400));
    let delay = run(&laid, "dqs", &lines).delay;
    assert!(is_near(delay.nominal, 234e-12, 0.05), "{delay:?}");
    assert!(delay.low < delay.nominal && delay.nominal < delay.high);

    let found = found(&build);
    let (delays, others): (Vec<String>, Vec<String>) =
        found.into_iter().partition(|f| f.starts_with("si.delay: dqs"));
    assert_eq!(delays.len(), 1, "{delays:#?}");
    assert_eq!(
        others,
        [
            "si.length: clock runs 39.09mm from pin to pin, more than 39mm",
            "si.length: inline runs 39.09mm from pin to pin, more than 38mm",
            "si.parallel: dqs and dq0 run side by side for 38.8mm, more than 30mm",
            "si.return_via: a via of dq2 changes the plane, and nothing joins the two planes within 2mm",
            "si.skew: dq1 runs 41.6mm and dqs 40mm: more than 1mm apart",
            "si.skew: dq2 runs 43.1mm and dqs 40mm: more than 1mm apart",
            "si.vias: vias on the way of t2: 2, more than 1",
        ]
    );
}

#[test]
fn limits_that_the_bus_keeps_give_no_findings() {
    let build = lane(
        "\
match_length([dq0, dq1], within: 1.7mm, to: dqs)
max_vias(t2, 2)
max_delay(dqs, 260ps)
max_length(clock, 39.1mm)
max_parallel(dqs, length: 39mm, gap: 3mm)
let near = max_parallel(dqs, length: 1mm)
",
    );
    // The lonely via stays: nobody has to ask for the return path of a fast net.
    let found = found(&build);
    assert!(
        matches!(&found[..], [one] if one.starts_with("si.return_via")),
        "{found:#?}"
    );
}

/// Two signals of 40 mm, `b` for 38 mm on L2 between the grounds on L1 and L3.
///
/// By hand: a line in laminate has the speed c / sqrt(er), with er between the 4.4 above and the 4.6 below 7.00 to
/// 7.15 ps/mm: 265.9 to 271.9 ps for 38 mm. With 2 mm on L1 (12 ps) and two barrels of 0.2355 mm (3.3 ps) `b` takes 281 to
/// 287 ps, `a` 234 ps and some percent for the solder mask: at least 35 ps apart, though the lengths differ by 0.47 mm only.
#[test]
fn delays_are_matched_across_layers_of_different_speed() {
    let design = "\
board Main() {
  net gnd is Return
  net a { rise_time: 0.3ns }
  net b { rise_time: 0.3ns }
  let tg = TestPoint() { p: gnd }
  let ua = TestPoint() { p: a }
  let ma = TestPoint() { p: a }
  let ub = TestPoint() { p: b }
  let mb = TestPoint() { p: b }
}
";
    let layout = "\
place(tg, at: (-27mm, 0mm))
place(ua, at: (-20mm, 8mm))
place(ma, at: (20mm, 8mm))
place(ub, at: (-20mm, -8mm))
place(mb, at: (20mm, -8mm))
let g1 = track([tg.p], width: 0.3mm, path: [via(id: \"g\", at: (-25mm, 0mm))])
let z1 = zone(gnd, on: inner(1), area: rect(58mm, 20mm, at: (0mm, 9mm)))
let z2 = zone(gnd, on: inner(2), area: rect(58mm, 38mm))
let z3 = zone(gnd, on: top, area: rect(58mm, 21mm, at: (0mm, -8.5mm)))
let ta = track([ua.p, ma.p], width: 0.2mm, path: [manual])
let tb = track([ub.p, mb.p], width: 0.2mm, path: [
  via(id: \"x\", at: (-19mm, -8mm), span: (top, inner(1))), via(id: \"y\", at: (19mm, -8mm), span: (inner(1), top)),
])
match_length([a, b], within: 1mm)
match_delay([a, b], within: 20ps)
";
    let layout = format!("{}{layout}", stackup(60, 40));
    let build = build(&format!("{HEAD}{design}{CONTEXT}"), &layout);
    let (laid, lines) = (laid(&build), lines(&[]));
    let b = run(&laid, "b", &lines);
    assert_eq!((b.length, b.vias), (Nm(40_471_000), 2));
    assert!((281e-12..287e-12).contains(&b.delay.nominal), "{b:?}");
    let skews: Vec<String> = found(&build)
        .into_iter()
        .filter(|f| !f.starts_with("si.return"))
        .collect();
    assert!(
        matches!(&skews[..], [one] if one.starts_with("si.skew: a takes 24")),
        "{skews:#?}"
    );
}

// ---- cost ----------------------------------------------------------------------------------------------------------------------

/// `rows` signals of 40 mm beside each other, 1 mm apart, over one plane.
fn board_of(rows: usize) -> Build {
    let height = rows + 10;
    let mut layout = stackup(60, u32::try_from(height).unwrap());
    let _ = writeln!(layout, "place(tg, at: (-27mm, 0mm))");
    let _ = writeln!(
        layout,
        "let g = track([tg.p], width: 0.3mm, path: [via(id: \"g\", at: (-25mm, 0mm))])"
    );
    let _ = writeln!(layout, "zone(gnd, on: inner(1))");
    for i in 0..rows {
        let y = i as f64 - rows as f64 / 2.0;
        let _ = writeln!(
            layout,
            "place(u[{i}], at: (-20mm, {y:.1}mm))\nplace(m[{i}], at: (20mm, {y:.1}mm))"
        );
        let _ = writeln!(
            layout,
            "let t{i} = track([u[{i}].p, m[{i}].p], width: 0.2mm, path: [manual])"
        );
    }
    let design = format!(
        "board Main() {{\n  net gnd is Return\n  port s: [Net; {rows}]\n  let tg = TestPoint() {{ p: gnd }}\n  \
         let u: [TestPoint; {rows}] = TestPoint() {{ p: s }}\n  let m: [TestPoint; {rows}] = TestPoint() {{ p: s }}\n}}\n"
    );
    build(&format!("{HEAD}{design}{CONTEXT}"), &layout)
}

/// Asks everything about every signal, and says how long that took at best.
fn cost(rows: usize) -> Duration {
    let build = &board_of(rows);
    let lines = lines(&[]);
    let nets: BTreeSet<String> = (0..rows).map(|i| format!("s[{i}]")).collect();
    let mut best = Duration::MAX;
    for _ in 0..5 {
        let start = Instant::now();
        let laid = laid(build);
        for net in &nets {
            assert_eq!(run(&laid, net, &lines).length, Nm(40_000_000));
            assert_eq!(laid.stretches(net, &lines).len(), 1);
        }
        let gaps = SignalMeasure::ReturnGaps {
            nets: nets.clone(),
            margin: Nm(200_000),
        };
        assert_eq!(laid.signal_spots(&gaps, &lines).len(), 0);
        let beside = SignalMeasure::ParallelRuns {
            aggressors: nets.clone(),
            victims: nets.clone(),
            near: Nearness::Distance(Nm(1_000_000)),
            longer: Nm(10_000_000),
            across_layers: false,
        };
        assert_eq!(laid.signal_spots(&beside, &lines).len(), nets.len() - 1);
        best = best.min(start.elapsed());
    }
    best
}

/// Four times the signals may cost four times as much, not sixteen. The bound lies between, for a busy machine.
#[test]
fn the_cost_grows_with_the_board_and_not_with_its_square() {
    // What else runs only ever adds time, and not evenly: the least of each over a few rounds is compared.
    let (mut small, mut large) = (cost(40), cost(160));
    for _ in 0..4 {
        if large < small * 9 {
            return;
        }
        (small, large) = (small.min(cost(40)), large.min(cost(160)));
    }
    assert!(large < small * 9, "{small:?} for 40 signals, {large:?} for 160");
}

/// The slot lies in the middle of one straight segment. By hand: of the 45.4 mm of `dp` the slanted ends have 1 mm each, and
/// the slot takes 2 mm, so 41.4 mm of the 43.4 mm between the ends keep their plane and their impedance.
#[test]
fn a_slot_takes_the_plane_from_its_own_length_only() {
    let tracks = "\
let tp = track([jp.p, mp.p], width: 0.15mm, path: [node(id: \"l\", at: (-21.7mm, 0.24mm)), node(id: \"r\", at: (21.7mm, 0.24mm))])
let tn = track([jn.p, mn.p], width: 0.15mm, path: [node(id: \"l\", at: (-21.7mm, -0.24mm)), node(id: \"r\", at: (21.7mm, -0.24mm))])
";
    let build = usb(tracks, " - rect(2mm, 6mm, at: (0mm, 0mm))", "");
    let all = laid(&build).stretches("dp", &lines(PAIR));
    let coupled = |known: bool| {
        let of = all
            .iter()
            .filter(|s| s.gap.is_some() && s.impedance.is_some() == known);
        of.map(|s| s.length.0).sum::<i64>()
    };
    assert_eq!(
        (coupled(true), coupled(false)),
        (41_400_000, 2_000_000),
        "{all:#?}"
    );
}

// ---- pins on several pads ----------------------------------------------------------------------------------------------------

/// A chip whose pin `x` is on two pads 10 mm apart, between the two test points of its net. A second pin `gnd` on two pads
/// lies below. `joined` says whether the chip joins the pads of a pin inside.
///
/// By hand: from `s` at x = -20 mm to pad 1 at x = -5 mm it is 15 mm, from pad 2 at x = 5 mm to `e` at x = 20 mm again. Around
/// the chip a track goes 5 mm up, 40 mm across and 5 mm down: 50 mm.
fn on_two_pads(joined: bool, tracks: &str) -> Build {
    let design = format!(
        "{HEAD}\
use std::package::{{Package, PadId}}
package Pads() -> [layout, body] {{
  pad(\"1\", shape: circle(d: 1mm), at: (-5mm, 0mm))
  pad(\"2\", shape: circle(d: 1mm), at: (5mm, 0mm))
  pad(\"3\", shape: circle(d: 1mm), at: (-5mm, -5mm))
  pad(\"4\", shape: circle(d: 1mm), at: (5mm, -5mm))
}}
component Chip(
  package: Package = Custom(Pads()), pads: {{Pin: PadId}} = {{x: [1, 2], gnd: [3, 4]}},
  joined: {{Pin: Bool}} = {{x: {joined}, gnd: {joined}}},
) {{
  port x: Net
  port gnd: Net
}}
board Main() {{
  net x
  net gnd is Return
  let chip = Chip() {{ x: x, gnd: gnd }}
  let s = TestPoint() {{ p: x }}
  let e = TestPoint() {{ p: x }}
  let g = TestPoint() {{ p: gnd }}
}}
{CONTEXT}"
    );
    let head = stackup(60, 40);
    let layout = format!(
        "{head}\
place(chip, at: (0mm, 0mm))
place(s, at: (-20mm, 0mm))
place(e, at: (20mm, 0mm))
place(g, at: (10mm, -5mm))
{tracks}"
    );
    build(&design, &layout)
}

const TO_BOTH_PADS: &str = "\
let into = track([s.p, chip.x], width: 0.3mm)
let on = track([e.p, chip.x], width: 0.3mm)
";
const AROUND: &str = "\
let around = track([s.p, e.p], width: 0.3mm, path: [node(id: \"l\", at: (-20mm, 5mm)), node(id: \"r\", at: (20mm, 5mm))])
";

/// The length in micrometres of the net from one pin to another, and whether copper leads all the way.
fn way(build: &Build, from: Option<&str>, to: Option<&str>) -> (i64, bool) {
    let pin = |name: Option<&str>| name.map(|n| zap_model::Path::parse(n).unwrap());
    let leg = Leg {
        net: "x".to_owned(),
        from: pin(from),
        to: pin(to),
    };
    let run = laid(build).run(&Course::Legs(vec![leg]), &lines(&[]));
    ((run.length.0 + 500) / 1000, run.whole)
}

#[test]
fn no_way_leads_through_a_part_that_does_not_join_its_pads() {
    let apart = on_two_pads(false, TO_BOTH_PADS);
    assert_eq!(way(&apart, None, None), (15_000, false));
    assert_eq!(way(&apart, Some("s.p"), Some("chip.x")), (15_000, true));
    assert_eq!(way(&apart, Some("chip.x"), Some("e.p")), (15_000, true));
    assert!(!way(&apart, Some("s.p"), Some("e.p")).1);

    // The part adds nothing to the two pieces: 15 mm + 15 mm.
    let joined = on_two_pads(true, TO_BOTH_PADS);
    assert_eq!(way(&joined, None, None), (30_000, true));
    assert_eq!(way(&joined, Some("s.p"), Some("e.p")), (30_000, true));
}

#[test]
fn copper_around_a_part_is_as_long_as_it_is() {
    let tracks = format!("{TO_BOTH_PADS}{AROUND}");
    // From pad to pad it is 15 mm + 50 mm + 15 mm.
    let apart = on_two_pads(false, &tracks);
    assert_eq!(way(&apart, Some("s.p"), Some("e.p")), (50_000, true));
    assert_eq!(way(&apart, None, None), (80_000, true));

    let joined = on_two_pads(true, &tracks);
    assert_eq!(way(&joined, Some("s.p"), Some("e.p")), (30_000, true));
}

/// Pad 3 has a via 1.5 mm beside it. The via 1.5 mm beside pad 4 is that of the test point: near, of the same net, and no copper
/// leads from the pad to it.
#[test]
fn each_pad_that_copper_does_not_join_needs_its_vias() {
    let vias = "\
let at3 = track([chip.gnd], width: 0.3mm, path: [via(id: \"a\", at: (-6.5mm, -5mm))])
let at4 = track([g.p], width: 0.3mm, path: [via(id: \"b\", at: (6.5mm, -5mm))])
zone(gnd, on: inner(1), area: rect(58mm, 38mm))
supply_vias(chip.gnd, count: 1, within: 2mm)
";
    let few = found(&on_two_pads(false, vias));
    assert_eq!(few.len(), 1, "{few:#?}");
    assert!(few[0].starts_with("pdn.vias"), "{few:#?}");
    assert_eq!(found(&on_two_pads(true, vias)), Vec::<String>::new());

    let led = format!("{vias}let to4 = track([g.p, chip.gnd], width: 0.3mm)\n");
    assert_eq!(found(&on_two_pads(false, &led)), Vec::<String>::new());
}
