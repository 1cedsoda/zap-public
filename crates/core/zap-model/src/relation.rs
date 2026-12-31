//! Relations about tracks and their items, which only the finished copper can answer (spec section 12.3).

use zap_base::diag::Span;
use zap_base::num::{Angle, Nm, Point2};

use crate::{LayoutRule, LengthBound, Path, PlaceAnchor, ZoneShape};

/// Something with a direction: a track, or a stated curve as a chain of points in the frame of the relation.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Directed {
    Track(Path),
    Curve(Vec<Point2>),
}

/// What a relation says about tracks. Directions are those of the straight segments, modulo half a turn.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TrackRule {
    /// A rule about places whose ends are items or the copper of tracks.
    Placed(LayoutRule),
    /// The angle from each segment to the segment of `to` nearest to it.
    Turned {
        track: Path,
        to: Directed,
        angle: Angle,
    },
    /// The direction of each segment in the frame of the relation.
    Heading {
        track: Path,
        angle: Angle,
    },
    /// Every segment lies on the line of `to`.
    Collinear {
        track: Path,
        to: Directed,
    },
    /// The track touches `to` and does not cross it.
    Tangent {
        track: Path,
        to: Directed,
    },
    /// A point on the centre line of a track, or in its middle.
    OnTrack {
        point: PlaceAnchor,
        track: Path,
        middle: bool,
    },
    /// The length of `a` over that of `b`, from and to in millionths.
    Ratio {
        a: Directed,
        b: Directed,
        of: (i64, i64),
    },
    /// `track` runs beside `other`, their centre lines `offset` apart.
    Follow {
        track: Path,
        other: Path,
        offset: Nm,
    },
    Straight(Path),
    /// Every corner is an arc of at least this radius along the centre line.
    BendRadius {
        track: Path,
        min: Nm,
    },
    NoCross {
        a: Path,
        b: Path,
    },
}

impl TrackRule {
    /// Whether the router looks for a way that keeps it. The others are checked on the finished copper alone.
    pub fn is_searched(&self) -> bool {
        matches!(
            self,
            TrackRule::Follow { .. }
                | TrackRule::NoCross { .. }
                | TrackRule::Placed(
                    LayoutRule::Gap {
                        bound: LengthBound::AtLeast(_),
                        ..
                    } | LayoutRule::Clearance { .. }
                        | LayoutRule::Region { .. }
                )
        )
    }
}
/// The spans of a track between two of its nodes, by their names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Stretch {
    pub track: Path,
    pub from: String,
    pub to: String,
}

/// A relation of tracks with the statement that states it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TrackRelation {
    pub rule: TrackRule,
    /// Only this much of one of its tracks counts.
    pub between: Option<Stretch>,
    /// Only what lies in this area counts.
    pub within: Option<ZoneShape>,
    pub span: Span,
    /// The instance whose layout states it and whose frame it is measured in.
    pub scope: Path,
}
