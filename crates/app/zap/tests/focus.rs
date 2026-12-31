//! Net colors and cross-probing on the sensor node, from the scenes the editor server sends: both views
//! color every net alike, and a focus set in one lights the same nets in the other.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_base::color::Rgba;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_client::focus::{NetIndex, lit};
use zap_client::look::{BoardMode, Look};
use zap_client::{Canvas, FocusTarget, ViewState};
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_protocol::ViewKey;
use zap_protocol::scene::{Pick, PickKind, SceneSnapshot};
use zap_scene::{NetColors, PickId, Shape};

struct Views {
    root: SceneSnapshot,
    bar: SceneSnapshot,
    board: SceneSnapshot,
    /// The board without its copper, so every net has ratsnest lines: the sensor node is fully routed.
    unrouted: SceneSnapshot,
}

fn views() -> Views {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let mut builder = MemoryWorld::builder();
    let mut stack = vec![dir.clone()];
    while let Some(at) = stack.pop() {
        for entry in std::fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            let relative: &Path = path.strip_prefix(&dir).unwrap();
            if path.is_dir() {
                if !relative.starts_with("out") {
                    stack.push(path);
                }
            } else {
                let name = relative.to_str().unwrap().to_owned();
                builder = builder.file(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let world = ProjectWorld::new(builder.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new("src/main.zap").unwrap())
        .unwrap();
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    assert!(build.elaborated().elaborated);
    let mut board = build.layout().board.clone();
    board.copper.clear();
    board.vias.clear();
    let mut cache = zap_scene::board::SceneCache::default();
    let unrouted = {
        let shared = zap_session::editor::views::Shared::of(&build);
        let drawn =
            zap_session::editor::views::board_snapshot(&ViewKey::Board, &build, &board, &mut cache, &shared);
        (*drawn.scene).clone()
    };
    let view = |key: ViewKey| zap_session::editor::views::scene_of(&key, Some(&build)).unwrap();
    Views {
        root: view(ViewKey::root_sheet()),
        bar: view(ViewKey::Schematic {
            sheet: "bar".to_owned(),
        }),
        board: view(ViewKey::Board),
        unrouted,
    }
}

/// The colors the lines of each net are drawn in, by the net's name in the design.
fn line_colors(view: &SceneSnapshot, layer: impl Fn(&str) -> bool) -> BTreeMap<String, BTreeSet<Rgba>> {
    let index = NetIndex::new(&view.nets);
    let mut out: BTreeMap<String, BTreeSet<Rgba>> = BTreeMap::new();
    for l in view.layers.iter().filter(|l| layer(&l.info.name)) {
        for item in l.groups.iter().flat_map(|g| g.items.iter()) {
            let Some(pick) = item.pick.and_then(|id| view.pick(id)) else {
                continue;
            };
            if let (PickKind::Net, Shape::Polyline(_), Some(color)) =
                (pick.kind, &item.shape, item.style.color)
            {
                let net = &view.nets.nets[index.of_pick(pick).unwrap()];
                out.entry(net.name.clone()).or_default().insert(color);
            }
        }
    }
    out
}

#[test]
fn both_views_color_nets_alike() {
    let v = views();
    assert_eq!(v.root.nets, v.board.nets);
    assert_eq!(v.root.nets, v.bar.nets);
    let color = |name: &str| v.root.nets.nets.iter().find(|n| n.name == name).unwrap().color;
    let wires = line_colors(&v.root, |l| l == "wires");
    let inside = line_colors(&v.bar, |l| l == "wires");
    let rats = line_colors(&v.unrouted, |l| l == "Ratsnest");
    assert!(
        wires.len() > 5 && !inside.is_empty() && rats.len() > 5,
        "{} {} {}",
        wires.len(),
        inside.len(),
        rats.len()
    );
    for (net, drawn) in wires.iter().chain(&inside) {
        assert_eq!(drawn, &BTreeSet::from([color(net)]), "{net} on a sheet");
    }
    for (net, drawn) in &rats {
        assert_eq!(
            drawn,
            &BTreeSet::from([NetColors::on_board(color(net))]),
            "{net} on the board"
        );
    }
    let both = wires.keys().filter(|n| rats.contains_key(*n)).count();
    assert!(both > 3, "{both} nets drawn in both views");

    // Copper by net: each pad in the color its net has on the sheet.
    let mut scene = v.board.to_scene();
    let look = Look {
        mode: BoardMode::Nets,
        side: zap_client::layout::CopperSide::Top,
        single: false,
        focus: None,
        selection: &BTreeSet::new(),
        solid: false,
    };
    zap_client::look::apply(&mut scene, &v.board, &look);
    let top = zap_client::look::copper_layer(&v.board, look.side).unwrap();
    let index = NetIndex::new(&v.board.nets);
    let mut pads = 0;
    for item in &scene.layers[&top].items {
        let pick = v.board.pick(item.pick.unwrap()).unwrap();
        if let (PickKind::Pad, Some(net)) = (pick.kind, index.of_pick(pick)) {
            let expected = NetColors::on_board(v.board.nets.nets[net].color);
            assert_eq!(item.style.color, Some(expected), "{}", pick.name);
            pads += 1;
        }
    }
    assert!(pads > 100, "{pads} pads");
}

/// The nets lit in `view`, by the picks that are lit: what a person sees, not what was asked for.
fn seen(view: &SceneSnapshot, target: &FocusTarget) -> (BTreeSet<String>, BTreeSet<Pick>) {
    let index = NetIndex::new(&view.nets);
    let picks: BTreeSet<PickId> = lit(view, &index, target).picks;
    let picks: BTreeSet<Pick> = picks.iter().map(|id| view.pick(*id).unwrap().clone()).collect();
    let nets = picks
        .iter()
        .filter_map(|p| index.of_pick(p))
        .map(|i| view.nets.nets[i].name.clone())
        .collect();
    (nets, picks)
}

fn pick(kind: PickKind, name: &str) -> Pick {
    Pick {
        kind,
        name: name.to_owned(),
    }
}

/// What a double click on `on` in `from` puts in focus, as `to` shows it once it follows.
fn probed(from: &SceneSnapshot, on: &Pick, to: &SceneSnapshot) -> FocusTarget {
    assert!(
        from.picks.iter().any(|(_, p)| p == on),
        "{on:?} is not in {:?}",
        from.view
    );
    let target = NetIndex::new(&from.nets).target(on).unwrap();
    let mut state = ViewState::default();
    let (from, to) = (Canvas::from(&from.view), Canvas::from(&to.view));
    state.focus.set_following(to, true);
    state.focus.stick(target, Some(from));
    state.focus.shown(to).unwrap().clone()
}

#[test]
fn a_net_is_probed_from_the_schematic_to_the_board_and_back() {
    let v = views();
    // From a sheet to the board.
    let on_board = probed(&v.root, &pick(PickKind::Pin, "sensor.i2c.sda"), &v.board);
    let (nets, picks) = seen(&v.board, &on_board);
    assert_eq!(nets.len(), 1, "{nets:?}");
    for pad in ["mcu.gpio4", "r_sda.b", "sensor.i2c.sda"] {
        assert!(picks.contains(&pick(PickKind::Pad, pad)), "{pad} in {picks:?}");
    }
    assert!(!picks.contains(&pick(PickKind::Pad, "mcu.gpio5")));
    // And back from a pad.
    let on_sheet = probed(&v.board, &pick(PickKind::Pad, "r_sda.b"), &v.root);
    assert_eq!(on_sheet, on_board);
    let (back, picks) = seen(&v.root, &on_sheet);
    assert_eq!(back, nets);
    assert!(picks.contains(&pick(PickKind::Pin, "mcu.gpio4")));
    // From the sheet of a block, which calls the net by its port.
    let gnd = probed(&v.bar, &pick(PickKind::Net, "bar.rail.gnd"), &v.board);
    assert_eq!(gnd, FocusTarget::Net("gnd".to_owned()));
    assert!(seen(&v.board, &gnd).1.contains(&pick(PickKind::Pad, "ldo.gnd")));
}

#[test]
fn the_wiring_of_a_part_and_of_a_block_is_probed() {
    let v = views();
    let part = probed(&v.board, &pick(PickKind::Instance, "ldo"), &v.root);
    assert_eq!(part, FocusTarget::Wiring("ldo".to_owned()));
    let (nets, picks) = seen(&v.root, &part);
    assert_eq!(nets, ["gnd", "rail.vcc", "supply.vcc"].map(str::to_owned).into());
    assert!(picks.contains(&pick(PickKind::Instance, "ldo")));
    assert_eq!(seen(&v.board, &part).0, nets);

    let block = probed(&v.root, &pick(PickKind::Instance, "bar"), &v.board);
    let (nets, _) = seen(&v.board, &block);
    let index = NetIndex::new(&v.root.nets);
    let crossing: BTreeSet<String> = index
        .nets_of(&block)
        .into_iter()
        .map(|i| v.root.nets.nets[i].name.clone())
        .collect();
    assert_eq!(
        crossing.len(),
        6,
        "ground, supply and four data lines: {crossing:?}"
    );
    assert!(crossing.is_subset(&nets));
}
