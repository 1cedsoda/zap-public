use proptest::prelude::*;
use zap_base::num::Nm;

use super::*;

fn square(x: i64, y: i64, w: i64, h: i64) -> Shape {
    let p = |x: i64, y: i64| Point2::new(Nm(x), Nm(y));
    Shape::polygon(&[p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)]).unwrap()
}

type Boxes = Vec<(i64, i64, i64, i64, bool)>;

/// Boxes on a coarse grid put on and cut out one after another: corners touch, holes merge, pieces fall apart.
fn shape(boxes: &Boxes) -> Shape {
    boxes
        .iter()
        .fold(square(0, 0, 12, 12), |shape, &(x, y, w, h, cut)| {
            let one = square(x, y, w, h);
            if cut {
                shape.difference(&one)
            } else {
                shape.union(&one)
            }
        })
}

fn boxes() -> impl Strategy<Value = Boxes> {
    prop::collection::vec((-2_i64..13, -2_i64..13, 1_i64..5, 1_i64..5, any::<bool>()), 0..14)
}

proptest! {
    #[test]
    fn exchanging_the_edges_that_differ_gives_the_other_shape(a in boxes(), b in boxes(), more in boxes()) {
        // Shapes with much in common, and with little.
        for other in [[a.clone(), more].concat(), b] {
            let (a, b) = (shape(&a), shape(&other));
            let (was, is) = (a.edges(), b.edges());
            let gone = was.difference(&is).copied().collect();
            let come = is.difference(&was).copied().collect();
            prop_assert_eq!(a.patched(&gone, &come), Some(b));
        }
    }
}
/// A piece of copper in a hole that nothing happens to, while another hole of the polygon around it changes.
#[test]
fn a_piece_in_a_hole_stays() {
    let around = square(0, 0, 12, 12).difference(&square(2, 4, 5, 5));
    let piece = square(3, 5, 3, 3);
    let (with, bored) = (
        around.union(&piece),
        around.union(&piece.difference(&square(4, 6, 1, 1))),
    );
    let more = |shape: &Shape| shape.difference(&square(9, 1, 1, 1));
    // It comes, it stays while a hole in it goes, or comes.
    for (a, b) in [
        (around.clone(), more(&with)),
        (bored.clone(), more(&with)),
        (with, more(&bored)),
    ] {
        let (was, is) = (a.edges(), b.edges());
        let gone = was.difference(&is).copied().collect();
        let come = is.difference(&was).copied().collect();
        assert_eq!(a.patched(&gone, &come), Some(b));
    }
}

#[test]
fn edges_that_do_not_fit_are_refused() {
    let a = square(0, 0, 10, 10);
    let elsewhere = square(1, 1, 2, 2).edges();
    assert_eq!(
        a.patched(&elsewhere, &BTreeSet::new()),
        None,
        "it has no such edges"
    );
    let one = a.edges().into_iter().take(1).collect();
    assert_eq!(a.patched(&one, &BTreeSet::new()), None, "a gap is left");
}
