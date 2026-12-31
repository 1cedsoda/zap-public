use zap_base::num::{Nm, Point2};
use zap_geom::poly::Shape;

use super::*;
use crate::gerber::model::Object;

fn pt(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x), Nm(y))
}

#[test]
fn constructed_copper_and_vias_join_the_layers() {
    let (d, b, f) = (
        crate::gerber::tests::design(),
        crate::gerber::tests::board(),
        crate::gerber::tests::footprints(),
    );
    let l1 = b.stackup.copper()[0];
    let l2 = b.stackup.copper()[1];
    let copper = [
        CopperItem {
            by: Default::default(),
            layer: l1,
            net: Some("sig".to_owned()),
            geometry: CopperGeometry::Track {
                points: vec![pt(0, 0), pt(1_000_000, 0)],
                width: Nm(200_000),
            },
        },
        CopperItem {
            by: Default::default(),
            layer: l2,
            net: None,
            geometry: CopperGeometry::Area(Shape::rect(pt(0, 0), pt(1_000, 1_000)).expect("rect")),
        },
    ];
    let vias = [Via {
        by: Default::default(),
        make: Default::default(),
        at: pt(500_000, 0),
        drill: Nm(300_000),
        diameter: Nm(600_000),
        from: l1,
        to: l2,
        net: Some("sig".to_owned()),
    }];
    let input = FabInput {
        copper: &copper,
        vias: &vias,
        ..FabInput::new("demo", &d, &b, &f)
    };
    let (data, _) = collect(&input);
    let top = data.layers.iter().find(|l| l.name == "L1").expect("L1");
    let bottom = data.layers.iter().find(|l| l.name == "L2").expect("L2");
    assert!(
        top.objects
            .iter()
            .any(|o| matches!(o, Object::Stroke(s) if s.function == Some(AperFunction::Conductor)))
    );
    assert!(
        bottom
            .objects
            .iter()
            .any(|o| matches!(o, Object::Region(r) if r.function == Some(AperFunction::NonConductor)))
    );
    for layer in [top, bottom] {
        assert!(
            layer
                .objects
                .iter()
                .any(|o| matches!(o, Object::Flash(f) if f.function == Some(AperFunction::ViaPad)))
        );
    }
    let pth = data.drills.iter().find(|s| s.plated).expect("pth");
    assert!(pth.holes.iter().any(|h| h.function == DrillFunction::ViaDrill));
}

#[test]
fn slots_follow_the_part_rotation() {
    let frame = Frame::new(
        zap_base::num::Vec2::new(Nm(0), Nm(0)),
        zap_base::num::Angle::RIGHT,
        false,
    );
    let drill = zap_geom::footprint::Drill {
        size: (Nm(2_000), Nm(1_000)),
    };
    let mut pad = Pad {
        number: "1".to_owned(),
        signal: None,
        center: pt(0, 0),
        size: (Nm(3_000), Nm(2_000)),
        shape: zap_geom::footprint::PadShape::Oval,
        kind: PadKind::Plated(drill),
        mask: Nm(0),
        paste: None,
        rotation: zap_base::num::Angle::ZERO,
        polygon: None,
    };
    let slot = |pad: &Pad| {
        let function = DrillFunction::ComponentDrill;
        let hole = drilled(&frame, pt(0, 0), pad, function, ObjectAttrs::default()).expect("hole");
        assert_eq!(hole.diameter, Nm(1_000));
        (hole.at, hole.end)
    };
    assert_eq!(slot(&pad), (pt(0, -500), Some(pt(0, 500))));
    // The turn of the pad comes on top.
    pad.rotation = zap_base::num::Angle::RIGHT;
    assert_eq!(slot(&pad), (pt(500, 0), Some(pt(-500, 0))));
}
