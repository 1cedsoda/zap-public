use zap_base::num::{Nm, Point2};

use crate::board::Board;
use crate::footprint::{Area, Line};
use crate::layers::{Rel, SideKind, Stackup};
use crate::sketch::Frame;
use zap_model::Path;

fn part() -> Path {
    Path::parse("u").unwrap()
}

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1_000), Nm(y * 1_000))
}

fn board() -> Board {
    Board::rectangle(Nm(10_000_000), Nm(10_000_000), Stackup::two_layer_fr4())
}

fn rect(x0: i64, y0: i64, x1: i64, y1: i64) -> Line {
    Line {
        points: vec![pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)],
        width: Nm(100_000),
        closed: true,
    }
}

#[test]
fn a_line_inside_is_printed_as_it_is() {
    let line = rect(1_000, 1_000, 4_000, 4_000);
    let frame = Frame::IDENTITY;
    assert!(board().prints_whole(&frame, std::slice::from_ref(&line)));
    assert_eq!(
        board().printed(&part(), &frame, std::slice::from_ref(&line)),
        Some(vec![line])
    );
}

#[test]
fn a_body_beyond_the_edge_is_open_there() {
    let line = rect(-2_000, 1_000, 4_000, 4_000);
    let frame = Frame::IDENTITY;
    assert!(!board().prints_whole(&frame, std::slice::from_ref(&line)));
    // The ink ends at the edge: the line half its width before it.
    let points = vec![pt(50, 1_000), pt(4_000, 1_000), pt(4_000, 4_000), pt(50, 4_000)];
    let expected = Line {
        points,
        width: Nm(100_000),
        closed: false,
    };
    assert_eq!(board().printed(&part(), &frame, &[line]), Some(vec![expected]));
}

#[test]
fn a_filled_area_ends_at_the_edge_and_an_opening_does_not() {
    let area = |kind, x0| Area {
        kind,
        rel: Rel::Near,
        outer: rect(x0, 1_000, 4_000, 4_000).points,
        holes: Vec::new(),
    };
    let (frame, board) = (Frame::IDENTITY, board());
    let bounds = |found: &[Area]| {
        let xs = found.iter().flat_map(|a| a.outer.iter().map(|p| p.x));
        (xs.clone().min(), xs.max())
    };
    let silk = area(SideKind::Silk, -2_000);
    assert!(!board.fills_whole(&frame, std::slice::from_ref(&silk)));
    let found = board.filled(&part(), &frame, &silk).unwrap();
    assert_eq!(bounds(&found), (Some(Nm(0)), Some(Nm(4_000_000))));
    for whole in [area(SideKind::Silk, 1_000), area(SideKind::Mask, -2_000)] {
        assert!(board.fills_whole(&frame, std::slice::from_ref(&whole)));
        assert_eq!(board.filled(&part(), &frame, &whole), Some(vec![whole]));
    }
}

#[test]
fn a_cutout_is_not_printed_on_and_nothing_is_beside_the_board() {
    let mut board = board();
    board.outline.holes = vec![vec![
        pt(4_000, 4_000),
        pt(6_000, 4_000),
        pt(6_000, 6_000),
        pt(4_000, 6_000),
    ]];
    let across = Line {
        points: vec![pt(2_000, 5_000), pt(8_000, 5_000)],
        width: Nm(100_000),
        closed: false,
    };
    let found = board.printed(&part(), &Frame::IDENTITY, &[across]).unwrap();
    let ends: Vec<_> = found.iter().map(|l| (l.points[0], l.points[1])).collect();
    assert_eq!(
        ends,
        [
            (pt(2_000, 5_000), pt(3_950, 5_000)),
            (pt(6_050, 5_000), pt(8_000, 5_000))
        ]
    );
    let beside = rect(20_000, 20_000, 21_000, 21_000);
    assert_eq!(
        board.printed(&part(), &Frame::IDENTITY, &[beside]),
        Some(Vec::new())
    );
}
