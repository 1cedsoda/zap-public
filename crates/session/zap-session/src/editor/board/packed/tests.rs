use std::collections::BTreeSet;

use zap_base::num::{Nm, Point2};
use zap_geom::board::copper::LaidBy;

use super::*;
use crate::editor::board::tests::layout;

fn track(n: i64) -> CopperItem {
    let at = |x: i64| Point2::new(Nm(x * 1_000_000), Nm(n * 250_000));
    CopperItem {
        layer: 0,
        net: Some(format!("n{}", n / 8)),
        geometry: CopperGeometry::Track {
            points: vec![at(0), at(3)],
            width: Nm(200_000),
        },
        by: LaidBy::Artwork(0),
    }
}

fn board(copper: &[CopperItem]) -> Board {
    let mut layout = Layout::clone(&layout());
    layout.board.copper = copper.to_vec();
    Board::new(Arc::new(layout))
}

fn runs(boards: &[Board]) -> Vec<&Run> {
    boards
        .iter()
        .flat_map(|board| board.runs.iter().flatten())
        .collect()
}

#[test]
fn boards_share_the_copper_an_edit_leaves_and_come_back_as_they_were() {
    let first: Vec<CopperItem> = (0..20_000).map(track).collect();
    let mut second = first.clone();
    // One piece goes, one comes, one gets another net at the same place.
    second.remove(3_000);
    second.insert(9_000, track(70_000));
    second[15_000].net = None;
    let copper = [first, second, Vec::new()];
    let mut boards: Vec<Board> = copper.iter().map(|copper| board(copper)).collect();
    // The first is packed on its own, the others beside it.
    pack(&mut [&mut boards[0]]);
    pack(&mut boards.iter_mut().collect::<Vec<_>>());

    let held = |boards: &[Board]| -> BTreeSet<_> {
        let runs = runs(boards).into_iter();
        runs.map(|run| Arc::as_ptr(run).cast::<CopperItem>()).collect()
    };
    let (alone, together) = (held(&boards[..1]).len(), held(&boards).len());
    assert!(alone > 40, "{alone} runs");
    // Each of the three changes is in one run, and a piece that comes or goes may be or have been the end of one.
    assert!(
        together <= alone + 6,
        "{together} runs, {alone} of the first board"
    );

    for (board, copper) in boards.iter_mut().zip(&copper) {
        assert_eq!(board.whole().board.copper, *copper);
    }
}

#[test]
fn a_board_in_use_stays_whole() {
    let copper: Vec<CopperItem> = (0..1_000).map(track).collect();
    let mut kept = board(&copper);
    let shown = kept.whole();
    pack(&mut [&mut kept]);
    assert_eq!(shown.board.copper, copper);
    assert!(kept.runs.is_none());
    drop(shown);
    pack(&mut [&mut kept]);
    assert!(kept.runs.is_some());
}
