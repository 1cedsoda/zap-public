// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Direct current through the copper of boards that are laid out (spec section 12.8), against values calculated by hand and
//! against [`squares`], plain finite differences over a grid that shares nothing with the code under test.
//!
//! Outside the boards have 35 µm of copper: a square of it has 1.724e-8 / 35e-6 = 492.6 µΩ, inside 15.2 µm and 1134 µΩ.

use std::sync::Arc;

use zap_base::diag::Severity;
use zap_base::num::Nm;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_geom::board::current::{Conductor, ConductorKind, Currents, Draw, NetDrop, NetFlow};
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_model::Path;
use zap_rules::drc::Violation;
use zap_rules::drc::measure::Laid;

const SQUARE: f64 = 1.724e-8 / 35e-6;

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

/// `parts` test points with a round pad of 0.6 mm on the net `v`, and a layout of 60 by 40 mm.
fn points(parts: &str, layout: &str) -> Build {
    let mut design = String::from(
        "use std::units::*\nuse std::electrical::*\nuse std::fab::JlcpcbStandard4L\nuse std::passive::TestPoint\n\
         board Main() {\n  net v is Supply\n",
    );
    for part in parts.split(' ') {
        design += &format!("  let {part} = TestPoint() {{ p: v }}\n");
    }
    design += "}\ncontext Default {\n  root: Main()\n  target: JlcpcbStandard4L\n}\n";
    let head = "use std::layers::*\nboard_outline(rect(60mm, 40mm))\nstackup_region(Jlc04161H_7628, area: rect(60mm, 40mm))\n";
    build(&design, &format!("{head}{layout}"))
}

fn pin(part: &str) -> Path {
    Path::parse(&format!("{part}.p")).unwrap()
}

/// 5 A from the point `a` to the point `b`.
fn five_amperes(build: &Build) -> Arc<NetDrop> {
    flow(build, &[("b", 5_000_000)])
}

fn flow(build: &Build, draws: &[(&str, i64)]) -> Arc<NetDrop> {
    let e = build.elaborated();
    let laid = Laid::new(
        &e.design,
        &build.layout().board,
        &e.layout,
        &build.setup().footprints,
    );
    let draws = draws.iter().map(|(part, ua)| Draw {
        pin: pin(part),
        ua: *ua,
    });
    let drop = laid.flow(&NetFlow {
        net: "v".to_owned(),
        sources: vec![pin("a")],
        cases: vec![draws.collect()],
    });
    assert!(drop.solved);
    drop
}

fn volts(drop: &NetDrop, part: &str) -> f64 {
    let of = drop.pins.iter().find(|p| p.pin == pin(part)).expect("the pin");
    of.nv.expect("copper leads there") as f64 * 1e-9
}

fn of_kind(drop: &NetDrop, kind: ConductorKind) -> Vec<&Conductor> {
    drop.conductors.iter().filter(|c| c.kind == kind).collect()
}

fn amperes(c: &Conductor) -> f64 {
    c.ua as f64 * 1e-6
}

#[track_caller]
fn near(value: f64, expected: f64, share: f64) {
    assert!(
        (value / expected - 1.0).abs() <= share,
        "{value} is not {expected} within {share}"
    );
}

