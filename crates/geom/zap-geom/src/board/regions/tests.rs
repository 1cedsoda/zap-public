use zap_base::num::Nm;

use super::*;
use crate::board::copper::{LaidBy, Via, ViaMake};
use crate::footprint::Drill;
use crate::sketch::Polygon;
use crate::stack::{ViaKind, library};

const fn mm(n: i64) -> Nm {
    Nm(n * 1_000_000)
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Shape {
    let at = |x, y| Point2::new(mm(x), mm(y));
    Shape::rect(at(x0, y0), at(x1, y1)).expect("in range")
}

/// Four rigid layers on 20 mm, and a tail of 10 mm that continues `L2` and `L3`.
fn rigid_flex() -> Board {
    let (rigid, tail) = library::rigid_flex4();
    let stackup = rigid.stackup().clone();
    let corners = [(0, 0), (30, 0), (30, 10), (0, 10)];
    let corners = corners.map(|(x, y)| Point2::new(mm(x), mm(y)));
    let mut board = Board::new(Polygon::new(corners.to_vec()), stackup);
    board.regions.regions = vec![
        Region::new("rigid", rigid, rect(0, 0, 20, 10)),
        Region::new("tail", tail, rect(20, 0, 30, 10)).continuing([(0, 1), (1, 2)]),
    ];
    board
}

fn names(board: &Board, layers: &[usize]) -> Vec<String> {
    let name = |i: &usize| board.stackup.layer(*i).expect("a layer").name.clone();
    layers.iter().map(name).collect()
}

#[test]
fn a_tail_has_the_copper_it_continues() {
    let board = rigid_flex();
    let (rigid, tail) = (Point2::new(mm(5), mm(5)), Point2::new(mm(25), mm(5)));
    assert_eq!(names(&board, &board.copper_at(rigid)), ["L1", "L2", "L3", "L4"]);
    assert_eq!(names(&board, &board.copper_at(tail)), ["L2", "L3"]);
    let pad = |kind, side| names(&board, &board.pad_layers(kind, side, tail));
    assert_eq!(pad(PadKind::Smd, Side::Top), ["L2"]);
    assert_eq!(pad(PadKind::Smd, Side::Bottom), ["L3"]);
    let drill = Drill::round(Nm(300_000));
    assert_eq!(pad(PadKind::Plated(drill), Side::Top), ["L2", "L3"]);
}

#[test]
fn a_role_is_one_of_the_region_where_the_statement_lies() {
    let board = rigid_flex();
    let on = |role: ZoneLayer, area: Shape| {
        let layer = board.layer_of(&role, |region| region.intersection(&area).area() > 0);
        layer.map(|l| names(&board, &[l]).remove(0))
    };
    let (rigid, tail, both) = (rect(1, 1, 5, 5), rect(22, 1, 28, 5), rect(10, 1, 28, 5));
    assert_eq!(on(ZoneLayer::Top, rigid.clone()).as_deref(), Some("L1"));
    assert_eq!(on(ZoneLayer::Top, tail.clone()).as_deref(), Some("L2"));
    assert_eq!(on(ZoneLayer::Bottom, tail.clone()).as_deref(), Some("L3"));
    // The tail has no inner copper; the rigid part has.
    assert_eq!(on(ZoneLayer::Inner(1), tail), None);
    assert_eq!(on(ZoneLayer::Inner(1), both).as_deref(), Some("L2"));
    assert_eq!(on(ZoneLayer::Inner(3), rigid), None);
}

#[test]
fn a_layer_ends_where_its_regions_do() {
    let board = rigid_flex();
    let layer = |name: &str| board.stackup.index_of(name).expect("a layer");
    let area = board.copper_area(layer("L1")).expect("not everywhere");
    assert_eq!(area.area(), rect(0, 0, 20, 10).area());
    assert_eq!(board.copper_area(layer("L2")), None);
    let without: Vec<&str> = board
        .regions_without(layer("L4"))
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(without, ["tail"]);
}

#[test]
fn a_board_without_regions_has_its_stackup_everywhere() {
    let board = Board::rectangle(mm(10), mm(10), crate::layers::Stackup::four_layer_fr4());
    let anywhere = Point2::new(mm(50), mm(50));
    assert_eq!(board.copper_at(anywhere), board.stackup.copper());
    assert_eq!(board.stack().regions.len(), 1);
    assert_eq!(
        board.layer_of(&ZoneLayer::Inner(2), |_| false),
        board.stackup.index_of("L3")
    );
}

#[test]
fn a_via_through_all_layers_of_its_region_is_a_through_via() {
    let board = rigid_flex();
    let kind = |at: Point2, from: usize, to: usize| {
        let via = Via {
            at,
            drill: Nm(200_000),
            diameter: Nm(450_000),
            from,
            to,
            net: None,
            by: LaidBy::Hand,
            make: ViaMake::default(),
        };
        via.style(&board).expect("copper layers").kind
    };
    let copper = board.stackup.copper();
    let (rigid, tail) = (Point2::new(mm(5), mm(5)), Point2::new(mm(25), mm(5)));
    assert_eq!(kind(rigid, copper[0], copper[3]), ViaKind::Through);
    assert_eq!(kind(rigid, copper[1], copper[2]), ViaKind::Buried);
    assert_eq!(kind(tail, copper[1], copper[2]), ViaKind::Through);
}
