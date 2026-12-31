use zap_base::num::{Angle, Decimal, Nm, Point2};

use crate::sketch::anchor::{AnchorFailure, AnchorRole, Compass, CornerSel, EdgePart, EdgeSel};
use crate::sketch::entity::{
    Arc, Circle, Ellipse, Entity, EntityKind, Point, Polygon, Polyline, Ray, Rect, RoundRect, Segment, Slot,
    TextBox,
};
use crate::sketch::value::{AnchorValue, Dir, Line};

fn p(x: i64, y: i64) -> Point2 {
    Point2 { x: Nm(x), y: Nm(y) }
}

fn deg(d: i64) -> Angle {
    Angle(d * 1_000_000)
}

fn rect() -> Rect {
    Rect {
        center: p(0, 0),
        width: Nm(10),
        height: Nm(4),
        rotation: deg(0),
        mirrored: false,
    }
}

fn at(e: &Entity, role: &str) -> Result<AnchorValue, AnchorFailure> {
    e.anchor(&AnchorRole::parse(role).unwrap_or_else(|| panic!("`{role}` does not parse")))
}

#[test]
fn text_form_round_trips() {
    for text in [
        "center",
        "origin",
        "axis_x",
        "centroid",
        "bbox.ne",
        "bbox.s",
        "start",
        "dir",
        "corner.ne",
        "corner.sw",
        "corner[2]",
        "edge.top",
        "edge.left.mid",
        "edge[1].start",
        "hole[0].corner[2]",
        "hole[1].edge[0].dir",
        "quadrant(1)",
        "vertex[3]",
        "tangent(45deg)",
        "at(60deg)",
        "at(22.5deg)",
        "at(0.25)",
    ] {
        let role = AnchorRole::parse(text).unwrap_or_else(|| panic!("`{text}` does not parse"));
        assert_eq!(role.to_string(), text);
    }
}

#[test]
fn malformed_text_names_no_role() {
    for text in [
        "",
        "corner.north",
        "edge[x]",
        "quadrant(a)",
        "foo",
        "corner[1].mid",
        "hole[0]",
        "edge.top.ne",
    ] {
        assert_eq!(AnchorRole::parse(text), None, "{text}");
    }
}

#[test]
fn roles_are_typed_before_evaluation() {
    assert_eq!(
        AnchorRole::parse("edge.top").map(|r| r.value_kind()),
        Some(crate::sketch::ValueKind::Segment)
    );
    assert_eq!(
        AnchorRole::parse("edge.top.normal").map(|r| r.value_kind()),
        Some(crate::sketch::ValueKind::Dir)
    );
    assert_eq!(AnchorRole::AxisY.value_kind(), crate::sketch::ValueKind::Line);
}

#[test]
fn rectangle_anchors_by_role() {
    let r = Entity::Rect(rect());
    assert_eq!(at(&r, "corner.ne"), Ok(AnchorValue::Point(p(5, 2))));
    assert_eq!(at(&r, "corner[0]"), at(&r, "corner.sw"));
    assert_eq!(
        at(&r, "edge.top"),
        Ok(AnchorValue::Segment(Segment::new(p(5, 2), p(-5, 2))))
    );
    assert_eq!(at(&r, "edge.top.mid"), Ok(AnchorValue::Point(p(0, 2))));
    assert_eq!(at(&r, "edge.bottom.normal"), Ok(AnchorValue::Dir(Dir::NORTH)));
    assert_eq!(
        at(&r, "axis_x"),
        Ok(AnchorValue::Line(Line {
            through: p(0, 0),
            dir: Dir::EAST
        }))
    );
    assert_eq!(at(&r, "bbox.nw"), Ok(AnchorValue::Point(p(-5, 2))));
    assert_eq!(
        at(&r, "corner[4]"),
        Err(AnchorFailure::IndexOutOfRange { index: 4, len: 4 })
    );
}

