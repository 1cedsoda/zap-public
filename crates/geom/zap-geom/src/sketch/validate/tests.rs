use zap_base::diag::{Code, FileId, Span};
use zap_base::num::{Nm, Point2};

use crate::sketch::constraint::{Axis, Constraint, ConstraintKind, Ref, Target};
use crate::sketch::entity::{Circle, Entity, Point, Polygon, Rect, Segment};
use crate::sketch::model::Sketch;
use crate::sketch::validate::codes;

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

fn r(text: &str) -> Ref {
    Ref::parse(text).unwrap()
}

fn base() -> Sketch {
    let mut s = Sketch::new();
    s.add(
        "pad1",
        Entity::Rect(Rect::new(p(0, 0), Nm(10), Nm(4))),
        Span::DETACHED,
    )
    .unwrap();
    s.add(
        "hole",
        Entity::Circle(Circle {
            center: p(20, 0),
            radius: Nm(2),
        }),
        Span::DETACHED,
    )
    .unwrap();
    s.add(
        "tri",
        Entity::Polygon(Polygon::new(vec![p(0, 10), p(4, 10), p(0, 14)])),
        Span::DETACHED,
    )
    .unwrap();
    s.add_construction(
        "axis",
        Entity::Segment(Segment::new(p(0, -50), p(0, 50))),
        Span::DETACHED,
    )
    .unwrap();
    s
}

fn codes_of(s: &Sketch) -> Vec<Code> {
    s.validate().iter().map(|d| d.code).collect()
}

fn with(kind: ConstraintKind) -> Sketch {
    let mut s = base();
    s.constrain(Constraint::new(kind, Span::new(FileId(0), 5, 9)));
    s
}

#[test]
fn a_sound_sketch_has_no_diagnostics() {
    let s = with(ConstraintKind::Symmetric {
        a: r("pad1.corner.nw"),
        b: r("pad1.corner.ne"),
        about: r("axis"),
    });
    assert!(s.validate().is_empty(), "{:?}", s.validate());
    let s = with(ConstraintKind::Radius {
        of: r("hole"),
        value: Target::Param("d_hole".to_string()),
    });
    assert!(s.validate().is_empty());
}

#[test]
fn a_renamed_entity_is_reported_not_reattached() {
    let s = with(ConstraintKind::Coincident(r("pad.center"), r("hole.center")));
    let diags = s.validate();
    let d = diags.iter().next().unwrap();
    assert_eq!(d.code, codes::UNKNOWN_ENTITY);
    assert_eq!(d.span, Span::new(FileId(0), 5, 9));
    assert!(d.message.contains("pad.center"), "{}", d.message);
    assert!(!d.hints.is_empty());
    assert_eq!(s.dof().unresolved, 1);
}

#[test]
fn unknown_anchor_index_and_parameter() {
    assert_eq!(
        codes_of(&with(ConstraintKind::Fixed(r("hole.corner.ne")))),
        [codes::UNKNOWN_ANCHOR]
    );
    assert_eq!(
        codes_of(&with(ConstraintKind::Fixed(r("tri.corner[3]")))),
        [codes::ANCHOR_INDEX]
    );
    assert_eq!(
        codes_of(&with(ConstraintKind::Fixed(r("hole.quadrant(7)")))),
        [codes::ANCHOR_PARAM]
    );
}

#[test]
fn operands_of_the_wrong_kind() {
    let s = with(ConstraintKind::Radius {
        of: r("axis"),
        value: Target::Equal(Nm(1)),
    });
    assert_eq!(codes_of(&s), [codes::OPERAND_KIND]);
    let s = with(ConstraintKind::Coincident(r("pad1"), r("hole.center")));
    assert_eq!(codes_of(&s), [codes::OPERAND_KIND]);
    let s = with(ConstraintKind::Inside {
        what: r("hole"),
        region: r("axis"),
    });
    assert_eq!(codes_of(&s), [codes::OPERAND_KIND]);
    let s = with(ConstraintKind::Parallel(r("pad1.edge.top"), r("axis")));
    assert!(codes_of(&s).is_empty());
}

#[test]
fn malformed_entities_and_constraints() {
    let mut s = base();
    s.add(
        "dot",
        Entity::Circle(Circle {
            center: p(0, 0),
            radius: Nm(0),
        }),
        Span::DETACHED,
    )
    .unwrap();
    s.add("p", Entity::Point(Point { at: p(1, 1) }), Span::DETACHED)
        .unwrap();
    s.constrain(Constraint::detached(ConstraintKind::Align {
        axis: Axis::X,
        refs: vec![r("p")],
    }));
    let diags = s.validate();
    let found: Vec<(Code, Option<&str>)> = diags.iter().map(|d| (d.code, d.path.as_deref())).collect();
    assert_eq!(
        found,
        [
            (codes::INVALID_SHAPE, Some("dot")),
            (codes::INVALID_CONSTRAINT, None)
        ]
    );
}

#[test]
fn derived_references_are_checked_too() {
    let missing = Ref::Intersect {
        a: Box::new(r("axis")),
        b: Box::new(r("hole")),
        index: 0,
    };
    assert_eq!(
        codes_of(&with(ConstraintKind::Fixed(missing))),
        [codes::NO_INTERSECTION]
    );
    let nested = Ref::Nearest {
        point: Box::new(r("ghost.center")),
        on: Box::new(r("hole")),
    };
    assert_eq!(
        codes_of(&with(ConstraintKind::Fixed(nested))),
        [codes::UNKNOWN_ENTITY]
    );
}
