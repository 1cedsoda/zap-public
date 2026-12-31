//! Blocks drawn open on the sheet around them (`expand`): the sheet inside is the block's own, what is in the way
//! makes room in the view alone, and edits go where they go on the sheet itself.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::num::Point2;
use zap_base::world::{Root, World};
use zap_build::{Build, BuildOptions};
use zap_lang::outcome::Elaborated;
use zap_model::Path;
use zap_model::schematic::{LabelKind, Options, Side, SymbolKind};
use zap_protocol::ViewKey;
use zap_protocol::scene::SceneSnapshot;
use zap_scene::schematic::{PlacedSymbol, Schematic};
use zap_session::editor::views::{scene_of, schematic_options};
use zap_session::schematic::Realizer;

use crate::designs;

const HEAD: &str = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n";

/// `x` holds `y`, which holds two resistors, and stands between neighbours of the root.
const NESTED: &str = "
module Inner() {
  port a: Net
  port b: Net
  net mid
  let r = Resistor(value: 1kΩ) { a: a, b: mid }
  let s = Resistor(value: 2kΩ) { a: mid, b: b }
}

module Outer() {
  port a: Net
  port b: Net
  let q = Resistor(value: 3kΩ) { a: a, b: b }
  let y = Inner() { a: a, b: b }
}

module Main() {
  port vin: Net
  port gnd: Net
  net out
  let up = Resistor(value: 4kΩ) { a: vin, b: gnd }
  let x = Outer() { a: vin, b: out }
  let down = Resistor(value: 5kΩ) { a: out, b: gnd }
}
";

const PLACED: &str = "place(x, at: (0mm, 0mm))
place(up, at: (0mm, 30.48mm))
place(down, at: (40.64mm, 0mm), rot: 270deg)
";

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

fn build(facts: &str) -> Build {
    let main = format!("{HEAD}{NESTED}");
    let project = designs::project(&[("main.zap", &main), ("main.sch.zap", facts)]);
    let root = project.world().resolve(&Root::Project, project.root()).unwrap();
    let build = Build::new(Arc::new(project.world().clone()), root, BuildOptions::default());
    let errors: Vec<_> = build.elaborated().diagnostics.errors().collect();
    assert!(errors.is_empty(), "{errors:?}");
    build
}

fn view(build: &Build, sheet: &str) -> SceneSnapshot {
    let sheet = sheet.to_owned();
    scene_of(&ViewKey::Schematic { sheet }, Some(build)).unwrap()
}

fn symbol<'a>(sheet: &'a Schematic, name: &str) -> &'a PlacedSymbol {
    let found = sheet
        .symbols
        .iter()
        .find(|s| s.instance == p(name) && s.kind != SymbolKind::Port);
    found.unwrap_or_else(|| panic!("no `{name}`"))
}

fn minus(a: Point2, b: Point2) -> (i64, i64) {
    (a.x.0 - b.x.0, a.y.0 - b.y.0)
}

fn overlap(a: &PlacedSymbol, b: &PlacedSymbol) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// The sheet of `x` as it is when it is opened alone, moved as a whole: every symbol, wire and label of it.
fn assert_inside(outer: &Schematic, inner: &Schematic, sheet: &str) {
    let open = outer.open.iter().find(|o| o.sheet == p(sheet)).expect("open");
    let at = minus(open.at, Point2::ORIGIN);
    for own in inner.symbols.iter().filter(|s| s.kind != SymbolKind::Port) {
        let here = symbol(outer, &own.instance.to_string());
        assert_eq!(minus(here.origin, own.origin), at, "{}", own.instance);
        assert_eq!((here.quarter_turns, here.mirror), (own.quarter_turns, own.mirror));
        // The corners of a symbol have room for labels, so its pins say where it is drawn.
        for Point2 { x, y } in here.pins.iter().map(|pin| pin.at) {
            let is_in = open.min.x < x && x < open.max.x && open.min.y < y && y < open.max.y;
            assert!(is_in, "{here:?} in {open:?}");
        }
    }
    for wire in &inner.wires {
        let there = |w: &&zap_scene::schematic::Wire| {
            w.net == wire.net && minus(w.from, wire.from) == at && minus(w.to, wire.to) == at
        };
        assert!(
            outer.wires.iter().any(|w| there(&w)),
            "{wire:?} is missing in `{sheet}`"
        );
    }
}

fn sensor_node() -> (Elaborated, Options) {
    let e = designs::clean(&designs::example("sensor-node"));
    let options = schematic_options(&e, None);
    assert_eq!(options.expanded, BTreeSet::from([p("bar")]));
    (e, options)
}

#[test]
fn the_sheet_inside_is_the_one_of_the_block_alone() {
    let (e, options) = sensor_node();
    let realizer = Realizer::of(&e);
    let root = realizer.realize(&Path::root(), &options);
    let bar = symbol(&root, "bar");
    assert!(bar.open && bar.mirror, "stated mirrored: its tab is on the left");
    let facing = Options {
        tab_side: Side::Left,
        ..options.clone()
    };
    assert_inside(&root, &realizer.realize(&p("bar"), &facing), "bar");

    // Every line of the parent that ends at the block ends at a port of the open one.
    for pin in &bar.pins {
        let is_rail =
            |l: &&zap_scene::schematic::NetLabel| l.kind != LabelKind::Net && l.pin == Some(pin.path.clone());
        let met = root.wires.iter().any(|w| w.from == pin.at || w.to == pin.at);
        assert!(
            met || root.labels.iter().any(|l| is_rail(&l)),
            "{} is open",
            pin.path
        );
    }
}

