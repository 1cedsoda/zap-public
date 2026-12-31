//! Basic zone fill: the zone outline minus the copper of other nets grown by the clearance.
//!
//! Deferred: thermal reliefs (pads of the zone's own net are covered solid for now), a minimum fill width
//! (shrink-grow by half of it), hatching and priorities between overlapping zones. Each is another
//! operation on the same shapes.

use zap_base::diag::{Code, Diagnostic, Span};
use zap_base::num::{Nm, Point2};

use crate::poly::offset::Join;
use crate::poly::{PolyError, Shape};

#[cfg(test)]
mod tests;

/// A piece of a zone that touches no copper of its own net and was removed.
pub const ZONE_ISLAND: Code = Code("poly.zone_island");

/// The result of filling a zone.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ZoneFill {
    /// The copper that remains.
    pub copper: Shape,
    /// Pieces removed because they contain no anchor (unconnected copper).
    pub islands: Shape,
}

impl ZoneFill {
    /// One warning per removed island, at `span`.
    pub fn findings(&self, span: Span) -> Vec<Diagnostic> {
        self.islands
            .polygons()
            .iter()
            .filter_map(|p| Shape::from_polygon(p.clone()).bbox())
            .map(|b| {
                Diagnostic::warning(
                    ZONE_ISLAND,
                    span,
                    format!(
                        "an island of the zone at {} is not connected to its net and was removed",
                        crate::poly::check::describe_rect(&b)
                    ),
                )
            })
            .collect()
    }
}

/// Fills `outline` around `obstacles` (copper of other nets) keeping `clearance`. Obstacles are grown by
/// `clearance + tolerance + 1 nm` with round joins, so despite flattened arcs every gap is at least
/// `clearance` and the fill passes [`crate::poly::clearance_violation`] for the same values. With `anchors`
/// (points on the zone's own net, e.g. pad centers) the pieces that contain none of them are moved to
/// [`ZoneFill::islands`]; without anchors every piece is kept.
pub fn fill_zone(
    outline: &Shape,
    obstacles: &[Shape],
    clearance: Nm,
    anchors: &[Point2],
    tolerance: Nm,
) -> Result<ZoneFill, PolyError> {
    if clearance.0 < 0 {
        return Err(PolyError::offset_out_of_range(clearance.0));
    }
    let margin = clearance
        .checked_add(tolerance)
        .and_then(|m| m.checked_add(Nm(1)))
        .ok_or_else(|| PolyError::offset_out_of_range(clearance.0))?;
    let keep_out = Shape::union_all(obstacles).offset(margin, Join::Round, tolerance)?;
    let filled = outline.difference(&keep_out);
    if anchors.is_empty() {
        return Ok(ZoneFill {
            copper: filled,
            islands: Shape::empty(),
        });
    }
    let (kept, islands): (Vec<_>, Vec<_>) = filled
        .polygons()
        .iter()
        .map(|p| Shape::from_polygon(p.clone()))
        .partition(|piece| anchors.iter().any(|&a| piece.contains(a)));
    Ok(ZoneFill {
        copper: Shape::union_all(&kept),
        islands: Shape::union_all(&islands),
    })
}