/// The resistance of a sheet between two discs in squares: five points on a grid of `h` millimetres, solved by plain
/// conjugate gradients.
fn squares(size: (f64, f64), h: f64, copper: impl Fn(f64, f64) -> bool, a: [f64; 3], b: [f64; 3]) -> f64 {
    let (nx, ny) = ((size.0 / h).round() as usize, (size.1 / h).round() as usize);
    let at = |i: usize, n: usize| (i as f64 + 0.5 - n as f64 / 2.0) * h;
    let within = |[x, y, r]: [f64; 3], p: (f64, f64)| (p.0 - x).hypot(p.1 - y) <= r;
    let place = |i: usize, j: usize| (at(i, nx), at(j, ny));
    let mut kind = vec![0_u8; nx * ny];
    let mut u = vec![0.0; nx * ny];
    for j in 0..ny {
        for i in 0..nx {
            let p = place(i, j);
            kind[j * nx + i] = if within(a, p) {
                2
            } else if within(b, p) {
                3
            } else {
                u8::from(copper(p.0, p.1))
            };
            u[j * nx + i] = if within(b, p) { 1.0 } else { 0.0 };
        }
    }
    // The free points, each with the copper beside it.
    let beside = |k: usize| {
        let (i, j) = (k % nx, k / nx);
        let all = [
            (i > 0).then(|| k - 1),
            (i + 1 < nx).then_some(k + 1),
            (j > 0).then(|| k - nx),
            (j + 1 < ny).then_some(k + nx),
        ];
        let copper: Vec<usize> = all.into_iter().flatten().filter(|n| kind[*n] != 0).collect();
        copper
    };
    let free: Vec<(usize, Vec<usize>)> = (0..nx * ny)
        .filter(|k| kind[*k] == 1)
        .map(|k| (k, beside(k)))
        .collect();
    let flow = |u: &[f64], out: &mut [f64]| {
        for (k, beside) in &free {
            let mut sum = beside.len() as f64 * u[*k];
            for n in beside {
                sum -= u[*n];
            }
            out[*k] = sum;
        }
    };
    let dot = |a: &[f64], b: &[f64]| free.iter().map(|(k, _)| a[*k] * b[*k]).sum::<f64>();
    let mut image = vec![0.0; nx * ny];
    flow(&u, &mut image);
    let mut rest: Vec<f64> = image.iter().map(|x| -x).collect();
    let mut along = rest.clone();
    let mut size_of = dot(&rest, &rest);
    while size_of > 1e-12 {
        flow(&along, &mut image);
        let step = size_of / dot(&along, &image);
        for (k, _) in &free {
            u[*k] += step * along[*k];
            rest[*k] -= step * image[*k];
        }
        let next = dot(&rest, &rest);
        for (k, _) in &free {
            along[*k] = rest[*k] + next / size_of * along[*k];
        }
        size_of = next;
    }
    let at_a = (0..nx * ny).filter(|k| kind[*k] == 2);
    let current: f64 = at_a
        .flat_map(beside)
        .filter(|n| kind[*n] == 1)
        .map(|n| u[n])
        .sum();
    1.0 / current
}

/// By hand: 30 mm of a 2 mm wide track are 15 squares, 7.39 mΩ, and 5 A lose 36.9 mV in them. The pads reach 0.3 mm into
/// the track at each end. 5 A over 2 mm by 35 µm are 71.4 A/mm². The section is 108.5 square mils; the equation of
/// IPC-2221 makes that (5 / (0.048 * 108.5^0.725))^(1 / 0.44) = 16.8 K.
#[test]
fn a_track_loses_what_its_squares_say() {
    let build = points(
        "a b",
        "place(a, at: (-15.3mm, 0mm))\nplace(b, at: (15.3mm, 0mm))\n\
         let t = track([a.p, b.p], width: 2mm, path: [manual])\n",
    );
    let drop = five_amperes(&build);
    let pad = drop.pins[0].at;
    assert_eq!(pad.max.x.0 - pad.min.x.0, 600_000);
    near(volts(&drop, "b"), 5.0 * 15.0 * SQUARE, 0.005);
    near(volts(&drop, "b"), 0.0369, 0.005);
    let [track] = of_kind(&drop, ConductorKind::Track)[..] else {
        panic!("{drop:?}")
    };
    near(track.density as f64 * 1e-3, 71.4, 0.005);
    near(track.rise_mk as f64 * 1e-3, 16.8, 0.02);
    assert_eq!((track.width, track.ua), (Nm(2_000_000), 5_000_000));
}

/// Two tracks beside each other share the current by their widths, wherever they meet; a stub carries none.
#[test]
fn tracks_share_a_current_and_a_stub_has_none() {
    let build = points(
        "a b",
        "place(a, at: (-15mm, 0mm))\nplace(b, at: (15mm, 0mm))\n\
         let t = track([a.p, b.p], width: 0.6mm, path: [node(id: \"l\", at: (-15mm, 5mm)), node(id: \"r\", at: (15mm, 5mm))])\n\
         let s = track([a.p, b.p], width: 0.3mm, path: [node(id: \"l\", at: (-15mm, -5mm)), node(id: \"r\", at: (15mm, -5mm))])\n\
         let e = track([a.p], width: 0.3mm, path: [node(id: \"l\", at: (-25mm, 0mm))])\n",
    );
    let drop = five_amperes(&build);
    let tracks = of_kind(&drop, ConductorKind::Track);
    let of = |y: i64, width: i64| {
        let found = tracks.iter().filter(|c| {
            c.width == Nm(width) && c.at.min.y.0.signum() == y.signum() || c.at.max.y.0.signum() == 0
        });
        found.map(|c| amperes(c)).fold(0.0, f64::max)
    };
    near(of(1, 600_000), 5.0 * 2.0 / 3.0, 0.002);
    near(of(-1, 300_000), 5.0 / 3.0, 0.002);
}

