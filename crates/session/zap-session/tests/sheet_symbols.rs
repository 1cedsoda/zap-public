//! The puzzle pieces of the hierarchy on the sensor node: the block `bar` in the root sheet, the port
//! tab in its own sheet, and both locked into each other when the block is drawn open. The drawings are
//! written to the test's temporary directory (`target/tmp/sheet-*.svg`).

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;

use zap_base::num::Point2;
use zap_geom::schematic::{Metrics, Xf, Xy, symbol};
use zap_lang::outcome::Elaborated;
use zap_model::Path;
use zap_model::schematic::{LabelKind, Side, SymbolKind};
use zap_scene::schematic::{PlacedSymbol, Schematic, layers};
use zap_scene::{Item, Scene, Shape};
use zap_session::schematic::Realizer;

use crate::designs;

fn p(text: &str) -> Path {
    Path::parse(text).unwrap()
}

fn sensor_node() -> Elaborated {
    designs::clean(&designs::example("sensor-node"))
}

fn save(name: &str, scene: &Scene) {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), zap_scene::to_svg(scene)).unwrap();
}

fn xy(p: Point2) -> Xy {
    (p.x.0, p.y.0)
}

/// The corner points of an area or a closed stroke.
fn corners(item: &Item) -> Option<Vec<Xy>> {
    match &item.shape {
        Shape::Polygon(area) => Some(area.outer.iter().copied().map(xy).collect()),
        Shape::Polyline(line) if line.closed => Some(line.points.iter().copied().map(xy).collect()),
        _ => None,
    }
}

/// Whether `layer` draws the closed outline `points`, whatever its first corner and direction.
fn draws(scene: &Scene, layer: zap_scene::LayerId, points: &[Xy]) -> bool {
    let want: BTreeSet<Xy> = points.iter().copied().collect();
    scene.layers[&layer]
        .items
        .iter()
        .filter_map(corners)
        .any(|have| have.len() == points.len() && have.into_iter().collect::<BTreeSet<_>>() == want)
}

fn unhatched(scene: &Scene) -> bool {
    scene
        .layers
        .values()
        .flat_map(|l| &l.items)
        .all(|i| i.style.hatch.is_none())
}

fn tab_of(sheet: &Schematic) -> &PlacedSymbol {
    let tabs: Vec<&PlacedSymbol> = sheet
        .symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::Port)
        .collect();
    assert_eq!(tabs.len(), 1, "one port tab per sheet");
    tabs[0]
}

const PORTS: [&str; 6] = [
    "bar.data[0]",
    "bar.data[1]",
    "bar.data[2]",
    "bar.data[3]",
    "bar.rail.gnd",
    "bar.rail.vcc",
];

#[test]
fn a_block_and_its_sheet_show_the_same_ports_on_one_edge_each() {
    let e = sensor_node();
    let options = zap_session::editor::views::schematic_options(&e, None);
    let realizer = Realizer::new(&e.design);
    let root = realizer.realize(&Path::root(), &options);
    save("sheet-root.svg", &root.scene);
    let bar = root.symbols.iter().find(|s| s.instance == p("bar")).unwrap();
    assert_eq!(bar.kind, SymbolKind::Block);
    // Mirrored in main.sch.zap: the ports face the microcontroller on the left.
    assert!(
        bar.pins.iter().all(|pin| pin.side == Side::Left),
        "{:?}",
        bar.pins
    );

    let sheet = realizer.realize(&p("bar"), &options);
    save("sheet-bar.svg", &sheet.scene);
    let tab = tab_of(&sheet);
    assert!(tab.pins.iter().all(|pin| pin.side == Side::Left));
    for symbol in [bar, tab] {
        let ports: Vec<String> = symbol.pins.iter().map(|pin| pin.path.to_string()).collect();
        assert_eq!(ports, PORTS);
    }
    assert!(unhatched(&root.scene) && unhatched(&sheet.scene));
    // Every port is wired or, on a rail, drawn with the rail's symbol: nothing falls back to a name.
    for pin in tab
        .pins
        .iter()
        .filter(|pin| pin.path.to_string().contains("data"))
    {
        let wired = sheet.wires.iter().any(|w| w.from == pin.at || w.to == pin.at);
        assert!(wired, "{} is not wired", pin.path);
    }
}

