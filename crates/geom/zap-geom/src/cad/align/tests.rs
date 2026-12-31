use std::sync::Arc;

use zap_base::num::{Angle, Nm, Point2};
use zap_base::world::ContentHash;

use crate::cad::align::{SeatRule, Up, by_pins, by_seating_plane, seat};
use crate::cad::tests::model;
use crate::cad::{EngineId, Model, ModelPart, PlacedModel, PlanarFace, Pose, SCHEMA};
use crate::footprint::{Bounds, Drill, Pad, PadKind, placeholder};

fn placed(model: &Model, pose: Pose) -> PlacedModel {
    PlacedModel::new(ContentHash::of(b""), Arc::new(model.clone()), pose).unwrap()
}

/// `model` turned and moved, as another program might have drawn it.
fn redrawn(model: &Model, pose: Pose) -> Model {
    let mut out = model.clone();
    for part in &mut out.parts {
        for p in &mut part.positions {
            *p = pose.apply(*p);
        }
    }
    let turn = Pose {
        rot: pose.rot,
        ..Pose::default()
    };
    for f in &mut out.planes {
        f.normal = turn.apply(f.normal.map(Nm)).map(|v| v.0);
        let (a, b) = (pose.apply(f.min), pose.apply(f.max));
        f.min = core::array::from_fn(|k| a[k].min(b[k]));
        f.max = core::array::from_fn(|k| a[k].max(b[k]));
    }
    out
}

/// Every way to turn a drawing by quarter turns (some twice), each at another place.
fn poses() -> impl Iterator<Item = Pose> {
    let quarter = |n: i64| Angle(n * 90_000_000);
    (0..64).map(move |i| Pose {
        at: [Nm(i * 1_234_567), Nm(-7_000_001), Nm(i * 333)],
        rot: [quarter(i % 4), quarter(i / 4 % 4), quarter(i / 16)],
    })
}

/// Lands of `size` at the `centers`, in micrometers.
fn lands(size: (i64, i64), centers: impl IntoIterator<Item = (i64, i64)>) -> Vec<Pad> {
    let um = |v: i64| Nm(v * 1000);
    let land = |(x, y)| Pad {
        center: Point2::new(um(x), um(y)),
        size: (um(size.0), um(size.1)),
        ..placeholder(1).pads.remove(0)
    };
    centers.into_iter().map(land).collect()
}

/// SO-8 at 1.27 mm.
fn so8() -> Vec<Pad> {
    let side = |x: i64, down: i64| (0..4).map(move |i| (x, down * (1905 - 1270 * i)));
    lands((1950, 600), side(-2475, 1).chain(side(2475, -1)))
}

/// Four posts in a row at 2.54 mm.
fn header() -> Vec<Pad> {
    {
        let mut posts = lands((1700, 1700), (0..4).map(|i| (0, 3810 - 2540 * i)));
        for post in &mut posts {
            post.kind = PadKind::Plated(Drill::round(Nm(1_000_000)));
        }
        posts
    }
}

#[test]
fn the_names_of_directions_read_back() {
    for up in Up::ALL {
        assert_eq!(Up::parse(up.name()), Some(up));
        let [sign, axis] = up.name().as_bytes() else {
            panic!("{up:?}");
        };
        let mut direction = [Nm::ZERO; 3];
        direction[usize::from(axis - b'x')] = Nm(if *sign == b'-' { -1 } else { 1 });
        for turns in 0..4 {
            assert_eq!(up.pose(turns).apply(direction), [Nm(0), Nm(0), Nm(1)], "{up:?}");
        }
    }
    assert_eq!(Up::parse("y"), Some(Up::PosY));
    assert_eq!(Up::parse("+w"), None);
}

#[test]
fn a_surface_mounted_part_stands_on_its_leads() {
    let so8 = model("so8");
    let aligned = by_seating_plane(&so8, Up::PosZ).unwrap();
    assert_eq!(aligned.seat.rule, SeatRule::Contacts);
    let (min, max) = placed(&so8, aligned.pose).bounds();
    assert_eq!(min, [Nm(-3_000_000), Nm(-2_450_000), Nm(0)]);
    assert_eq!(max, [Nm(3_000_000), Nm(2_450_000), Nm(1_500_000)]);
}

#[test]
fn a_through_hole_part_stands_on_its_housing_with_the_pins_below() {
    let header = model("header_inch");
    let aligned = by_seating_plane(&header, Up::PosY).unwrap();
    assert_eq!(aligned.seat.rule, SeatRule::Housing);
    let (min, max) = placed(&header, aligned.pose).bounds();
    assert_eq!((min[2], max[2]), (Nm(-3_000_000), Nm(8_540_000)));
}

/// A housing of 4 x 4 mm whose underside is 0.3 mm above the tip of something round.
#[test]
fn balls_carry_a_part_without_flat_contacts() {
    let um = |p: [i64; 3]| p.map(|v| Nm(v * 1000));
    let model = Model {
        schema: SCHEMA,
        engine: EngineId {
            name: "hand".to_owned(),
            version: "1".to_owned(),
            adapter: 1,
        },
        units: Vec::new(),
        parts: vec![ModelPart {
            name: String::new(),
            color: None,
            positions: vec![
                um([0, 0, 300]),
                um([4000, 0, 300]),
                um([4000, 4000, 1300]),
                um([2000, 2000, 0]),
            ],
            indices: vec![0, 1, 2, 0, 1, 3],
        }],
        planes: vec![PlanarFace {
            part: 0,
            normal: [0, 0, -1_000_000_000],
            area: 16_000_000,
            min: um([0, 0, 300]),
            max: um([4000, 4000, 300]),
        }],
        notes: Vec::new(),
    };
    let found = seat(&model, Up::PosZ).unwrap();
    assert_eq!((found.rule, found.height), (SeatRule::Lowest, Nm(0)));
}

#[test]
fn the_pads_find_direction_turn_and_position_however_the_file_is_drawn() {
    for (name, pads, below, height) in [
        ("so8", so8(), 0, 1_500_000),
        ("header_inch", header(), -3_000_000, 8_540_000),
    ] {
        let original = model(name);
        let middle = pads
            .iter()
            .map(Pad::bounds)
            .reduce(Bounds::union)
            .unwrap()
            .center();
        for pose in poses() {
            let model = redrawn(&original, pose);
            let fit = by_pins(&model, &pads).unwrap();
            assert_eq!(
                (fit.matched, fit.pads, fit.extra),
                (pads.len(), pads.len(), 0),
                "{name} {pose:?}"
            );
            let (min, max) = placed(&model, fit.aligned.pose).bounds();
            assert_eq!((min[2], max[2]), (Nm(below), Nm(height)), "{name} {pose:?}");
            // Both parts are symmetric, so the body is in the middle of its pads.
            for (lo, hi, at) in [(min[0], max[0], middle.x), (min[1], max[1], middle.y)] {
                assert!(
                    (lo.0 + hi.0 - 2 * at.0).abs() < 1000,
                    "{name} {pose:?}: {min:?} {max:?}"
                );
            }
            // Turned by half it looks the same: the pins do not show which one is pin 1.
            assert_eq!(fit.alternatives.len(), 1, "{name} {pose:?}");
        }
    }
}

#[test]
fn a_model_of_another_part_does_not_pass_for_a_fit() {
    for (name, pads) in [("header_inch", so8()), ("so8", header())] {
        let fit = by_pins(&model(name), &pads);
        assert!(fit.as_ref().is_none_or(|f| f.matched < f.pads), "{name}: {fit:?}");
    }
}
