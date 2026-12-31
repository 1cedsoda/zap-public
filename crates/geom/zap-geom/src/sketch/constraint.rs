//! The constraint vocabulary (`docs/07-layout.typ`, "Constraints"), as data. Constraints name what they
//! hold on to by entity name and anchor role ([`Ref`]), never by position in a list, so a reference that
//! stops resolving is reported (see `Sketch::validate`) instead of attaching to whatever took its place.
//! Solving them is the geometry solver's job.

use core::fmt;

use zap_base::diag::Span;
use zap_base::num::{Angle, Decimal, Nm, Point2, Vec2};

use crate::sketch::anchor::{AnchorRole, Deg};
use crate::sketch::value::AnchorValue;

#[cfg(test)]
mod tests;

/// What a constraint refers to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ref {
    /// A whole entity of the sketch, by name.
    Entity(String),
    /// An anchor of an entity: `name.role`.
    Anchor {
        entity: String,
        role: AnchorRole,
    },
    /// A literal value in the sketch's frame.
    Value(AnchorValue),
    /// Point `index` of `intersect(a, b)`, in the order that follows the geometry (see
    /// [`intersect`](crate::sketch::intersect)).
    Intersect {
        a: Box<Ref>,
        b: Box<Ref>,
        index: usize,
    },
    Project {
        point: Box<Ref>,
        onto: Box<Ref>,
    },
    Nearest {
        point: Box<Ref>,
        on: Box<Ref>,
    },
    /// An entity: `offset(of, by)`.
    Offset {
        of: Box<Ref>,
        by: Nm,
    },
}

impl Ref {
    pub fn entity(name: impl Into<String>) -> Ref {
        Ref::Entity(name.into())
    }

    pub fn anchor(name: impl Into<String>, role: AnchorRole) -> Ref {
        Ref::Anchor {
            entity: name.into(),
            role,
        }
    }

    pub fn point(p: Point2) -> Ref {
        Ref::Value(AnchorValue::Point(p))
    }

    /// Parses `name` or `name.role` (`r1.corner.ne`, `pcd.quadrant(1)`). Entity names contain no `.`, so
    /// the first dot separates the name from the role.
    pub fn parse(text: &str) -> Option<Ref> {
        match text.split_once('.') {
            None => (!text.is_empty()).then(|| Ref::entity(text)),
            Some((name, role)) if !name.is_empty() => Some(Ref::anchor(name, AnchorRole::parse(role)?)),
            Some(_) => None,
        }
    }

    /// The entity names this reference depends on, in order of appearance.
    pub fn entity_names(&self) -> Vec<&str> {
        let mut out = Vec::new();
        self.collect_names(&mut out);
        out
    }

    fn collect_names<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Ref::Entity(name) | Ref::Anchor { entity: name, .. } => out.push(name),
            Ref::Value(_) => {}
            Ref::Intersect { a, b, .. } => {
                a.collect_names(out);
                b.collect_names(out);
            }
            Ref::Project { point, onto: other } | Ref::Nearest { point, on: other } => {
                point.collect_names(out);
                other.collect_names(out);
            }
            Ref::Offset { of, .. } => of.collect_names(out),
        }
    }
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ref::Entity(name) => f.write_str(name),
            Ref::Anchor { entity, role } => write!(f, "{entity}.{role}"),
            Ref::Value(v) => match v {
                AnchorValue::Point(p) => write!(f, "({}nm, {}nm)", p.x.0, p.y.0),
                other => write!(f, "{other:?}"),
            },
            Ref::Intersect { a, b, index } => write!(f, "intersect({a}, {b})[{index}]"),
            Ref::Project { point, onto } => write!(f, "project({point}, onto: {onto})"),
            Ref::Nearest { point, on } => write!(f, "nearest({point}, on: {on})"),
            Ref::Offset { of, by } => write!(f, "offset({of}, {}nm)", by.0),
        }
    }
}

/// The value a dimension asks for. `Param` names a field whose value the solver reads; `Driven` only
/// measures and removes no freedom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target<T> {
    Equal(T),
    AtMost(T),
    AtLeast(T),
    Between(T, T),
    Param(String),
    Driven,
}

impl<T> Target<T> {
    /// Whether the target is an equation (removes one degree of freedom).
    pub fn is_equation(&self) -> bool {
        matches!(self, Target::Equal(_) | Target::Param(_))
    }

