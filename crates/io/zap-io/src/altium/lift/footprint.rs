//! A footprint of a library as the text of a `.kicad_mod` file, which the reader of KiCad's libraries takes on.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::Angle;

use super::land::{Drawings, Drawn, Lands, Placed, drawn_node, on_layer, outline_of, point, pt};
use super::{Drawing, Lifter, Shape, bounds, contains, overlap};
use crate::altium::pcb::library::Footprint;
use crate::altium::pcb::{BOTTOM, MULTI, Pad, Purpose, TOP, Via, is_plane};
use crate::altium::record::Units;
use crate::altium::sch::At;
use crate::kicad::Loss;
use crate::kicad::pcb::rotate;
use crate::kicad::sch::Pt;
use crate::kicad::sexpr::Sexpr;
use crate::kicad::units::{kicad_deg, kicad_mm};
use zap_base::num::Nm;

/// What a part keeps free around its pads and its body where its library has no courtyard, as the import of KiCad's
/// footprints does.
const MARGIN: i64 = 250_000;
/// Mechanical 15: where most of the libraries that were read have the courtyard, also those that do not name the layer.
/// It is taken for one only where it goes around all pads.
const WIZARD_YARD: u8 = 71;

fn mm(v: i64) -> Sexpr {
    Sexpr::atom(kicad_mm(Nm(v)))
}

/// `called` is the name it is to have, `model` the path of a model by its place in the library.
pub(crate) fn footprint(
    of: &Footprint,
    called: &str,
    model: &dyn Fn(usize) -> Option<String>,
) -> (String, Vec<Loss>) {
    let mut lifter = Lifter::new(&of.board);
    let mut copper = Vec::new();
    let mut items = Vec::new();
    let mut yard = Vec::new();
    let (mut keepouts, mut unknown, mut filled) = (0, 0, 0);
    let mut unnamed = Vec::new();
    let mut corners = Vec::new();
    for drawing in lifter.drawings() {
        let common = drawing.common;
        if common.keepout || common.layer == crate::altium::pcb::KEEPOUT {
            keepouts += 1;
            continue;
        }
        let on = match common.layer {
            TOP..=BOTTOM | MULTI => {
                copper.push(drawing);
                continue;
            }
            33 => "F.SilkS",
            34 => "B.SilkS",
            35 => "F.Paste",
            36 => "B.Paste",
            37 => "F.Mask",
            38 => "B.Mask",
            layer => match of.board.purposes.get(&layer) {
                Some(Purpose::Assembly { bottom: false }) => "F.Fab",
                Some(Purpose::Courtyard { bottom: false }) => "F.CrtYd",
                None if layer == WIZARD_YARD => {
                    corners.extend(drawing.shape.points());
                    unnamed.push(node(drawing.shape, "F.CrtYd"));
                    continue;
                }
                _ => {
                    unknown += usize::from(!is_plane(layer));
                    continue;
                }
            },
        };
        filled += usize::from(matches!(&drawing.shape, Shape::Area { holes, .. } if !holes.is_empty()));
        let node = node(drawing.shape, on);
        match on {
            "F.CrtYd" => yard.push(node),
            _ => items.push(node),
        }
    }
    let around = |(a, b): (Pt, Pt), (c, d): (Pt, Pt)| a.x <= c.x && a.y <= c.y && b.x >= d.x && b.y >= d.y;
    let is_yard = bounds(&corners)
        .zip(bounds(&pads_of(of)))
        .is_some_and(|(all, pads)| around(all, pads));
    if yard.is_empty() && is_yard {
        yard = unnamed;
    } else {
        unknown += unnamed.len();
    }
    let of_what = |what: &str| format!("drawings of `{}` {what}", of.name);
    lifter.count(
        "footprint.keepout",
        keepouts,
        &of_what("keep copper out; that is left out"),
    );
    lifter.count(
        "footprint.mechanical",
        unknown,
        &of_what(
            "are on mechanical layers that are neither courtyard nor assembly drawing; they are left out",
        ),
    );
    lifter.count(
        "footprint.drawing",
        filled,
        &of_what("are areas with holes; the holes are filled"),
    );

    let mut lands = Lands::default();
    let placed = Placed {
        reference: String::new(),
        value: String::new(),
        pattern: called.to_owned(),
        at: At::default(),
        bottom: false,
        angle: Angle::ZERO,
        pads: of.board.pads.iter().collect(),
        drawn: Drawings::default(),
    };
    let land = lands.place(&placed, &vec![None; of.board.pads.len()]);
    lifter.losses.append(&mut lands.losses);
    if !lands.more.is_empty() {
        lifter.lose(
            "footprint.pad_shape",
            format!(
                "`{}` has pads whose copper differs from layer to layer; they have the smallest everywhere",
                of.name
            ),
        );
    }
    let mut pads: Vec<Sexpr> = land
        .sexpr
        .items()
        .iter()
        .filter(|i| i.head() == Some("pad"))
        .cloned()
        .collect();
    let mut more: BTreeMap<usize, Vec<Vec<Pt>>> = BTreeMap::new();
    for drawing in copper {
        let owner = owner(of, &drawing);
        let layer = drawing.common.layer;
        match (owner, drawing.shape) {
            (Some(pad), shape) => more.entry(pad).or_default().push(shape.filled().0),
            // The reader says that it is left out.
            (None, shape) => items.push(node(shape, if layer == BOTTOM { "B.Cu" } else { "F.Cu" })),
        }
    }
    for (pad, rings) in more {
        let pad = &of.board.pads[pad];
        let at = point("at", pt(pad.at));
        let is_it = |node: &&mut Sexpr| {
            node.arg(0) == Some(pad.name.trim())
                && node.child("at").and_then(|a| Some((a.arg(0)?, a.arg(1)?))) == at.arg(0).zip(at.arg(1))
        };
        if let Some(node) = pads.iter_mut().find(is_it) {
            grow(node, pad, &rings);
        }
    }
    pads.extend(of.board.vias.iter().map(|via| via_node(of, via)));

    if yard.is_empty() {
        yard.extend(court(of));
    }
    let mut out = vec![Sexpr::atom("footprint"), Sexpr::string(called)];
    out.push(Sexpr::list("layer", vec![Sexpr::string("F.Cu")]));
    if !of.description.is_empty() {
        out.push(Sexpr::list("descr", vec![Sexpr::string(of.description.clone())]));
    }
    out.extend(pads);
    out.extend(items);
    out.extend(yard);
    let is_filled_in = |text: &str| {
        let text = text.trim().trim_start_matches('.');
        ["", "designator", "comment"]
            .iter()
            .any(|t| text.eq_ignore_ascii_case(t))
    };
    for text in &of.board.texts {
        if matches!(text.common.layer, 33 | 34) && !is_filled_in(&text.text) {
            let layer = if text.common.layer == 33 {
                "F.SilkS"
            } else {
                "B.SilkS"
            };
            out.push(Sexpr::list(
                "fp_text",
                vec![
                    Sexpr::atom("user"),
                    Sexpr::string(text.text.clone()),
                    point("at", pt(text.at)),
                    Sexpr::list("layer", vec![Sexpr::string(layer)]),
                ],
            ));
        }
    }
    out.extend(body(of, model, &mut lifter));
    (Sexpr::List(out).write(), lifter.losses)
}