#[test]
fn rotated_rectangle_names_corners_in_its_own_frame() {
    let r = Entity::Rect(Rect {
        rotation: deg(90),
        ..rect()
    });
    assert_eq!(at(&r, "corner.ne"), Ok(AnchorValue::Point(p(-2, 5))));
    assert_eq!(
        at(&r, "axis_x"),
        Ok(AnchorValue::Line(Line {
            through: p(0, 0),
            dir: Dir::NORTH
        }))
    );
}

#[test]
fn rounded_rectangle_edges_are_the_straight_parts() {
    let r = Entity::RoundRect(RoundRect {
        rect: rect(),
        radius: Nm(1),
    });
    assert_eq!(
        at(&r, "edge.bottom"),
        Ok(AnchorValue::Segment(Segment::new(p(-4, -2), p(4, -2))))
    );
    assert_eq!(at(&r, "corner.ne"), Ok(AnchorValue::Point(p(5, 2))));
}

#[test]
fn segment_parameters_are_exact_rationals() {
    let s = Entity::Segment(Segment::new(p(0, 0), p(10, 0)));
    assert_eq!(
        s.anchor(&AnchorRole::At(Decimal::new(25, 2))),
        Ok(AnchorValue::Point(p(3, 0)))
    );
    assert_eq!(
        s.anchor(&AnchorRole::At(Decimal::new(15, 1))),
        Err(AnchorFailure::ParamOutOfRange)
    );
    assert_eq!(at(&s, "mid"), Ok(AnchorValue::Point(p(5, 0))));
    let degenerate = Entity::Segment(Segment::new(p(1, 1), p(1, 1)));
    assert_eq!(at(&degenerate, "dir"), Err(AnchorFailure::Degenerate));
}

#[test]
fn circle_and_arc_anchors() {
    let c = Entity::Circle(Circle {
        center: p(0, 0),
        radius: Nm(10),
    });
    assert_eq!(at(&c, "quadrant(1)"), Ok(AnchorValue::Point(p(0, 10))));
    assert_eq!(at(&c, "quadrant(4)"), Err(AnchorFailure::ParamOutOfRange));
    assert_eq!(at(&c, "tangent(0deg)"), Ok(AnchorValue::Dir(Dir::NORTH)));
    assert_eq!(at(&c, "at(180deg)"), Ok(AnchorValue::Point(p(-10, 0))));
    let a = Entity::Arc(Arc {
        center: p(0, 0),
        radius: Nm(10),
        start: deg(0),
        sweep: deg(90),
    });
    assert_eq!(at(&a, "end"), Ok(AnchorValue::Point(p(0, 10))));
    // 10 · cos 45° = 7.07…
    assert_eq!(at(&a, "mid"), Ok(AnchorValue::Point(p(7, 7))));
    assert_eq!(
        a.anchor(&AnchorRole::At(Decimal::ONE)),
        Ok(AnchorValue::Point(p(0, 10)))
    );
}

#[test]
fn ellipse_quadrants_follow_its_axes() {
    let e = Entity::Ellipse(Ellipse {
        center: p(1, 1),
        rx: Nm(6),
        ry: Nm(2),
        rotation: deg(90),
    });
    assert_eq!(at(&e, "quadrant(0)"), Ok(AnchorValue::Point(p(1, 7))));
    assert_eq!(at(&e, "quadrant(1)"), Ok(AnchorValue::Point(p(-1, 1))));
}

#[test]
fn slot_anchors() {
    let s = Entity::Slot(Slot {
        center: p(0, 0),
        length: Nm(10),
        width: Nm(4),
        rotation: deg(0),
    });
    assert_eq!(at(&s, "start"), Ok(AnchorValue::Point(p(-3, 0))));
    assert_eq!(at(&s, "end"), Ok(AnchorValue::Point(p(3, 0))));
    assert_eq!(
        at(&s, "edge.top"),
        Ok(AnchorValue::Segment(Segment::new(p(3, 2), p(-3, 2))))
    );
    assert!(matches!(
        at(&s, "edge.left"),
        Err(AnchorFailure::NotOnEntity { .. })
    ));
}