/// The tab stands outside of everything its sheet draws; the block drawn open ends in a notch that is the
/// edge of the tab, point for point, and its ports are the tab's, at the same heights.
#[test]
fn an_expanded_block_interlocks_with_the_tab_of_its_sheet() {
    let e = sensor_node();
    let realizer = Realizer::new(&e.design);
    for side in [Side::Right, Side::Left] {
        let left = side == Side::Left;
        let mut options = zap_session::editor::views::schematic_options(&e, None);
        options.placements.get_mut(&p("bar")).unwrap().mirror = left;
        let root = realizer.realize(&Path::root(), &options);
        save(
            &format!("sheet-bar-expanded-{side:?}.svg").to_lowercase(),
            &root.scene,
        );
        options.tab_side = side;
        let m = Metrics::of(&options);
        let sheet = realizer.realize(&p("bar"), &options);
        let open = &root.open[0];
        assert_eq!((root.open.len(), &open.sheet), (1, &p("bar")));
        let on_root = |points: &[Xy]| -> Vec<Xy> {
            let at = xy(open.at);
            points.iter().map(|q| (q.0 + at.0, q.1 + at.1)).collect()
        };

        // The tab as the sheet draws it, and the notch as the block draws it.
        let laid_nets = zap_geom::schematic::DesignNets::new(&e.design);
        let bar = p("bar");
        let laid = zap_solvers::schematic::lay_out(&laid_nets, &bar, &options);
        let t = laid.arranged.tab.unwrap();
        let place =
            |xf: Xf, points: Vec<Xy>| -> Vec<Xy> { points.into_iter().map(|p| xf.apply(p)).collect() };
        let shape = &laid.sheet.local[t].shape;
        let tab = place(laid.arranged.frames[t], symbol::outline(shape, m).unwrap());
        assert!(draws(&sheet.scene, layers::SYMBOLS, &tab));
        assert!(draws(&root.scene, layers::SYMBOLS, &on_root(&tab)));
        let frames: Vec<Vec<Xy>> = root.scene.layers[&layers::FRAMES]
            .items
            .iter()
            .filter_map(corners)
            .collect();
        let bump = on_root(&tab[1..5]);
        assert!(!frames.is_empty());
        for block in &frames {
            assert_eq!(block.len(), 8, "a rectangle with a notch");
            assert!(bump.iter().all(|q| block.contains(q)), "the bump fills the notch");
        }

        // Every port is wired whichever edge the tab stands at.
        assert!(
            sheet.labels.iter().all(|l| l.kind != LabelKind::Net),
            "{:?}",
            sheet.labels
        );
        // Nothing of the sheet but the tab reaches the wall, and all of it lies in the box.
        let wall = tab[2].0;
        let inside = |p: Xy| if left { p.0 > wall } else { p.0 < wall };
        let tab_symbol = tab_of(&sheet);
        for s in sheet.symbols.iter().filter(|s| s.kind != SymbolKind::Port) {
            assert!(
                inside(xy(s.min)) && inside(xy(s.max)),
                "{} reaches the tab",
                s.instance
            );
        }
        for w in &sheet.wires {
            assert!(inside(xy(w.from)) && inside(xy(w.to)), "{w:?} runs past the tab");
        }
        let (lo, hi) = sheet.scene.bounds_2d().unwrap();
        let drawn = on_root(&[xy(lo), xy(hi)]);
        let (lo, hi) = (drawn[0], drawn[1]);
        for block in &frames {
            let xs: Vec<i64> = block.iter().map(|p| p.0).collect();
            let ys: Vec<i64> = block.iter().map(|p| p.1).collect();
            assert!(*ys.iter().min().unwrap() < lo.1 && hi.1 < *ys.iter().max().unwrap());
            if left {
                assert!(hi.0 < *xs.iter().max().unwrap());
            } else {
                assert!(*xs.iter().min().unwrap() < lo.0);
            }
        }

        // The parent's wires meet the ports beyond the tab, in line with the pins inside.
        let block = root.symbols.iter().find(|s| s.instance == bar && s.open).unwrap();
        assert_eq!(block.mirror, left);
        assert_eq!(block.pins.len(), PORTS.len());
        for (outer, inner) in block.pins.iter().zip(&tab_symbol.pins) {
            let (at, within) = (xy(outer.at), on_root(&[xy(inner.at)])[0]);
            assert_eq!(outer.path, inner.path);
            assert_eq!(at.1, within.1);
            assert!(at.0 < lo.0 || at.0 > hi.0, "outside of everything drawn");
        }
    }
}