fn node(shape: Shape, layer: &str) -> Sexpr {
    drawn_node(&shape.drawn(), layer, false)
}

/// The pad that a figure of copper belongs to: the one it names, else the only one it lies on.
fn owner(of: &Footprint, drawing: &Drawing) -> Option<usize> {
    let pads = &of.board.pads;
    let layer = drawing.common.layer;
    let stated = (drawing.of.0 == "Region")
        .then(|| of.board.regions.iter().find(|r| r.index == drawing.of.1)?.pad)
        .flatten();
    if let Some(found) = stated.and_then(|place| of.places.iter().position(|p| *p == place)) {
        return Some(found);
    }
    let ring = match &drawing.shape {
        Shape::Area { outline, .. } => outline.clone(),
        Shape::Stroke { points, width } => {
            let shape = Shape::Stroke {
                points: points.clone(),
                width: *width,
            };
            shape.filled().0
        }
    };
    let on = pads.iter().enumerate().filter(|(_, pad)| {
        pad.common.layer == layer && overlap(&ring, &on_layer(pad, if layer == BOTTOM { 2 } else { 0 }))
    });
    let on: Vec<(usize, &str)> = on.map(|(n, pad)| (n, pad.name.trim())).collect();
    let names: BTreeSet<&str> = on.iter().map(|(_, name)| *name).collect();
    on.first().filter(|_| names.len() == 1).map(|(n, _)| *n)
}

