use crate::dims::dims;
use zs_identity::{Family, Outline};
use zs_ir::*;

/// Two-terminal and crystal bodies lie with their length along x, between the pads; dual and quad
/// packages have the long side along y.
pub(crate) fn along_x(family: Family) -> bool {
    matches!(
        family,
        Family::Chip | Family::Crystal | Family::Sod | Family::MoldedDiode
    )
}

/// A box with leads from the outline: the degraded body when no model exists. `None` for an outline whose
/// height no rule knows.
pub fn from_outline(o: &Outline, fp: Option<&Footprint>) -> Option<Body> {
    let d = dims(o)?;
    // The box's length runs along x, across the lead rows.
    let (length, width) = (d.body.x, d.body.y);
    let standoff = if o.family.leaded() { 0.05 } else { 0.0 };
    let leads = fp
        .map(|f| {
            f.copper_pads()
                .map(|p| {
                    let w = p.size.x.min(p.size.y) * 0.7;
                    (
                        Pt::new(p.at.x - p.size.x * 0.35, p.at.y - w / 2.0),
                        Pt::new(p.at.x + p.size.x * 0.35, p.at.y + w / 2.0),
                        0.15,
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Some(Body {
        ir: IR_VERSION,
        shape: if leads.is_empty() {
            BodyShape::Box {
                length,
                width,
                height: d.height - standoff,
                standoff,
            }
        } else {
            BodyShape::BoxWithLeads {
                length,
                width,
                height: d.height - standoff,
                standoff,
                leads,
            }
        },
        offset: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0],
        scale: [1.0, 1.0, 1.0],
        degraded: true,
    })
}

/// A body that is a stored model file.
pub fn model(artifact: &str, format: &str) -> Body {
    Body {
        ir: IR_VERSION,
        shape: BodyShape::Model {
            artifact: artifact.into(),
            format: format.into(),
        },
        offset: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0, 0.0],
        scale: [1.0, 1.0, 1.0],
        degraded: false,
    }
}
