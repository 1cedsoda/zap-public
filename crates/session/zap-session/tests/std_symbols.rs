//! The symbols of std on a sheet against `recorded/symbols.*.txt`: every kind, however it lies, under every name a pin
//! may have.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;
use std::fmt::Debug;
use std::sync::Arc;

use zap_base::diag::Severity;
use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World as _};
use zap_build::{Build, BuildOptions};
use zap_geom::schematic::{DesignNets, Metrics, Xy};
use zap_lang::check;
use zap_lang::facts::{self, Lowered};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::{design, world::World};
use zap_model::Path;
use zap_model::schematic::{Fixed, Glyph, Options, Side, SymbolKind};
use zap_protocol::ViewKey;
use zap_scene::schematic::{Schematic, draw_sheet, layers};
use zap_scene::{Fill, Item, LayerId, Shape};
use zap_session::editor::views::scene_of;
use zap_session::schematic::Realizer;
use zap_solvers::schematic::lay_out;
use zap_test::Recorded;

/// What a stroke leaves on the sheet, whichever way it is written.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Mark {
    Line {
        points: Vec<Xy>,
        width: i64,
    },
    Edge {
        points: Vec<Xy>,
        width: i64,
    },
    Area {
        points: Vec<Xy>,
    },
    Ring {
        center: Xy,
        radius: i64,
        width: i64,
    },
    Disc {
        center: Xy,
        radius: i64,
    },
    /// A box with round corners: its extent and the ends of its straight top and left edges.
    Rounded {
        min: Xy,
        max: Xy,
        top: Xy,
        left: Xy,
        width: Option<i64>,
    },
}

fn xy(p: Point2) -> Xy {
    (p.x.0, p.y.0)
}

fn path(mut points: Vec<Xy>, width: i64) -> Mark {
    points.dedup();
    let back: Vec<Xy> = points.iter().rev().copied().collect();
    Mark::Line {
        points: points.min(back),
        width,
    }
}

/// A closed line (with a width) or an area (without), from its least point on, counter-clockwise.
fn ring(mut points: Vec<Xy>, width: Option<i64>) -> Mark {
    points.dedup();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let xs = || points.iter().map(|p| p.0);
    let ys = || points.iter().map(|p| p.1);
    let min = (xs().min().unwrap(), ys().min().unwrap());
    let max = (xs().max().unwrap(), ys().max().unwrap());
    if points.len() > 8 {
        let top = points.iter().filter(|p| p.1 == max.1).map(|p| p.0);
        let left = points.iter().filter(|p| p.0 == min.0).map(|p| p.1);
        return Mark::Rounded {
            min,
            max,
            top: (top.clone().min().unwrap(), top.max().unwrap()),
            left: (left.clone().min().unwrap(), left.max().unwrap()),
            width,
        };
    }
    let next = |i: usize| points[(i + 1) % points.len()];
    let twice: i128 = (0..points.len())
        .map(|i| {
            i128::from(points[i].0) * i128::from(next(i).1) - i128::from(next(i).0) * i128::from(points[i].1)
        })
        .sum();
    if twice < 0 {
        points.reverse();
    }
    let least = (0..points.len()).min_by_key(|i| points[*i]).unwrap();
    points.rotate_left(least);
    match width {
        Some(width) => Mark::Edge { points, width },
        None => Mark::Area { points },
    }
}

fn painted(item: &Item) -> Mark {
    let points = |of: &[Point2]| of.iter().copied().map(xy).collect::<Vec<_>>();
    let width = match item.style.fill {
        Fill::Outline { width } => Some(width.0),
        _ => None,
    };
    match &item.shape {
        Shape::Polyline(l) if l.closed => ring(points(&l.points), Some(l.width.0)),
        Shape::Polyline(l) => path(points(&l.points), l.width.0),
        Shape::Polygon(p) => ring(points(&p.outer), width),
        Shape::Circle(c) => {
            let (center, radius) = (xy(c.center), c.radius.0);
            match width {
                Some(width) => Mark::Ring {
                    center,
                    radius,
                    width,
                },
                None => Mark::Disc { center, radius },
            }
        }
        other => panic!("{other:?}"),
    }
}

