use zap_base::num::{Angle, Nm, Point2};

use super::*;
use crate::gerber::model::{Flash, LayerFunction, PinRef, Region, Stroke};

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

fn square(x: i64, y: i64, s: i64) -> Vec<Point2> {
    vec![pt(x, y), pt(x + s, y), pt(x + s, y + s), pt(x, y + s)]
}

fn layer(objects: Vec<Object>) -> FabLayer {
    FabLayer {
        name: "L1".to_owned(),
        function: LayerFunction::Copper {
            position: 1,
            count: 2,
        },
        objects,
    }
}

fn net(name: &str) -> ObjectAttrs {
    ObjectAttrs {
        net: Some(name.to_owned()),
        ..ObjectAttrs::default()
    }
}

#[test]
fn regions_go_first_by_area_with_their_holes_cleared() {
    let island = Object::Region(Region {
        outer: square(40, 40, 20),
        holes: Vec::new(),
        function: Some(AperFunction::Conductor),
        attrs: net("b"),
    });
    let zone = Object::Region(Region {
        outer: square(0, 0, 100),
        holes: vec![square(30, 30, 40)],
        function: Some(AperFunction::Conductor),
        attrs: net("a"),
    });
    let track = Object::Stroke(Stroke {
        points: vec![pt(0, 0), pt(10, 0)],
        closed: false,
        width: Nm(5),
        function: Some(AperFunction::Conductor),
        attrs: net("a"),
    });
    let text = write(
        &layer(vec![island, track, zone]),
        &crate::gerber::Software::default(),
    );
    let zone_at = text.find("%TO.N,a*%").expect("zone");
    let clear_at = text.find("%LPC*%").expect("hole");
    let island_at = text.find("%TO.N,b*%").expect("island");
    assert!(zone_at < clear_at && clear_at < island_at, "{text}");
    assert!(text.contains("%TD.N*%"), "{text}");
    // The region function stays in force across the net change: no blanket `%TD*%`.
    assert!(!text.contains("%TD*%"), "{text}");
    assert!(text.contains("G36*\nX0Y0D02*\nX100Y0D01*"), "{text}");
    assert!(text.contains("%ADD10C,0.000005*%"), "{text}");
}

#[test]
fn flashes_share_apertures_and_name_their_pins() {
    let flash = |x: i64, pad: &str| {
        Object::Flash(Flash {
            at: pt(x, 0),
            shape: PadShape::Rect {
                w: Nm(1_000_000),
                h: Nm(500_000),
            },
            rotation: Angle(270_000_000),
            function: Some(AperFunction::SmdPad),
            attrs: ObjectAttrs {
                net: Some(String::new()),
                pin: Some(PinRef {
                    reference: "u,1".to_owned(),
                    pad: pad.to_owned(),
                    pin: None,
                }),
                component: None,
            },
        })
    };
    let text = write(
        &layer(vec![flash(0, "1"), flash(10, "2")]),
        &crate::gerber::Software::default(),
    );
    assert_eq!(text.matches("%ADD").count(), 1, "{text}");
    assert!(text.contains("%ADD10R,0.5X1*%"), "{text}");
    assert!(text.contains("%TO.P,u\\u002C1,2*%"), "{text}");
    assert!(text.contains("%TO.N,N/C*%"));
    assert!(text.contains("%TF.GenerationSoftware,ZapDesigner,zap,"));
}

#[test]
fn growing_keeps_shapes() {
    let rr = PadShape::RoundRect {
        w: Nm(100),
        h: Nm(50),
        r: Nm(12),
    };
    assert_eq!(
        grown(rr, Nm(5)),
        Some(PadShape::RoundRect {
            w: Nm(110),
            h: Nm(60),
            r: Nm(17)
        })
    );
    assert_eq!(
        grown(rr, Nm(-20)),
        Some(PadShape::RoundRect {
            w: Nm(60),
            h: Nm(10),
            r: Nm(0)
        })
    );
    assert_eq!(grown(PadShape::Circle { diameter: Nm(10) }, Nm(-5)), None);
    assert_eq!(grown(rr, Nm(-1_000_000)), None);
}