#[test]
fn polygon_anchors_and_holes() {
    let g = Entity::Polygon(Polygon {
        outer: vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)],
        holes: vec![vec![p(2, 2), p(4, 2), p(4, 4)]],
    });
    assert_eq!(at(&g, "corner[1]"), Ok(AnchorValue::Point(p(10, 0))));
    assert_eq!(
        at(&g, "edge[3]"),
        Ok(AnchorValue::Segment(Segment::new(p(0, 10), p(0, 0))))
    );
    assert_eq!(at(&g, "hole[0].corner[2]"), Ok(AnchorValue::Point(p(4, 4))));
    assert_eq!(
        at(&g, "corner[5]"),
        Err(AnchorFailure::IndexOutOfRange { index: 5, len: 4 })
    );
    assert_eq!(
        at(&g, "hole[3].corner[0]"),
        Err(AnchorFailure::IndexOutOfRange { index: 3, len: 1 })
    );
    assert_eq!(
        at(&g, "corner.ne"),
        Err(AnchorFailure::NotOnEntity {
            kind: EntityKind::Polygon,
            role: AnchorRole::Corner(CornerSel::Ne)
        })
    );
}

#[test]
fn unknown_and_unbounded_anchors_fail() {
    let c = Entity::Circle(Circle {
        center: p(0, 0),
        radius: Nm(1),
    });
    assert!(matches!(
        at(&c, "corner.ne"),
        Err(AnchorFailure::NotOnEntity {
            kind: EntityKind::Circle,
            ..
        })
    ));
    let l = Entity::Line(Line {
        through: p(0, 0),
        dir: Dir::EAST,
    });
    assert_eq!(at(&l, "bbox.ne"), Err(AnchorFailure::Unbounded));
    assert_eq!(at(&l, "center"), Err(AnchorFailure::Unbounded));
}

#[test]
fn every_listed_role_evaluates_to_its_kind() {
    let entities = [
        Entity::Point(Point { at: p(1, 2) }),
        Entity::Segment(Segment::new(p(0, 0), p(4, 2))),
        Entity::Line(Line {
            through: p(0, 0),
            dir: Dir::NORTH,
        }),
        Entity::Ray(Ray {
            origin: p(1, 1),
            dir: Dir::EAST,
        }),
        Entity::Circle(Circle {
            center: p(0, 0),
            radius: Nm(5),
        }),
        Entity::Arc(Arc {
            center: p(0, 0),
            radius: Nm(5),
            start: deg(30),
            sweep: deg(120),
        }),
        Entity::Ellipse(Ellipse {
            center: p(0, 0),
            rx: Nm(5),
            ry: Nm(3),
            rotation: deg(0),
        }),
        Entity::Polyline(Polyline {
            points: vec![p(0, 0), p(5, 0), p(5, 5)],
        }),
        Entity::Polygon(Polygon {
            outer: vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)],
            holes: vec![vec![p(2, 2), p(4, 2), p(4, 4)]],
        }),
        Entity::Rect(rect()),
        Entity::RoundRect(RoundRect {
            rect: rect(),
            radius: Nm(1),
        }),
        Entity::Slot(Slot {
            center: p(0, 0),
            length: Nm(10),
            width: Nm(4),
            rotation: deg(0),
        }),
        Entity::TextBox(TextBox {
            rect: rect(),
            text: "R1".to_string(),
        }),
    ];
    for e in &entities {
        let roles = e.roles();
        assert!(!roles.is_empty());
        for role in roles {
            let value = e
                .anchor(&role)
                .unwrap_or_else(|f| panic!("{:?} `{role}`: {f:?}", e.kind()));
            assert_eq!(value.kind(), role.value_kind(), "{:?} `{role}`", e.kind());
        }
    }
}

#[test]
fn edge_parts_and_compass_names() {
    assert_eq!(EdgePart::Mid.role(), AnchorRole::Mid);
    assert_eq!(Compass::parse("sw"), Some(Compass::Sw));
    assert_eq!(
        AnchorRole::parse("edge[2].normal"),
        Some(AnchorRole::Edge(EdgeSel::Index(2), Some(EdgePart::Normal)))
    );
}
