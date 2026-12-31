use super::*;

fn nm(v: i64) -> Nm {
    Nm(v)
}

#[test]
fn quarter_turns_use_standard_apertures() {
    let rect = PadShape::Rect { w: nm(2), h: nm(1) };
    assert_eq!(Aperture::of(rect, Angle(0)), Some(Aperture::Rect(nm(2), nm(1))));
    assert_eq!(
        Aperture::of(rect, Angle(90_000_000)),
        Some(Aperture::Rect(nm(1), nm(2)))
    );
    assert_eq!(
        Aperture::of(rect, Angle(-90_000_000)),
        Some(Aperture::Rect(nm(1), nm(2)))
    );
    assert_eq!(
        Aperture::of(rect, Angle(180_000_000)),
        Some(Aperture::Rect(nm(2), nm(1)))
    );
    let oval = PadShape::Obround { w: nm(4), h: nm(4) };
    assert_eq!(Aperture::of(oval, Angle(33)), Some(Aperture::Circle(nm(4))));
}

#[test]
fn round_rects_degrade_to_simpler_shapes() {
    let sharp = PadShape::RoundRect {
        w: nm(20),
        h: nm(10),
        r: nm(0),
    };
    assert_eq!(
        Aperture::of(sharp, Angle(0)),
        Some(Aperture::Rect(nm(20), nm(10)))
    );
    let full = PadShape::RoundRect {
        w: nm(20),
        h: nm(10),
        r: nm(5),
    };
    assert_eq!(
        Aperture::of(full, Angle(0)),
        Some(Aperture::Obround(nm(20), nm(10)))
    );
    let rr = PadShape::RoundRect {
        w: nm(20),
        h: nm(10),
        r: nm(2),
    };
    assert_eq!(
        Aperture::of(rr, Angle(90_000_000)),
        Some(Aperture::RoundRect {
            diameter: nm(4),
            corners: [(3, -8), (3, 8), (-3, 8), (-3, -8)],
        })
    );
}

#[test]
fn other_angles_use_macros() {
    let rect = PadShape::Rect {
        w: nm(2_000),
        h: nm(2_000),
    };
    let Some(Aperture::RotRect { corners }) = Aperture::of(rect, Angle(45_000_000)) else {
        panic!("expected a rotated rectangle");
    };
    assert_eq!(corners[0], (0, -1414));
    let oval = PadShape::Obround {
        w: nm(3_000),
        h: nm(1_000),
    };
    let Some(Aperture::RotObround { diameter, ends }) = Aperture::of(oval, Angle(45_000_000)) else {
        panic!("expected a rotated obround");
    };
    assert_eq!(diameter, nm(1_000));
    assert_eq!(ends, [(-707, -707), (707, 707)]);
    assert_eq!(
        Aperture::RotObround { diameter, ends }.definition(),
        "RotObround,0.001X-0.000707X-0.000707X0.000707X0.000707"
    );
}
