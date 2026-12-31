use zap_base::diag::Span;
use zap_base::num::{Angle, Nm};
use zap_model::Path;

use super::{Device, Mate, Misfit, beside_each_other, exit, hang, reach};
use crate::cad::Pose;
use crate::footprint::{Body3d, Material, Solid};

fn path(text: &str) -> Path {
    Path::parse(text).unwrap()
}

fn mm(x: i64, y: i64, z: i64) -> [Nm; 3] {
    [x, y, z].map(|v| Nm(v * 1_000_000))
}

fn pose(at: [Nm; 3], rot: [i64; 3]) -> Pose {
    Pose {
        at,
        rot: rot.map(|d| Angle(d * 1_000_000)),
    }
}

fn mate(name: &str, plug: &str, socket: &str) -> Mate {
    Mate {
        path: path(name),
        plug: path(plug),
        socket: path(socket),
        span: Span::DETACHED,
    }
}

/// Two boards with a connector in the middle of each, both upwards, 5 mm and 3 mm high.
fn stack() -> Device {
    Device {
        boards: vec![path("low"), path("high")],
        faces: [("low.j", 5), ("high.p", 3)]
            .map(|(part, z)| (path(part), pose(mm(0, 0, z), [0; 3])))
            .into(),
        mates: vec![mate("m", "high.p", "low.j")],
        ..Device::default()
    }
}

/// The connectors sit at (10, 20) on the boards, on their upper face at 1.6 mm.
fn on_board(_: &Path, _: &Path) -> Option<Pose> {
    Some(Pose {
        at: [Nm(10_000_000), Nm(20_000_000), Nm(1_600_000)],
        ..Pose::default()
    })
}

#[test]
fn a_mated_board_lies_face_to_face_on_the_other() {
    let made = stack().assemble(&on_board);
    assert!(made.misfits.is_empty() && made.faceless.is_empty());
    let (low, high) = (made.standing[&path("low")], made.standing[&path("high")]);
    assert_eq!((low.pose, low.group, high.group), (Pose::default(), 0, 0));
    // Contact 1 to contact 1: x stays, the board is turned over about it.
    let corner = high.pose.apply(mm(10, 20, 0));
    assert_eq!(
        corner,
        [
            Nm(10_000_000),
            Nm(20_000_000),
            Nm(1_600_000 + 8_000_000 + 1_600_000)
        ]
    );
    assert_eq!(
        high.pose.apply(mm(11, 21, 0))[..2],
        [Nm(11_000_000), Nm(19_000_000)]
    );
}

#[test]
fn what_is_placed_takes_what_is_mated_with_it_along() {
    let mut device = stack();
    let there = pose(mm(100, 0, 7), [0, 0, 90]);
    device.mounts.insert(path("high"), there);
    let made = device.assemble(&on_board);
    assert_eq!(made.standing[&path("high")].pose, there);
    let low = made.standing[&path("low")];
    assert_eq!(low.group, 0);
    let face = |board: &str, z| {
        let of = on_board(&path(board), &path("j")).unwrap();
        pose(mm(0, 0, z), [0; 3])
            .then(&of)
            .then(&made.standing[&path(board)].pose)
            .at
    };
    assert_eq!(face("low", 5), face("high", 3));
}

#[test]
fn two_places_that_do_not_meet_are_a_misfit() {
    let mut device = stack();
    device.mounts.insert(path("low"), Pose::default());
    let fits = stack().assemble(&on_board).standing[&path("high")].pose;
    device.mounts.insert(path("high"), fits);
    assert!(device.assemble(&on_board).misfits.is_empty());
    let off = Pose {
        at: [Nm(fits.at[0].0 + 2_000_000), fits.at[1], fits.at[2]],
        ..fits
    };
    device.mounts.insert(path("high"), off);
    let made = device.assemble(&on_board);
    let [Misfit { mate: 0, gap, turn }] = made.misfits[..] else {
        panic!("{:?}", made.misfits)
    };
    assert_eq!((gap, turn), (Nm(2_000_000), Angle::ZERO));
}

#[test]
fn boards_without_a_relation_are_groups_beside_each_other() {
    let mut device = stack();
    device.mates.clear();
    let made = device.assemble(&on_board);
    assert_eq!(made.standing[&path("low")].group, 0);
    assert_eq!(made.standing[&path("high")].group, 1);
    let extents = [Some((Nm(-5), Nm(20))), None, Some((Nm(3), Nm(4)))];
    let moved = beside_each_other(&extents);
    assert_eq!(moved, [Nm::ZERO, Nm::ZERO, Nm(20 + 10_000_000 - 3)]);
}

#[test]
fn a_connector_without_a_face_is_told() {
    let mut device = stack();
    device.faces.remove(&path("low.j"));
    let made = device.assemble(&on_board);
    assert_eq!(made.faceless, [(0, path("low.j"))]);
    assert_eq!(made.standing[&path("high")].group, 1);
}

#[test]
fn a_cable_is_as_long_as_it_is_stated() {
    let mut body = Body3d::default();
    body.push(Material::Plastic, Solid::cuboid(mm(-4, -2, -6), mm(4, 2, 0)));
    let end = |x, turn| exit(&body, &Pose::default(), &pose(mm(x, 0, 0), [0, turn, 0]));
    // The plugs look away from each other, so the cable leaves them towards each other.
    let (a, b) = (end(0, 270), end(50, 90));
    assert_eq!(reach(&a, &b), Nm(38_000_000));
    let made = hang(&a, &b, Nm(80_000_000), Nm(2_000_000));
    let long: i64 = made
        .parts
        .iter()
        .map(|p| match &p.solid {
            Solid::Cylinder { from, to, .. } => to.0 - from.0,
            _ => 0,
        })
        .sum();
    assert!((long - 80_000_000).abs() < 100_000, "{long}");
}
