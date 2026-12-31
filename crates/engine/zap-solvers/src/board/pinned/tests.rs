use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::{CopperGeometry, CopperItem, LaidBy};
use zap_geom::board::fingerprint::Fingerprint;
use zap_geom::board::{Board, Footprints, Placements};
use zap_geom::layers::Stackup;
use zap_model::{ComponentDef, Design, Path, Placed, PortType};

use super::{Conflict, drop_joined, paths, rename_item};
use crate::designators::ID;
use crate::solver::{InputHash, Pin, PinFile, Pins};

#[test]
fn a_pin_of_a_board_on_a_panel_names_its_part_from_the_board_and_from_the_panel() {
    let mut pins: Pins<String> = Pins::default();
    pins.items
        .insert("r1".to_owned(), Pin::solved("R", "R1".to_owned()));
    let mut file = PinFile::new(ID);
    file.pin(
        ID,
        "Run:board[(0, 1)]",
        &InputHash::of(ID, &Fingerprint::new()),
        &pins,
    );
    let want = ["board[(0, 1)].r1", "r1"].map(|p| Path::parse(p).unwrap());
    assert_eq!(paths(&file), want.into());
}

#[test]
fn the_paths_in_the_name_of_a_wire_are_renamed() {
    let now = |path: &str| path.replace("u1", "mcu");
    for (item, to) in [
        ("u1.vdd -> c1.a", "mcu.vdd -> c1.a"),
        ("c1.a -> u1.vdd", "c1.a -> mcu.vdd"),
        ("fan u1.vdd", "fan mcu.vdd"),
        ("join u1.vdd -> u1.gnd", "join mcu.vdd -> mcu.gnd"),
        ("u1.sw: u1.lx -> n2", "mcu.sw: mcu.lx -> n2"),
        ("sw: u1 -> n2", "sw: u1 -> n2"),
        ("u1.usb: 0", "mcu.usb: 0"),
        ("u1[\"a: b -> c\"].x -> u1.y", "mcu[\"a: b -> c\"].x -> mcu.y"),
    ] {
        assert_eq!(rename_item("route", item, now), to);
    }
    assert_eq!(rename_item("place", "u1", now), "mcu");
}

#[test]
fn a_wire_without_a_way_is_open_only_while_nothing_else_joins_its_pins() {
    let mut design = Design::new();
    let resistor = ComponentDef::new("R").part();
    let resistor = resistor.port("a", PortType::Net).port("b", PortType::Net);
    design.define_component(resistor).unwrap();
    design.define_component(ComponentDef::new("Top")).unwrap();
    design.instantiate(Path::root(), "Top", Span::DETACHED).unwrap();
    let path = |text: &str| Path::parse(text).unwrap();
    design
        .declare_net(path("v"), PortType::Net, Span::DETACHED)
        .unwrap();
    let mm = |v: i64| Nm(v * 1_000_000);
    let mut placed = BTreeMap::new();
    for (name, x) in [("r1", 5), ("r2", 30)] {
        design.instantiate(path(name), "R", Span::DETACHED).unwrap();
        design
            .connect(path("v"), path(&format!("{name}.a")), Span::DETACHED)
            .unwrap();
        placed.insert(path(name), Placed::at(Point2::new(mm(x), mm(10)), Span::DETACHED));
    }
    let mut board = Board::rectangle(mm(40), mm(20), Stackup::two_layer_fr4());
    board.placements = Placements::from_placed(&placed);
    let left = |board: &Board| {
        let wire = |item: &str| Conflict {
            item: item.to_owned(),
            why: "every way is blocked".to_owned(),
        };
        let mut open = vec![wire("r1.a -> r2.a"), wire("bus: r1.a -> n2")];
        drop_joined(&mut open, &design, board, &Footprints::default());
        open.into_iter().map(|c| c.item).collect::<Vec<_>>()
    };
    assert_eq!(left(&board), ["r1.a -> r2.a", "bus: r1.a -> n2"]);
    board.copper.push(CopperItem {
        layer: board.stackup.copper()[0],
        net: Some("v".to_owned()),
        by: LaidBy::Hand,
        geometry: CopperGeometry::Track {
            points: vec![Point2::new(mm(0), mm(10)), Point2::new(mm(40), mm(10))],
            width: mm(1),
        },
    });
    assert_eq!(left(&board), ["bus: r1.a -> n2"]);
}
