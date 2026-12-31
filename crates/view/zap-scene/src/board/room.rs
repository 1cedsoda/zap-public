//! The rooms of a board as a layer of its own: a dashed line around each area, with the name of whose room it is.

use zap_base::color::Rgba;
use zap_base::num::Nm;
use zap_geom::board::room::Drawn;

use super::affinity::dashes;
use crate::board::BoardView;
use crate::{Cap, HAlign, Item, Layer, LayerId, LayerRole, Polyline, Source, Text, VAlign};

/// The scene layer [`draw`] puts them on.
pub const ROOM_LAYER: LayerId = LayerId(4);
const COLOR: Rgba = Rgba::opaque(110, 170, 230);
const WIDTH: Nm = Nm(80_000);

/// Adds `rooms` to a board view, above what is drawn so far. Without any the view has no such layer. A room is no thing to
/// pick: a click on its line goes to what lies below.
pub fn draw(view: &mut BoardView, rooms: &[Drawn]) {
    if rooms.is_empty() {
        return;
    }
    let layers = || view.scene.layers.values();
    let z = layers().map(|l| l.z).max().unwrap_or(0).saturating_add(1);
    let mut layer = Layer::new("Rooms", LayerRole::Custom("Rooms".into()), COLOR, z);
    layer.elevation = layers().map(|l| l.elevation).max().unwrap_or(Nm::ZERO);
    for room in rooms {
        let source = Source::Room(room.index);
        let lines = room.rings.iter().flat_map(|ring| dashes(ring, true));
        let lines = lines.map(|points| {
            Item::new(Polyline {
                points,
                width: WIDTH,
                cap: Cap::Round,
                closed: false,
            })
        });
        let name = Item::new(Text {
            anchor: room.at,
            text: room.name.clone(),
            height: room.height,
            rotation: Default::default(),
            h_align: HAlign::Left,
            v_align: VAlign::Top,
            mirrored: false,
            italic: false,
        });
        for item in lines.chain([name]) {
            layer.items.push(item.with_source(source.id()));
        }
        view.sources.insert(source.id(), source);
    }
    view.scene.layers.insert(ROOM_LAYER, layer);
}
