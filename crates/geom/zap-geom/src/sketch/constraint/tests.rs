use zap_base::num::{Nm, Point2, Vec2};

use crate::sketch::anchor::{AnchorRole, CornerSel};
use crate::sketch::constraint::{Axis, ConstraintKind, Pattern, Ref, Target};

#[test]
fn refs_parse_by_name_and_role() {
    assert_eq!(
        Ref::parse("r1.corner.ne"),
        Some(Ref::anchor("r1", AnchorRole::Corner(CornerSel::Ne)))
    );
    assert_eq!(
        Ref::parse("pcd.quadrant(1)"),
        Some(Ref::anchor("pcd", AnchorRole::Quadrant(1)))
    );
    assert_eq!(Ref::parse("hole[2]"), Some(Ref::entity("hole[2]")));
    assert_eq!(Ref::parse(".center"), None);
    assert_eq!(Ref::parse("r1.bogus"), None);
    assert_eq!(Ref::parse(""), None);
}

#[test]
fn refs_print_as_written() {
    let r = Ref::Intersect {
        a: Box::new(Ref::parse("a.edge.top").unwrap()),
        b: Box::new(Ref::entity("axis")),
        index: 1,
    };
    assert_eq!(r.to_string(), "intersect(a.edge.top, axis)[1]");
    assert_eq!(r.entity_names(), vec!["a", "axis"]);
    let o = Ref::Offset {
        of: Box::new(Ref::entity("outline")),
        by: Nm(500_000),
    };
    assert_eq!(o.to_string(), "offset(outline, 500000nm)");
    assert_eq!(
        Ref::point(Point2 { x: Nm(1), y: Nm(-2) }).to_string(),
        "(1nm, -2nm)"
    );
}

#[test]
fn malformed_constraints_are_reported() {
    let one = ConstraintKind::Align {
        axis: Axis::X,
        refs: vec![Ref::entity("a")],
    };
    assert_eq!(one.problems().len(), 1);
    assert_eq!(one.name(), "align_x");
    let two = ConstraintKind::Distribute {
        axis: Axis::Y,
        refs: vec![Ref::entity("a"), Ref::entity("b")],
    };
    assert_eq!(two.problems().len(), 1);
    let inverted = ConstraintKind::Dist {
        a: Ref::entity("a"),
        b: Ref::entity("b"),
        value: Target::Between(Nm(5), Nm(3)),
    };
    assert_eq!(
        inverted.problems(),
        vec!["the lower bound 5nm exceeds the upper bound 3nm".to_string()]
    );
    let negative = ConstraintKind::Radius {
        of: Ref::entity("c"),
        value: Target::Equal(Nm(-1)),
    };
    assert_eq!(negative.problems().len(), 1);
    let signed = ConstraintKind::DistX {
        a: Ref::entity("a"),
        b: Ref::entity("b"),
        value: Target::Equal(Nm(-1)),
    };
    assert!(signed.problems().is_empty());
    let still = ConstraintKind::Pattern {
        items: vec![Ref::entity("a"), Ref::entity("b")],
        pattern: Pattern::Linear { step: Vec2::ZERO },
    };
    assert_eq!(still.problems(), vec!["the pattern step is zero".to_string()]);
}

#[test]
fn targets_classify() {
    assert!(Target::Equal(Nm(1)).is_equation());
    assert!(Target::<Nm>::Param("pitch".to_string()).is_equation());
    assert!(Target::AtMost(Nm(1)).is_inequality());
    assert!(!Target::<Nm>::Driven.is_equation());
}

#[test]
fn operands_follow_source_order() {
    let k = ConstraintKind::Symmetric {
        a: Ref::entity("l"),
        b: Ref::entity("r"),
        about: Ref::entity("axis"),
    };
    let names: Vec<String> = k.operands().iter().map(|(r, _)| r.to_string()).collect();
    assert_eq!(names, ["l", "r", "axis"]);
}
