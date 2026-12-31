use zap_base::diag::{FileId, Span};
use zap_base::num::{Nm, Point2, Vec2};

use crate::sketch::anchor::{AnchorFailure, AnchorRole};
use crate::sketch::constraint::{Constraint, ConstraintKind, Ref, Target};
use crate::sketch::entity::{Circle, Entity, Point, Rect, Segment};
use crate::sketch::frame::Frame;
use crate::sketch::model::{ResolveFailure, Resolved, Sketch, valid_name};
use crate::sketch::validate::codes;
use crate::sketch::value::AnchorValue;

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

fn span(start: u32) -> Span {
    Span::new(FileId(0), start, start + 1)
}

fn point(x: i64, y: i64) -> Entity {
    Entity::Point(Point { at: p(x, y) })
}

fn r(text: &str) -> Ref {
    Ref::parse(text).unwrap()
}

#[test]
fn names_are_unique_and_the_first_definition_stays() {
    let mut s = Sketch::new();
    s.add("a", point(0, 0), span(0)).unwrap();
    let err = s.add("a", point(9, 9), span(10)).unwrap_err();
    assert_eq!(err.code, codes::DUPLICATE_NAME);
    assert_eq!(err.labels.first().map(|l| l.span), Some(span(0)));
    assert_eq!(s.entities().len(), 1);
    assert_eq!(s.get("a").map(|e| &e.entity), Some(&point(0, 0)));
}

#[test]
fn names_cannot_contain_a_dot() {
    let mut s = Sketch::new();
    assert_eq!(
        s.add("a.b", point(0, 0), span(0)).unwrap_err().code,
        codes::INVALID_NAME
    );
    assert!(valid_name("hole[3]"));
    assert!(!valid_name(""));
    assert!(!valid_name("a b"));
}

#[test]
fn order_is_source_order_and_names_are_sorted() {
    let mut s = Sketch::new();
    for name in ["zeta", "alpha", "mid"] {
        s.add(name, point(0, 0), Span::DETACHED).unwrap();
    }
    let order: Vec<&str> = s.entities().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(order, ["zeta", "alpha", "mid"]);
    assert_eq!(s.names().collect::<Vec<_>>(), ["alpha", "mid", "zeta"]);
}

#[test]
fn construction_geometry_is_not_manufactured() {
    let mut s = Sketch::new();
    s.add_construction(
        "axis",
        Entity::Segment(Segment::new(p(0, -10), p(0, 10))),
        Span::DETACHED,
    )
    .unwrap();
    s.add(
        "pad",
        Entity::Rect(Rect::new(p(0, 0), Nm(2), Nm(2))),
        Span::DETACHED,
    )
    .unwrap();
    let made: Vec<&str> = s.manufactured().map(|e| e.name.as_str()).collect();
    assert_eq!(made, ["pad"]);
    assert_eq!(
        s.anchor("axis", &AnchorRole::Mid),
        Ok(AnchorValue::Point(p(0, 0)))
    );
}

#[test]
fn references_resolve_by_exact_name_only() {
    let mut s = Sketch::new();
    s.add(
        "pad1",
        Entity::Rect(Rect::new(p(0, 0), Nm(10), Nm(4))),
        Span::DETACHED,
    )
    .unwrap();
    assert_eq!(
        s.resolve(&r("pad1.corner.ne")),
        Ok(Resolved::Value(AnchorValue::Point(p(5, 2))))
    );
    assert_eq!(
        s.resolve(&r("pad.corner.ne")),
        Err(ResolveFailure::UnknownEntity("pad".to_string()))
    );
    assert!(matches!(
        s.resolve(&r("pad1.quadrant(0)")),
        Err(ResolveFailure::Anchor {
            failure: AnchorFailure::NotOnEntity { .. },
            ..
        })
    ));
}

#[test]
fn derived_references() {
    let mut s = Sketch::new();
    s.add(
        "c",
        Entity::Circle(Circle {
            center: p(0, 0),
            radius: Nm(5),
        }),
        Span::DETACHED,
    )
    .unwrap();
    s.add(
        "l",
        Entity::Segment(Segment::new(p(-10, 3), p(10, 3))),
        Span::DETACHED,
    )
    .unwrap();
    let x = |index| Ref::Intersect {
        a: Box::new(r("c")),
        b: Box::new(r("l")),
        index,
    };
    assert_eq!(s.resolve(&x(1)), Ok(Resolved::Value(AnchorValue::Point(p(4, 3)))));
    assert_eq!(
        s.resolve(&x(2)),
        Err(ResolveFailure::NoSuchIntersection { index: 2, count: 2 })
    );
    let proj = Ref::Project {
        point: Box::new(Ref::point(p(7, 20))),
        onto: Box::new(r("l")),
    };
    assert_eq!(s.resolve(&proj), Ok(Resolved::Value(AnchorValue::Point(p(7, 3)))));
    let grown = Ref::Offset {
        of: Box::new(r("c")),
        by: Nm(1),
    };
    assert_eq!(
        s.resolve(&grown),
        Ok(Resolved::Entity(Entity::Circle(Circle {
            center: p(0, 0),
            radius: Nm(6)
        })))
    );
    let bad = Ref::Project {
        point: Box::new(r("l.dir")),
        onto: Box::new(r("c")),
    };
    assert!(matches!(s.resolve(&bad), Err(ResolveFailure::WrongKind { .. })));
}

#[test]
fn degrees_of_freedom_by_count() {
    let mut s = Sketch::new();
    s.add("a", point(0, 0), Span::DETACHED).unwrap();
    s.add("b", point(5, 0), Span::DETACHED).unwrap();
    s.add(
        "r",
        Entity::Rect(Rect::new(p(0, 0), Nm(10), Nm(4))),
        Span::DETACHED,
    )
    .unwrap();
    assert_eq!(s.dof().free(), 9);
    s.constrain(Constraint::detached(ConstraintKind::Fixed(r("a"))));
    s.constrain(Constraint::detached(ConstraintKind::Dist {
        a: r("a"),
        b: r("b"),
        value: Target::Equal(Nm(5)),
    }));
    s.constrain(Constraint::detached(ConstraintKind::Horizontal(Ref::Value(
        AnchorValue::Segment(Segment::new(p(0, 0), p(5, 0))),
    ))));
    s.constrain(Constraint::detached(ConstraintKind::Fixed(r("r"))));
    s.constrain(Constraint::detached(ConstraintKind::Dist {
        a: r("a"),
        b: r("r"),
        value: Target::AtLeast(Nm(1)),
    }));
    s.constrain(Constraint::detached(ConstraintKind::Length {
        of: r("r.edge.top"),
        value: Target::Driven,
    }));
    s.constrain(Constraint::detached(ConstraintKind::Coincident(
        r("a"),
        r("gone"),
    )));
    let dof = s.dof();
    assert_eq!((dof.total, dof.removed, dof.free()), (9, 9, 0));
    assert_eq!(
        (dof.equations, dof.inequalities, dof.driven, dof.unresolved),
        (4, 1, 1, 1)
    );
}

#[test]
fn placing_a_sketch_moves_its_entities() {
    let mut s = Sketch::new();
    s.add("a", point(1, 2), Span::DETACHED).unwrap();
    let f = Frame::translate(Vec2 { x: Nm(10), y: Nm(0) });
    let placed = s.entities_in(&f).unwrap();
    assert_eq!(placed.first().map(|e| &e.entity), Some(&point(11, 2)));
    assert_eq!(placed.first().map(|e| e.name.as_str()), Some("a"));
}
