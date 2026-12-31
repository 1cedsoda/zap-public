//! The footprint of a part without a package: two columns of square pads, numbered counterclockwise like
//! a DIP from the top left, a courtyard around them and a box as body. It already exercises the role
//! binding and the bottom-side swap, and keeps unfinished designs viewable.

use zap_base::num::{Nm, Point2};

use crate::footprint::geom::{Bounds, pt};
use crate::footprint::model::{Body3d, Footprint, Material, Pad, PadKind, PadShape, PinOrder, Solid};

#[cfg(test)]
mod tests;

/// Pad pitch within a column.
const PITCH: Nm = Nm(1_270_000);
/// Distance between the two pad columns.
const COLUMN_GAP: Nm = Nm(3_000_000);
/// Side length of a square pad.
const PAD: Nm = Nm(600_000);
/// Courtyard clearance around the pads.
const MARGIN: Nm = Nm(250_000);
/// Height of the placeholder body.
const BODY_HEIGHT: Nm = Nm(1_000_000);

fn pad(number: usize, center: Point2) -> Pad {
    Pad {
        number: (number + 1).to_string(),
        signal: None,
        center,
        size: (PAD, PAD),
        shape: PadShape::Rect,
        kind: PadKind::Smd,
        mask: Nm::ZERO,
        paste: None,
        rotation: zap_base::num::Angle::ZERO,
        polygon: None,
    }
}

/// The placeholder for a part with `pins` pins.
pub fn placeholder(pins: usize) -> Footprint {
    let pad_extent = PAD.0 + 2 * MARGIN.0;
    let (pads, courtyard, body) = match pins {
        0 => (Vec::new(), (pad_extent, pad_extent), (PAD.0, PAD.0)),
        1 => (
            vec![pad(0, Point2::ORIGIN)],
            (pad_extent, pad_extent),
            (PAD.0, PAD.0),
        ),
        n => {
            let per_column = n.div_ceil(2);
            let rows = i64::try_from(per_column).unwrap_or(i64::MAX);
            // (rows - 1) * PITCH / 2 is exact: PITCH is even.
            let top = (rows - 1).saturating_mul(PITCH.0 / 2);
            let half_gap = COLUMN_GAP.0 / 2;
            let pads = (0..n)
                .map(|i| {
                    let (x, y) = if i < per_column {
                        let row = i64::try_from(i).unwrap_or(i64::MAX);
                        (-half_gap, top.saturating_sub(row.saturating_mul(PITCH.0)))
                    } else {
                        let row = i64::try_from(i - per_column).unwrap_or(i64::MAX);
                        (half_gap, row.saturating_mul(PITCH.0).saturating_sub(top))
                    };
                    pad(i, pt(Nm(x), Nm(y)))
                })
                .collect();
            let span_y = (2 * top).saturating_add(PAD.0);
            (
                pads,
                (COLUMN_GAP.0 + pad_extent, span_y.saturating_add(2 * MARGIN.0)),
                (COLUMN_GAP.0 - PAD.0, span_y),
            )
        }
    };
    let mut solid = Body3d::default();
    let (bx, by) = (body.0 / 2, body.1 / 2);
    solid.push(
        Material::Epoxy,
        Solid::cuboid([Nm(-bx), Nm(-by), Nm::ZERO], [Nm(bx), Nm(by), BODY_HEIGHT]),
    );
    Footprint {
        name: format!("Placeholder-{pins}"),
        pads,
        courtyard: Bounds::around(Point2::ORIGIN, Nm(courtyard.0 / 2), Nm(courtyard.1 / 2)).corners(),
        silk: Vec::new(),
        fab: Vec::new(),
        areas: Vec::new(),
        body: solid,
        pin_order: PinOrder::Sequential,
    }
}
