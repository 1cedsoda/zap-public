use super::roots;

#[test]
fn an_item_joining_two_trees_puts_all_its_unknowns_in_one_subsystem() {
    // The first item links 0 and 5, the second 1 and 3. The third then joins 2, 3, 4 and 5: merging its
    // unknowns into a root found once at the start detaches the tree of 3 when the root of 5 (0) comes in.
    let items = [&[0u32, 5][..], &[1, 3][..], &[2, 3, 4, 5][..]];
    let r = roots(6, items);
    assert_eq!(r, vec![0; 6]);
}

#[test]
fn items_without_shared_unknowns_stay_apart() {
    let items = [&[0u32, 1][..], &[2, 3][..], &[][..], &[4][..]];
    assert_eq!(roots(5, items), vec![0, 0, 2, 2, 4]);
}

#[test]
fn roots_do_not_depend_on_item_order() {
    let items = [&[0u32, 5][..], &[1, 3][..], &[2, 3, 4, 5][..], &[6, 7][..]];
    let forward = roots(8, items);
    let mut reversed = items;
    reversed.reverse();
    assert_eq!(roots(8, reversed), forward);
}
