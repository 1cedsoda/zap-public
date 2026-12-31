//! The assembly drawing of one side: the board outline, each part's fab outline and its reference
//! designator in its middle, for every part on that side, the ones without room on the silkscreen
//! ([`zap_geom::board::place_legends`]) included. Seen from that side: the bottom is mirrored left to right.

use std::collections::BTreeMap;

use super::BoardView;
use crate::{Cap, Item, Layer, LayerId, LayerRole, Polyline, Scene, Source};
use zap_base::color::Rgba;
use zap_base::num::{Nm, Point2};
use zap_geom::layers::Side;
use zap_model::{Design, Designators};

use zap_geom::board::footprint::{Footprints, resolve};
use zap_geom::board::{Board, text_strokes};

#[cfg(test)]
mod tests;

const OUTLINE: LayerId = LayerId(1);
const PARTS: LayerId = LayerId(2);
const TEXT: LayerId = LayerId(3);
const LINE: Nm = Nm(100_000);
const TEXT_LINE: Nm = Nm(120_000);
/// Text height: readable at print scale; a designator longer than its part overlaps the neighbours'
/// outlines, never another designator's middle.
const TEXT_HEIGHT: Nm = Nm(700_000);

/// The drawing of `side`, on white, with the designators that are printed on the board; the assembler's stand behind
/// them where they are others: `R1 (A1-R1)`.
pub fn assembly_drawing(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    (designators, assembly): (&Designators, &Designators),
    side: Side,
) -> BoardView {
    let mirror = side.is_bottom();
    let flip = |p: Point2| if mirror { Point2::new(Nm(-p.x.0), p.y) } else { p };
    let mut scene = Scene::new(Rgba::WHITE);
    scene
        .layers
        .insert(OUTLINE, Layer::new("Outline", LayerRole::Outline, Rgba::BLACK, 1));
    scene.layers.insert(
        PARTS,
        Layer::new("Assembly", LayerRole::Assembly, Rgba::opaque(90, 90, 90), 2),
    );
    scene.layers.insert(
        TEXT,
        Layer::new("Designators", LayerRole::Assembly, Rgba::BLACK, 3),
    );
    let polyline = |points: Vec<Point2>, width: Nm, closed: bool| {
        Item::new(Polyline {
            points,
            width,
            cap: Cap::Round,
            closed,
        })
    };
    let mut push = |layer: LayerId, item: Item| {
        if let Some(l) = scene.layers.get_mut(&layer) {
            l.items.push(item);
        }
    };
    let mut sources = BTreeMap::from([(Source::Board.id(), Source::Board)]);
    let outline = Source::Board.id();
    for ring in std::iter::once(&board.outline.outer).chain(board.outline.holes.iter()) {
        push(
            OUTLINE,
            polyline(ring.iter().map(|p| flip(*p)).collect(), LINE, true).with_source(outline),
        );
    }
    for (path, designator) in designators.iter() {
        let Some(world) = board.placements.world(path) else {
            continue;
        };
        if world.side != side {
            continue;
        }
        let part = Source::Instance(path.clone());
        let id = part.id();
        sources.insert(id, part);
        let footprint = resolve(design, path, footprints).footprint;
        for line in &footprint.fab {
            let points: Option<Vec<Point2>> = line
                .points
                .iter()
                .map(|p| world.frame.apply_point(*p).map(flip))
                .collect();
            if let Some(points) = points {
                push(PARTS, polyline(points, LINE, line.closed).with_source(id));
            }
        }
        let Some(center) = world.frame.apply_point(Point2::ORIGIN).map(flip) else {
            continue;
        };
        let mut text = designator.to_owned();
        if let Some(other) = assembly.get(path).filter(|a| *a != designator) {
            text = format!("{text} ({other})");
        }
        if !design.is_fitted(path) {
            text.push_str(" DNP");
        }
        for stroke in text_strokes(&text, center, TEXT_HEIGHT, false, false) {
            push(TEXT, polyline(stroke, TEXT_LINE, false).with_source(id));
        }
    }
    BoardView {
        scene,
        sources,
        ..BoardView::default()
    }
}
