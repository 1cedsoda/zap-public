//! Validation of a sketch: malformed entities, malformed constraints, and references that do not resolve
//! or resolve to the wrong kind of thing, all as `sketch.*` diagnostics.

use zap_base::diag::{Diagnostic, Diagnostics};

use crate::sketch::constraint::{Constraint, Operand, Ref};
use crate::sketch::entity::Entity;
use crate::sketch::model::{ResolveFailure, Resolved, Sketch};
use crate::sketch::value::AnchorValue;

#[cfg(test)]
mod tests;

/// The diagnostic codes of this crate. Renaming one is a breaking change.
pub mod codes {
    use zap_base::diag::Code;

    pub const INVALID_NAME: Code = Code("sketch.invalid_name");
    pub const DUPLICATE_NAME: Code = Code("sketch.duplicate_name");
    pub const INVALID_SHAPE: Code = Code("sketch.invalid_shape");
    pub const INVALID_CONSTRAINT: Code = Code("sketch.invalid_constraint");
    pub const UNKNOWN_ENTITY: Code = Code("sketch.unknown_entity");
    pub const UNKNOWN_ANCHOR: Code = Code("sketch.unknown_anchor");
    pub const ANCHOR_INDEX: Code = Code("sketch.anchor_index");
    pub const ANCHOR_PARAM: Code = Code("sketch.anchor_param");
    pub const DEGENERATE: Code = Code("sketch.degenerate");
    pub const UNBOUNDED: Code = Code("sketch.unbounded");
    pub const UNSUPPORTED: Code = Code("sketch.unsupported");
    pub const OVERFLOW: Code = Code("sketch.overflow");
    pub const NO_INTERSECTION: Code = Code("sketch.no_intersection");
    pub const OPERAND_KIND: Code = Code("sketch.operand_kind");
}

/// Whether a resolved operand is of the kind the constraint needs.
fn accepts(o: Operand, r: &Resolved) -> bool {
    use AnchorValue as V;
    use Entity as E;
    match (o, r) {
        (Operand::Any, _) => true,
        (Operand::Point, Resolved::Value(V::Point(_)) | Resolved::Entity(E::Point(_))) => true,
        (
            Operand::Directed,
            Resolved::Value(V::Dir(_) | V::Line(_) | V::Segment(_))
            | Resolved::Entity(E::Segment(_) | E::Line(_) | E::Ray(_)),
        ) => true,
        (
            Operand::Linear,
            Resolved::Value(V::Line(_) | V::Segment(_))
            | Resolved::Entity(E::Segment(_) | E::Line(_) | E::Ray(_)),
        ) => true,
        (Operand::Segment, Resolved::Value(V::Segment(_)) | Resolved::Entity(E::Segment(_))) => true,
        (Operand::Curve, Resolved::Value(V::Line(_) | V::Segment(_))) => true,
        (Operand::Curve, Resolved::Entity(e)) => !matches!(e, E::Point(_)),
        (Operand::Round, Resolved::Entity(E::Circle(_) | E::Arc(_))) => true,
        (
            Operand::Lengthy,
            Resolved::Value(V::Segment(_)) | Resolved::Entity(E::Segment(_) | E::Arc(_) | E::Polyline(_)),
        ) => true,
        (
            Operand::Region,
            Resolved::Entity(
                E::Circle(_)
                | E::Ellipse(_)
                | E::Polygon(_)
                | E::Rect(_)
                | E::RoundRect(_)
                | E::Slot(_)
                | E::TextBox(_),
            ),
        ) => true,
        _ => false,
    }
}

fn unresolved(c: &Constraint, r: &Ref, failure: &ResolveFailure) -> Diagnostic {
    let mut d = Diagnostic::error(
        failure.code(),
        c.span,
        format!(
            "`{r}` in `{}` does not resolve: {}",
            c.kind.name(),
            failure.message()
        ),
    );
    if let ResolveFailure::UnknownEntity(name) = failure {
        d = d.with_hint(format!(
            "references follow names, never positions: define `{name}` or change the reference"
        ));
    }
    d
}

impl Sketch {
    /// Every problem of the sketch as diagnostics, in a fixed order: entities in sketch order, then
    /// constraints in order with their operands in source order.
    pub fn validate(&self) -> Diagnostics {
        let mut out = Diagnostics::new();
        for e in self.entities() {
            for problem in e.entity.problems() {
                out.push(
                    Diagnostic::error(
                        codes::INVALID_SHAPE,
                        e.span,
                        format!("{} `{}`: {problem}", e.entity.kind().name(), e.name),
                    )
                    .with_path(e.name.clone()),
                );
            }
        }
        for c in self.constraints() {
            for problem in c.kind.problems() {
                out.push(Diagnostic::error(
                    codes::INVALID_CONSTRAINT,
                    c.span,
                    format!("`{}`: {problem}", c.kind.name()),
                ));
            }
            for (r, operand) in c.kind.operands() {
                match self.resolve(r) {
                    Err(failure) => out.push(unresolved(c, r, &failure)),
                    Ok(res) if !accepts(operand, &res) => out.push(Diagnostic::error(
                        codes::OPERAND_KIND,
                        c.span,
                        format!(
                            "`{}` needs {} for `{r}`, but it is a {}",
                            c.kind.name(),
                            operand.name(),
                            res.describe()
                        ),
                    )),
                    Ok(_) => {}
                }
            }
        }
        out
    }
}
