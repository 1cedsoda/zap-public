use proptest::prelude::*;
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};

use super::*;
use crate::Circle;

fn dot(x: i64, pick: Option<u64>) -> Item {
    let mut item = Item::new(Circle {
        center: Point2::new(Nm(x), Nm(0)),
        radius: Nm(1),
    });
    item.pick = pick.map(PickId);
    item
}

fn dots() -> impl Strategy<Value = Vec<Item>> {
    let one = (0_i64..4, prop::option::of(0_u64..3)).prop_map(|(x, pick)| dot(x, pick));
    prop::collection::vec(one, 0..12)
}

fn is_canonical(items: &Items) -> bool {
    let pick = |run: &Arc<Vec<Item>>| run.first().map(|item| item.pick);
    let mut pairs = items.runs().windows(2);
    items.runs().iter().all(|run| !run.is_empty()) && pairs.all(|w| pick(&w[0]) != pick(&w[1]))
}

proptest! {
    #[test]
    fn items_stay_a_list_however_they_are_put_together(a in dots(), b in dots(), gone in 0_i64..4) {
        let (first, second) = (Items::from(a.clone()), Items::from(b.clone()));
        let mut list = [a, b].concat();

        let mut extended = first.clone();
        extended.extend(second.clone());
        let mut shared = first.clone();
        second.runs().iter().for_each(|run| shared.push_run(Arc::clone(run)));
        prop_assert_eq!(&extended, &Items::from(list.clone()));
        prop_assert_eq!(&shared, &extended);
        prop_assert_eq!(shared.len(), list.len());
        prop_assert_eq!(shared.is_empty(), list.is_empty());
        // Neither changed what it was made from.
        prop_assert_eq!(first.into_iter().chain(second).collect::<Vec<_>>(), list.clone());

        let stays = |item: &Item| *item != dot(gone, item.pick.map(|p| p.0));
        shared.retain(stays);
        list.retain(stays);
        prop_assert!(is_canonical(&shared));
        prop_assert_eq!(shared.iter().cloned().collect::<Vec<_>>(), list.clone());
        prop_assert_eq!(shared, Items::from(list));
    }
}

#[test]
fn a_change_copies_only_the_runs_it_is_for() {
    let before = Items::from(vec![
        dot(0, Some(1)),
        dot(1, Some(2)),
        dot(2, Some(2)),
        dot(3, None),
    ]);
    let mut after = before.clone();
    after.change(
        |pick| (pick == Some(PickId(2))).then_some(Rgba::WHITE),
        |color, _, style| style.color = Some(*color),
    );
    let is_shared = |i: usize| Arc::ptr_eq(&before.runs()[i], &after.runs()[i]);
    assert_eq!([is_shared(0), is_shared(1), is_shared(2)], [true, false, true]);
    let colors: Vec<_> = after.iter().map(|item| item.style.color).collect();
    assert_eq!(colors, [None, Some(Rgba::WHITE), Some(Rgba::WHITE), None]);
    assert!(before.iter().all(|item| item.style.color.is_none()));
}
