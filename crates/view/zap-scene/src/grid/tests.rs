use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};

use crate::Grid;

fn grid(pitch: i64) -> Grid {
    Grid {
        pitch: Nm(pitch),
        origin: Point2::ORIGIN,
        color: Rgba::WHITE,
        width: Nm(1),
        dots: true,
    }
}

#[test]
fn steps_grow_with_the_zoom_and_nest() {
    let mm = 1_000_000;
    let g = grid(mm / 10);
    // 100 px per mm: the pitch itself is 10 px apart.
    assert_eq!(g.steps(10_000.0, 7.0), Some([Nm(mm / 10), Nm(mm / 2), Nm(mm)]));
    // 10 px per mm: 0.1 mm would be 1 px.
    assert_eq!(g.steps(100_000.0, 7.0), Some([Nm(mm), Nm(5 * mm), Nm(10 * mm)]));
    for zoom in 0..40 {
        let npp = 1.5f64.powi(zoom);
        let [a, b, c] = g.steps(npp, 7.0).unwrap();
        assert!(a.0 as f64 / npp >= 7.0);
        assert!(b.0 % a.0 == 0 && c.0 % b.0 == 0 && a.0 % g.pitch.0 == 0);
    }
    assert_eq!(grid(0).steps(1.0, 7.0), None);
}
