//! Constructed copper (docs/07-layout.typ, "Copper is constructed"): a base shape plus a list of operations,
//! kept as data so that the shape can be rebuilt whenever an input changes and so that the source diff
//! shows the construction, not the polygon.
//!
//! ```text
//! copper sw_node = t1.shape
//!   .union(pour(...))
//!   .cut(slot(...))
//!   .cut(circle(d: 1.2mm) at j1.hole[0].center)
//! ```
//!
//! maps to `Construction::new(Base::Track { .. }).union(..).cut(..).cut(..)`. Operations apply in the
//! recorded order (cuts and unions do not commute). Teardrops, necks and chamfers are later operations.

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::{Nm, Point2};

use crate::poly::offset::{Join, StrokeStyle, stroke};
use crate::poly::{PolyError, Shape};

#[cfg(test)]
mod tests;

/// A cut that separates a piece of copper into more pieces (a finding, not a silent open circuit).
pub const SPLIT: Code = Code("poly.split");

/// Where a construction starts: a primitive described by its parameters, or literal geometry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Base {
    /// Literal geometry (an imported outline, a cached result).
    Shape(Shape),
    /// A closed ring, non-zero fill.
    Polygon(Vec<Point2>),
    /// The axis-aligned rectangle spanned by two corners.
    Rect { a: Point2, b: Point2 },
    /// A disk inside the true circle within `tolerance`.
    Circle {
        center: Point2,
        radius: Nm,
        tolerance: Nm,
    },
    /// A stroked open path: a track's wire, or a slot.
    Stroke {
        path: Vec<Point2>,
        style: StrokeStyle,
        tolerance: Nm,
    },
}

impl Base {
    pub fn build(&self) -> Result<Shape, PolyError> {
        match self {
            Base::Shape(shape) => Ok(shape.clone()),
            Base::Polygon(points) => Shape::polygon(points),
            Base::Rect { a, b } => Shape::rect(*a, *b),
            Base::Circle {
                center,
                radius,
                tolerance,
            } => Shape::circle(*center, *radius, *tolerance),
            Base::Stroke {
                path,
                style,
                tolerance,
            } => stroke(path, *style, *tolerance),
        }
    }
}

/// One recorded operation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Union(Construction),
    /// Difference: removes the operand.
    Cut(Construction),
    Intersect(Construction),
    Xor(Construction),
    /// Grow (positive) or shrink (negative) the result so far.
    Offset {
        delta: Nm,
        join: Join,
        tolerance: Nm,
    },
}

/// A shape as a base and an ordered list of operations whose operands are constructions themselves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Construction {
    base: Base,
    steps: Vec<Step>,
}

impl From<Base> for Construction {
    fn from(base: Base) -> Construction {
        Construction::new(base)
    }
}

impl From<Shape> for Construction {
    fn from(shape: Shape) -> Construction {
        Construction::new(Base::Shape(shape))
    }
}

impl Construction {
    pub fn new(base: Base) -> Construction {
        Construction {
            base,
            steps: Vec::new(),
        }
    }

    pub fn base(&self) -> &Base {
        &self.base
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Appends any step.
    pub fn then(mut self, step: Step) -> Construction {
        self.steps.push(step);
        self
    }

    pub fn union(self, other: impl Into<Construction>) -> Construction {
        self.then(Step::Union(other.into()))
    }

    pub fn cut(self, other: impl Into<Construction>) -> Construction {
        self.then(Step::Cut(other.into()))
    }

    pub fn intersect(self, other: impl Into<Construction>) -> Construction {
        self.then(Step::Intersect(other.into()))
    }

    pub fn xor(self, other: impl Into<Construction>) -> Construction {
        self.then(Step::Xor(other.into()))
    }

    pub fn offset(self, delta: Nm, join: Join, tolerance: Nm) -> Construction {
        self.then(Step::Offset {
            delta,
            join,
            tolerance,
        })
    }

    /// Rebuilds the shape from the base through every step.
    pub fn build(&self) -> Result<Shape, PolyError> {
        Ok(self.build_checked(Span::DETACHED)?.0)
    }

    /// Rebuilds the shape and reports, at `span`, every cut that splits a piece of copper into several
    /// (copper separated by a cut), once per split piece, whatever happens to the other pieces in the same
    /// cut. Findings inside operand constructions are reported too, after the outer ones.
    pub fn build_checked(&self, span: Span) -> Result<(Shape, Vec<Diagnostic>), PolyError> {
        let mut findings = Vec::new();
        let mut nested = Vec::new();
        let mut shape = self.base.build()?;
        for (index, step) in self.steps.iter().enumerate() {
            shape = match step {
                Step::Union(other) => shape.union(&operand(other, span, &mut nested)?),
                Step::Intersect(other) => shape.intersection(&operand(other, span, &mut nested)?),
                Step::Xor(other) => shape.xor(&operand(other, span, &mut nested)?),
                Step::Cut(other) => {
                    let after = shape.difference(&operand(other, span, &mut nested)?);
                    for (piece, count) in split_pieces(&shape, &after) {
                        let at = piece
                            .bbox()
                            .map(|r| format!(" (the piece within {})", crate::poly::check::describe_rect(&r)))
                            .unwrap_or_default();
                        findings.push(Diagnostic::warning(
                            SPLIT,
                            span,
                            format!(
                                "the cut in step {index} separates the copper: one piece{at} becomes {count}"
                            ),
                        ));
                    }
                    after
                }
                Step::Offset {
                    delta,
                    join,
                    tolerance,
                } => shape.offset(*delta, *join, *tolerance)?,
            };
        }
        findings.extend(nested);
        Ok((shape, findings))
    }
}

/// The pieces of `before` that a cut left in more than one piece of `after`, with that number. Every
/// piece of a cut result lies within one piece of the shape before the cut, so each is counted where its
/// first vertex lies.
fn split_pieces(before: &Shape, after: &Shape) -> Vec<(Shape, usize)> {
    let pieces: Vec<Shape> = before
        .polygons()
        .iter()
        .map(|p| Shape::from_polygon(p.clone()))
        .collect();
    let mut counts = vec![0usize; pieces.len()];
    for part in after.polygons() {
        let Some(&v) = part.outer().points().first() else {
            continue;
        };
        if let Some(i) = pieces.iter().position(|piece| piece.contains(v)) {
            counts[i] += 1;
        }
    }
    pieces
        .into_iter()
        .zip(counts)
        .filter(|(_, count)| *count > 1)
        .collect()
}

fn operand(
    construction: &Construction,
    span: Span,
    findings: &mut Vec<Diagnostic>,
) -> Result<Shape, PolyError> {
    let (shape, nested) = construction.build_checked(span)?;
    findings.extend(nested);
    Ok(shape)
}
