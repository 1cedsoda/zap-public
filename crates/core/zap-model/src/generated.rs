//! Copper that statements ask for by a rule and that is made anew on every build (`docs/21-pro.typ`, layout comfort):
//! teardrops, fences of vias along tracks and vias at the points of a pattern. Nothing of it is chosen, so nothing of it
//! is pinned.

use zap_base::diag::Span;
use zap_base::num::{Nm, Point2};

use crate::Path;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GeneratedSpec {
    /// The instance whose layout states it and whose frame its points are in.
    pub instance: Path,
    pub makes: Generated,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Generated {
    Teardrops(TeardropSpec),
    Fence(FenceSpec),
    Stitching(StitchingSpec),
}

/// A track gets wider towards the pads and vias it ends on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TeardropSpec {
    /// `None` for every net.
    pub nets: Option<Vec<Path>>,
    /// With hollow sides, else with straight ones.
    pub curved: bool,
    /// How far one reaches from the edge of the pad, and how wide it begins, at most.
    pub length: Nm,
    pub width: Nm,
}

/// Vias of `net` around tracks.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FenceSpec {
    pub net: Path,
    pub tracks: Vec<Path>,
    /// From via to via along the fence, at most.
    pub pitch: Nm,
    /// From the centre line of the tracks to the centres of the vias.
    pub offset: Nm,
    pub via: GeneratedVia,
}

/// Vias of `net` at stated points.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StitchingSpec {
    pub net: Path,
    pub at: Vec<Point2>,
    pub via: GeneratedVia,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GeneratedVia {
    /// The pad and the drill; without them the process's.
    pub size: Option<(Nm, Nm)>,
    /// The least gap to other copper, where nothing asks for more.
    pub clearance: Nm,
}