    pub fn is_inequality(&self) -> bool {
        matches!(self, Target::AtMost(_) | Target::AtLeast(_) | Target::Between(..))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Axis {
    X,
    Y,
}

/// How copies are laid out. Instance 0 is the reference; instance `k` is offset `k` steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pattern {
    Linear {
        step: Vec2,
    },
    Circular {
        center: Ref,
        step: Angle,
    },
    /// Row-major: instance `k` is at column `k % columns`, row `k / columns`.
    Matrix {
        columns: u32,
        step_x: Vec2,
        step_y: Vec2,
    },
}

/// One constraint of the sketcher's full set, grouped as in the concept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstraintKind {
    // Position
    Coincident(Ref, Ref),
    /// A point on a curve (line, segment, circle, arc, outline).
    On {
        point: Ref,
        curve: Ref,
    },
    /// The referenced point or entity does not move.
    Fixed(Ref),
    /// The entity keeps its sizes and rotation (its lengths and angles are constants); only its position
    /// moves. A placed part is a rigid rectangle.
    Rigid(Ref),
    At {
        point: Ref,
        at: Point2,
    },
    Midpoint {
        point: Ref,
        of: Ref,
    },
    Concentric(Ref, Ref),
    // Direction
    Horizontal(Ref),
    Vertical(Ref),
    Parallel(Ref, Ref),
    Perpendicular(Ref, Ref),
    Collinear(Ref, Ref),
    Tangent(Ref, Ref),
    Angle {
        a: Ref,
        b: Ref,
        value: Target<Angle>,
    },
    // Size
    Dist {
        a: Ref,
        b: Ref,
        value: Target<Nm>,
    },
    DistX {
        a: Ref,
        b: Ref,
        value: Target<Nm>,
    },
    DistY {
        a: Ref,
        b: Ref,
        value: Target<Nm>,
    },
    Length {
        of: Ref,
        value: Target<Nm>,
    },
    Radius {
        of: Ref,
        value: Target<Nm>,
    },
    Diameter {
        of: Ref,
        value: Target<Nm>,
    },
    /// Equal size: lengths of segments, radii of circles and arcs.
    Equal(Ref, Ref),
    Ratio {
        a: Ref,
        b: Ref,
        value: Target<Decimal>,
    },
    // Arrangement
    Symmetric {
        a: Ref,
        b: Ref,
        about: Ref,
    },
    Align {
        axis: Axis,
        refs: Vec<Ref>,
    },
    /// Equal spacing of points along an axis, in the given order.
    Distribute {
        axis: Axis,
        refs: Vec<Ref>,
    },
    Pattern {
        items: Vec<Ref>,
        pattern: Pattern,
    },
    /// `b` is the mirror image of `a` about a line.
    Mirror {
        a: Ref,
        b: Ref,
        about: Ref,
    },
    /// Points in increasing order along an axis (an inequality chain).
    Order {
        axis: Axis,
        refs: Vec<Ref>,
    },
    // Inequalities
    Inside {
        what: Ref,
        region: Ref,
    },
    Outside {
        what: Ref,
        region: Ref,
    },
    Clearance {
        a: Ref,
        b: Ref,
        value: Target<Nm>,
    },
    NoOverlap(Vec<Ref>),
    SameSide {
        refs: Vec<Ref>,
        of: Ref,
    },
}

/// What a constraint operand has to resolve to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operand {
    /// A point value or point entity.
    Point,
    /// Something with a direction: a direction, line, segment, ray.
    Directed,
    /// A straight carrier: line, segment, ray.
    Linear,
    /// A segment (value or entity).
    Segment,
    /// Any curve or outline.
    Curve,
    /// A circle or arc.
    Round,
    /// Something with a length: segment, arc, polyline.
    Lengthy,
    /// A closed region: circle, ellipse, polygon, rectangle, rounded rectangle, slot, text box.
    Region,
    Any,
}

impl Operand {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Operand::Point => "a point",
            Operand::Directed => "something with a direction",
            Operand::Linear => "a line, segment or ray",
            Operand::Segment => "a segment",
            Operand::Curve => "a curve",
            Operand::Round => "a circle or arc",
            Operand::Lengthy => "a segment, arc or polyline",
            Operand::Region => "a closed shape",
            Operand::Any => "anything",
        }
    }
}

