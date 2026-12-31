use super::*;

fn orient(angle: i64, mirror_x: bool, mirror_y: bool) -> Orient {
    Orient {
        at: Pt { x: 100, y: 200 },
        angle: Angle(angle * 1_000_000),
        mirror_x,
        mirror_y,
    }
}

#[test]
fn library_points_land_on_the_sheet() {
    // A pin 10 to the right and 5 up in the library.
    let p = (Nm(10), Nm(5));
    assert_eq!(orient(0, false, false).apply(p), Pt { x: 110, y: 195 });
    // A quarter turn counterclockwise on screen: right becomes up.
    assert_eq!(orient(90, false, false).apply(p), Pt { x: 95, y: 190 });
    assert_eq!(orient(180, false, false).apply(p), Pt { x: 90, y: 205 });
    assert_eq!(orient(270, false, false).apply(p), Pt { x: 105, y: 210 });
    assert_eq!(orient(0, true, false).apply(p), Pt { x: 110, y: 205 });
    assert_eq!(orient(0, false, true).apply(p), Pt { x: 90, y: 195 });
}
