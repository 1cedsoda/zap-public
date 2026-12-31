// Helpers outside `#[test]` functions unwrap and panic on fixtures that are wrong by construction.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;

use crate::sketch::{Arc, Dir, Entity, Line, Point, Polygon, Rect, Sketch};
use zap_base::diag::{FileId, Span};
use zap_base::num::{Angle, Nm, Point2};

use super::{Model, Slot, angle_of, dir_angle, nm_of, params, rebuild, resolution};
use crate::solve::sym::tests::zoo;

fn close(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn unmoved_values_rebuild_the_entity_exactly() {
    for (name, e) in zoo() {
        let p = params(&e);
        let n = p.vals.len();
        assert_eq!(p.slots.len(), n, "{name}");
        assert_eq!(rebuild(&e, &p.vals, &vec![true; n]).as_ref(), Some(&e), "{name}");
        // Values that are not marked as moved are not read.
        let off: Vec<f64> = p.vals.iter().map(|v| v + 1.0).collect();
        assert_eq!(rebuild(&e, &off, &vec![false; n]).as_ref(), Some(&e), "{name}");
    }
}

/// A move of every parameter by a different whole number of micrometers or degrees.
fn shift(slot: Slot, i: usize) -> f64 {
    let k = (i + 1) as f64;
    match slot {
        Slot::X | Slot::Y | Slot::Len => 0.001 * k,
        Slot::Rot => k.to_radians(),
        Slot::Sweep => 5f64.to_radians(),
    }
}

#[test]
fn moved_values_are_written_back_into_their_places() {
    let turn = core::f64::consts::TAU;
    let mut all = zoo();
    all.push((
        "two_holes",
        poly(
            &[(0, 0), (9, 0), (9, 9), (0, 9)],
            &[&[(1, 1), (2, 1), (1, 2)], &[(5, 5), (6, 5), (6, 6), (5, 6)]],
        ),
    ));
    for (name, e) in all {
        let p = params(&e);
        let n = p.vals.len();
        let moved: Vec<f64> = p
            .vals
            .iter()
            .zip(&p.slots)
            .enumerate()
            .map(|(i, (v, s))| v + shift(*s, i))
            .collect();
        let r = rebuild(&e, &moved, &vec![true; n]).unwrap();
        assert_eq!(r.kind(), e.kind(), "{name}");
        let back = params(&r);
        assert_eq!(back.rings, p.rings, "{name}");
        for (i, slot) in p.slots.iter().enumerate() {
            let (got, want) = (back.vals[i], moved[i]);
            let ok = match slot {
                // Rotations come back normalized into one turn and rounded to a microdegree; directions as
                // the nearest integer vector, read as an angle in (−π, π].
                Slot::Rot => {
                    let d = (got - want).rem_euclid(turn);
                    let line = matches!(e, Entity::Line(_) | Entity::Ray(_));
                    d.min(turn - d) <= resolution(Slot::Rot) * 1.01 && (line || (0.0..turn).contains(&got))
                }
                _ => close(got, want, 1e-9),
            };
            assert!(ok, "{name}: parameter {i} ({slot:?}) is {got}, want {want}");
        }
        match (&e, &r) {
            (Entity::Rect(a), Entity::Rect(b)) => assert_eq!(a.mirrored, b.mirrored),
            (Entity::RoundRect(a), Entity::RoundRect(b)) => assert_eq!(a.rect.mirrored, b.rect.mirrored),
            (Entity::TextBox(a), Entity::TextBox(b)) => {
                assert_eq!((&a.text, a.rect.mirrored), (&b.text, b.rect.mirrored));
            }
            _ => {}
        }
    }
}

fn um(x: i64, y: i64) -> Point2 {
    Point2::new(Nm(x * 1000), Nm(y * 1000))
}

#[test]
fn angles_keep_their_form_unless_they_changed() {
    let rect = Entity::Rect(Rect {
        rotation: Angle(-30_000_000),
        ..Rect::new(um(0, 0), Nm(2_000_000), Nm(1_000_000))
    });
    let p = params(&rect);
    let all = vec![true; p.vals.len()];
    // Unchanged: as it was, not normalized.
    let Some(Entity::Rect(same)) = rebuild(&rect, &p.vals, &all) else {
        panic!()
    };
    assert_eq!(same.rotation, Angle(-30_000_000));
    let mut turned = p.vals.clone();
    turned[4] += 1f64.to_radians();
    let Some(Entity::Rect(r)) = rebuild(&rect, &turned, &all) else {
        panic!()
    };
    assert_eq!(r.rotation, Angle(331_000_000));

    // A full-turn sweep stays a full turn.
    let arc = Entity::Arc(Arc::full(um(1, 2), Nm(3_000_000)));
    let p = params(&arc);
    let mut v = p.vals.clone();
    v[3] += 10f64.to_radians();
    let Some(Entity::Arc(a)) = rebuild(&arc, &v, &[true; 5]) else {
        panic!()
    };
    assert_eq!((a.start, a.sweep), (Angle(10_000_000), Angle::FULL_TURN));

    // A direction that did not turn by a microdegree keeps its integer vector.
    let dir = Dir::new(3, 1).unwrap();
    let line = Entity::Line(Line {
        through: um(0, 0),
        dir,
    });
    let p = params(&line);
    let all = vec![true; 3];
    let Some(Entity::Line(l)) = rebuild(&line, &p.vals, &all) else {
        panic!()
    };
    assert_eq!(l.dir, dir);
    let mut v = p.vals.clone();
    v[2] += 1f64.to_radians();
    let Some(Entity::Line(l)) = rebuild(&line, &v, &all) else {
        panic!()
    };
    let want = Dir::from_angle(angle_of(v[2]).unwrap().normalized());
    assert_eq!(l.dir, want);
    assert!(close(dir_angle(l.dir), v[2], 1e-8));

    // Beyond 64 bits there is no entity.
    let far = Entity::Point(Point { at: um(0, 0) });
    assert_eq!(rebuild(&far, &[1e20, 0.0], &[true, true]), None);
}

#[test]
fn unit_conversions() {
    assert_eq!(angle_of(core::f64::consts::PI), Some(Angle(180_000_000)));
    assert_eq!(angle_of(-core::f64::consts::FRAC_PI_2), Some(Angle(-90_000_000)));
    assert_eq!(nm_of(1.5), Some(Nm(1_500_000)));
    assert!(close(resolution(Slot::X), 5e-7, 1e-20));
    assert!(close(resolution(Slot::Len), 5e-7, 1e-20));
    let udeg = core::f64::consts::PI / 180e6;
    assert!(close(resolution(Slot::Rot), 0.5 * udeg, 1e-24));
    assert!(close(resolution(Slot::Sweep), 0.5 * udeg, 1e-24));
}

fn span(i: u32) -> Span {
    Span::new(FileId(0), i, i + 1)
}

fn poly(pts: &[(i64, i64)], holes: &[&[(i64, i64)]]) -> Entity {
    let ring = |r: &[(i64, i64)]| r.iter().map(|&(x, y)| um(x, y)).collect::<Vec<_>>();
    Entity::Polygon(Polygon {
        outer: ring(pts),
        holes: holes.iter().map(|h| ring(h)).collect(),
    })
}

#[test]
fn start_values_come_from_a_compatible_previous_solution() {
    let hexagon = poly(&[(0, 0), (2, 0), (3, 1), (2, 2), (0, 2), (-1, 1)], &[]);
    let mut sketch = Sketch::new();
    sketch
        .add("a", Entity::Point(Point { at: um(1, 1) }), span(0))
        .unwrap();
    sketch
        .add("f", Entity::Point(Point { at: um(2, 2) }), span(10))
        .unwrap();
    sketch.add("g", hexagon.clone(), span(20)).unwrap();
    sketch.add("h", hexagon.clone(), span(30)).unwrap();
    sketch
        .add("k", Entity::Point(Point { at: um(4, 4) }), span(40))
        .unwrap();
    let moved_point = Entity::Point(Point { at: um(5, 5) });
    let mut prev = BTreeMap::new();
    prev.insert("a".to_string(), moved_point.clone());
    prev.insert("f".to_string(), moved_point.clone());
    // Same number of values, other rings; fewer values; another kind.
    prev.insert(
        "g".to_string(),
        poly(&[(0, 0), (4, 0), (0, 4)], &[&[(1, 1), (2, 1), (1, 2)]]),
    );
    prev.insert("h".to_string(), poly(&[(0, 0), (4, 0), (0, 4)], &[]));
    prev.insert("k".to_string(), Entity::Arc(Arc::full(um(0, 0), Nm(1000))));
    let m = Model::build(&sketch, &prev, &|n: &str| n == "f");
    let start = |n: &str| &m.ents[m.index[n]].start;
    assert_eq!(start("a"), &moved_point);
    assert_eq!(start("f"), &Entity::Point(Point { at: um(2, 2) }));
    assert_eq!(start("g"), &hexagon);
    assert_eq!(start("h"), &hexagon);
    assert_eq!(start("k"), &Entity::Point(Point { at: um(4, 4) }));
    // The fixed point has no unknowns; everything else is unknown, in entity order.
    let f = &m.ents[m.index["f"]];
    assert!(f.fixed && m.var_of[f.base].is_none() && m.var_of[f.base + 1].is_none());
    assert_eq!(m.var_count(), 2 + 12 + 12 + 2);
    assert!(close(m.x0()[0], 0.005, 0.0) && close(m.x0()[1], 0.005, 0.0));
    assert_eq!(m.slot_of_param(f.base + 2), Some(Slot::X));
}
