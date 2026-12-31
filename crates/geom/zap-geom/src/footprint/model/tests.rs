use zap_base::num::{Nm, Point2};

use crate::footprint::geom::um;
use crate::footprint::model::{Axis, Body3d, Drill, Material, Pad, PadKind, PadShape, Solid};

fn pad(shape: PadShape, kind: PadKind) -> Pad {
    Pad {
        number: "1".into(),
        signal: None,
        center: Point2::new(um(1000), um(0)),
        size: (um(800), um(400)),
        shape,
        kind,
        mask: um(50),
        paste: Some(Nm::ZERO),
        rotation: zap_base::num::Angle::ZERO,
        polygon: None,
    }
}

#[test]
fn outlines_grow_and_shrink() {
    let rect = pad(PadShape::Rect, PadKind::Smd);
    let b = crate::footprint::Bounds::of(&rect.outline(um(50))).expect("points");
    assert_eq!((b.width(), b.height()), (um(900), um(500)));
    assert!(rect.outline(um(-300)).is_empty());
    let round = pad(PadShape::RoundRect { percent: 25 }, PadKind::Smd);
    assert_eq!(round.copper().len(), 20);
    let oval = pad(PadShape::Oval, PadKind::Smd);
    let b = crate::footprint::Bounds::of(&oval.copper()).expect("points");
    assert_eq!((b.width(), b.height()), (um(800), um(400)));
    let hole = pad(PadShape::Oval, PadKind::Hole(Drill::round(um(400))));
    assert!(hole.copper().is_empty());
    assert_eq!(hole.drill(), Some(Drill::round(um(400))));
}

#[test]
fn a_hole_turns_with_its_pad() {
    let slot = Drill {
        size: (um(600), um(200)),
    };
    let mut pad = pad(PadShape::Oval, PadKind::Plated(slot));
    let at = |x, y| Point2::new(um(x), um(y));
    assert_eq!(pad.bore(), Some((at(800, 0), at(1200, 0), um(200))));
    pad.rotation = zap_base::num::Angle::RIGHT;
    assert_eq!(pad.bore(), Some((at(1000, -200), at(1000, 200), um(200))));
    let b = crate::footprint::Bounds::of(&pad.drill_outline()).expect("points");
    assert_eq!((b.width(), b.height()), (um(200), um(600)));
    pad.kind = PadKind::Hole(Drill::round(um(400)));
    assert_eq!(pad.bore(), Some((at(1000, 0), at(1000, 0), um(400))));
    pad.kind = PadKind::Smd;
    assert_eq!((pad.bore(), pad.drill_outline().len()), (None, 0));
}

#[test]
fn a_radius_of_whole_percent_is_a_percentage_and_any_other_stays_exact() {
    let of = |radius: i64| PadShape::rounded(um(7000), Nm(radius));
    assert_eq!(of(1_750_000), PadShape::RoundRect { percent: 25 });
    assert_eq!(of(250_000), PadShape::Rounded { radius: um(250) });
    assert_eq!((of(0), of(3_500_000)), (PadShape::Rect, PadShape::Oval));
    for radius in [0, 250_000, 1_750_000, 3_500_000] {
        assert_eq!(of(radius).radius(um(7000)), Nm(radius));
    }
}

#[test]
fn body_bounds_and_height() {
    let mut body = Body3d::default();
    assert_eq!(body.height(), Nm::ZERO);
    body.push(
        Material::Epoxy,
        Solid::cuboid([um(-1), um(-2), um(0)], [um(1), um(2), um(3)]),
    );
    body.push(
        Material::Metal,
        Solid::Prism {
            axis: Axis::Y,
            profile: vec![
                Point2::new(um(0), um(0)),
                Point2::new(um(5), um(0)),
                Point2::new(um(5), um(4)),
            ],
            from: um(3),
            to: um(-3),
        },
    );
    assert_eq!(
        body.bounds(),
        Some(([um(-1), um(-3), um(0)], [um(5), um(3), um(4)]))
    );
    assert_eq!(body.height(), um(4));
}

#[test]
fn turned_and_polygon_pads_have_their_outline() {
    let mut p = pad(PadShape::Rect, PadKind::Smd);
    p.size = (Nm(2_000_000), Nm(1_000_000));
    p.rotation = zap_base::num::Angle(90_000_000);
    let b = p.bounds();
    assert_eq!(
        (b.max.x.0 - b.min.x.0, b.max.y.0 - b.min.y.0),
        (1_000_000, 2_000_000)
    );
    // A triangle grown by 0.1 mm keeps its corners on the bisectors and grows.
    p.rotation = zap_base::num::Angle::ZERO;
    p.polygon = Some(vec![
        Point2::new(Nm(0), Nm(0)),
        Point2::new(Nm(2_000_000), Nm(0)),
        Point2::new(Nm(0), Nm(2_000_000)),
    ]);
    assert_eq!(p.copper().len(), 3);
    let grown = p.outline(Nm(100_000));
    assert_eq!(grown[0], Point2::new(Nm(-100_000), Nm(-100_000)));
    assert!(grown[1].x.0 > 2_000_000);
    // Shrunk away: nothing left.
    assert!(p.outline(Nm(-1_000_000)).is_empty());
    // A far-side pad needs the far copper.
    let far = Pad {
        kind: PadKind::SmdFar,
        ..pad(PadShape::Rect, PadKind::Smd)
    };
    assert!(
        far.roles()
            .iter()
            .any(|r| r.role == crate::layers::Role::Far && !r.optional)
    );
}
