use zap_base::color::Rgba;
use zap_protocol::scene::SceneNet;
use zap_scene::{Fill, Layer, LayerId, Polygon, Polyline, Scene, Style};

use super::*;

fn net(name: &str, pins: &[&str], names: &[&str]) -> SceneNet {
    let own = |list: &[&str]| list.iter().map(|s| (*s).to_owned()).collect();
    SceneNet {
        name: name.to_owned(),
        color: Rgba::BLACK,
        pins: own(pins),
        names: own(names),
    }
}

/// `u1` and the block `bar` with `r[0]` and `d` in it; `bar.mid` stays inside the block.
fn table() -> NetTable {
    NetTable {
        nets: vec![
            net("bar.mid", &["bar.d.a", "bar.r[0].b"], &["bar.mid"]),
            net("gnd", &["bar.d.k", "u1.gnd"], &["bar.rail.gnd", "gnd"]),
            net("sig", &["bar.r[0].a", "u1.out"], &["bar.data", "sig"]),
            net("u1.nc", &["u1.nc"], &[]),
        ],
        blocks: vec!["bar".to_owned()],
    }
}

fn pick(kind: PickKind, name: &str) -> Pick {
    Pick {
        kind,
        name: name.to_owned(),
    }
}

fn names(table: &NetTable, target: &FocusTarget) -> Vec<String> {
    let nets = NetIndex::new(table).nets_of(target);
    nets.into_iter().map(|i| table.nets[i].name.clone()).collect()
}

#[test]
fn a_net_is_found_by_every_name_a_view_gives_it() {
    let table = table();
    let index = NetIndex::new(&table);
    let gnd = Some(FocusTarget::Net("gnd".to_owned()));
    for on in [
        pick(PickKind::Net, "gnd"),
        pick(PickKind::Net, "bar.rail.gnd"),
        pick(PickKind::Port, "bar.rail.gnd"),
        pick(PickKind::Pin, "u1.gnd"),
        pick(PickKind::Pad, "bar.d.k"),
    ] {
        assert_eq!(index.target(&on), gnd, "{on:?}");
    }
    assert_eq!(index.target(&pick(PickKind::Board, "")), None);
}

#[test]
fn a_part_focuses_all_its_nets_a_block_only_those_through_its_ports() {
    let table = table();
    let wiring = |path: &str| FocusTarget::Wiring(path.to_owned());
    assert_eq!(names(&table, &wiring("u1")), ["gnd", "sig", "u1.nc"]);
    assert_eq!(names(&table, &wiring("bar")), ["gnd", "sig"]);
    assert_eq!(names(&table, &wiring("bar.r[0]")), ["bar.mid", "sig"]);
    // One unit's symbol stands for its part.
    let unit = NetIndex::new(&table).target(&pick(PickKind::Instance, "u1.a"));
    assert_eq!(unit, Some(wiring("u1")));
}

#[test]
fn a_bus_focuses_every_net_it_carries() {
    let table = NetTable {
        nets: vec![
            net("mcu.i2c.scl", &["mcu.i2c.scl", "sensor.i2c.scl"], &[]),
            net("mcu.i2c.sda", &["mcu.i2c.sda", "sensor.i2c.sda"], &[]),
            net("mcu.irq", &["mcu.irq"], &[]),
        ],
        blocks: Vec::new(),
    };
    let index = NetIndex::new(&table);
    // From the line and from the pins at both of its ends.
    for on in [
        pick(PickKind::Bus, "mcu.i2c"),
        pick(PickKind::Pin, "mcu.i2c"),
        pick(PickKind::Pin, "sensor.i2c"),
    ] {
        let target = index.target(&on).unwrap();
        assert_eq!(names(&table, &target), ["mcu.i2c.scl", "mcu.i2c.sda"], "{on:?}");
    }
    assert_eq!(index.target(&pick(PickKind::Bus, "mcu.spi")), None);
}

#[test]
fn a_sticky_focus_takes_no_hover_and_ends() {
    let (a, b) = (FocusTarget::Net("a".to_owned()), FocusTarget::Net("b".to_owned()));
    let mut focus = FocusState::default();
    assert!(focus.hover(Canvas::Schematic, Some(a.clone())));
    assert!(!focus.hover(Canvas::Schematic, Some(a.clone())));
    assert_eq!(focus.shown(Canvas::Schematic), Some(&a));
    focus.stick(a.clone(), Some(Canvas::Schematic));
    assert!(!focus.hover(Canvas::Schematic, Some(b)));
    assert_eq!(focus.shown(Canvas::Schematic), Some(&a));
    assert!(focus.clear());
    assert!(!focus.clear());
    assert_eq!(focus.shown(Canvas::Schematic), None);
}