fn lowered(text: &str) -> Lowered {
    let files = MemoryWorld::builder().file("main.zap".to_owned(), text.to_owned());
    let world = ProjectWorld::new(files.build().expect("a world"), embedded());
    let main = VPath::new("main.zap").expect("a path");
    let root = world.resolve(&Root::Project, &main).expect("a file");
    let checked = check(&world, root, &ProjectLinks::default());
    let w = World::new(&checked);
    let design = design::build(&w).expect("a design");
    let lowered = facts::lower(&w, &design, &zap_geom::footprint::Options::default(), None);
    let found = checked.diagnostics.iter().chain(&lowered.diagnostics);
    let found: Vec<String> = found
        .filter(|d| d.severity == Severity::Error)
        .map(|d| format!("{} {}", d.code.as_str(), d.message))
        .collect();
    assert!(found.is_empty(), "{text}\n{}", found.join("\n"));
    lowered
}

fn sheet(of: &Lowered, options: &Options) -> Schematic {
    let nets = DesignNets::new(&of.design).with_symbols(&of.symbols);
    let root = Path::root();
    draw_sheet(&nets, &root, options, &lay_out(&nets, &root, options))
}

fn marks(of: &Schematic, on: &[LayerId]) -> Vec<Mark> {
    let layers = on.iter().filter_map(|l| of.scene.layers.get(l));
    let items = layers.flat_map(|l| &l.items);
    let drawn = items.filter(|i| !matches!(i.shape, Shape::Text(_)));
    drawn.map(painted).collect()
}

const BODIES: [LayerId; 2] = [layers::SYMBOLS, layers::OUTLINES];

/// What only one of both draws: ours, then the reference's.
fn apart<T: Debug + Ord + Clone>(mut ours: Vec<T>, mut reference: Vec<T>) -> (Vec<T>, Vec<T>) {
    ours.sort();
    reference.sort();
    let kept = ours.clone();
    let mut rest = reference.clone();
    ours.retain(|mark| match rest.iter().position(|r| r == mark) {
        Some(at) => {
            rest.remove(at);
            false
        }
        None => true,
    });
    assert_eq!(kept.len() - ours.len(), reference.len() - rest.len());
    (ours, rest)
}

fn recorded(test: &str) -> Recorded {
    Recorded::new(format!(
        "{}/tests/recorded/symbols.{test}.txt",
        env!("CARGO_MANIFEST_DIR")
    ))
}

/// Compares the marks of the sheet with those recorded.
fn compare(out: &mut Recorded, what: &str, of: &Lowered, options: &Options) {
    let ours = sheet(of, options);
    assert!(!marks(&ours, &BODIES).is_empty(), "{what}");
    assert!(ours.diagnostics.is_empty(), "{what}");
    let mut drawn = marks(
        &ours,
        &[layers::SYMBOLS, layers::OUTLINES, layers::PINS, layers::WIRES],
    );
    drawn.sort();
    out.add_hash(what, &format!("{} marks", drawn.len()), &format!("{drawn:?}"));
}

/// Parts `P` with `pins`, each on the net that stands beside it.
fn source(symbol: &str, pins: &[(&str, &str)], more: &str) -> String {
    let ports: String = pins.iter().map(|(p, _)| format!("  port {p}: Net\n")).collect();
    let to: Vec<String> = pins.iter().map(|(p, net)| format!("{p}: {net}")).collect();
    let nets: BTreeSet<&str> = pins.iter().map(|(_, net)| *net).collect();
    let nets: String = nets.iter().map(|n| format!("  net {n}\n")).collect();
    format!(
        "use std::electrical::*\nuse std::symbol::*\ncomponent P(symbol: Symbol = {symbol}) {{\n{ports}}}\n\
         component Chip(symbol: Symbol = Box {{ right: [[o]] }}) {{ port o: Net }}\n\
         module Main() {{\n{nets}  let p = P() {{ {} }}\n{more}}}\n",
        to.join(", ")
    )
}

