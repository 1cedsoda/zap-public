use std::collections::BTreeSet;

use crate::PickId;

use super::{Hit, PickTable};

fn set(ids: &[u64]) -> BTreeSet<Hit> {
    ids.iter().map(|id| PickId(*id).into()).collect()
}

#[test]
fn new_ids_get_indices_in_id_order_starting_at_one() {
    let mut table = PickTable::default();
    table.sync(&set(&[900, 5, u64::MAX]));
    assert_eq!(table.index(PickId(5).into()), 1);
    assert_eq!(table.index(PickId(900).into()), 2);
    assert_eq!(table.index(PickId(u64::MAX).into()), 3);
    assert_eq!(table.id(3), Some(PickId(u64::MAX).into()));
    assert_eq!(table.id(0), None);
    assert_eq!(table.index(PickId(6).into()), 0);
}

#[test]
fn survivors_keep_their_index_and_freed_ones_are_reused() {
    let mut table = PickTable::default();
    table.sync(&set(&[1, 2, 3]));
    table.sync(&set(&[1, 3, 10, 11]));
    assert_eq!(table.index(PickId(1).into()), 1);
    assert_eq!(table.index(PickId(3).into()), 3);
    assert_eq!(
        table.index(PickId(10).into()),
        2,
        "the freed index 2 is reused first"
    );
    assert_eq!(table.index(PickId(11).into()), 4);
    assert_eq!(table.index(PickId(2).into()), 0);
    assert_eq!(table.id(2), Some(PickId(10).into()));
}
