//! A design for KiCad: the board file ([`board`]) and the netlist, the `.net` S-expression file Eeschema writes (format version `"E"`), which Pcbnew
//! and other tools import. One `comp` per part instance (an instance with pins), one `net` per derived net
//! with its pins as `node`s.
//!
//! Mapping: `ref` is the instance path (`psu.r_hi`, `led[2]`); `value` is the instance's `value` parameter
//! (strings as written, quantities in declared units), else its narrowed `value` field, else the
//! component name; `libsource` names the component as the part. A node's `pin` is the pin path inside its
//! instance (`a`, `p[3]`), or its pad numbers, as KiCad numbers pins, when the part says them: by the land pattern the
//! design made for it.

use std::collections::BTreeSet;

use zap_geom::board::copper::{CopperGeometry, LaidBy};
use zap_geom::board::{Board, Footprints};
use zap_geom::layers::Side;

use zap_lang::outcome::Elaborated;
use zap_model::{Design, NodeKind, Path};

#[cfg(test)]
mod tests;

/// One part instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comp {
    pub reference: String,
    pub value: String,
    pub part: String,
}

/// One net with its nodes as (ref, pin).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    pub name: String,
    pub nodes: Vec<(String, String)>,
}

/// The KiCad netlist of an elaborated design; `source` names the root file in the header.
pub fn netlist(elaborated: &Elaborated, footprints: &Footprints, source: &str) -> String {
    let design = &elaborated.design;
    let parts: BTreeSet<&Path> = design
        .nodes()
        .values()
        .filter(|node| node.kind == NodeKind::Pin)
        .map(|node| &node.scope)
        .collect();
    let comps: Vec<Comp> = parts.into_iter().map(|path| comp(design, path)).collect();
    let nets: Vec<Net> = elaborated
        .nets
        .iter()
        .map(|net| Net {
            name: net.name.to_string(),
            nodes: net
                .pins
                .iter()
                .flat_map(|pin| nodes(design, footprints, pin))
                .collect(),
        })
        .collect();
    write(source, &comps, &nets)
}

fn comp(design: &Design, path: &Path) -> Comp {
    let instance = design.instance(path);
    let part = instance.map(|i| i.type_name().to_owned()).unwrap_or_default();
    let value = param_text(design, path, "value", &zap_base::units::DisplayOptions::ascii())
        .unwrap_or_else(|| part.clone());
    Comp {
        reference: path.to_string(),
        value,
        part,
    }
}

use zap_io::gerber::value::param_text;

/// The (ref, pin) of a pin: its instance and its path inside that instance, or one node per number of its pads.
fn nodes(design: &Design, footprints: &Footprints, pin: &Path) -> Vec<(String, String)> {
    let Some(scope) = design.nodes().get(pin).map(|n| &n.scope) else {
        return Vec::new();
    };
    if !pin.starts_with(scope) {
        return Vec::new();
    }
    let Some(inner) = pin.segments().get(scope.segments().len()..) else {
        return Vec::new();
    };
    let name = Path::from_segments(inner.to_vec()).to_string();
    let reference = scope.to_string();
    if let Some(made) = footprints.parts.get(scope).filter(|m| !m.placeholder) {
        let pads = made.footprint.pads.iter().zip(&made.pins);
        let own = pads.filter(|(_, p)| p.as_ref() == Some(pin));
        let numbers: BTreeSet<&str> = own.map(|(pad, _)| pad.number.as_str()).collect();
        if !numbers.is_empty() {
            return numbers
                .into_iter()
                .map(|n| (reference.clone(), n.to_owned()))
                .collect();
        }
    }

    let pads = design
        .instance(scope)
        .and_then(|i| match i.params.get(zap_geom::board::PADS_PARAM) {
            Some(zap_model::Value::Str(map)) => map.split_whitespace().find_map(|entry| {
                entry
                    .split_once('=')
                    .filter(|(p, _)| *p == name)
                    .map(|(_, pads)| pads.to_owned())
            }),
            _ => None,
        });
    match pads {
        Some(pads) => pads
            .split(',')
            .map(|pad| (reference.clone(), pad.to_owned()))
            .collect(),
        None => vec![(reference, name)],
    }
}