/// How the part lies: along the sheet, turned round by a chip that drives its second pin, upright with ground at
/// either end, and narrow with another part close beside it.
#[test]
fn every_part_of_two_pins_is_as_recorded() {
    let plain: &[&[&str]] = &[&["a", "b"], &["x", "y"]];
    let polar: &[&[&str]] = &[
        &["anode", "cathode"],
        &["a", "k"],
        &["neg", "pos"],
        &["c", "x"],
        &["p", "x"],
    ];
    let kinds = [
        ("Resistor", plain),
        ("Capacitor", plain),
        ("PolarizedCapacitor", polar),
        ("Inductor", plain),
        ("Ferrite", plain),
        ("Crystal", plain),
        ("Diode", polar),
        ("Schottky", polar),
        ("Zener", polar),
        ("Tvs", polar),
        ("Led", polar),
    ];
    let options = Options::default();
    let mut out = recorded("two_pins");
    for (kind, names) in kinds {
        for pins in names {
            let (a, b) = (pins[0], pins[1]);
            let what = |how: &str| format!("{kind} {pins:?} {how}");
            let lying = lowered(&source(kind, &[(a, "n1"), (b, "n2")], ""));
            compare(&mut out, &what("lying"), &lying, &options);
            // How a symbol lies depends on which pin leads, not on the other names for it.
            if !matches!(a, "a" | "anode" | "neg") {
                continue;
            }
            for on in ["n1", "n2"] {
                let chip = format!("  let u = Chip() {{ o: {on} }}\n");
                let driven = lowered(&source(kind, &[(a, "n1"), (b, "n2")], &chip));
                compare(&mut out, &what("driven"), &driven, &options);
            }
            for nets in [["n1", "gnd"], ["gnd", "n1"]] {
                let upright = lowered(&source(kind, &[(a, nets[0]), (b, nets[1])], ""));
                compare(&mut out, &what("upright"), &upright, &options);
            }
            let second = format!("  let q = P() {{ {a}: n1, {b}: n2 }}\n");
            let beside = lowered(&source(kind, &[(a, "n1"), (b, "n2")], &second));
            let mut close = Options::default();
            for (part, y) in [("p", 0), ("q", 1)] {
                let at = Point2::new(Nm(0), Nm(y * close.grid.0));
                let fixed = Fixed {
                    at,
                    quarter_turns: None,
                    mirror: false,
                };
                close.placements.insert(Path::parse(part).expect("a path"), fixed);
            }
            compare(&mut out, &what("close"), &beside, &close);
            let wide = marks(&sheet(&beside, &options), &BODIES);
            let narrow = marks(&sheet(&beside, &close), &BODIES);
            let across = |marks: &[Mark]| marks.iter().filter_map(height).max();
            assert!(across(&narrow) < across(&wide), "{}", what("close"));
        }
    }
    out.assert();
}

/// The marks of one part of `symbol` in `style`, and where its pins are.
fn styled(symbol: &str, pins: &[(&str, &str)], style: &str) -> (Vec<Mark>, Vec<(Path, Point2)>) {
    let of = lowered(&source(
        symbol,
        pins,
        &format!("  default Symbol(style: {style})\n"),
    ));
    let drawn = sheet(&of, &Options::default());
    assert!(drawn.diagnostics.is_empty(), "{symbol} in {style}");
    let mut marks = marks(&drawn, &BODIES);
    assert!(!marks.is_empty(), "{symbol} in {style}");
    marks.sort();
    let pins = drawn.symbols.iter().flat_map(|s| &s.pins);
    (marks, pins.map(|pin| (pin.path.clone(), pin.at)).collect())
}

/// Both styles draw every standard symbol, with the pins at the same places: a sheet stays as it is arranged.
#[test]
fn every_symbol_is_drawn_in_both_styles() {
    let two = [("a", "n1"), ("b", "n2")];
    let polar = [("anode", "n1"), ("cathode", "n2")];
    let bipolar = [("b", "n1"), ("c", "n2"), ("e", "n3")];
    let mosfet = [("g", "n1"), ("d", "n2"), ("s", "n3")];
    let amplifier = [
        ("inn", "n1"),
        ("inp", "n2"),
        ("out", "n3"),
        ("vcc", "n4"),
        ("vee", "n5"),
    ];
    let quartz = [("a", "n1"), ("b", "n2"), ("gnd", "n3")];
    // Where the two standards have one sign, the last is `false`.
    type Kind<'a> = (&'a str, &'a [(&'a str, &'a str)], bool);
    let kinds: [Kind<'_>; 17] = [
        ("Resistor", &two, true),
        ("Capacitor", &two, false),
        ("PolarizedCapacitor", &polar, true),
        ("Inductor", &two, false),
        ("Ferrite", &two, false),
        ("Crystal", &two, false),
        ("Diode", &polar, true),
        ("Schottky", &polar, true),
        ("Zener", &polar, true),
        ("Tvs", &polar, true),
        ("Led", &polar, true),
        ("Npn", &bipolar, false),
        ("Pnp", &bipolar, false),
        ("Nmos", &mosfet, false),
        ("Pmos", &mosfet, false),
        ("OpAmp {}", &amplifier, true),
        ("CrystalCase", &quartz, false),
    ];
    for (symbol, pins, differs) in kinds {
        let (ansi, iec) = (styled(symbol, pins, "ansi"), styled(symbol, pins, "iec"));
        assert_eq!(ansi.1, iec.1, "{symbol}: the pins");
        assert_eq!(ansi.0 != iec.0, differs, "{symbol}: the marks");
        let stated_nothing = sheet(&lowered(&source(symbol, pins, "")), &Options::default());
        let mut plain = marks(&stated_nothing, &BODIES);
        plain.sort();
        assert_eq!(plain, ansi.0, "{symbol}: ANSI is what nothing stated gives");
    }
}