/// Two areas of 8 mm by 8 mm joined by a strip 1 mm wide and 5 mm long. The strip carries everything: 142.9 A/mm² and
/// at least 5 squares.
#[test]
fn a_neck_of_an_area_is_found_with_its_width() {
    let build = points(
        "a b",
        "place(a, at: (-6.5mm, 0mm))\nplace(b, at: (6.5mm, 0mm))\n\
         copper(v, on: top, shape: rect(8mm, 8mm, at: (-6.5mm, 0mm)) + rect(8mm, 8mm, at: (6.5mm, 0mm)) + rect(6mm, 1mm))\n",
    );
    let drop = five_amperes(&build);
    let neck = of_kind(&drop, ConductorKind::Neck);
    let strip = neck
        .iter()
        .find(|c| c.at.max.x.0.abs() < 2_500_000)
        .expect("the strip");
    near(strip.width.0 as f64, 1e6, 0.06);
    near(amperes(strip), 5.0, 0.001);
    near(strip.density as f64 * 1e-3, 142.9, 0.06);
    let copper = |x: f64, y: f64| {
        (2.5..=10.5).contains(&x.abs()) && y.abs() <= 4.0 || x.abs() <= 2.5 && y.abs() <= 0.5
    };
    let by_grid = squares((22.0, 9.0), 0.1, copper, [-6.5, 0.0, 0.3], [6.5, 0.0, 0.3]);
    near(volts(&drop, "b"), 5.0 * by_grid * SQUARE, 0.04);
    assert!(volts(&drop, "b") > 5.0 * 5.0 * SQUARE);
}

/// A strip of 0.4 mm at an angle: where its copper steps from one cell of the raster to the next, a single pixel may join
/// the two, and the current runs along the cut. That is no neck of 10 µm (`pdn.current` once said so at the corner of a
/// pour).
#[test]
fn a_slanted_strip_is_as_wide_as_it_is() {
    for angle in [5, 20, 45, 63, 88] {
        let build = points(
            "a b",
            &format!(
                "place(a, at: rotate((-5mm, 0mm), by: {angle}deg))\nplace(b, at: rotate((5mm, 0mm), by: {angle}deg))\n\
                 copper(v, on: top, shape: rotate(rect(10mm, 0.4mm), by: {angle}deg))\n"
            ),
        );
        let drop = flow(&build, &[("b", 1_000_000)]);
        let warmest = &drop.conductors[0];
        // The raster knows a width to a pixel of 50 µm at each side.
        assert!(warmest.width.0 >= 300_000, "{angle}: {warmest:?}");
        let necks = of_kind(&drop, ConductorKind::Neck);
        assert!(
            necks.iter().any(|c| (amperes(c) - 1.0).abs() < 0.02),
            "{angle}: {necks:?}"
        );
    }
}

