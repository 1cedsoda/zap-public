use zap_base::num::{Nm, Point2};

use crate::footprint::geom::um;
use crate::footprint::placeholder;

#[test]
fn placeholder_keeps_its_geometry() {
    let p = |x: i64, y: i64| Point2::new(um(x), um(y));
    let f = placeholder(8);
    let centers: Vec<Point2> = f.pads.iter().map(|pad| pad.center).collect();
    assert_eq!(centers[0], p(-1500, 1905));
    assert_eq!(centers[3], p(-1500, -1905));
    assert_eq!(centers[4], p(1500, -1905));
    assert_eq!(centers[7], p(1500, 1905));
    assert_eq!(
        f.courtyard_bounds().height(),
        Nm(2 * 1_905_000 + 600_000 + 500_000)
    );
    let two = placeholder(2);
    assert_eq!(two.courtyard_bounds().width(), um(4100));
    assert!(placeholder(0).pads.is_empty());
    assert_eq!(placeholder(1).pads[0].center, Point2::ORIGIN);
}