/// The leads of an amplifier end at the edge of its box, those of the supplies too.
#[test]
fn the_leads_end_at_the_body_of_the_style() {
    let pins = [
        ("inn", "n1"),
        ("inp", "n2"),
        ("out", "n3"),
        ("vcc", "n4"),
        ("vee", "n5"),
    ];
    let of = lowered(&source("OpAmp {}", &pins, "  default Symbol(style: iec)\n"));
    let drawn = sheet(&of, &Options::default());
    let points = |mark: &Mark| match mark {
        Mark::Line { points, .. } | Mark::Edge { points, .. } => points.clone(),
        _ => Vec::new(),
    };
    let boxes = marks(&drawn, &BODIES);
    let edges = boxes.iter().filter(|m| matches!(m, Mark::Edge { .. }));
    let body: Vec<Xy> = edges
        .max_by_key(|m| points(m).iter().map(|p| p.1).max())
        .map(points)
        .expect("a box");
    let (left, right) = (
        body.iter().map(|p| p.0).min().unwrap(),
        body.iter().map(|p| p.0).max().unwrap(),
    );
    let (low, high) = (
        body.iter().map(|p| p.1).min().unwrap(),
        body.iter().map(|p| p.1).max().unwrap(),
    );
    let leads: Vec<Vec<Xy>> = marks(&drawn, &[layers::PINS]).iter().map(points).collect();
    let on_edge = |p: &Xy| {
        (left..=right).contains(&p.0)
            && (low..=high).contains(&p.1)
            && (p.0 == left || p.0 == right || p.1 == low || p.1 == high)
    };
    let ending = leads.iter().filter(|lead| lead.iter().any(on_edge)).count();
    assert_eq!(ending, pins.len(), "{body:?} {leads:?}");
}
/// The outermost scope decides, as with every `default`: a context switches the style of the whole design.
#[test]
fn a_context_switches_the_style() {
    let main = "use std::units::*
use std::electrical::Net
use std::passive::Resistor
use std::symbol::Symbol

module Half() {
  port a: Net
  port b: Net
  default Symbol(style: ansi)
  let r = Resistor(value: 1kΩ) { a: a, b: b }
}
module Main() {
  port vin: Net
  port gnd: Net
  net mid
  let h = Half() { a: vin, b: mid }
  let r = Resistor(value: 1kΩ) { a: mid, b: gnd }
}
context Default { root: Main() }
context Europe extends Default {
  default Symbol(style: iec)
}
";
    // One zigzag, or one box.
    let strokes = |context: Option<&str>, part: &str| {
        let world = MemoryWorld::builder().file("main.zap".to_owned(), main.to_owned());
        let world = ProjectWorld::new(world.build().expect("a world"), embedded());
        let path = VPath::new("main.zap").expect("a path");
        let root = world.resolve(&Root::Project, &path).expect("a file");
        let options = BuildOptions {
            context: context.map(str::to_owned),
            ..BuildOptions::default()
        };
        let build = Build::new(Arc::new(world), root, options);
        let errors: Vec<_> = build.elaborated().diagnostics.errors().collect();
        assert!(errors.is_empty(), "{errors:?}");
        let symbols = &build.elaborated().symbols;
        symbols[&Path::parse(part).expect("a path")]
            .drawing
            .strokes
            .clone()
    };
    for part in ["h.r", "r"] {
        assert_eq!(strokes(None, part), strokes(Some("Default"), part), "{part}");
        assert_ne!(strokes(None, part), strokes(Some("Europe"), part), "{part}");
    }
    assert_eq!(strokes(Some("Europe"), "h.r"), strokes(Some("Europe"), "r"));
}