/// Two areas of 8 mm by 8 mm joined by 0.3 mm of copper. Over 3 mm that is a conductor of this width. Over 0.1 mm the
/// areas at its ends take the heat.
#[test]
fn a_short_neck_is_cooled_by_the_copper_at_its_ends() {
    let warmest = |long: f64| {
        let at = 4.0 + long / 2.0;
        let build = points(
            "a b",
            &format!(
                "place(a, at: (-{at}mm, 0mm))\nplace(b, at: ({at}mm, 0mm))\n\
                 copper(v, on: top, shape: rect(8mm, 8mm, at: (-{at}mm, 0mm)) + rect(8mm, 8mm, at: ({at}mm, 0mm)) \
                 + rect({}mm, 0.3mm))\n",
                long + 1.0
            ),
        );
        let drop = flow(&build, &[("b", 1_000_000)]);
        let of = |c: &&Conductor| c.at.max.x.0.abs() < 1_500_000 && c.at.max.y.0.abs() < 500_000;
        let neck = of_kind(&drop, ConductorKind::Neck).into_iter().find(of).cloned();
        let neck = neck.expect("the neck");
        (neck.width.0 as f64, neck.rise_mk as f64)
    };
    let (long, short) = (warmest(3.0), warmest(0.1));
    near(long.0, 0.3e6, 0.1);
    assert!(short.1 < long.1 / 2.0, "{short:?} {long:?}");
}
/// A slot of 1 mm makes the current go around its end: 15 mm by 10 mm, cut from the lower edge to 2.5 mm below the upper.
#[test]
fn a_slot_in_a_plane_makes_the_way_longer() {
    let whole = "place(a, at: (-5mm, -2.5mm))\nplace(b, at: (5mm, -2.5mm))\ncopper(v, on: top, shape: rect(15mm, 10mm)";
    let (a, b) = ([-5.0, -2.5, 0.3], [5.0, -2.5, 0.3]);
    let within = |x: f64, y: f64| x.abs() <= 7.5 && y.abs() <= 5.0;
    let open = five_amperes(&points("a b", &format!("{whole})\n")));
    near(
        volts(&open, "b"),
        5.0 * squares((16.0, 11.0), 0.1, within, a, b) * SQUARE,
        0.04,
    );
    let slotted = five_amperes(&points(
        "a b",
        &format!("{whole} - rect(1mm, 7.5mm, at: (0mm, -1.25mm)))\n"),
    ));
    let cut = |x: f64, y: f64| within(x, y) && !(x.abs() <= 0.5 && y <= 2.5);
    near(
        volts(&slotted, "b"),
        5.0 * squares((16.0, 11.0), 0.1, cut, a, b) * SQUARE,
        0.04,
    );
    assert!(volts(&slotted, "b") > 1.3 * volts(&open, "b"));
}

/// One via of 0.3 mm in a 3 mm track (finding F16). By hand: the barrel has a section of π * 0.32 mm * 20 µm = 0.0201 mm²
/// and is 1.55 mm long, 1.33 mΩ, so 5 A lose 6.6 mV in it and have a density of 249 A/mm².
#[test]
fn one_via_carries_the_whole_track() {
    let build = points(
        "a b",
        "place(a, at: (-10.5mm, 0mm))\nplace(b, at: (10.5mm, 0mm), side: bottom)\n\
         let t = track([a.p, b.p], width: 3mm, path: [via(id: \"x\", at: (0mm, 0mm), drill: 0.3mm, diameter: 0.6mm)])\n",
    );
    let drop = five_amperes(&build);
    let [via] = of_kind(&drop, ConductorKind::Via)[..] else {
        panic!("{drop:?}")
    };
    near(amperes(via), 5.0, 1e-6);
    near(via.density as f64 * 1e-3, 248.7, 0.01);
    assert!(via.rise_mk > 100_000, "{via:?}");
    // Between the pads and the ring of the via there are twice 9.7 mm of track.
    let by_hand = 5.0 * (2.0 * 9.7 / 3.0 * SQUARE + 1.33e-3);
    near(volts(&drop, "b"), by_hand, 0.03);
}

/// Four vias at the corners of a square between two areas, with the points far away along the middle: they share alike
/// in pairs, and together they carry everything.
#[test]
fn an_array_of_vias_shares_a_current() {
    let vias = [(-1, -1), (-1, 1), (1, 1), (1, -1)].map(|(x, y)| {
        let id = format!("v{}{}", x + 1, y + 1);
        format!("via(id: \"{id}\", at: ({x}mm, {y}mm), drill: 0.3mm, diameter: 0.6mm)")
    });
    let layout = format!(
        "place(a, at: (-15mm, 0mm))\nplace(b, at: (15mm, 0mm), side: bottom)\n\
         copper(v, on: top, shape: rect(20mm, 6mm, at: (-8mm, 0mm)))\ncopper(v, on: bottom, shape: rect(20mm, 6mm, at: (8mm, 0mm)))\nlet t = track([a.p], width: 0.3mm, path: [{}])\n",
        vias.join(", ")
    );
    let drop = five_amperes(&points("a b", &layout));
    let vias = of_kind(&drop, ConductorKind::Via);
    assert_eq!(vias.len(), 4);
    near(vias.iter().map(|v| amperes(v)).sum(), 5.0, 0.001);
    let mut shares: Vec<f64> = vias.iter().map(|v| amperes(v)).collect();
    shares.sort_by(f64::total_cmp);
    near(shares[0], shares[1], 0.03);
    near(shares[2], shares[3], 0.03);
    assert!(shares[0] > 1.0 && shares[3] < 1.5, "{shares:?}");
}

