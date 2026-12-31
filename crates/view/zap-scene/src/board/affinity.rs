//! The affinity lines of a board, coloured by score.

use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_geom::board::affinity::AffinityStatus;
use zap_model::Affinity;

use crate::board::{BoardView, Pick};
use crate::{Cap, Circle, Fill, Item, Layer, LayerId, LayerRole, Polyline, Source, Style};

#[cfg(test)]
mod tests;

/// The scene layer [`draw`] puts the lines on, above everything of the board.
pub const AFFINITY_LAYER: LayerId = LayerId(2);
/// Width of an affinity line.
pub const AFFINITY_WIDTH: Nm = Nm(80_000);

/// Dashes and rings are what tells these lines from the ratsnest, whose lines are whole and end bare: they say what
/// belongs together, not what is missing.
const DASH: Nm = Nm(400_000);
const RING: Nm = Nm(250_000);

/// Of one line, however long it is.
const MOST_DASHES: i128 = 200;

/// The colour of a score: red (0) through yellow to green (1); violated affinities are red.
fn score_color(score: f64) -> Rgba {
    let s = score.clamp(0.0, 1.0);
    let (r, g) = if s < 0.5 {
        (230.0, 60.0 + 340.0 * s)
    } else {
        (230.0 - 360.0 * (s - 0.5), 230.0)
    };
    Rgba::opaque(r.clamp(0.0, 255.0) as u8, g.clamp(0.0, 255.0) as u8, 70)
}

/// The dashes along `points`, one at every corner and end. They are lines of their own: the renderer of the editor draws
/// [`Style::dash`] without gaps.
pub(super) fn dashes(points: &[Point2], closed: bool) -> Vec<Vec<Point2>> {
    let back = points.first().filter(|_| closed && points.len() > 2);
    let next = points.iter().skip(1).chain(back);
    let mut out = Vec::new();
    for (a, b) in points.iter().zip(next) {
        let (dx, dy) = (i128::from(b.x.0 - a.x.0), i128::from(b.y.0 - a.y.0));
        let length = (dx * dx + dy * dy).isqrt();
        // As many dashes as gaps and one more, all of one length near that of a dash.
        let count = ((length / i128::from(DASH.0) + 1) / 2).clamp(1, MOST_DASHES);
        let at = |k: i128| a.lerp(*b, k, 2 * count - 1).unwrap_or(*a);
        out.extend((0..count).map(|i| vec![at(2 * i), at(2 * i + 1)]));
    }
    out
}
/// Adds the affinity lines to a board view: one line between the nearest anchors per distance with a ring at each end, the
/// closed polygon per loop and the hull of each group, all dashed, coloured by score, pickable as [`Pick::Affinity`]. What
/// keeps its ends apart is drawn, in red, only where they are too close: the line says what is wrong, not what belongs
/// together.
/// Unmeasured affinities are not drawn.
pub fn draw(view: &mut BoardView, affinities: &[Affinity], statuses: &[AffinityStatus]) {
    let z = view
        .scene
        .layers
        .values()
        .map(|l| l.z)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    let mut layer = Layer::new(
        "Affinities",
        LayerRole::Custom("Affinities".into()),
        Rgba::opaque(230, 230, 70),
        z,
    );
    layer.elevation = view
        .scene
        .layers
        .values()
        .map(|l| l.elevation)
        .max()
        .unwrap_or(Nm::ZERO);
    let mut picks = Vec::new();
    for status in statuses {
        let (Some(m), Some(affinity)) = (&status.measured, affinities.get(status.index)) else {
            continue;
        };
        if affinity.keeps_apart() && !status.violated {
            continue;
        }
        let color = score_color(if status.violated {
            0.0
        } else {
            status.score.unwrap_or(0.0)
        });
        let pick = Pick::Affinity(status.index);
        let source = Source::from(&pick);
        for points in dashes(&m.points, affinity.is_area()) {
            let dash = Item::new(Polyline {
                points,
                width: AFFINITY_WIDTH,
                cap: Cap::Round,
                closed: false,
            })
            .with_style(Style {
                color: Some(color),
                ..Style::default()
            });
            layer
                .items
                .push(dash.with_pick(pick.id()).with_source(source.id()));
        }

        for end in m.points.iter().filter(|_| !affinity.is_area()) {
            let ring = Circle {
                center: *end,
                radius: RING,
            };
            let ring = Item::new(ring).with_style(Style {
                color: Some(color),
                fill: Fill::Outline {
                    width: AFFINITY_WIDTH,
                },
                ..Style::default()
            });
            layer
                .items
                .push(ring.with_pick(pick.id()).with_source(source.id()));
        }
        picks.push(pick);
        view.sources.insert(source.id(), source);
    }
    view.scene.layers.insert(AFFINITY_LAYER, layer);
    for pick in picks {
        view.picks.entry(pick.id()).or_insert(pick);
    }
}
