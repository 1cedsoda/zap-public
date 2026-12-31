//! Swap groups (`swappable(..)`, spec section 9.5): connections of a part that can take each other's place.

use zap_base::diag::Span;

use crate::Path;

/// Members of one part of which each does the job of any other: equal amplifiers of a package, pins of a connector.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SwapGroup {
    pub part: Path,
    /// At least two, each with as many pins as the others.
    pub members: Vec<SwapMember>,
    pub span: Span,
}

/// A pin, or a port of several pins.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SwapMember {
    /// Below the part: `ch[0]`.
    pub name: Path,
    /// The pins from the top of the design. The one at a position does in every member the same.
    pub pins: Vec<Path>,
}
