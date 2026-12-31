//! The stated dimensions of a board as a layer of its own.

use zap_base::color::Rgba;
use zap_base::num::Nm;
use zap_geom::board::dimension::Drawn;

use crate::board::BoardView;
use crate::{Cap, HAlign, Item, Layer, LayerId, LayerRole, Polygon, Polyline, Source, Text, VAlign};

/// The scene layer [`draw`] puts them on.
pub const DIMENSION_LAYER: LayerId = LayerId(3);
/// The color on the dark board of the editor.
const COLOR: Rgba = Rgba::opaque(210, 214, 222);

/// Adds `dimensions` to a board view, above what is drawn so far. Without any the view has no such layer.
pub fn draw(view: &mut BoardView, dimensions: &[Drawn]) {
    if dimensions.is_empty() {
        return;
    }
    let layers = || view.scene.layers.values();
    let z = layers().map(|l| l.z).max().unwrap_or(0).saturating_add(1);
    let mut layer = Layer::new("Dimensions", LayerRole::Dimension, COLOR, z);
    layer.elevation = layers().map(|l| l.elevation).max().unwrap_or(Nm::ZERO);
    for of in dimensions {
        let source = of.index.map_or(Source::Board, Source::Dimension);
        let id = source.id();
        let width = Nm(of.height.0 / 12);
        let lines = of.lines.iter().map(|points| {
            Item::new(Polyline {
                points: points.clone(),
                width,
                cap: Cap::Butt,
                closed: false,
            })
        });
        let arrows = of.arrows.iter().map(|tip| {
            Item::new(Polygon {
                outer: tip.to_vec().into(),
                holes: Vec::new(),
            })
        });
        let text = Item::new(Text {
            anchor: of.at,
            text: of.text.clone(),
            height: of.height,
            rotation: of.rotation,
            h_align: HAlign::Center,
            v_align: VAlign::Middle,
            mirrored: false,
            italic: false,
        });
        for item in lines.chain(arrows).chain([text]) {
            layer.items.push(item.with_source(id));
        }
        view.sources.insert(id, source);
    }
    view.scene.layers.insert(DIMENSION_LAYER, layer);
}