/// How far a mark reaches up the sheet.
fn height(mark: &Mark) -> Option<i64> {
    let points = match mark {
        Mark::Line { points, .. } | Mark::Edge { points, .. } | Mark::Area { points } => points,
        Mark::Rounded { min, max, .. } => return Some(max.1 - min.1),
        Mark::Ring { .. } | Mark::Disc { .. } => return None,
    };
    let ys = || points.iter().map(|p| p.1);
    Some(ys().max()? - ys().min()?)
}

#[test]
fn every_part_with_named_pins_is_as_recorded() {
    let bipolar: &[&[&str]] = &[&["b", "c", "e"], &["base", "collector", "emitter"]];
    let mosfet: &[&[&str]] = &[
        &["g", "d", "s"],
        &["gate", "drain", "source", "bulk"],
        &["g", "d", "s", "b"],
        &["g", "d", "s", "body"],
    ];
    let amplifier: &[&[&str]] = &[
        &["inn", "inp", "out"],
        &["in_n", "in_p", "output", "vcc", "vee"],
        &["inm", "plus", "o", "vdd", "vss"],
        &["minus", "pos", "out", "vp", "gnd"],
        &["neg", "noninv", "out", "v_pos", "vn"],
        &["inv", "inp", "out", "vpos", "v_neg"],
        &["inn_a", "inp_a", "out_a", "pwr", "vneg"],
    ];
    let several: &[&[&str]] = &[&["inn_a", "inp_a", "out_a", "inn_b", "inp_b", "out_b", "vcc", "gnd"]];
    let quartz: &[&[&str]] = &[&["a", "b", "gnd"], &["x1", "x2", "case"], &["xin", "xout", "lid"]];
    let kinds = [
        ("Npn", Glyph::Npn, bipolar),
        ("Pnp", Glyph::Pnp, bipolar),
        ("Nmos", Glyph::Nmos, mosfet),
        ("Pmos", Glyph::Pmos, mosfet),
        ("OpAmp {}", Glyph::OpAmp, amplifier),
        ("OpAmp { units: 2 }", Glyph::OpAmp, several),
        ("CrystalCase", Glyph::CrystalCase, quartz),
    ];
    let mut out = recorded("named_pins");
    for (name, glyph, names) in kinds {
        for pins in names {
            let nets: Vec<String> = (0..pins.len()).map(|i| format!("n{i}")).collect();
            let pins: Vec<(&str, &str)> = pins
                .iter()
                .copied()
                .zip(nets.iter().map(String::as_str))
                .collect();
            let of = lowered(&source(name, &pins, ""));
            let what = format!("{name} {pins:?}");
            let kinds = sheet(&of, &Options::default()).symbols;
            assert!(!kinds.is_empty(), "{what}");
            for symbol in kinds {
                assert_eq!(symbol.kind, SymbolKind::Glyph(glyph), "{what}");
            }
            compare(&mut out, &what, &of, &Options::default());
        }
    }
    out.assert();
}

/// `mark` seen from `at`.
fn from(mark: &Mark, at: Point2) -> Mark {
    match mark {
        Mark::Line { points, width } => Mark::Line {
            points: points.iter().map(|p| (p.0 - at.x.0, p.1 - at.y.0)).collect(),
            width: *width,
        },
        other => panic!("{other:?}"),
    }
}

/// A part that stands for a rail looks like the mark the painter puts at the pins of the rail.
#[test]
fn the_marks_of_rails_are_the_reference() {
    for (symbol, net) in [("Ground", "gnd"), ("Supply", "vcc")] {
        // The mark of the rail stands at the resistor, that of the part at a net without a name for a rail.
        let more = format!("  net {net}\n  let r = R() {{ a: {net}, b: n1 }}\n");
        let text = source(symbol, &[("x", "n1")], &more)
            + "component R(symbol: Symbol = Resistor) { port a: Net\n port b: Net }\n";
        let of = lowered(&text);
        let drawn = sheet(&of, &Options::default());
        let place = |path: &str| {
            let pins = drawn.symbols.iter().flat_map(|s| &s.pins);
            let mut pins = pins.filter(|p| p.path.to_string() == path);
            pins.next().expect("a pin").at
        };
        let ours: Vec<Mark> = marks(&drawn, &[layers::SYMBOLS])
            .iter()
            .map(|m| from(m, place("p.x")))
            // Not the resistor's.
            .filter(
                |m| matches!(m, Mark::Line { points, .. } if points.iter().all(|p| p.0.abs() <= 2_540_000)),
            )
            .collect();
        let rail = marks(&drawn, &[layers::LABELS]);
        // Its lead is one of the lines of pins on our side.
        // Wider lines are the glow behind it.
        let line = Metrics::of(&Options::default()).line();
        let level = |m: &Mark| matches!(m, Mark::Line { points, width } if points[0].1 == points[1].1 && *width == line);
        let rail: Vec<Mark> = rail.iter().map(|m| from(m, place("r.a"))).filter(level).collect();
        assert!(!rail.is_empty(), "{symbol}");
        let differ = apart(ours, rail);
        assert!(differ.0.is_empty() && differ.1.is_empty(), "{symbol} {differ:#?}");
    }
}

