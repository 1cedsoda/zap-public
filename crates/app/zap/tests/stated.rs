// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! What a layout or schematic file states acts: from the text to the board and to the sheet.

use std::sync::Arc;

use zap_base::diag::FileId;
use zap_base::num::{Nm, Point2};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_geom::board::copper::CopperGeometry;
use zap_geom::board::zones::item_shape;
use zap_geom::board::{Board, Footprints};
use zap_geom::layers::{FabProfile, Stackup};
use zap_geom::poly::Shape;
use zap_lang::facts::{Lowered, lower_for};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::{check, query};
use zap_model::Path;
use zap_model::schematic::stated_options;
use zap_scene::schematic::Schematic;
use zap_session::schematic::realize;
use zap_solvers::board::pinned::FromPins;
use zap_solvers::board::{BoardSetup, LayoutCache, LayoutSolution, layout_design};

const MAIN: &str = "\
use std::units::*
use std::electrical::Net
use std::layers::*
use std::passive::Resistor

board Main() {
  net a
  net b
  net c
  net d
  net gnd
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: c }
  let t = Resistor(value: 1kΩ) { a: d, b: gnd }
}
";

/// The board of all layouts: `r` and `s` lie 25 mm apart and share the net `a`.
const BOARD: &str = "\
board_outline(rect(40mm, 20mm, at: (20mm, 10mm)))
place(r, at: (5mm, 10mm))
place(s, at: (30mm, 10mm))
place(t, at: (35mm, 3mm))
";

fn project(file: &str, text: &str) -> (ProjectWorld<MemoryWorld>, FileId) {
    let files = [("zap.toml", "[package]\n"), ("main.zap", MAIN), (file, text)];
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file(path.to_owned(), text.to_owned());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("main.zap").unwrap())
        .unwrap();
    (world, root)
}

fn stated(file: &str, text: &str) -> Lowered {
    stated_for(file, text, None)
}

fn stated_for(file: &str, text: &str, target: Option<&FabProfile>) -> Lowered {
    let (world, root) = project(file, text);
    let checked = check(&world, root, &ProjectLinks::default());
    assert!(
        !checked.diagnostics.iter().any(|d| d.is_error()),
        "{:?}",
        checked.diagnostics
    );
    let w = query::world::World::new(&checked);
    let design = query::design::build(&w).expect("a design");
    lower_for(
        &w,
        &design,
        target,
        &zap_geom::footprint::Options::default(),
        None,
    )
}