impl ConstraintKind {
    pub fn name(&self) -> &'static str {
        match self {
            ConstraintKind::Coincident(..) => "coincident",
            ConstraintKind::On { .. } => "on",
            ConstraintKind::Fixed(_) => "fixed",
            ConstraintKind::Rigid(_) => "rigid",
            ConstraintKind::At { .. } => "at",
            ConstraintKind::Midpoint { .. } => "midpoint",
            ConstraintKind::Concentric(..) => "concentric",
            ConstraintKind::Horizontal(_) => "horizontal",
            ConstraintKind::Vertical(_) => "vertical",
            ConstraintKind::Parallel(..) => "parallel",
            ConstraintKind::Perpendicular(..) => "perpendicular",
            ConstraintKind::Collinear(..) => "collinear",
            ConstraintKind::Tangent(..) => "tangent",
            ConstraintKind::Angle { .. } => "angle",
            ConstraintKind::Dist { .. } => "dist",
            ConstraintKind::DistX { .. } => "dist_x",
            ConstraintKind::DistY { .. } => "dist_y",
            ConstraintKind::Length { .. } => "length",
            ConstraintKind::Radius { .. } => "radius",
            ConstraintKind::Diameter { .. } => "diameter",
            ConstraintKind::Equal(..) => "equal",
            ConstraintKind::Ratio { .. } => "ratio",
            ConstraintKind::Symmetric { .. } => "symmetric",
            ConstraintKind::Align { axis: Axis::X, .. } => "align_x",
            ConstraintKind::Align { axis: Axis::Y, .. } => "align_y",
            ConstraintKind::Distribute { .. } => "distribute",
            ConstraintKind::Pattern { .. } => "pattern",
            ConstraintKind::Mirror { .. } => "mirror",
            ConstraintKind::Order { .. } => "order",
            ConstraintKind::Inside { .. } => "inside",
            ConstraintKind::Outside { .. } => "outside",
            ConstraintKind::Clearance { .. } => "clearance",
            ConstraintKind::NoOverlap(_) => "no_overlap",
            ConstraintKind::SameSide { .. } => "same_side",
        }
    }

    /// Every operand with what it must resolve to, in source order.
    pub(crate) fn operands(&self) -> Vec<(&Ref, Operand)> {
        use ConstraintKind as K;
        use Operand as O;
        match self {
            K::Coincident(a, b) => vec![(a, O::Point), (b, O::Point)],
            K::On { point, curve } => vec![(point, O::Point), (curve, O::Curve)],
            K::Fixed(r) => vec![(r, O::Any)],
            K::Rigid(r) => vec![(r, O::Any)],
            K::At { point, .. } => vec![(point, O::Point)],
            K::Midpoint { point, of } => vec![(point, O::Point), (of, O::Segment)],
            K::Concentric(a, b) => vec![(a, O::Round), (b, O::Round)],
            K::Horizontal(r) | K::Vertical(r) => vec![(r, O::Directed)],
            K::Parallel(a, b) | K::Perpendicular(a, b) => vec![(a, O::Directed), (b, O::Directed)],
            K::Angle { a, b, .. } => vec![(a, O::Directed), (b, O::Directed)],
            K::Collinear(a, b) => vec![(a, O::Linear), (b, O::Linear)],
            K::Tangent(a, b) => vec![(a, O::Curve), (b, O::Curve)],
            K::Dist { a, b, .. } | K::Clearance { a, b, .. } => vec![(a, O::Any), (b, O::Any)],
            K::DistX { a, b, .. } | K::DistY { a, b, .. } => vec![(a, O::Point), (b, O::Point)],
            K::Length { of, .. } => vec![(of, O::Lengthy)],
            K::Radius { of, .. } | K::Diameter { of, .. } => vec![(of, O::Round)],
            K::Equal(a, b) => vec![(a, O::Any), (b, O::Any)],
            K::Ratio { a, b, .. } => vec![(a, O::Lengthy), (b, O::Lengthy)],
            K::Symmetric { a, b, about } => vec![(a, O::Point), (b, O::Point), (about, O::Linear)],
            K::Mirror { a, b, about } => vec![(a, O::Any), (b, O::Any), (about, O::Linear)],
            K::Align { refs, .. } | K::Distribute { refs, .. } | K::Order { refs, .. } => {
                each(refs, O::Point)
            }
            K::Pattern { items, pattern } => {
                let mut out = each(items, O::Any);
                if let Pattern::Circular { center, .. } = pattern {
                    out.push((center, O::Point));
                }
                out
            }
            K::Inside { what, region } | K::Outside { what, region } => {
                vec![(what, O::Any), (region, O::Region)]
            }
            K::NoOverlap(refs) => each(refs, O::Any),
            K::SameSide { refs, of } => {
                let mut out = each(refs, O::Any);
                out.push((of, O::Linear));
                out
            }
        }
    }

    /// What is wrong with the constraint's own parameters (counts, values), independent of the sketch.
    pub fn problems(&self) -> Vec<String> {
        use ConstraintKind as K;
        let mut out = Vec::new();
        let mut need = |refs: &[Ref], n: usize| {
            if refs.len() < n {
                out.push(format!("`{}` needs at least {n} references", self.name()));
            }
        };
        match self {
            K::Align { refs, .. } | K::Order { refs, .. } | K::NoOverlap(refs) => need(refs, 2),
            K::Distribute { refs, .. } => need(refs, 3),
            K::SameSide { refs, .. } => need(refs, 1),
            K::Pattern { items, .. } => need(items, 2),
            _ => {}
        }
        match self {
            K::Pattern {
                pattern: Pattern::Linear { step },
                ..
            } if *step == Vec2::ZERO => {
                out.push("the pattern step is zero".to_string());
            }
            K::Pattern {
                pattern: Pattern::Circular { step, .. },
                ..
            } if step.normalized() == Angle::ZERO => {
                out.push("the pattern step angle is a whole turn".to_string());
            }
            K::Pattern {
                pattern: Pattern::Matrix { columns: 0, .. },
                ..
            } => {
                out.push("a matrix pattern needs at least one column".to_string());
            }
            K::Angle { value, .. } => target_problems(
                value,
                |a| a.0 < 0,
                |a, b| a.0 > b.0,
                |a| Deg(*a).to_string(),
                &mut out,
            ),
            K::Dist { value, .. }
            | K::Length { value, .. }
            | K::Radius { value, .. }
            | K::Diameter { value, .. }
            | K::Clearance { value, .. } => target_problems(
                value,
                |v| v.0 < 0,
                |a, b| a.0 > b.0,
                |v| format!("{}nm", v.0),
                &mut out,
            ),
            // Signed: the sign says on which side.
            K::DistX { value, .. } | K::DistY { value, .. } => target_problems(
                value,
                |_| false,
                |a, b| a.0 > b.0,
                |v| format!("{}nm", v.0),
                &mut out,
            ),
            K::Ratio { value, .. } => target_problems(
                value,
                |r| r.mantissa() <= 0,
                |a, b| a.cmp_value(b) == core::cmp::Ordering::Greater,
                |r| r.to_string(),
                &mut out,
            ),
            _ => {}
        }
        out
    }
}