#[test]
fn a_canvas_shows_the_focus_of_the_other_when_it_follows() {
    let a = FocusTarget::Net("a".to_owned());
    let mut focus = FocusState::default();
    focus.hover(Canvas::Schematic, Some(a.clone()));
    assert_eq!(focus.shown(Canvas::Board), None);
    focus.set_following(Canvas::Board, true);
    assert_eq!(focus.shown(Canvas::Board), Some(&a));
    // The pointer is not on the board, so the board has no hover to end.
    assert!(!focus.hover(Canvas::Board, None));
    focus.stick(a.clone(), Some(Canvas::Board));
    assert_eq!(focus.shown(Canvas::Schematic), None);
    // Set by a command: everywhere.
    focus.stick(a.clone(), None);
    assert_eq!(focus.shown(Canvas::Schematic), Some(&a));
}

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn square(half: i64) -> Polygon {
    Polygon {
        outer: vec![at(-half, -half), at(half, -half), at(half, half), at(-half, half)].into(),
        holes: Vec::new(),
    }
}

#[test]
fn inside_a_courtyard_is_the_part_and_an_area_is_not_hovered() {
    let mut scene = Scene::new(Rgba::BLACK);
    let mut copper = Layer::new("top", LayerRole::Copper, Rgba::BLACK, 10);
    copper
        .items
        .push(Item::new(square(1000)).with_pick(PickId(1)).with_style(Style {
            color: Some(Rgba::new(0, 0, 0, 150)),
            ..Style::default()
        }));
    copper.items.push(
        Item::new(Polyline {
            points: vec![at(50, -900), at(50, 900)],
            width: Nm(10),
            cap: zap_scene::Cap::Round,
            closed: false,
        })
        .with_pick(PickId(2)),
    );
    let mut yard = Layer::new("courtyard", LayerRole::Courtyard, Rgba::BLACK, 20);
    yard.items
        .push(Item::new(square(200)).with_pick(PickId(3)).with_style(Style {
            fill: Fill::Outline { width: Nm(2) },
            ..Style::default()
        }));
    scene.layers.insert(LayerId(1), copper);
    scene.layers.insert(LayerId(2), yard);
    let picks = vec![
        (PickId(1), pick(PickKind::Net, "gnd")),
        (PickId(2), pick(PickKind::Net, "sig")),
        (PickId(3), pick(PickKind::Instance, "u1")),
    ];
    let snapshot = SceneSnapshot::new(ViewKey::Board, &scene, picks, Vec::new());
    let find = |p: Point2, areas: bool| {
        pick_for_focus(&snapshot, p, Nm(1), view::Shown::default(), areas).map(|p| p.name)
    };
    assert_eq!(find(at(0, 0), false).as_deref(), Some("u1"));
    assert_eq!(find(at(50, 0), false).as_deref(), Some("sig"));
    let part = |p: Point2| part_around(&snapshot, p, view::Shown::default()).map(|p| p.name.as_str());
    assert_eq!(
        part(at(50, 0)),
        Some("u1"),
        "a drag takes the part under the track"
    );
    assert_eq!(part(at(600, 0)), None);
    assert_eq!(find(at(600, 0), false), None);
    assert_eq!(find(at(600, 0), true).as_deref(), Some("gnd"));
}

#[test]
fn of_two_leads_in_reach_the_nearer_one_is_taken() {
    let lead = |y: i64, id: u64| {
        Item::new(Polyline {
            points: vec![at(0, y), at(100, y)],
            width: Nm(2),
            cap: zap_scene::Cap::Round,
            closed: false,
        })
        .with_pick(PickId(id))
    };
    let mut scene = Scene::new(Rgba::BLACK);
    let mut pins = Layer::new("pins", LayerRole::Drawing, Rgba::BLACK, 10);
    pins.items.extend([lead(10, 1), lead(0, 2)]);
    scene.layers.insert(LayerId(1), pins);
    let picks = vec![
        (PickId(1), pick(PickKind::Pin, "a1.en")),
        (PickId(2), pick(PickKind::Pin, "a1.vin")),
    ];
    let snapshot = SceneSnapshot::new(ViewKey::root_sheet(), &scene, picks, Vec::new());
    let taken = |y: i64| {
        view::nearest_kind_at(
            &snapshot,
            at(50, y),
            Nm(12),
            &[PickKind::Pin],
            view::Shown::default(),
        )
        .map(|p| p.name)
    };
    assert_eq!(taken(9).as_deref(), Some("a1.en"));
    assert_eq!(taken(1).as_deref(), Some("a1.vin"));
    assert_eq!(taken(40), None);
}
