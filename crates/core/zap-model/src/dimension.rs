//! Dimensions of a board drawing (`dimension(..)` and its kin, spec section 12.5).

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm};

use crate::{Path, PlaceAnchor, PlaceAxis};

/// A stated dimension. It says what is measured; the value follows from the finished board.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DimensionSpec {
    /// The module that states it.
    pub instance: Path,
    pub kind: DimensionKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DimensionKind {
    /// Between two points, or how far they are apart along one axis of the board.
    Distance {
        a: PlaceAnchor,
        b: PlaceAnchor,
        along: Option<PlaceAxis>,
        /// How far the line is from what it measures: to the left on the way from `a` to `b`, up or to the right with an axis.
        offset: Nm,
    },
    /// Counterclockwise from the ray through `a` to that through `b`.
    Angle {
        at: PlaceAnchor,
        a: PlaceAnchor,
        b: PlaceAnchor,
        /// Of the arc it is written on.
        radius: Nm,
    },
    Round {
        of: Round,
        measure: RoundMeasure,
        /// Where the line leaves the circle.
        toward: Angle,
    },
    /// How far `point` is from `from` along an axis, written at the end of a line away from the axis.
    Ordinate {
        point: PlaceAnchor,
        from: PlaceAnchor,
        along: PlaceAxis,
        offset: Nm,
    },
}

/// Something round.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Round {
    Circle {
        center: PlaceAnchor,
        radius: Nm,
    },
    /// The hole of a pin, or the first one of a part.
    Hole(PlaceAnchor),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoundMeasure {
    Radius,
    Diameter,
}