/// Copper that ends before the pad leads nowhere: that is said, not taken for no drop.
#[test]
fn a_pin_without_copper_has_no_drop() {
    let build = points("a b", "place(a, at: (-15mm, 0mm))\nplace(b, at: (15mm, 0mm))\n");
    let drop = five_amperes(&build);
    assert_eq!(drop.pins[0].nv, None);
}

/// The same board gives the same answer to the last digit.
#[test]
fn answers_repeat() {
    let layout = "place(a, at: (-12mm, 3mm))\nplace(b, at: (12mm, -4mm))\nplace(c, at: (2mm, 9mm))\nzone(v, on: top, area: rect(50mm, 30mm))\n";
    let (one, two) = (points("a b c", layout), points("a b c", layout));
    let draws = [("b", 2_000_000), ("c", 700_000)];
    let drop = flow(&one, &draws);
    assert_eq!(drop, flow(&two, &draws));
    assert!(volts(&drop, "b") > volts(&drop, "c") && volts(&drop, "c") > 0.0);
    assert!(drop.patches.len() > 1_000);
}

// ---- the rules ----------------------------------------------------------------------------------------------------------

/// What the rules of currents find on a board that breaks no other rule, as code, severity and message in order.
fn found(build: &Build) -> Vec<String> {
    let drc = build.drc().expect("a target");
    let is_ours = |v: &&Violation| v.code.as_str().starts_with("pdn.");
    let broken = drc
        .violations
        .iter()
        .filter(|v| v.severity == Severity::Error && !is_ours(v));
    let broken: Vec<&String> = broken.map(|v| &v.message).collect();
    assert!(broken.is_empty(), "the board itself breaks rules: {broken:#?}");
    let ours = drc.violations.iter().filter(is_ours);
    let mut out: Vec<String> = ours
        .map(|v| format!("{}: {}", v.code.as_str(), v.message.replace('`', "")))
        .collect();
    out.sort();
    out
}

const RULES: &str = "\
use std::units::*
use std::electrical::*
use std::model::*
use std::connector::PinHeader
use std::active::LdoPart
use std::passive::*
use std::package::chip::*
component Load(amperes: Current) {
  port vcc: Net
  port gnd: Net
  require(vcc, current: <= amperes)
}
/// Makes the supply of its core itself.
component Chip() {
  port vcc: Net is SupplyIn
  port gnd: Net is Return
  port out: Net
  port dvdd: Net
  port io: Net
  port test: Net
  provide(out, voltage: 1.1V, current: <= 100mA)
  require(dvdd, current: <= 50mA)
}
component Silent() {
  port vcc: Net is SupplyIn
  port gnd: Net is Return
}
";

fn board(design: &str, size: &str, layout: &str) -> Build {
    let context = "context Default {\n  root: Main()\n}\n";
    let layout = format!("use std::si::*\nuse std::layers::*\nboard_outline(rect({size}))\n{layout}");
    build(&format!("{RULES}board Main() {{\n{design}}}\n{context}"), &layout)
}

