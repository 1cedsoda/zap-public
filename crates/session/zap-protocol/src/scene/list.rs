//! What became of a list whose entries mostly stay in their order: a part that moved is one body and one object of
//! thousands.

use serde::{Deserialize, Serialize};

/// `remove` entries from `at` on (counted in the old list) gave way to `insert`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Splice<T> {
    pub at: usize,
    pub remove: usize,
    pub insert: Vec<T>,
}

/// How many entries of both lists together are looked at for the place where they agree again. Beyond it all up to the
/// common end is sent, so two lists with nothing in common do not take the square of their length.
const NEAR: usize = 64;

/// What makes `new` of `old`, in the order of the places; empty when they are equal.
pub(super) fn splices<T: Clone + PartialEq>(old: &[T], new: &[T]) -> Vec<Splice<T>> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let (mut old, mut new, mut at) = (&old[start..], &new[start..], start);
    let end = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b);
    let end = end.count();
    old = &old[..old.len() - end];
    new = &new[..new.len() - end];
    let mut out = Vec::new();
    while !(old.is_empty() && new.is_empty()) {
        let (remove, insert) = until_equal(old, new);
        out.push(Splice {
            at,
            remove,
            insert: new[..insert].to_vec(),
        });
        (old, new) = (&old[remove..], &new[insert..]);
        let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        (old, new) = (&old[same..], &new[same..]);
        at += remove + same;
    }
    out
}

/// How many entries to skip in each until both go on alike.
fn until_equal<T: PartialEq>(old: &[T], new: &[T]) -> (usize, usize) {
    for skipped in 1..=NEAR {
        for i in 0..=skipped {
            let j = skipped - i;
            if let (Some(a), Some(b)) = (old.get(i), new.get(j))
                && a == b
            {
                return (i, j);
            }
        }
    }
    (old.len(), new.len())
}

/// Makes the new list of the old one. Places the list does not have are skipped.
pub(super) fn apply<T: Clone>(list: &mut Vec<T>, splices: &[Splice<T>]) {
    if splices.is_empty() {
        return;
    }
    let mut old = std::mem::take(list).into_iter();
    let mut at = 0;
    for splice in splices {
        list.extend(old.by_ref().take(splice.at.saturating_sub(at)));
        old.by_ref().take(splice.remove).for_each(drop);
        list.extend(splice.insert.iter().cloned());
        at = splice.at.saturating_add(splice.remove);
    }
    list.extend(old);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn one_changed_entry_is_one_splice() {
        let old: Vec<u32> = (0..10_000).collect();
        let mut new = old.clone();
        new[5_000] = 1;
        new.insert(7_000, 2);
        let sent = splices(&old, &new);
        let short: Vec<_> = sent
            .iter()
            .map(|s| (s.at, s.remove, s.insert.as_slice()))
            .collect();
        assert_eq!(short, [(5_000, 1, &[1][..]), (7_000, 0, &[2][..])]);
    }

    #[test]
    fn a_long_run_that_came_is_sent_alone() {
        let old: Vec<u32> = (0..1_000).collect();
        let mut new = old.clone();
        new.splice(500..500, 5_000..5_400);
        let sent = splices(&old, &new);
        assert_eq!(sent.len(), 1);
        assert_eq!((sent[0].remove, sent[0].insert.len()), (0, 400));
    }

    proptest! {
        #[test]
        fn the_splices_make_the_new_list(
            old in prop::collection::vec(0u8..6, 0..200),
            new in prop::collection::vec(0u8..6, 0..200),
        ) {
            let mut list = old.clone();
            apply(&mut list, &splices(&old, &new));
            prop_assert_eq!(list, new);
        }
    }
}