fn codes(of: &Lowered) -> Vec<&str> {
    of.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

fn laid(text: &str, stackup: Stackup) -> (Lowered, Board, LayoutSolution) {
    let four = zap_geom::layers::fab::profile("JlcpcbStandard4L");
    let target = four.filter(|t| t.copper_layers == stackup.copper().len());
    let lowered = stated_for("main.pcb.zap", &format!("{BOARD}{text}"), target);
    assert_eq!(
        codes(&lowered),
        Vec::<&str>::new(),
        "{text}: {:?}",
        lowered.diagnostics
    );
    let setup = BoardSetup {
        stackup,
        ..BoardSetup::default()
    };
    let made = layout_design(
        &lowered.design,
        &lowered.placements,
        &lowered.layout,
        &lowered.affinities,
        &setup,
        &mut LayoutCache::default(),
        &FromPins::none(),
    );
    (lowered, made.board, made.solution)
}

fn routed(text: &str) -> (Board, Vec<String>) {
    let (_, board, solution) = laid(text, Stackup::two_layer_fr4());
    let found = solution.diagnostics.iter().map(|d| d.code.as_str().to_owned());
    (board, found.collect())
}

/// A wall on the top side between `r` and `s`.
const WALL: &str = "let wall = keepout(rect(2mm, 30mm, at: (17mm, 10mm)), on: [top], of: copper)\n";

fn at(x: f64, y: f64) -> Point2 {
    let nm = |v: f64| Nm(zap_base::num::round::round_f64_to_i64(v * 1e6).unwrap());
    Point2::new(nm(x), nm(y))
}
/// The copper of the net `a` on a layer.
fn on(board: &Board, layer: usize) -> Shape {
    let own = board
        .copper
        .iter()
        .filter(|c| c.layer == layer && c.net.as_deref() == Some("a"));
    own.filter_map(item_shape)
        .fold(Shape::empty(), |all, s| all.union(&s))
}

fn area(x0: f64, y0: f64, x1: f64, y1: f64) -> Shape {
    Shape::rect(at(x0, y0), at(x1, y1)).unwrap()
}

#[test]
fn a_keepout_of_vias_moves_the_vias_and_lets_the_track_through() {
    let (board, found) = routed(&format!("{WALL}route(a)\n"));
    assert_eq!(found, Vec::<String>::new());
    let near = |v: &zap_geom::board::copper::Via| (v.at.x.0 - at(17.0, 0.0).x.0).abs() < 6_000_000;
    assert!(
        board.vias.len() == 2 && board.vias.iter().any(near),
        "{:?}",
        board.vias
    );

    let keepout = "let free = keepout(rect(12mm, 30mm, at: (17mm, 10mm)), of: vias)\n";
    let (board, found) = routed(&format!("{WALL}{keepout}route(a)\n"));
    assert_eq!(found, Vec::<String>::new());
    assert_eq!(board.vias.len(), 2);
    assert!(!board.vias.iter().any(near), "{:?}", board.vias);
    let bottom = board.stackup.copper()[1];
    assert!(on(&board, bottom).overlaps(&area(16.0, 0.0, 18.0, 20.0)));
}

#[test]
fn a_route_stays_on_its_layers_and_changes_them_only_where_it_may() {
    let (board, found) = routed("route(a, on: [bottom])\n");
    assert_eq!(found, Vec::<String>::new());
    let copper = board.stackup.copper();
    // The pads are on the top side: there the route only comes up to them.
    assert!(
        !on(&board, copper[0]).overlaps(&area(6.0, 0.0, 26.0, 20.0)),
        "{:?}",
        board.copper
    );
    assert!(on(&board, copper[1]).overlaps(&area(16.0, 0.0, 18.0, 20.0)));

    let (board, found) = routed(&format!("{WALL}route(a, vias: [])\n"));
    assert!(board.vias.is_empty(), "{:?}", board.vias);
    assert_eq!(found, ["route.unrouted"]);
}

#[test]
fn a_route_takes_its_width_from_the_impedance() {
    let text = "\
zone(gnd, on: inner(1), islands: keep)
route(a, on: [top], profile: ImpedanceProfile { single: 50Ω, diff: None, layers: [top], reference: gnd })
";
    let width = |text: &str| {
        let (_, board, solution) = laid(text, Stackup::four_layer_fr4());
        let own = board.copper.iter().filter(|c| c.net.as_deref() == Some("a"));
        let widths = own.filter_map(|c| match &c.geometry {
            CopperGeometry::Track { width, .. } => Some(*width),
            CopperGeometry::Area(_) => None,
        });
        let found: Vec<String> = solution.diagnostics.iter().map(|d| d.message.clone()).collect();
        (widths.max().expect("a track"), found)
    };
    let (fifty, found) = width(text);
    assert_eq!(found, Vec::<String>::new());
    let (forty, _) = width(&text.replace("50Ω", "40Ω"));
    // 50 Ω over the plane below: a little under twice the height of the dielectric.
    let stackup = Stackup::four_layer_fr4();
    let height = stackup.layer(stackup.copper()[0] + 1).unwrap().thickness.0;
    assert!(
        (height * 3 / 2..height * 9 / 4).contains(&fifty.0),
        "{fifty:?} over {height}"
    );
    assert!(forty > fifty);
    let (_, found) = width(&text.replace("zone(gnd, on: inner(1), islands: keep)\n", ""));
    assert!(found.iter().any(|m| m.contains("gives no width")), "{found:?}");
}

#[test]
fn a_cut_leaves_the_track_and_stated_copper_joins_its_net() {
    let track = "let t1 = track([r.a, s.a], width: 1mm, path: [node(id: \"n1\", at: (17mm, 15mm))]";
    let slot = area(15.0, 14.8, 19.0, 15.2);
    let (whole, _) = routed(&format!("{track})\n"));
    let top = whole.stackup.copper()[0];
    assert!(on(&whole, top).overlaps(&slot));
    let (cut, _) = routed(&format!("{track}, cut: rect(4mm, 0.4mm, at: (17mm, 15mm)))\n"));
    assert!(!on(&cut, top).overlaps(&slot));
    assert!(on(&cut, top).overlaps(&area(16.0, 15.2, 18.0, 15.6)));

    let (shape, _) = routed("copper(a, on: bottom, shape: rect(3mm, 2mm, at: (17mm, 5mm)))\n");
    let bottom = shape.stackup.copper()[1];
    assert_eq!(on(&shape, bottom), area(15.5, 4.0, 18.5, 6.0));
}

#[test]
fn the_router_of_the_editor_gets_the_keepouts() {
    use zap_solvers::route::interactive::{Kind, from_board};
    let text = format!(
        "{WALL}let free = keepout(rect(4mm, 4mm, at: (10mm, 5mm)), of: vias)\nlet low = keepout(rect(4mm, 4mm, at: (25mm, 5mm)), of: parts)\n"
    );
    let (lowered, board, _) = laid(&text, Stackup::two_layer_fr4());
    let (parts, _) = from_board(
        &lowered.design,
        &board,
        &lowered.layout,
        &Footprints::default(),
        &zap_solvers::board::RouteRules::default(),
        |_| false,
    );
    // By name: `free`, `low`, `wall`.
    let mut areas: Vec<_> = parts
        .solids
        .iter()
        .filter(|s| matches!(s.kind, Kind::Keepout | Kind::NoVias))
        .map(|s| (s.key, s.kind == Kind::NoVias, s.layers.clone()))
        .collect();
    areas.sort();
    assert_eq!(
        areas,
        [(0, true, vec![0, 1]), (2, false, vec![0]), (2, true, vec![0, 1])]
    );
}

#[test]
fn a_waiver_covers_its_area_and_its_gap() {
    let copper = "\
copper(a, on: bottom, shape: rect(2mm, 2mm, at: (10mm, 5mm)))
copper(b, on: bottom, shape: rect(2mm, 2mm, at: (12.05mm, 5mm)))
";
    let left = |waiver: &str| {
        let layout = format!("use std::design::waive\n{BOARD}{copper}{waiver}");
        let options = BuildOptions {
            fallback_target: zap_geom::layers::fab::profile("JlcpcbStandard2L"),
            ..BuildOptions::default()
        };
        let (world, root) = project("main.pcb.zap", &layout);
        let build = Build::new(Arc::new(world), root, options);
        let found = &build.analysis(Checks::All).diagnostics;
        found
            .iter()
            .filter(|d| d.code.as_str() == "drc.clearance")
            .count()
    };
    let waive = |limits: &str| format!("waive(\"drc.clearance\", {limits}because: \"a spark gap\")\n");
    let here = "within: rect(1mm, 3mm, at: (11mm, 5mm)), ";
    assert_eq!(left(""), 1);
    assert_eq!(left(&waive("")), 0);
    assert_eq!(left(&waive(here)), 0);
    assert_eq!(left(&waive(&format!("{here}min: 0.04mm, "))), 0);
    assert_eq!(left(&waive(&format!("{here}min: 0.06mm, "))), 1);
    assert_eq!(left(&waive("within: rect(1mm, 3mm, at: (21mm, 5mm)), ")), 1);
}

// ---- the schematic ---------------------------------------------------------------------------------------------------

fn sheet(text: &str) -> Schematic {
    let lowered = stated("main.sch.zap", text);
    assert_eq!(
        codes(&lowered),
        Vec::<&str>::new(),
        "{text}: {:?}",
        lowered.diagnostics
    );
    let options = stated_options(&lowered.schematic, &lowered.purposes);
    realize(&lowered.design, &Path::root(), &options)
}

fn origins(of: &Schematic) -> [Point2; 3] {
    ["r", "s", "t"].map(|name| {
        let path = Path::parse(name).unwrap();
        of.symbols.iter().find(|s| s.instance == path).unwrap().origin
    })
}

#[test]
fn relations_between_symbols_hold_on_the_sheet() {
    let step = |a: Point2, b: Point2| (b.x.0 - a.x.0, b.y.0 - a.y.0);
    let [r, s, t] = origins(&sheet("align([r, s, t], shape: row, pitch: 30.48mm)\n"));
    assert_eq!((step(r, s), step(s, t)), ((30_480_000, 0), (30_480_000, 0)));
    let [r, s, t] = origins(&sheet("align([t, r, s], shape: column)\n"));
    assert!(
        t.x == r.x && r.x == s.x && t.y > r.y && r.y > s.y,
        "{r:?} {s:?} {t:?}"
    );
    let [r, s, t] = origins(&sheet("order([t, s, r], axis: x)\n"));
    assert!(t.x < s.x && s.x < r.x, "{r:?} {s:?} {t:?}");
    // A stated position stays, what is related to it moves.
    let held = "place(s, at: (50.8mm, 25.4mm))\ndist_x(s, r, eq: 25.4mm)\ndist_y(s, r, eq: 0mm)\n";
    let [r, s, _] = origins(&sheet(held));
    assert_eq!(s, at(50.8, 25.4));
    assert_eq!(r, at(76.2, 25.4));

    let against = "place(r, at: (0mm, 0mm))\nplace(s, at: (0mm, 25.4mm))\nalign([r, s], shape: row)\n";
    assert_eq!(codes(&stated("main.sch.zap", against)), ["sch.invalid"]);
}

/// The findings about the sheet of `text`, with the relations that need the finished one.
fn unmet(text: &str) -> usize {
    let (world, root) = project("main.sch.zap", text);
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    let found = &build.analysis(Checks::Design).diagnostics;
    found.iter().filter(|d| d.code.as_str() == "sch.invalid").count()
}

#[test]
fn distances_and_mirror_images_of_symbols_hold_on_the_sheet() {
    let far = |a: Point2, b: Point2| (((b.x.0 - a.x.0) as f64).hypot((b.y.0 - a.y.0) as f64)) / 1e6;
    let step = 1.28;
    let held = "place(s, at: (50.8mm, 25.4mm))\n";
    let [r, s, _] = origins(&sheet(&format!("{held}dist(r, s, eq: 76.2mm)\n")));
    assert_eq!(s, at(50.8, 25.4));
    assert!((far(r, s) - 76.2).abs() < step, "{r:?}");

    // Between the edges: the origins are farther apart than the gap by at most the size of both, their labels included.
    let size = 30.0;
    let [r, s, _] = origins(&sheet(&format!("{held}apart(r, s, min: 101.6mm)\n")));
    assert!((101.6..101.6 + size).contains(&far(r, s)), "{r:?}");
    let turned = "place(s, at: (152.4mm, 25.4mm))\nplace(r, rot: 90deg)\n";
    let [r, s, _] = origins(&sheet(turned));
    assert!(far(r, s) > 2.54 + size, "they are near each other already: {r:?}");
    let [r, s, _] = origins(&sheet(&format!("{turned}near(r, s, max: 2.54mm)\n")));
    assert!(far(r, s) < 2.54 + size, "{r:?}");

    let about = "symmetric(s, r, about: segment((0mm, 0mm), (0mm, 1mm)))\n";
    let [r, ..] = origins(&sheet(&format!("{held}{about}")));
    assert_eq!(r, at(-50.8, 25.4));

    let [r, s, t] = origins(&sheet("align([r, s, t], shape: grid, pitch: 25.4mm)\n"));
    assert_eq!((s.x.0 - r.x.0, s.y), (25_400_000, r.y));
    assert_eq!((t.x, t.y.0 - r.y.0), (r.x, -25_400_000));
}

#[test]
fn what_the_finished_sheet_does_not_meet_is_a_finding() {
    let held = "place(r, at: (0mm, 0mm))\nplace(s, at: (101.6mm, 0mm))\n";
    assert_eq!(unmet(&format!("{held}near(r, s, max: 10.16mm)\n")), 1);
    assert_eq!(unmet(&format!("{held}near(t, s, max: 10.16mm)\n")), 0);
    assert_eq!(unmet(&format!("{held}apart(r, s, min: 50.8mm)\n")), 0);
    // Each could hold alone.
    let against = "dist_x(r, s, eq: 25.4mm)\napart(r, s, min: 50.8mm)\ndist_y(r, s, eq: 0mm)\n";
    assert!(unmet(against) > 0);
}

/// Where a relation leads onto another symbol, the nearest free place that meets it is taken; without one it is a finding.
#[test]
fn no_relation_puts_a_symbol_on_another() {
    let held = "place(r, at: (0mm, 0mm))\nplace(s, at: (25.4mm, 0mm))\n";
    let near = format!("{held}near(t, r, max: 5.08mm)\ndist_x(r, t, min: 20.32mm)\n");
    let [r, s, t] = origins(&sheet(&near));
    assert_eq!((r, s), (at(0.0, 0.0), at(25.4, 0.0)));
    assert!(t.y != r.y && t.x.0 >= 19_050_000, "{t:?}");
    assert_eq!(unmet(&near), 0);

    assert_eq!(unmet("dist_x(r, s, eq: 2.54mm)\n"), 0);
    // Neither may be anywhere else.
    assert_eq!(unmet("dist_x(r, s, eq: 2.54mm)\ndist_y(r, s, eq: 0mm)\n"), 1);
    assert_eq!(unmet("align([r, s, t], shape: row, pitch: 5.08mm)\n"), 1);
    // Who states both positions may.
    assert_eq!(
        unmet("place(r, at: (0mm, 0mm))\nplace(s, at: (2.54mm, 0mm))\nnear(t, r)\n"),
        0
    );
}
#[test]
fn a_style_gives_lines_their_width_and_symbols_their_color() {
    let svg = |text: &str| zap_scene::to_svg(&sheet(text).scene);
    let plain = svg("");
    let nets = svg("style(a, width: 0.7mm)\n");
    assert!(!plain.contains("stroke-width=\"0.7\"") && nets.contains("stroke-width=\"0.7\""));
    let symbol = svg("style(r, color: \"#12ab34\", width: 0.6mm)\n");
    assert!(!plain.contains("#12ab34") && symbol.contains("stroke=\"#12ab34\" stroke-width=\"0.6\""));
    assert_eq!(
        codes(&stated("main.sch.zap", "style(a, width: 2mm)\n")),
        ["sch.invalid"]
    );
}

#[test]
fn an_area_follows_the_parts_or_is_refused() {
    let of = |statement: &str| {
        let lowered = stated("main.pcb.zap", &format!("{BOARD}{statement}\n"));
        let said = codes(&lowered)
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        (lowered.layout.constraints.len(), lowered.layout.rooms.len(), said)
    };
    let (before, _, _) = of("");
    assert_eq!(of("inside(r, s.courtyard)"), (before + 1, 0, vec![]));
    assert_eq!(
        of("near(r, fits(s, margin: 1mm), max: 3mm)"),
        (before + 1, 0, vec![])
    );
    let computed = "s.courtyard.offset(1mm)";
    let refused = |code: &str| (before, 0, vec![code.to_owned()]);
    assert_eq!(of(&format!("inside(r, {computed})")), refused("layout.relation"));
    assert_eq!(of(&format!("room(r, area: {computed})")), refused("layout.room"));
    assert_eq!(of("room(r)\nroom(s, area: fits(all))"), (before, 2, vec![]));

    let zones = |area: &str| {
        let lowered = stated(
            "main.pcb.zap",
            &format!("{BOARD}zone(a, on: top, area: {area})\n"),
        );
        let said = codes(&lowered).iter().map(ToString::to_string).collect();
        (lowered.layout.zones.len(), said)
    };
    let unknown: (usize, Vec<String>) = (0, vec!["layout.area".to_owned()]);
    for area in ["fits(all)", "fits([r, s], margin: 1mm)", "s.courtyard"] {
        assert_eq!(zones(area), (1, vec![]), "{area}");
    }
    for area in [computed, "fits(all).offset(1mm)", "fits(all) - rect(1mm, 1mm)"] {
        assert_eq!(zones(area), unknown, "{area}");
    }
    // What is needed before the parts have places says so, and is not left out without a word.
    let late = refused("layout.area");
    for statement in [
        "keepout(fits(r))",
        "keepin(r.courtyard, height: 2mm)",
        "copper(a, on: top, shape: fits(r))",
        "marking(on: silk(top), shape: fits(r))",
        "line(on: silk(top), shape: fits(r).boundary())",
        "let w = track([r.a, s.a], cut: fits(t))",
    ] {
        assert_eq!(of(statement), late, "{statement}");
    }
    let waived = format!(
        "use std::design::waive\n{BOARD}waive(\"drc.clearance\", at: r, within: fits(r), because: \"near\")\n"
    );
    assert_eq!(
        codes(&stated("main.pcb.zap", &waived)),
        ["layout.area", "waive.unused"]
    );
    assert_eq!(of("zone(a, on: silk(top))"), refused("layout.layer"));
}