fn each(refs: &[Ref], o: Operand) -> Vec<(&Ref, Operand)> {
    refs.iter().map(|r| (r, o)).collect()
}

fn target_problems<T>(
    t: &Target<T>,
    invalid: impl Fn(&T) -> bool,
    greater: impl Fn(&T, &T) -> bool,
    show: impl Fn(&T) -> String,
    out: &mut Vec<String>,
) {
    match t {
        Target::Equal(v) | Target::AtMost(v) | Target::AtLeast(v) => {
            if invalid(v) {
                out.push(format!("the value {} is out of range", show(v)));
            }
        }
        Target::Between(lo, hi) => {
            for v in [lo, hi] {
                if invalid(v) {
                    out.push(format!("the value {} is out of range", show(v)));
                }
            }
            if greater(lo, hi) {
                out.push(format!(
                    "the lower bound {} exceeds the upper bound {}",
                    show(lo),
                    show(hi)
                ));
            }
        }
        Target::Param(name) => {
            if name.is_empty() {
                out.push("the parameter name is empty".to_string());
            }
        }
        Target::Driven => {}
    }
}

/// A constraint with the place it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Constraint {
    pub kind: ConstraintKind,
    pub span: Span,
    /// What messages call the constraint instead of its kind (`near(c1, u1.vdd)`), for constraints
    /// generated from a statement of another vocabulary.
    pub label: Option<String>,
}

impl Constraint {
    pub fn new(kind: ConstraintKind, span: Span) -> Constraint {
        Constraint {
            kind,
            span,
            label: None,
        }
    }

    /// The same constraint, called `label` in messages.
    pub fn labelled(mut self, label: impl Into<String>) -> Constraint {
        self.label = Some(label.into());
        self
    }

    /// The name messages use: the label, else the kind's name.
    pub fn name(&self) -> &str {
        self.label.as_deref().unwrap_or(self.kind.name())
    }

    /// A constraint with no source location (generated, or built through the API).
    pub fn detached(kind: ConstraintKind) -> Constraint {
        Constraint {
            kind,
            span: Span::DETACHED,
            label: None,
        }
    }
}
