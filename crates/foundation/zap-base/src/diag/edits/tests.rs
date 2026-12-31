use super::*;

fn e(start: u32, end: u32, insert: &str) -> TextEdit {
    TextEdit {
        start,
        end,
        insert: insert.to_owned(),
    }
}

#[test]
fn apply_and_inverse_round_trip() {
    let text = "let a = 1\nlet b = 2\n";
    let edits = vec![e(8, 9, "10"), e(10, 10, "// c\n")];
    let after = apply(text, &edits).unwrap();
    assert_eq!(after, "let a = 10\n// c\nlet b = 2\n");
    let back = inverse(text, &edits).unwrap();
    assert_eq!(apply(&after, &back).unwrap(), text);
}

#[test]
fn compose_keeps_separate_edits_separate() {
    let text = "aaaa\nbbbb\ncccc\n";
    let first = vec![e(0, 4, "AA")];
    // Against "AA\nbbbb\ncccc\n": replace `cccc`.
    let second = vec![e(8, 12, "C")];
    let both = compose(text, &first, &second).unwrap();
    assert_eq!(both, vec![e(0, 4, "AA"), e(10, 14, "C")]);
    assert_eq!(apply(text, &both).unwrap(), "AA\nbbbb\nC\n");
}

#[test]
fn compose_edit_inside_inserted_text() {
    let text = "x\n";
    let first = vec![e(2, 2, "let a = 1\n")];
    let second = vec![e(10, 11, "2")];
    let both = compose(text, &first, &second).unwrap();
    assert_eq!(apply(text, &both).unwrap(), "x\nlet a = 2\n");
    assert_eq!(both, vec![e(2, 2, "let a = 2\n")]);
}

#[test]
fn compose_that_cancels_is_empty() {
    let text = "abc";
    let first = vec![e(1, 2, "XY")];
    let second = vec![e(1, 3, "b")];
    assert_eq!(compose(text, &first, &second).unwrap(), Vec::new());
}

#[test]
fn rebase_shifts_and_detects_conflicts() {
    let stored = vec![e(10, 12, "zz")];
    assert_eq!(
        rebase(&stored, &[e(0, 2, "abcd")]).unwrap(),
        vec![e(12, 14, "zz")]
    );
    assert_eq!(rebase(&stored, &[e(20, 21, "")]).unwrap(), stored);
    assert!(rebase(&stored, &[e(11, 13, "")]).is_none());
    // An insertion right at the start of the stored range goes before it.
    assert_eq!(rebase(&stored, &[e(10, 10, "q")]).unwrap(), vec![e(11, 13, "zz")]);
}

#[test]
fn normalize_rejects_overlap() {
    assert!(normalize(vec![e(0, 3, "a"), e(2, 4, "b")]).is_none());
    assert!(normalize(vec![e(2, 2, "a"), e(2, 2, "b")]).is_none());
    assert_eq!(
        normalize(vec![e(5, 6, "b"), e(0, 1, "a"), e(3, 3, "")]).unwrap(),
        vec![e(0, 1, "a"), e(5, 6, "b")]
    );
}

#[test]
fn same_offset_insertions_agree_on_one_order() {
    let text = "ab";
    let a = vec![e(1, 1, "X")];
    let b = vec![e(1, 1, "Y")];
    // `a` first in both directions: `b` moved past `a` (through first) and `a` past `b` (through second).
    let b_after_a = rebase_tie(&b, &a, true).unwrap();
    let a_after_b = rebase_tie(&a, &b, false).unwrap();
    let one = apply(&apply(text, &a).unwrap(), &b_after_a).unwrap();
    let two = apply(&apply(text, &b).unwrap(), &a_after_b).unwrap();
    assert_eq!(one, "aXYb");
    assert_eq!(one, two);
}

mod laws {
    use proptest::prelude::*;

    use super::super::{TextEdit, apply, compose, inverse, rebase_tie};

    /// Sorted edits on a text of `len` bytes, at least one byte apart, from raw (gap, delete, insert).
    fn edits_for(len: usize, raw: &[(u8, u8, String)]) -> Vec<TextEdit> {
        let mut out = Vec::new();
        let mut pos = 0usize;
        for (gap, del, insert) in raw {
            let start = pos + usize::from(*gap % 4);
            let end = start + usize::from(*del % 4);
            if end > len {
                break;
            }
            out.push(TextEdit {
                start: start as u32,
                end: end as u32,
                insert: insert.clone(),
            });
            pos = end + 1;
        }
        out
    }

    fn raw() -> impl Strategy<Value = Vec<(u8, u8, String)>> {
        proptest::collection::vec((any::<u8>(), any::<u8>(), "[a-z]{0,3}"), 0..6)
    }

    proptest! {
        #[test]
        fn inverse_undoes(text in "[a-z\n]{0,24}", r in raw()) {
            let edits = edits_for(text.len(), &r);
            let after = apply(&text, &edits).unwrap();
            let back = inverse(&text, &edits).unwrap();
            prop_assert_eq!(apply(&after, &back).unwrap(), text);
        }

        #[test]
        fn compose_is_sequencing(text in "[a-z\n]{0,24}", ra in raw(), rb in raw()) {
            let a = edits_for(text.len(), &ra);
            let mid = apply(&text, &a).unwrap();
            let b = edits_for(mid.len(), &rb);
            let end = apply(&mid, &b).unwrap();
            let both = compose(&text, &a, &b).unwrap();
            prop_assert_eq!(apply(&text, &both).unwrap(), end);
        }

        /// TP1: both orders of two concurrent changes give the same text when the rebase succeeds.
        #[test]
        fn rebase_converges(text in "[a-z\n]{0,24}", ra in raw(), rb in raw()) {
            let a = edits_for(text.len(), &ra);
            let b = edits_for(text.len(), &rb);
            if let (Some(b2), Some(a2)) = (rebase_tie(&b, &a, true), rebase_tie(&a, &b, false)) {
                let one = apply(&apply(&text, &a).unwrap(), &b2).unwrap();
                let two = apply(&apply(&text, &b).unwrap(), &a2).unwrap();
                prop_assert_eq!(one, two);
            }
        }
    }
}
