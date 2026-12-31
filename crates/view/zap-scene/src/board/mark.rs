//! Rule findings drawn into a board scene.

use std::collections::BTreeSet;
use zap_base::color::Rgba;
use zap_base::diag::Severity;
use zap_base::num::{Nm, Point2};
use zap_geom::poly::Rect;

use crate::{Body, Fill, Item, Layer, LayerId, LayerRole, PickId, Polygon, Scene, Source, Style};

#[cfg(test)]
mod tests;

/// The scene layer [`mark`] draws on, above everything of the board.
pub const DRC_LAYER: LayerId = LayerId(2);
pub const ERROR_COLOR: Rgba = Rgba::opaque(235, 64, 52);
pub const WARNING_COLOR: Rgba = Rgba::opaque(245, 166, 35);
/// The outline width of a marker, and how far it reaches beyond the violation's box, so a point-sized
/// finding (a via, a hole) stays visible.
pub const MARKER_WIDTH: Nm = Nm(80_000);
const MARKER_MARGIN: Nm = Nm(250_000);

/// Draws a box around every finding on [`DRC_LAYER`] of `scene`, red for errors and orange for the rest, each
/// made by the [`Source::Finding`] of its place in `findings`.
pub fn mark(scene: &mut Scene, findings: impl IntoIterator<Item = (Rect, Severity)>) {
    let z = scene
        .layers
        .values()
        .map(|l| l.z)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut layer = Layer::new("DRC", LayerRole::Custom("Drc".into()), ERROR_COLOR, z);
    for (index, (at, severity)) in findings.into_iter().enumerate() {
        let m = MARKER_MARGIN.0;
        let (x0, y0) = (at.min.x.0.saturating_sub(m), at.min.y.0.saturating_sub(m));
        let (x1, y1) = (at.max.x.0.saturating_add(m), at.max.y.0.saturating_add(m));
        let outer = vec![
            Point2::new(Nm(x0), Nm(y0)),
            Point2::new(Nm(x1), Nm(y0)),
            Point2::new(Nm(x1), Nm(y1)),
            Point2::new(Nm(x0), Nm(y1)),
        ];
        let color = if severity == Severity::Error {
            ERROR_COLOR
        } else {
            WARNING_COLOR
        };
        layer.items.push(
            Item::new(Polygon {
                outer: outer.into(),
                holes: Vec::new(),
            })
            .with_style(Style {
                color: Some(color),
                fill: Fill::Outline { width: MARKER_WIDTH },
                ..Style::default()
            })
            .with_source(Source::Finding(index).id()),
        );
    }
    scene.layers.insert(DRC_LAYER, layer);
}

/// Colors the things of `picks` in a device as errors: their bodies, and their boxes and names seen from above.
pub fn mark_things(scene: &mut Scene, picks: &BTreeSet<PickId>) {
    mark_bodies(&mut scene.bodies, picks);
    for layer in scene.layers.values_mut() {
        let (plain, mut marked): (Vec<Item>, Vec<Item>) = std::mem::take(&mut layer.items)
            .into_iter()
            .partition(|item| item.pick.is_none_or(|p| !picks.contains(&p)));
        for item in &mut marked {
            item.style.color = Some(ERROR_COLOR);
        }
        // Boxes share edges: the red ones are on top.
        layer.items = plain.into_iter().chain(marked).collect();
    }
}

/// Colors the bodies of `picks` as errors: what is in each other's way.
pub fn mark_bodies(bodies: &mut [Body], picks: &BTreeSet<PickId>) {
    for body in bodies {
        if body.pick.is_some_and(|p| picks.contains(&p)) {
            body.color = ERROR_COLOR;
        }
    }
}
