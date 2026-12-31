use std::collections::BTreeMap;

use zap_base::diag::Span;
use zap_model::{ComponentDef, Path, Placed, PortType};

use super::*;
use crate::board::Placements;
use crate::layers::Stackup;

fn at(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000_000), Nm(y * 1_000_000))
}

fn on_board(x: i64, y: i64) -> PlaceAnchor {
    PlaceAnchor::Offset {
        anchor: Box::new(PlaceAnchor::Origin(Path::root())),
        by: at(x, y),
    }
}

fn drawn(kind: DimensionKind) -> Option<Drawn> {
    let mut design = Design::new();
    design
        .define_component(ComponentDef::new("C").part().port("a", PortType::Net))
        .expect("C");
    design.define_component(ComponentDef::new("Top")).expect("Top");
    design
        .instantiate(Path::root(), "Top", Span::DETACHED)
        .expect("the root");
    let part = Path::parse("c").expect("a path");
    design
        .instantiate(part.clone(), "C", Span::DETACHED)
        .expect("a part");
    let mut board = Board::rectangle(Nm(60_000_000), Nm(40_000_000), Stackup::two_layer_fr4());
    board.placements =
        Placements::from_placed(&BTreeMap::from([(part, Placed::at(at(10, 5), Span::DETACHED))]));
    let spec = DimensionSpec {
        instance: Path::root(),
        kind,
        span: Span::DETACHED,
    };
    draw(
        &[spec],
        &design,
        &BoardLayout::default(),
        &board,
        &Footprints::default(),
    )
    .pop()
}

fn distance(a: PlaceAnchor, b: PlaceAnchor, along: Option<PlaceAxis>, offset: i64) -> DimensionKind {
    DimensionKind::Distance {
        a,
        b,
        along,
        offset: Nm(offset * 1_000_000),
    }
}

#[test]
fn a_distance_stands_beside_what_it_measures() {
    let of = drawn(distance(on_board(0, 0), on_board(3, 4), None, 2)).expect("drawn");
    assert_eq!(of.text, "5");
    let of = drawn(distance(on_board(0, 0), on_board(30, 4), Some(PlaceAxis::X), 3)).expect("drawn");
    assert_eq!((of.text.as_str(), of.rotation), ("30", Angle::ZERO));
    // The line lies above the higher point, its ends over the points.
    assert!(of.lines.contains(&vec![at(0, 7), at(30, 7)]), "{of:?}");
    let of = drawn(distance(on_board(30, 4), on_board(0, 0), Some(PlaceAxis::Y), -3)).expect("drawn");
    assert_eq!((of.text.as_str(), of.rotation), ("4", Angle(90_000_000)));
    assert!(of.lines.iter().flatten().all(|p| p.x.0 <= 30_000_000), "{of:?}");
}

#[test]
fn a_part_is_measured_where_it_lies() {
    let part = PlaceAnchor::Origin(Path::parse("c").expect("a path"));
    let of = drawn(distance(on_board(0, 0), part, Some(PlaceAxis::X), 3)).expect("drawn");
    assert_eq!(of.text, "10");
}

#[test]
fn what_has_no_extent_is_left_out() {
    assert_eq!(drawn(distance(on_board(1, 1), on_board(1, 1), None, 2)), None);
    let missing = PlaceAnchor::Origin(Path::parse("nobody").expect("a path"));
    assert_eq!(drawn(distance(on_board(1, 1), missing, None, 2)), None);
    let hole = PlaceAnchor::Center(Path::parse("c").expect("a path"));
    let round = DimensionKind::Round {
        of: Round::Hole(hole),
        measure: RoundMeasure::Diameter,
        toward: Angle::ZERO,
    };
    assert_eq!(drawn(round), None);
}

#[test]
fn angles_go_counterclockwise_and_circles_have_their_sign() {
    let angle = |a, b| DimensionKind::Angle {
        at: on_board(0, 0),
        a,
        b,
        radius: Nm(5_000_000),
    };
    let text = |kind| drawn(kind).expect("drawn").text;
    assert_eq!(text(angle(on_board(9, 0), on_board(9, 9))), "45°");
    assert_eq!(text(angle(on_board(9, 9), on_board(9, 0))), "315°");
    let round = |measure| DimensionKind::Round {
        of: Round::Circle {
            center: on_board(1, 1),
            radius: Nm(1_600_000),
        },
        measure,
        toward: Angle(45_000_000),
    };
    assert_eq!(text(round(RoundMeasure::Radius)), "R1.6");
    assert_eq!(text(round(RoundMeasure::Diameter)), "Ø3.2");
}

#[test]
fn an_ordinate_has_a_sign() {
    let of = drawn(DimensionKind::Ordinate {
        point: on_board(-7, 3),
        from: on_board(0, 0),
        along: PlaceAxis::X,
        offset: Nm(4_000_000),
    });
    let of = of.expect("drawn");
    assert_eq!((of.text.as_str(), of.rotation), ("-7", Angle(90_000_000)));
}

#[test]
fn the_size_of_the_board_stands_beyond_the_stated_ones_and_only_once() {
    let board = Board::rectangle(Nm(60_000_000), Nm(40_000_000), Stackup::two_layer_fr4());
    let texts = |stated: &[Drawn]| -> Vec<String> {
        let all = overall(&board, stated).into_iter();
        all.map(|d| d.text).collect()
    };
    assert_eq!(texts(&[]), ["60", "40"]);
    let corner = |x| on_board(x, -20);
    let part = drawn(distance(corner(-30), corner(0), Some(PlaceAxis::X), -4)).expect("drawn");
    let beyond = overall(&board, std::slice::from_ref(&part));
    let lowest = |d: &Drawn| d.lines.iter().flatten().map(|p| p.y).min();
    assert!(lowest(&beyond[0]) < lowest(&part), "{beyond:?}");
    let width = drawn(distance(corner(-30), corner(30), Some(PlaceAxis::X), -4)).expect("drawn");
    assert_eq!(texts(&[width]), ["40"]);
}
