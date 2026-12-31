//! The sketch: named entities in a deterministic order, the construction flag, constraints, reference
//! resolution and degree-of-freedom counting.

use std::collections::BTreeMap;

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::Point2;

use crate::sketch::anchor::{AnchorFailure, AnchorRole};
use crate::sketch::constraint::{Constraint, ConstraintKind, Ref, Target};
use crate::sketch::derived::{intersect, nearest, offset, project};
use crate::sketch::entity::Entity;
use crate::sketch::frame::Frame;
use crate::sketch::validate::codes;
use crate::sketch::value::{AnchorValue, ValueKind};

#[cfg(test)]
mod tests;

/// An entity with its name. Construction entities take part in solving and carry anchors but are never
/// manufactured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SketchEntity {
    pub name: String,
    pub entity: Entity,
    pub construction: bool,
    pub span: Span,
}

/// A 2D sketch. Entities keep the order they were added in (the source order), and names are unique;
/// lookups go through an ordered index, so nothing about the result depends on hashing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sketch {
    entities: Vec<SketchEntity>,
    index: BTreeMap<String, usize>,
    constraints: Vec<Constraint>,
}

/// What a [`Ref`] resolves to: an anchor value or a whole entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Value(AnchorValue),
    Entity(Entity),
}

impl Resolved {
    /// A short description for messages ("point", "circle").
    pub fn describe(&self) -> &'static str {
        match self {
            Resolved::Value(v) => v.kind().name(),
            Resolved::Entity(e) => e.kind().name(),
        }
    }

    pub fn point(&self) -> Option<Point2> {
        match self {
            Resolved::Value(AnchorValue::Point(p)) => Some(*p),
            Resolved::Entity(Entity::Point(p)) => Some(p.at),
            _ => None,
        }
    }

    /// The value as an entity: points, lines and segments become point, line and segment entities; a
    /// direction has no place and is `None`.
    pub fn to_entity(&self) -> Option<Entity> {
        match self {
            Resolved::Entity(e) => Some(e.clone()),
            Resolved::Value(AnchorValue::Point(p)) => {
                Some(Entity::Point(crate::sketch::entity::Point { at: *p }))
            }
            Resolved::Value(AnchorValue::Line(l)) => Some(Entity::Line(*l)),
            Resolved::Value(AnchorValue::Segment(s)) => Some(Entity::Segment(*s)),
            Resolved::Value(AnchorValue::Dir(_)) => None,
        }
    }
}

/// Why a reference does not resolve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolveFailure {
    UnknownEntity(String),
    Anchor {
        entity: String,
        failure: AnchorFailure,
    },
    /// A derived anchor (`intersect`, `project`, `nearest`, `offset`) failed.
    Derived(AnchorFailure),
    WrongKind {
        expected: &'static str,
        found: &'static str,
    },
    NoSuchIntersection {
        index: usize,
        count: usize,
    },
}

impl ResolveFailure {
    pub fn code(&self) -> Code {
        match self {
            ResolveFailure::UnknownEntity(_) => codes::UNKNOWN_ENTITY,
            ResolveFailure::Anchor { failure, .. } | ResolveFailure::Derived(failure) => failure.code(),
            ResolveFailure::WrongKind { .. } => codes::OPERAND_KIND,
            ResolveFailure::NoSuchIntersection { .. } => codes::NO_INTERSECTION,
        }
    }

    pub fn message(&self) -> String {
        match self {
            ResolveFailure::UnknownEntity(name) => {
                format!("there is no entity named `{name}` in this sketch")
            }
            ResolveFailure::Anchor { entity, failure } => format!("`{entity}`: {}", failure.message()),
            ResolveFailure::Derived(failure) => failure.message(),
            ResolveFailure::WrongKind { expected, found } => format!("expected {expected}, found a {found}"),
            ResolveFailure::NoSuchIntersection { index, count } => {
                format!("intersection point {index} does not exist: there are {count}")
            }
        }
    }
}

/// Whether `name` can name an entity: letters, digits, `_` and `[index]` brackets. A `.` would be read as
/// the start of an anchor role.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '[' | ']'))
}

/// Degrees of freedom by count, in the style of Grübler's formula: the freedoms of all entities minus the
/// freedoms each equation removes. A necessary condition only: redundant equations make [`free`] too
/// small, and only the solver's rank analysis tells under-, well- and over-determined apart for sure.
///
/// [`free`]: DofReport::free
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DofReport {
    /// Freedoms of all entities, construction geometry included.
    pub total: u32,
    /// Freedoms removed by the equations.
    pub removed: u32,
    pub equations: u32,
    /// Inequalities remove no freedom by count.
    pub inequalities: u32,
    /// Driven dimensions only measure.
    pub driven: u32,
    /// Constraints left out because a reference does not resolve.
    pub unresolved: u32,
}

