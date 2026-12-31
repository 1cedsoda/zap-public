use zap_base::num::{Angle, Nm, Point2, Vec2};

use crate::sketch::frame::Frame;
use crate::sketch::value::{Dir, Line};

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

fn v(x: i64, y: i64) -> Vec2 {
    Vec2 { x: Nm(x), y: Nm(y) }
}

fn deg(d: i64) -> Angle {
    Angle(d * 1_000_000)
}

#[test]
fn identity_changes_nothing() {
    assert_eq!(Frame::IDENTITY.apply_point(p(3, -7)), Some(p(3, -7)));
    assert_eq!(Frame::default(), Frame::IDENTITY);
}

#[test]
fn quarter_rotation_is_exact() {
    let f = Frame::rotate(deg(90));
    assert_eq!(f.apply_point(p(1, 0)), Some(p(0, 1)));
    assert_eq!(f.apply_point(p(3, 4)), Some(p(-4, 3)));
    assert!(f.is_exact());
    assert!(!Frame::rotate(deg(30)).is_exact());
}

#[test]
fn mirror_flips_x_and_angles() {
    let m = Frame::mirrored();
    assert_eq!(m.apply_point(p(3, 4)), Some(p(-3, 4)));
    assert_eq!(m.apply_angle(deg(30)), deg(150));
    assert_eq!(m.apply_dir(Dir::EAST), Dir::WEST);
    assert_eq!(m.apply_dir(Dir::NORTH), Dir::NORTH);
}

#[test]
fn negative_rotation_is_normalized() {
    assert_eq!(Frame::rotate(deg(-90)).rotation, deg(270));
}

#[test]
fn composition_matches_applying_in_sequence() {
    let frames = [
        Frame::new(v(10, 0), deg(90), false),
        Frame::new(v(0, 5), deg(0), true),
        Frame::new(v(-3, 7), deg(270), true),
        Frame::new(v(100, -50), deg(180), false),
    ];
    let points = [p(0, 0), p(1, 2), p(-7, 3), p(1000, -999)];
    for inner in &frames {
        for outer in &frames {
            let Some(both) = inner.then(outer) else {
                panic!("composition overflowed")
            };
            for q in points {
                let step = inner.apply_point(q).and_then(|r| outer.apply_point(r));
                assert_eq!(both.apply_point(q), step, "{inner:?} then {outer:?} at {q:?}");
            }
            assert_eq!(
                both.apply_angle(deg(30)),
                outer.apply_angle(inner.apply_angle(deg(30)))
            );
        }
    }
}

#[test]
fn inverse_undoes_exact_frames() {
    for f in [
        Frame::new(v(10, 3), deg(90), false),
        Frame::new(v(-4, 9), deg(180), true),
        Frame::new(v(7, 7), deg(270), true),
    ] {
        let Some(inv) = f.inverse() else {
            panic!("inverse overflowed")
        };
        for q in [p(0, 0), p(5, -2), p(-11, 13)] {
            assert_eq!(f.apply_point(q).and_then(|r| inv.apply_point(r)), Some(q));
        }
        assert_eq!(f.then(&inv).map(|g| g.apply_point(p(2, 3))), Some(Some(p(2, 3))));
    }
}

#[test]
fn lines_move_with_the_frame() {
    let f = Frame::new(v(1, 1), deg(90), false);
    let l = Line {
        through: p(2, 0),
        dir: Dir::EAST,
    };
    assert_eq!(
        f.apply_line(l),
        Some(Line {
            through: p(1, 3),
            dir: Dir::NORTH
        })
    );
}