/// Finding F16 of the twelve boards. The via takes 0.80 A for 10 K, and 5 / 0.8 = 6.3; the track of 3 mm takes 5.3 A.
#[test]
fn five_amperes_through_one_via_are_found() {
    let design = |net: &str| {
        format!(
            "  net vin is Supply {net}\n  let j = PinHeader(n: 1, i_rated: 10A) {{ pin: [vin] }}\n  let load = TestPoint() {{ p: vin }}\n"
        )
    };
    let layout = "\
place(j, at: (-20mm, 0mm))
place(load, at: (20mm, 0mm), side: bottom)
let t = track([j.pin[0], load.p], width: 3mm, path: [via(id: \"a\", at: (0mm, 0mm), drill: 0.3mm, diameter: 0.6mm)])
";
    let stated = board(&design("{ current: 5A }"), "50mm, 30mm", layout);
    let found_there = found(&stated);
    assert_eq!(
        found_there,
        ["pdn.current: one via of vin carries 5A, more than the 800mA that make it 10K warmer"]
    );
    let hint = stated
        .drc()
        .unwrap()
        .violations
        .iter()
        .filter(|v| v.code.as_str() == "pdn.current")
        .find_map(|v| v.hint.clone());
    assert_eq!(
        hint.as_deref(),
        Some("7 such vias side by side carry it; too warm on this net: 1")
    );
    let silent = board(&design(""), "50mm, 30mm", layout);
    assert_eq!(
        found(&silent),
        ["pdn.unstated: nobody states the current of vin; pins that say nothing: 1, such as load.p"]
    );
}

/// By hand: 80 mm of 0.4 mm lose 200 * 492.6 µΩ * 1 A = 98.5 mV.
#[test]
fn a_long_thin_rail_loses_too_much() {
    let build = board(
        "  net v3 is Supply\n  net gnd is Return\n  let j = PinHeader(n: 2, i_rated: 10A) { pin: [v3, gnd] }\n  \
         let load = Load(amperes: 1A) { vcc: v3, gnd: gnd }\n",
        "100mm, 30mm",
        "place(j, at: (-42mm, 0mm))\nplace(load, at: (40mm, 0mm), rot: 180deg)\n\
         let t = track([j.pin[0], load.vcc], width: 0.4mm, path: [manual])\nzone(gnd, on: bottom)\nzone(gnd, on: top)\n\
         max_drop(v3, max: 50mV)\n",
    );
    let found = found(&build);
    let [one] = &found[..] else { panic!("{found:#?}") };
    let drop = one
        .strip_prefix("pdn.drop: v3 loses ")
        .and_then(|r| r.split("mV").next());
    near(drop.and_then(|d| d.parse().ok()).expect("a drop"), 98.5, 0.03);
}

/// What a regulator gives it takes, and what is behind a bead or a diode goes through the net before it: the input carries
/// the 700 mA of the load and the 1 mA of the regulator, although only the load states anything.
#[test]
fn currents_add_up_towards_the_connector() {
    let build = board(
        "  net vin is Supply\n  net vf\n  net v3 is Supply\n  net gnd is Return\n  \
         let j = PinHeader(n: 2, i_rated: 10A) { pin: [vin, gnd] }\n  \
         let fb = Ferrite() { a: vin, b: vf }\n  \
         let u = LdoPart(v_out: 3.3V, i_out_max: 1A, v_in_max: 6V, v_dropout: 300mV, i_q: 1mA) { vin: vf, vout: v3, gnd: gnd, en: vf }\n  \
         let load = Load(amperes: 700mA) { vcc: v3, gnd: gnd }\n",
        "60mm, 60mm",
        "",
    );
    let rails = build.rails();
    let of = |name: &str| {
        let rail = rails.iter().find(|r| r.flow.net == name).expect("a rail");
        assert!(rail.unstated.is_empty(), "{rail:?}");
        rail
    };
    assert_eq!(of("v3").total_ua, Some(700_000));
    assert_eq!(of("vf").total_ua, Some(701_000));
    assert_eq!(of("vin").total_ua, Some(701_000));
    let sources = |name: &str| {
        of(name)
            .flow
            .sources
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(sources("v3"), ["u.vout"]);
    assert_eq!(sources("vf"), ["fb.b"]);
    assert_eq!(sources("vin"), ["j.pin[0]"]);
    // The load's current goes back to the connector, not to the regulator.
    assert_eq!(sources("gnd"), ["j.pin[1]"]);
    assert_eq!(of("gnd").total_ua, Some(701_000));
}

/// Of two parts one says nothing. The source delivers 300 mA at most, so either the whole rest goes to that part, or nobody
/// knows where no source states a limit.
#[test]
fn a_silent_pin_gets_what_the_source_leaves_or_is_told() {
    let parts = "  net gnd is Return\n  let load = Load(amperes: 100mA) { vcc: v, gnd: gnd }\n  let s = Silent() { vcc: v, gnd: gnd }\n";
    let limited = board(
        &format!(
            "  net v is Supply\n{parts}  net vin is Supply {{ current: 1A }}\n  let j = PinHeader(n: 2, i_rated: 10A) {{ pin: [vin, gnd] }}\n  \
             let u = LdoPart(v_out: 3.3V, i_out_max: 300mA, v_in_max: 6V, v_dropout: 300mV, i_q: 1mA) {{ vin: vin, vout: v, gnd: gnd, en: vin }}\n"
        ),
        "60mm, 60mm",
        "",
    );
    let rail = limited
        .rails()
        .iter()
        .find(|r| r.flow.net == "v")
        .expect("a rail");
    let [case] = &rail.flow.cases[..] else {
        panic!("{rail:?}")
    };
    let of = |pin: &str| case.iter().find(|d| d.pin.to_string() == pin).map(|d| d.ua);
    assert_eq!((of("load.vcc"), of("s.vcc")), (Some(100_000), Some(200_000)));
    // It comes back the way it went, with what the regulator takes itself.
    let back = limited
        .rails()
        .iter()
        .find(|r| r.flow.net == "gnd")
        .expect("a rail");
    assert_eq!(back.total_ua, Some(301_000));
    let of = |pin: &str| {
        back.flow.cases[0]
            .iter()
            .find(|d| d.pin.to_string() == pin)
            .map(|d| d.ua)
    };
    assert_eq!((of("load.gnd"), of("s.gnd")), (Some(100_000), Some(200_000)));
    let open = board(
        &format!("  net v is Supply\n{parts}  let j = PinHeader(n: 2, i_rated: 10A) {{ pin: [v, gnd] }}\n"),
        "60mm, 60mm",
        "",
    );
    let rail = open.rails().iter().find(|r| r.flow.net == "v").expect("a rail");
    assert_eq!((rail.total_ua, rail.unstated.len()), (None, 1));
}

/// What a regulator could deliver does not run through the pull-up of a signal, and a part that makes a supply of another
/// one is no place where current begins.
#[test]
fn a_limit_ends_at_a_pull_up_and_at_a_part_with_a_supply_of_its_own() {
    let build = board(
        "  net vin is Supply { current: 1A }\n  net v is Supply\n  net core is Supply\n  net line\n  net gnd is Return\n  \
         let j = PinHeader(n: 2, i_rated: 10A) { pin: [vin, gnd] }\n  \
         let u = LdoPart(v_out: 3.3V, i_out_max: 300mA, v_in_max: 6V, v_dropout: 300mV, i_q: 1mA) { vin: vin, vout: v, gnd: gnd, en: vin }\n  \
         let r = Resistor(value: 4.7kΩ) { a: v, b: line }\n  \
         let m = Chip() { vcc: v, gnd: gnd, out: core, dvdd: core, io: line, test: gnd }\n",
        "60mm, 60mm",
        "",
    );
    let of = |name: &str| build.rails().iter().find(|r| r.flow.net == name);
    assert!(of("line").is_none(), "{:?}", of("line"));
    assert_eq!(of("v").and_then(|r| r.total_ua), Some(300_000));
    let back = of("gnd").expect("a rail");
    let sources: Vec<String> = back.flow.sources.iter().map(ToString::to_string).collect();
    assert_eq!(sources, ["j.pin[1]"]);
    assert_eq!(back.total_ua, Some(301_000));
    let pins: Vec<String> = back.flow.cases[0].iter().map(|d| d.pin.to_string()).collect();
    assert_eq!(
        pins,
        ["u.gnd", "m.gnd"],
        "an input tied to ground takes nothing back"
    );
}

/// The router changes the layer with as many vias as the stated current needs, side by side, and nothing is found.
#[test]
fn the_router_lays_vias_for_the_stated_current() {
    let routed = |current: &str| {
        board(
            &format!(
                "  net v is Supply {current}\n  let a = TestPoint() {{ p: v }}\n  let b = TestPoint() {{ p: v }}\n"
            ),
            "50mm, 30mm",
            "place(a, at: (-15mm, 0mm))\nplace(b, at: (15mm, 0mm), side: bottom)\nroute(v)\n",
        )
    };
    let five = routed("{ current: 5A }");
    let vias = &five.layout().board.vias;
    let needed = zap_geom::board::current::vias_for(5.0, vias[0].drill, 10.0);
    assert!(needed > 5, "{needed}");
    assert_eq!(vias.len(), needed);
    assert_eq!(found(&five), Vec::<String>::new());
    let carried = five.currents().expect("rules ran");
    let drop = carried.nets[0].drop.as_ref().expect("a stated current");
    near(
        of_kind(drop, ConductorKind::Via).iter().map(|v| amperes(v)).sum(),
        5.0,
        1e-3,
    );
    assert_eq!(routed("{ current: 500mA }").layout().board.vias.len(), 1);
}