#[test]
fn neighbours_make_room_in_the_view_and_keep_their_order() {
    let (e, options) = sensor_node();
    let realizer = Realizer::of(&e);
    let closed = Options {
        expanded: BTreeSet::new(),
        ..options.clone()
    };
    let closed = realizer.realize(&Path::root(), &closed);
    let open = realizer.realize(&Path::root(), &options);
    assert!(closed.cuts.is_empty() && closed.moved.is_empty() && closed.open.is_empty());
    assert_eq!(open.cuts.len(), 1);

    let bar = symbol(&open, "bar");
    let on_root = open.symbols.iter().filter(|s| s.kind != SymbolKind::Port);
    let on_root: Vec<&PlacedSymbol> = on_root.filter(|s| s.instance.segments().len() == 1).collect();
    for s in &on_root {
        let was = symbol(&closed, &s.instance.to_string());
        if s.instance != bar.instance {
            assert!(!overlap(s, bar), "`{}` lies on the open block", s.instance);
            assert_eq!(
                minus(s.origin, s.aside),
                minus(was.origin, Point2::ORIGIN),
                "{}",
                s.instance
            );
        }
        assert_eq!((s.quarter_turns, s.mirror), (was.quarter_turns, was.mirror));
    }
    // What stood left of something, or below it, still does.
    for (a, b) in on_root.iter().flat_map(|a| on_root.iter().map(move |b| (a, b))) {
        let (c, d) = (
            symbol(&closed, &a.instance.to_string()),
            symbol(&closed, &b.instance.to_string()),
        );
        let is_other = a.instance != bar.instance && b.instance != bar.instance;
        if is_other && c.max.x <= d.min.x {
            assert!(a.max.x <= b.min.x, "{} and {}", a.instance, b.instance);
        }
        if is_other && c.max.y <= d.min.y {
            assert!(a.max.y <= b.min.y, "{} and {}", a.instance, b.instance);
        }
    }
    // The person is told of those with a stated position, and only of them.
    assert!(open.moved.contains(&p("sensor")), "{:?}", open.moved);
    for path in &open.moved {
        assert!(options.placements.contains_key(path), "{path}");
        assert_ne!(symbol(&open, &path.to_string()).aside, Point2::ORIGIN);
    }
}

#[test]
fn an_open_block_shows_the_open_blocks_of_its_own_sheet() {
    let outer = view(&build(&format!("{PLACED}expand(x)\n")), "");
    assert!(
        outer.objects.iter().any(|o| o.path == "x.y") && !outer.objects.iter().any(|o| o.path == "x.y.r")
    );
    // `Outer` states that `y` is open: the same file, since all modules of a file share one.
    let build = build(&format!("{PLACED}expand(x)\nexpand(x.y)\n"));
    let e = build.elaborated();
    let options = schematic_options(e, None);
    let realizer = Realizer::of(e);
    let root = realizer.realize(&Path::root(), &options);
    let sheets: Vec<String> = root.open.iter().map(|o| o.sheet.to_string()).collect();
    assert_eq!(sheets, ["x", "x.y"], "each before those inside it");
    let facing = |sheet: &str| Options {
        tab_side: if symbol(&root, sheet).mirror {
            Side::Left
        } else {
            Side::Right
        },
        ..options.clone()
    };
    assert_inside(&root, &realizer.realize(&p("x"), &facing("x")), "x");
    let inner = realizer.realize(&p("x.y"), &facing("x.y"));
    assert_inside(&root, &inner, "x.y");

    let scene = view(&build, "");
    let block = |path: &str| {
        let open = scene.header.open.iter().find(|o| o.sheet == path).unwrap();
        open.block.as_ref().unwrap().component.clone()
    };
    assert_eq!(
        (block("x"), block("x.y")),
        ("Outer".to_owned(), "Inner".to_owned())
    );
    let placed: BTreeMap<&str, Option<&str>> = scene
        .objects
        .iter()
        .map(|o| (o.path.as_str(), o.place_as.as_deref()))
        .collect();
    assert_eq!(placed["up"], None);
    assert_eq!(placed["x.q"], Some("Outer.q"));
    assert_eq!(placed["x.y.r"], Some("Inner.r"));
    // A point of the view is a point of the sheet it lies on.
    for (path, sheet) in [("x.q", "x"), ("x.y.r", "x.y")] {
        let object = scene.objects.iter().find(|o| o.path == path).unwrap();
        let on = scene.sheet_of(path).unwrap();
        assert_eq!(on.sheet, sheet);
        assert_eq!(scene.sheet_at(object.at).map(|s| s.sheet.as_str()), Some(sheet));
        assert_eq!(on.home(object.at), object.home(object.at), "{path}");
    }
}

/// Opening a block asks for no arrangement: the pins of the sheet are those of the closed one.
#[test]
fn opening_a_block_changes_no_pin() {
    let (closed, open) = (build(PLACED), build(&format!("{PLACED}expand(x)\n")));
    for sheet in [Path::root(), p("x")] {
        let nets = |b: &Build| {
            zap_geom::schematic::DesignNets::new(&b.elaborated().design)
                .nets()
                .len()
        };
        assert_eq!(nets(&closed), nets(&open));
        let (a, b) = (closed.arrangement(&sheet), open.arrangement(&sheet));
        assert_eq!(
            a.pinned(None).map(|f| f.to_text()),
            b.pinned(None).map(|f| f.to_text())
        );
    }
}
