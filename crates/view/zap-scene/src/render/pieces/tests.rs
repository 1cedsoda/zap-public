use std::sync::Arc;

use super::{LARGE, Run, cut};
use crate::{Circle, Item, PickId};
use zap_base::num::{Nm, Point2};

fn run(pick: u64, items: usize) -> Run {
    let dot = Circle {
        center: Point2::new(Nm(0), Nm(0)),
        radius: Nm(1),
    };
    Arc::new(vec![Item::new(dot).with_pick(PickId(pick)); items])
}

/// Taking one run out leaves all pieces but the ones it touched.
#[test]
fn a_run_that_leaves_changes_the_pieces_next_to_it() {
    let runs: Vec<Run> = (0..5_000).map(|pick| run(pick, 1)).collect();
    let before = cut(&runs);
    assert!((50..500).contains(&before.len()), "{} pieces", before.len());
    assert_eq!(before.concat(), runs);
    for gone in [0, 1, 777, 2_500, 4_999] {
        let mut rest = runs.clone();
        rest.remove(gone);
        let after = cut(&rest);
        assert_eq!(after.concat(), rest);
        let new = after.iter().filter(|piece| !before.contains(piece)).count();
        assert!(new <= 1, "{new} new pieces without {gone}");
    }
}

#[test]
fn a_large_run_is_a_piece_of_its_own() {
    let runs = [run(1, 1), run(2, LARGE), run(3, 1)];
    let lengths: Vec<usize> = cut(&runs).iter().map(|piece| piece.len()).collect();
    assert_eq!(lengths, [1, 1, 1]);
    assert!(cut(&[]).is_empty());
}