impl DofReport {
    /// `total − removed`; negative means more equations than freedoms.
    pub fn free(&self) -> i64 {
        i64::from(self.total) - i64::from(self.removed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Equation,
    Inequality,
    Driven,
}

fn by_target<T>(t: &Target<T>) -> (u32, Class) {
    match t {
        Target::Equal(_) | Target::Param(_) => (1, Class::Equation),
        Target::Driven => (0, Class::Driven),
        Target::AtMost(_) | Target::AtLeast(_) | Target::Between(..) => (0, Class::Inequality),
    }
}

fn count_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

impl Sketch {
    pub fn new() -> Sketch {
        Sketch::default()
    }

    /// Adds an entity. Fails with `sketch.invalid_name` or `sketch.duplicate_name`; a duplicate never
    /// replaces the first definition.
    pub fn add(&mut self, name: impl Into<String>, entity: Entity, span: Span) -> Result<(), Diagnostic> {
        self.insert(name.into(), entity, false, span)
    }

    /// Adds construction geometry: solved and referenced, never manufactured.
    pub fn add_construction(
        &mut self,
        name: impl Into<String>,
        entity: Entity,
        span: Span,
    ) -> Result<(), Diagnostic> {
        self.insert(name.into(), entity, true, span)
    }

    fn insert(
        &mut self,
        name: String,
        entity: Entity,
        construction: bool,
        span: Span,
    ) -> Result<(), Diagnostic> {
        if !valid_name(&name) {
            return Err(Diagnostic::error(
                codes::INVALID_NAME,
                span,
                format!("`{name}` is not a valid entity name"),
            )
            .with_hint("names use letters, digits, `_` and `[index]`; a `.` starts an anchor"));
        }
        if let Some(&i) = self.index.get(&name) {
            let mut d = Diagnostic::error(
                codes::DUPLICATE_NAME,
                span,
                format!("an entity named `{name}` already exists"),
            );
            if let Some(first) = self.entities.get(i) {
                d = d.with_label(first.span, "first defined here");
            }
            return Err(d.with_path(name));
        }
        self.index.insert(name.clone(), self.entities.len());
        self.entities.push(SketchEntity {
            name,
            entity,
            construction,
            span,
        });
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&SketchEntity> {
        self.index.get(name).and_then(|&i| self.entities.get(i))
    }

    /// All entities in the order they were added.
    pub fn entities(&self) -> &[SketchEntity] {
        &self.entities
    }

    /// All entity names, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.index.keys().map(String::as_str)
    }

    /// The entities that are manufactured (not construction geometry), in order.
    pub fn manufactured(&self) -> impl Iterator<Item = &SketchEntity> {
        self.entities.iter().filter(|e| !e.construction)
    }

    pub fn constrain(&mut self, constraint: Constraint) {
        self.constraints.push(constraint);
    }

    pub fn constraints(&self) -> &[Constraint] {
        &self.constraints
    }

    fn lookup(&self, name: &str) -> Result<&SketchEntity, ResolveFailure> {
        self.get(name)
            .ok_or_else(|| ResolveFailure::UnknownEntity(name.to_string()))
    }

    /// The anchor `role` of the entity `name`.
    pub fn anchor(&self, name: &str, role: &AnchorRole) -> Result<AnchorValue, ResolveFailure> {
        self.lookup(name)?
            .entity
            .anchor(role)
            .map_err(|failure| ResolveFailure::Anchor {
                entity: name.to_string(),
                failure,
            })
    }

    /// Resolves a reference by exact name; nothing is guessed or re-attached.
    pub fn resolve(&self, r: &Ref) -> Result<Resolved, ResolveFailure> {
        let point = |p: Point2| Resolved::Value(AnchorValue::Point(p));
        match r {
            Ref::Entity(name) => Ok(Resolved::Entity(self.lookup(name)?.entity.clone())),
            Ref::Anchor { entity, role } => self.anchor(entity, role).map(Resolved::Value),
            Ref::Value(v) => Ok(Resolved::Value(*v)),
            Ref::Intersect { a, b, index } => {
                let (ea, eb) = (self.entity_of(a)?, self.entity_of(b)?);
                let points = intersect(&ea, &eb).map_err(ResolveFailure::Derived)?;
                points
                    .get(*index)
                    .map(|p| point(*p))
                    .ok_or(ResolveFailure::NoSuchIntersection {
                        index: *index,
                        count: points.len(),
                    })
            }
            Ref::Project { point: p, onto } => {
                let (p, e) = (self.point_of(p)?, self.entity_of(onto)?);
                project(p, &e).map(point).map_err(ResolveFailure::Derived)
            }
            Ref::Nearest { point: p, on } => {
                let (p, e) = (self.point_of(p)?, self.entity_of(on)?);
                nearest(p, &e).map(point).map_err(ResolveFailure::Derived)
            }
            Ref::Offset { of, by } => {
                let e = self.entity_of(of)?;
                offset(&e, *by)
                    .map(Resolved::Entity)
                    .map_err(ResolveFailure::Derived)
            }
        }
    }

    fn entity_of(&self, r: &Ref) -> Result<Entity, ResolveFailure> {
        let res = self.resolve(r)?;
        res.to_entity().ok_or(ResolveFailure::WrongKind {
            expected: "an entity, point, line or segment",
            found: res.describe(),
        })
    }

    fn point_of(&self, r: &Ref) -> Result<Point2, ResolveFailure> {
        let res = self.resolve(r)?;
        res.point().ok_or(ResolveFailure::WrongKind {
            expected: "a point",
            found: res.describe(),
        })
    }

    /// The entities placed in a parent frame, for instancing the sketch; `None` on coordinate overflow.
    pub fn entities_in(&self, frame: &Frame) -> Option<Vec<SketchEntity>> {
        self.entities
            .iter()
            .map(|e| {
                Some(SketchEntity {
                    entity: e.entity.transformed(frame)?,
                    ..e.clone()
                })
            })
            .collect()
    }

    /// The freedoms a reference carries when it is fixed or copied as a whole.
    fn freedom_of(&self, r: &Ref) -> Result<u32, ResolveFailure> {
        Ok(match self.resolve(r)? {
            Resolved::Entity(e) => e.dof(),
            Resolved::Value(v) => match v.kind() {
                ValueKind::Dir => 1,
                ValueKind::Point | ValueKind::Line => 2,
                ValueKind::Segment => 4,
            },
        })
    }

    fn count(&self, c: &Constraint) -> Result<(u32, Class), ResolveFailure> {
        use ConstraintKind as K;
        for (r, _) in c.kind.operands() {
            self.resolve(r)?;
        }
        let eq = |n: u32| (n, Class::Equation);
        Ok(match &c.kind {
            K::Coincident(..)
            | K::At { .. }
            | K::Midpoint { .. }
            | K::Concentric(..)
            | K::Collinear(..)
            | K::Symmetric { .. } => eq(2),
            K::On { .. }
            | K::Horizontal(_)
            | K::Vertical(_)
            | K::Parallel(..)
            | K::Perpendicular(..)
            | K::Tangent(..)
            | K::Equal(..) => eq(1),
            K::Fixed(r) => eq(self.freedom_of(r)?),
            K::Rigid(r) => eq(match self.resolve(r)? {
                Resolved::Entity(e) => e.shape_dof(),
                Resolved::Value(_) => 0,
            }),
            K::Mirror { b, .. } => eq(self.freedom_of(b)?),
            K::Angle { value, .. } => by_target(value),
            K::Dist { value, .. }
            | K::DistX { value, .. }
            | K::DistY { value, .. }
            | K::Length { value, .. }
            | K::Radius { value, .. }
            | K::Diameter { value, .. }
            | K::Clearance { value, .. } => by_target(value),
            K::Ratio { value, .. } => by_target(value),
            K::Align { refs, .. } => eq(count_u32(refs.len()).saturating_sub(1)),
            K::Distribute { refs, .. } => eq(count_u32(refs.len()).saturating_sub(2)),
            K::Pattern { items, .. } => {
                let mut n = 0u32;
                for item in items.iter().skip(1) {
                    n = n.saturating_add(self.freedom_of(item)?);
                }
                eq(n)
            }
            K::Order { .. } | K::Inside { .. } | K::Outside { .. } | K::NoOverlap(_) | K::SameSide { .. } => {
                (0, Class::Inequality)
            }
        })
    }

    /// Counts degrees of freedom; see [`DofReport`].
    pub fn dof(&self) -> DofReport {
        let mut report = DofReport {
            total: self
                .entities
                .iter()
                .map(|e| e.entity.dof())
                .fold(0, u32::saturating_add),
            ..DofReport::default()
        };
        for c in &self.constraints {
            match self.count(c) {
                Ok((n, Class::Equation)) => {
                    report.removed = report.removed.saturating_add(n);
                    report.equations += 1;
                }
                Ok((_, Class::Inequality)) => report.inequalities += 1,
                Ok((_, Class::Driven)) => report.driven += 1,
                Err(_) => report.unresolved += 1,
            }
        }
        report
    }
}
