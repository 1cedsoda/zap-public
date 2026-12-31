//! Boolean operations. All are total: in-range inputs give an in-range, canonical result.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;

use crate::poly::{Shape, work};

#[cfg(test)]
mod tests;

/// A boolean operation between two shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BoolOp {
    Union,
    Intersection,
    /// The first shape minus the second.
    Difference,
    /// Covered by exactly one of the two.
    Xor,
}

impl Shape {
    pub fn boolean(&self, other: &Shape, op: BoolOp) -> Shape {
        let rule = match op {
            BoolOp::Union => OverlayRule::Union,
            BoolOp::Intersection => OverlayRule::Intersect,
            BoolOp::Difference => OverlayRule::Difference,
            BoolOp::Xor => OverlayRule::Xor,
        };
        let (a, b) = (self.to_int(), other.to_int());
        work::did(a.iter().chain(&b).flatten().map(Vec::len).sum());
        // Canonical shapes have no overlaps, so non-zero and even-odd agree; non-zero is the engine default.
        let result = Overlay::<i64>::from_subj_and_clip(&a, &b).overlay(rule, FillRule::NonZero);
        Shape::from_int(result)
    }

    pub fn union(&self, other: &Shape) -> Shape {
        self.boolean(other, BoolOp::Union)
    }

    pub fn intersection(&self, other: &Shape) -> Shape {
        self.boolean(other, BoolOp::Intersection)
    }

    pub fn difference(&self, other: &Shape) -> Shape {
        self.boolean(other, BoolOp::Difference)
    }

    pub fn xor(&self, other: &Shape) -> Shape {
        self.boolean(other, BoolOp::Xor)
    }

    /// The union of all shapes in one engine pass (cheaper than folding [`Shape::union`]); the result does
    /// not depend on the order of `shapes`.
    pub fn union_all<'a>(shapes: impl IntoIterator<Item = &'a Shape>) -> Shape {
        let mut shapes = shapes.into_iter();
        let Some(first) = shapes.next() else {
            return Shape::empty();
        };
        let Some(second) = shapes.next() else {
            // Canonical as it is.
            return first.clone();
        };
        let mut overlay = Overlay::<i64>::new(0);
        for shape in [first, second].into_iter().chain(shapes) {
            let rings = shape.to_int();
            work::did(rings.iter().flatten().map(Vec::len).sum());
            overlay.add_source(&rings, ShapeType::Subject);
        }
        Shape::from_int(overlay.overlay(OverlayRule::Subject, FillRule::NonZero))
    }

    /// True if the two shapes share area (touching edges or corners do not count).
    pub fn overlaps(&self, other: &Shape) -> bool {
        !self.intersection(other).is_empty()
    }
}
