//! KiCad footprints as Zap footprints. A board file stores each footprint placed: pad positions in the
//! footprint frame but already flipped for a bottom part, pad angles including the footprint's rotation.
//! [`library_form`] turns such a footprint back into the library form a `.kicad_mod` file holds (top
//! side, unrotated), and [`convert`] reads the library form into a [`zap_geom::footprint::Footprint`]: pads with
//! their padstack, courtyard, silkscreen and fab lines, in the Zap frame (+y up).
//!
//! The library form is chosen so that a Zap placement of the footprint at the board file's position
//! reproduces every pad center: on the top at the footprint's angle, on the bottom mirrored and at the
//! footprint's angle plus 180 degrees.

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::footprint::{Footprint, PinOrder};

use crate::kicad::Loss;
use crate::kicad::geom;
use crate::kicad::pcb::PcbFootprint;
use crate::kicad::sch::Pt;
use crate::kicad::sexpr::Sexpr;
use crate::kicad::units::kicad_deg;

mod drawings;
mod pads;
#[cfg(test)]
mod tests;

const HALF_TURN: i64 = 180_000_000;

/// The Zap rotation of a footprint placed in a board file: its angle, plus a half turn on the bottom.
pub fn zap_rotation(fp: &PcbFootprint) -> Angle {
    if fp.bottom {
        Angle(fp.angle.0 + HALF_TURN).normalized()
    } else {
        fp.angle.normalized()
    }
}

fn swap_side(layer: &str) -> String {
    if let Some(rest) = layer.strip_prefix("F.") {
        format!("B.{rest}")
    } else if let Some(rest) = layer.strip_prefix("B.") {
        format!("F.{rest}")
    } else {
        layer.to_owned()
    }
}

fn negate(text: &str) -> String {
    match text.strip_prefix('-') {
        Some(rest) => rest.to_owned(),
        None if text.chars().all(|c| c == '0' || c == '.') => text.to_owned(),
        None => format!("-{text}"),
    }
}

/// The `.kicad_mod` form of a footprint placed in a board file, with the board's mask and paste margins
/// written into it where the footprint states none.
pub fn library_form(fp: &PcbFootprint, defaults: Defaults) -> Sexpr {
    let mut items = vec![Sexpr::atom("footprint"), Sexpr::string(fp.name())];
    items.push(Sexpr::list("version", vec![Sexpr::atom("20240108")]));
    items.push(Sexpr::list("generator", vec![Sexpr::string("zap")]));
    for item in fp.sexpr.items().iter().skip(2) {
        match item.head() {
            Some(
                "at" | "uuid" | "tstamp" | "path" | "sheetname" | "sheetfile" | "version" | "generator"
                | "generator_version",
            ) => {}
            None if matches!(item.text(), Some("locked" | "placed")) => {}
            Some("layer") => items.push(Sexpr::list("layer", vec![Sexpr::string("F.Cu")])),
            _ => items.push(unplace(item, fp, false)),
        }
    }
    // The board's margins become the footprint's own, so the data file means the same on its own.
    for (head, value) in [
        ("solder_mask_margin", defaults.mask),
        ("solder_paste_margin", defaults.paste),
    ] {
        if value != Nm::ZERO && fp.sexpr.child(head).is_none() {
            items.push(Sexpr::list(
                head,
                vec![Sexpr::atom(crate::kicad::units::kicad_mm(value))],
            ));
        }
    }
    Sexpr::List(items)
}

/// One child of a placed footprint in library form: flipped back for a bottom part, angles relative.
fn unplace(node: &Sexpr, fp: &PcbFootprint, in_pad: bool) -> Sexpr {
    let Sexpr::List(items) = node else {
        return node.clone();
    };
    let head = node.head().unwrap_or("");
    let is_pad = head == "pad";
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        match item {
            Sexpr::List(_) if is_pad && matches!(item.head(), Some("net" | "uuid" | "tstamp")) => {}
            Sexpr::List(_) => out.push(unplace(item, fp, is_pad || in_pad)),
            Sexpr::Str(text) if fp.bottom && matches!(head, "layer" | "layers") && i > 0 => {
                out.push(Sexpr::string(swap_side(text)));
            }
            _ => out.push(item.clone()),
        }
    }
    if matches!(head, "at" | "start" | "end" | "mid" | "center" | "xy")
        && fp.bottom
        && let Some(Sexpr::Atom(y)) = out.get(2)
    {
        out[2] = Sexpr::atom(negate(y));
    }
    if head == "at" {
        let placed = node.angle(2).unwrap_or(Angle::ZERO);
        // Text keeps its own orientation rules; only pads carry the footprint's rotation in the file.
        let relative = if !in_pad {
            placed
        } else if fp.bottom {
            Angle(fp.angle.0 + HALF_TURN - placed.0)
        } else {
            Angle(placed.0 - fp.angle.0)
        }
        .normalized();
        out.truncate(3);
        if relative != Angle::ZERO {
            out.push(Sexpr::atom(kicad_deg(relative)));
        }
    }
    Sexpr::List(out)
}

/// The board's defaults a footprint's pads fall back to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Defaults {
    pub mask: Nm,
    pub paste: Nm,
}

fn p(x: Nm, y: Nm) -> Point2 {
    Point2::new(x, Nm(-y.0))
}

fn zpt(q: Pt) -> Point2 {
    Point2::new(Nm(q.x), Nm(-q.y))
}

/// A footprint in library form (a `.kicad_mod` tree) as a Zap footprint, and what did not carry over.
pub fn convert(node: &Sexpr, defaults: Defaults) -> (Footprint, Vec<Loss>) {
    let name = node.arg(0).unwrap_or("");
    let name = name.rsplit(':').next().unwrap_or(name).to_owned();
    let mut losses = Vec::new();
    let mut loss = |kind: &'static str, what: String| {
        let l = Loss::new(kind, format!("footprint `{name}`: {what}"));
        if !losses.contains(&l) {
            losses.push(l);
        }
    };
    let (pads, mut areas) = pads::read(node, defaults, &mut loss);
    let drawings = drawings::read(node, &mut loss);
    areas.extend(drawings.areas);
    let court = drawings.court;
    let drawn: Vec<Point2> = court.iter().flatten().copied().map(zpt).collect();
    // One outline is the courtyard; anything else gives the box around it.
    let outline = match &geom::chains(court)[..] {
        [(points, true)] => Some(points.iter().copied().map(zpt).collect::<Vec<_>>()),
        _ => None,
    };
    let bounds = zap_geom::footprint::Bounds::of(&drawn).or_else(|| {
        let corners: Vec<Point2> = pads
            .iter()
            .flat_map(|pad| {
                let b = pad.bounds();
                [b.min, b.max]
            })
            .collect();
        zap_geom::footprint::Bounds::of(&corners).map(|b| zap_geom::footprint::Bounds {
            min: Point2::new(Nm(b.min.x.0 - 250_000), Nm(b.min.y.0 - 250_000)),
            max: Point2::new(Nm(b.max.x.0 + 250_000), Nm(b.max.y.0 + 250_000)),
        })
    });
    let boxed = || {
        bounds.map_or_else(Vec::new, |b| {
            vec![
                b.min,
                Point2::new(b.max.x, b.min.y),
                b.max,
                Point2::new(b.min.x, b.max.y),
            ]
        })
    };
    let courtyard = outline.unwrap_or_else(boxed);
    let footprint = Footprint {
        name,
        pads,
        courtyard,
        silk: drawings.silk,
        fab: drawings.fab,
        areas,
        body: Default::default(),
        pin_order: PinOrder::Sequential,
    };
    (footprint, losses)
}