const OWN: &str = "use std::units::*\nuse std::electrical::*\nuse std::symbol::*\n\
symbol Drawing() -> [schematic] {\n\
  let frame = stroke(boundary(rect(5.08mm, 5.08mm)), width: 0.2mm)\n\
  let mark = stroke(boundary(circle(d: 1mm)), filled: true)\n\
  pin_anchor(\"a\", at: (-5.08mm, 0mm), edge: left)\n\
  pin_anchor(\"b\", at: (5.08mm, PLACE), edge: EDGE)\n\
}\n\
component Lamp(symbol: Symbol = Custom(Drawing())) { port a: Net\n port b: Net }\n\
module Main() {\n net x\n net y\n let l = Lamp() { a: x, b: y }\n}\n";

/// The view a client gets has the drawing of the project's own `symbol` module, on every way to it.
#[test]
fn a_part_shows_the_symbol_of_its_project() {
    let text = OWN.replace("PLACE", "0mm").replace("EDGE", "right");
    let std = embedded().into_iter();
    let std: Vec<(String, String)> = std.map(|(p, t)| (format!("std/{p}"), t)).collect();
    let mut files: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    files.push(("zap.toml", "[package]\n"));
    files.push(("main.zap", &text));
    let project = zap_session::ops::Project::from_files(&files, "main.zap").expect("a project");
    let root = project
        .world()
        .resolve(&Root::Project, project.root())
        .expect("a file");
    let build = Build::new(Arc::new(project.world().clone()), root, BuildOptions::default());
    let sheet = Realizer::of(build.elaborated()).realize(&Path::root(), &Options::default());
    let view = ViewKey::Schematic { sheet: String::new() };
    let shown = scene_of(&view, Some(&build)).expect("a view");
    // The glow behind the drawing has a layer of its own.
    let bodies = shown.layers.iter().filter(|l| l.id == layers::SYMBOLS);
    let dots = bodies.flat_map(|l| &l.groups).flat_map(|g| g.items.iter());
    let dots = dots.filter(|i| matches!(&i.shape, Shape::Circle(_)) && i.style.fill == Fill::Solid);
    assert_eq!(dots.count(), 1);
    assert!(sheet.diagnostics.is_empty(), "{:?}", sheet.diagnostics);
    let lamp = &sheet.symbols[0];
    let sides: Vec<Side> = lamp.pins.iter().map(|p| p.side).collect();
    assert_eq!(sides, [Side::Left, Side::Right]);
    assert_eq!(lamp.pins[1].at.x.0 - lamp.pins[0].at.x.0, 10_160_000);
    let marks = marks(&sheet, &BODIES);
    let discs = marks
        .iter()
        .filter(|m| matches!(m, Mark::Disc { radius: 500_000, .. }));
    assert_eq!(discs.count(), 1, "{marks:#?}");
    let edges = marks
        .iter()
        .filter(|m| matches!(m, Mark::Edge { width: 200_000, .. }));
    assert_eq!(edges.count(), 1, "{marks:#?}");
}

#[test]
fn a_box_stands_in_where_two_pins_meet() {
    // `b` lies on `a`.
    let text = OWN
        .replace("(5.08mm, PLACE)", "(-5.08mm, 0.1mm)")
        .replace("EDGE", "left");
    let sheet = sheet(&lowered(&text), &Options::default());
    let found: Vec<&str> = sheet.diagnostics.iter().map(|(_, d)| d.code.as_str()).collect();
    assert_eq!(found, ["symbol.invalid"]);
    assert_eq!(sheet.symbols[0].kind, SymbolKind::Part);
}
