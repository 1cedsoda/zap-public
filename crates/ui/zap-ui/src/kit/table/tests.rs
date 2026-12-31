use core::cmp::Ordering;

use super::model::*;

fn bom() -> TableModel {
    TableModel::new(
        vec![
            Column::new("Ref", 80.0),
            Column::new("Value", 100.0).align_end(),
            Column::new("Note", 120.0).unsortable(),
        ],
        vec![
            vec![Cell::text("R10"), Cell::number("10kΩ", 10_000.0), Cell::text("a")],
            vec![Cell::text("R2"), Cell::number("4.7kΩ", 4_700.0), Cell::text("b")],
            vec![Cell::text("C1"), Cell::number("100nF", 1e-7), Cell::text("c")],
            vec![Cell::text("r3"), Cell::number("10kΩ", 10_000.0), Cell::text("d")],
        ],
    )
}

fn refs(t: &TableModel) -> Vec<String> {
    t.order()
        .iter()
        .map(|&r| t.rows()[r][0].text.to_string())
        .collect()
}

#[test]
fn natural_order() {
    assert_eq!(natural_cmp("R2", "R10"), Ordering::Less);
    assert_eq!(natural_cmp("R10", "R10"), Ordering::Equal);
    assert_eq!(natural_cmp("r3", "R10"), Ordering::Less);
    assert_eq!(natural_cmp("U1A", "U1B"), Ordering::Less);
    assert_eq!(
        natural_cmp("R007", "R7"),
        Ordering::Less,
        "ties break on the exact text"
    );
    assert_eq!(natural_cmp("R", "R1"), Ordering::Less);
}

#[test]
fn sort_cycles_ascending_descending_none() {
    let mut t = bom();
    t.cycle_sort(0);
    assert_eq!(refs(&t), vec!["C1", "R2", "r3", "R10"]);
    t.cycle_sort(0);
    assert_eq!(refs(&t), vec!["R10", "r3", "R2", "C1"]);
    t.cycle_sort(0);
    assert_eq!(t.sort(), None);
    assert_eq!(refs(&t), vec!["R10", "R2", "C1", "r3"]);
}

#[test]
fn numeric_sort_is_stable_for_equal_values() {
    let mut t = bom();
    t.cycle_sort(1);
    assert_eq!(refs(&t), vec!["C1", "R2", "R10", "r3"]);
    t.cycle_sort(1);
    assert_eq!(
        refs(&t),
        vec!["R10", "r3", "R2", "C1"],
        "equal keys keep data order"
    );
}

#[test]
fn unsortable_columns_ignore_clicks() {
    let mut t = bom();
    t.cycle_sort(2);
    assert_eq!(t.sort(), None);
    t.cycle_sort(9);
    assert_eq!(t.sort(), None);
}

#[test]
fn column_resize_stops_at_the_minimum() {
    let mut t = bom();
    assert!((t.resize_column(0, 30.0) - 110.0).abs() < 1e-3);
    assert!((t.resize_column(0, -500.0) - 40.0).abs() < 1e-3);
}

#[test]
fn selection_single_toggle_and_range() {
    let mut t = bom();
    t.cycle_sort(0); // C1 R2 r3 R10 -> row ids 2 1 3 0
    t.click(1, SelectModifiers::default());
    assert_eq!(t.selection(), vec![1]);
    t.click(
        3,
        SelectModifiers {
            range: true,
            toggle: false,
        },
    );
    assert_eq!(t.selection(), vec![0, 1, 3], "R2..R10 in display order");
    t.click(
        0,
        SelectModifiers {
            range: false,
            toggle: true,
        },
    );
    assert_eq!(t.selection(), vec![0, 1, 2, 3]);
    t.click(
        0,
        SelectModifiers {
            range: false,
            toggle: true,
        },
    );
    assert_eq!(t.selection(), vec![0, 1, 3]);
}

#[test]
fn keyboard_cursor_follows_sorting() {
    let mut t = bom();
    t.move_cursor(1, false);
    assert_eq!(t.cursor(), Some(0));
    assert_eq!(t.selection(), vec![0]);
    t.move_cursor(1, true);
    assert_eq!(t.selection(), vec![0, 1]);
    t.move_cursor(10, false);
    assert_eq!(t.cursor(), Some(3));
    t.cycle_sort(0);
    // Row 3 (r3) is the cursor row; after sorting it sits at display position 2.
    assert_eq!(t.cursor(), Some(2));
}
