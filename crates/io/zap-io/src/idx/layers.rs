//! The shapes of a message as the layers of a drawing.

use zap_geom::drawing::{Drawing, Format, Layer, Mark, Note};
use zap_geom::layers::Side;
use zap_geom::mech::exchange::{Contour, Message, Ring, Subject};

/// `BOARD` is the outline with its cutouts, `HOLES` and `HOLES_PLATED` are the holes. A limit is on a layer such as
/// `KEEPOUT_COMPONENT` or `KEEPIN_ROUTE`, and inside of that on one of its own name. The outlines of the parts are on
/// `PARTS`, in their places. Only the board is drawn when no layer is asked for.
pub fn drawing(message: &Message) -> Drawing {
    let mut layers = Layers::default();
    let board = &message.board;
    let outline = board.outline.as_ref().map(rings).unwrap_or_default();
    layers.add("BOARD", None, &outline);
    for hole in &board.holes {
        let layer = if hole.plated { "HOLES_PLATED" } else { "HOLES" };
        layers.add(layer, Some(hole.tag.name()), std::slice::from_ref(&hole.ring));
    }
    for limit in &board.limits {
        let keep = if limit.inside { "KEEPIN" } else { "KEEPOUT" };
        let of = match limit.of {
            Subject::Copper => "ROUTE",
            Subject::Vias => "VIA",
            Subject::Parts => "COMPONENT",
            Subject::TestPoints => "TESTPOINT",
            Subject::Other => "OTHER",
        };
        let on = match limit.side {
            None => "",
            Some(Side::Top) => "_TOP",
            Some(Side::Bottom) => "_BOTTOM",
        };
        let layer = format!("{keep}_{of}{on}");
        layers.add(&layer, Some(limit.tag.name()), &rings(&limit.area));
    }
    Drawing {
        format: Format::Idx,
        // The numbers are nanometres already.
        unit: Some(1.0),
        layers: layers.layers,
        marks: layers.marks,
        blocks: Vec::new(),
        unit_note: None,
        places: board
            .parts
            .iter()
            .flat_map(|p| p.tag.names.iter().map(|name| (name.clone(), p.station)))
            .collect(),
        notes: message
            .notes
            .iter()
            .map(|text| Note {
                text: text.clone(),
                differs: true,
            })
            .collect(),
    }
}

fn rings(contour: &Contour) -> Vec<Ring> {
    let mut out = vec![contour.outer.clone()];
    out.extend(contour.holes.iter().cloned());
    out
}

#[derive(Default)]
struct Layers {
    layers: Vec<Layer>,
    marks: Vec<Mark>,
}

impl Layers {
    fn layer(&mut self, name: &str, shown: bool, group: bool) -> u32 {
        let at = self.layers.iter().position(|l| l.name == name);
        let at = at.unwrap_or_else(|| {
            self.layers.push(Layer {
                name: name.to_owned(),
                label: None,
                shown,
                group,
            });
            self.layers.len() - 1
        });
        u32::try_from(at).unwrap_or(u32::MAX)
    }

    fn add(&mut self, layer: &str, own: Option<&str>, rings: &[Ring]) {
        if rings.is_empty() {
            return;
        }
        let mut layers = vec![self.layer(layer, layer == "BOARD", true)];
        layers.extend(own.map(|name| self.layer(name, true, false)));
        self.marks.push(Mark {
            layers,
            paths: rings.iter().map(Ring::path).collect(),
            fill: None,
            pen: None,
        });
    }
}