/// Gives a pad the copper of `rings`, which lie as the footprint does, beside its own.
fn grow(node: &mut Sexpr, pad: &Pad, rings: &[Vec<Pt>]) {
    let center = pt(pad.at);
    let own = &pad.figures[if pad.common.layer == BOTTOM { 2 } else { 0 }];
    let size = (Units(own.size.0).nm().0, Units(own.size.1).nm().0);
    let inside = |p: &Pt| {
        let (x, y) = rotate((p.x - center.x, p.y - center.y), Angle(-pad.angle.0));
        Pt { x, y }
    };
    let rings = rings.iter().map(|ring| ring.iter().map(inside).collect());
    let all = std::iter::once(outline_of(own, size)).chain(rings);
    let figures = all.map(|ring: Vec<Pt>| {
        let points = ring.into_iter().map(|p| point("xy", p)).collect();
        Sexpr::list("gr_poly", vec![Sexpr::list("pts", points)])
    });
    let figures = Sexpr::list("primitives", figures.collect());
    let Some(items) = node.items_mut() else { return };
    items.retain(|i| !matches!(i.head(), Some("primitives" | "roundrect_rratio" | "size")));
    if let Some(shape) = items.get_mut(3) {
        *shape = Sexpr::atom("custom");
    }
    items.push(Sexpr::list("size", vec![mm(1_000), mm(1_000)]));
    items.push(figures);
}

/// A via as KiCad's libraries have it: a hole with the number of the pad it is in.
fn via_node(of: &Footprint, via: &Via) -> Sexpr {
    let at = pt(via.at);
    let mut around = of.board.pads.iter().filter(|p| contains(&on_layer(p, 0), at));
    let number = around.next().map_or("", |p| p.name.trim());
    let mut layers = vec![Sexpr::string("*.Cu")];
    for (covered, layer) in [(via.common.tented.0, "F.Mask"), (via.common.tented.1, "B.Mask")] {
        if !covered {
            layers.push(Sexpr::string(layer));
        }
    }
    let (diameter, hole) = (Units(via.diameter).nm().0, Units(via.hole).nm().0);
    Sexpr::list(
        "pad",
        vec![
            Sexpr::string(number),
            Sexpr::atom("thru_hole"),
            Sexpr::atom("circle"),
            point("at", at),
            Sexpr::list("size", vec![mm(diameter), mm(diameter)]),
            Sexpr::list("drill", vec![mm(hole)]),
            Sexpr::list("layers", layers),
        ],
    )
}

/// The corners of all pads.
fn pads_of(of: &Footprint) -> Vec<Pt> {
    let side = |pad: &Pad| if pad.common.layer == BOTTOM { 2 } else { 0 };
    let pads = of.board.pads.iter();
    pads.flat_map(|pad| on_layer(pad, side(pad))).collect()
}

/// A box around the pads and the body.
fn court(of: &Footprint) -> Option<Sexpr> {
    let bodies = of
        .board
        .bodies
        .iter()
        .flat_map(|b| b.outline.iter().copied().map(pt));
    let mut points = pads_of(of);
    points.extend(bodies);
    let (a, b) = bounds(&points)?;
    let (a, b) = (
        Pt {
            x: a.x - MARGIN,
            y: a.y - MARGIN,
        },
        Pt {
            x: b.x + MARGIN,
            y: b.y + MARGIN,
        },
    );
    let points = vec![a, Pt { x: b.x, y: a.y }, b, Pt { x: a.x, y: b.y }];
    Some(drawn_node(&Drawn::Area { points }, "F.CrtYd", false))
}

/// The first 3D model, as it stands on the footprint.
fn body(of: &Footprint, model: &dyn Fn(usize) -> Option<String>, lifter: &mut Lifter) -> Option<Sexpr> {
    let name = &of.name;
    let mut found = of.board.bodies.iter().filter_map(|b| Some((b, model(b.model?)?)));
    let first = found.next();
    let others = found.count();
    let plain = of.board.bodies.iter().filter(|b| b.model.is_none()).count();
    lifter.count(
        "footprint.body",
        plain,
        &format!("bodies of `{name}` are extruded outlines or models that the library does not have; they are left out"),
    );
    lifter.count(
        "footprint.body",
        others,
        &format!("more 3D models of `{name}` are left out; it has the first"),
    );
    let (body, path) = first?;
    let xyz = |head: &str, of: [Sexpr; 3]| Sexpr::list(head, vec![Sexpr::list("xyz", of.into())]);
    let at = pt(body.at);
    let turn = Angle(body.angle.0 + body.turns[2].0);
    // KiCad turns clockwise, and its offset has y up.
    let turns =
        [body.turns[0], body.turns[1], turn].map(|a| Sexpr::atom(kicad_deg(Angle(-a.0).normalized())));
    Some(Sexpr::list(
        "model",
        vec![
            Sexpr::string(path),
            xyz("offset", [mm(at.x), mm(-at.y), mm(Units(body.up).nm().0)]),
            xyz("scale", [1, 1, 1].map(|n| Sexpr::atom(n.to_string()))),
            xyz("rotate", turns),
        ],
    ))
}