/// The file text for `comps` and `nets`, in the given order.
pub fn write(source: &str, comps: &[Comp], nets: &[Net]) -> String {
    let mut out = String::from("(export (version \"E\")\n");
    out.push_str(&format!(
        "  (design\n    (source {})\n    (tool \"zap\"))\n",
        quote(source)
    ));
    out.push_str("  (components");
    for comp in comps {
        out.push_str(&format!(
            "\n    (comp (ref {})\n      (value {})\n      (libsource (lib \"zap\") (part {}) (description \"\")))",
            quote(&comp.reference),
            quote(&comp.value),
            quote(&comp.part)
        ));
    }
    out.push_str(")\n  (nets");
    for (i, net) in nets.iter().enumerate() {
        out.push_str(&format!(
            "\n    (net (code \"{}\") (name {})",
            i + 1,
            quote(&net.name)
        ));
        for (reference, pin) in &net.nodes {
            out.push_str(&format!(
                "\n      (node (ref {}) (pin {}))",
                quote(reference),
                quote(pin)
            ));
        }
        out.push(')');
    }
    out.push_str("))\n");
    out
}

/// A KiCad string: in double quotes, with `\` and `"` escaped and line breaks as `\n`.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The board as a KiCad `.kicad_pcb` ([`zap_io::kicad::export`]): every placed part with its footprint and
/// the net of each pad, the tracks and vias, stated copper and drawings, the outline with its
/// cutouts. Zones are left out (KiCad pours its own), as are the filling and the second drills of vias.
pub fn board(design: &Design, board: &Board, footprints: &Footprints) -> String {
    use zap_io::kicad::export;
    let netlist = design.netlist();
    let copper = board.stackup.copper();
    let side = |layer: usize| -> Option<u8> {
        copper
            .iter()
            .position(|l| *l == layer)
            .and_then(|i| u8::try_from(i).ok())
    };
    let resolved: Vec<(
        String,
        String,
        zap_geom::board::PartFootprint,
        zap_geom::board::WorldPlacement,
    )> = design
        .instances()
        .iter()
        .filter(|(path, _)| design.is_on_board(path))
        .filter_map(|(path, _)| {
            let world = board.placements.world(path)?;
            let value = param_text(design, path, "value", &zap_base::units::DisplayOptions::ascii())
                .unwrap_or_default();
            Some((
                path.to_string(),
                value,
                zap_geom::board::resolve(design, path, footprints),
                world,
            ))
        })
        .collect();
    let parts = resolved
        .iter()
        .map(|(reference, value, part, world)| export::Part {
            reference: reference.clone(),
            value: value.clone(),
            footprint: &part.footprint,
            at: world.frame.apply_point(Default::default()).unwrap_or_default(),
            rotation: world.frame.rotation,
            bottom: world.frame.mirror,
            is_fitted: Path::parse(reference).is_none_or(|path| design.is_fitted(&path)),
            nets: part
                .pins
                .iter()
                .map(|pin| {
                    pin.as_ref()
                        .and_then(|p| netlist.net_of(p))
                        .map(|n| n.name.to_string())
                })
                .collect(),
        })
        .collect();
    let mut tracks = Vec::new();
    let mut areas = 0;
    let mut drawings = Vec::new();
    for item in &board.copper {
        match (&item.geometry, side(item.layer)) {
            (CopperGeometry::Area(shape), Some(layer)) if !matches!(item.by, LaidBy::Zone(_)) => drawings
                .push(export::Drawing {
                    layer: export::ShapeLayer::Copper(layer),
                    shape: shape.clone(),
                    net: item.net.clone(),
                }),
            (CopperGeometry::Track { points, width }, Some(layer)) => tracks.push(export::Track {
                layer,
                points: points.clone(),
                width: *width,
                net: item.net.clone(),
            }),
            _ => areas += 1,
        }
    }
    drawings.extend(board.markings.iter().map(|m| export::Drawing {
        layer: export::ShapeLayer::Side {
            kind: m.kind,
            bottom: m.side == Side::Bottom,
        },
        shape: m.shape.clone(),
        net: None,
    }));

    let vias = board
        .vias
        .iter()
        .filter_map(|v| {
            let style = v.style(board)?;
            Some(export::Via {
                at: v.at,
                drill: v.drill,
                diameter: v.diameter,
                kind: style.kind,
                layers: (style.span.top, style.span.bottom),
                net: v.net.clone(),
            })
        })
        .collect();
    let (text, _) = export::board(&export::Board {
        parts,
        tracks,
        vias,
        outline: board.outline.outer.clone(),
        cutouts: board.outline.holes.clone(),
        drawings,

        thickness: Some(board.stackup.thickness()),
        areas,
        copper_layers: copper.len(),
    });
    text
}
