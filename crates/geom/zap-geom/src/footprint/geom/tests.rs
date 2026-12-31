use zap_base::num::{Nm, Point2};

use crate::footprint::geom::{Bounds, rounded_rect, um};

fn p(x: i64, y: i64) -> Point2 {
    Point2::new(um(x), um(y))
}

#[test]
fn bounds_anchors() {
    let b = Bounds {
        min: p(-1000, -500),
        max: p(3000, 500),
    };
    assert_eq!(b.anchor("center"), Some(p(1000, 0)));
    assert_eq!(b.anchor("ne"), Some(p(3000, 500)));
    assert_eq!(b.anchor("w"), Some(p(-1000, 0)));
    assert_eq!(b.anchor("x"), None);
    assert_eq!(b.grow(um(100)).width(), um(4200));
}

#[test]
fn rounded_outlines_are_closed_ccw_and_inside_the_box() {
    let c = p(100, -200);
    let sharp = rounded_rect(c, um(500), um(300), Nm::ZERO);
    assert_eq!(sharp.len(), 4);
    let round = rounded_rect(c, um(500), um(300), um(100));
    assert_eq!(round.len(), 20);
    assert!(Point2::ring_area2(&round).is_some_and(|a| a > 0));
    let b = Bounds::of(&round).expect("points");
    assert_eq!(b, Bounds::around(c, um(500), um(300)));
    // A full radius: a stadium without repeated points.
    let stadium = rounded_rect(c, um(500), um(300), um(300));
    assert!(stadium.windows(2).all(|w| w[0] != w[1]));
    assert_ne!(stadium.first(), stadium.last());
    // A circle: both sides equal.
    let circle = rounded_rect(Point2::ORIGIN, um(500), um(500), um(500));
    assert_eq!(circle.len(), 16);
    assert!(circle.iter().any(|q| *q == p(500, 0)));
}
