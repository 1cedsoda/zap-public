//! A Zap board as a `.kicad_pcb` (KiCad 8 format): footprints with their pads, silkscreen, fab and
//! courtyard, the tracks and vias as segments and vias, and the outline on `Edge.Cuts`, with the net of
//! every pad. The inverse of the import's placement rule: a part on the top at rotation `r` is a KiCad
//! footprint at angle `r`, one on the bottom at `r - 180` degrees, flipped. Stated copper and
//! drawings are polygons on their layers. Zones are not written (KiCad fills its own from an outline; Zap's pour is
//! copper, not a zone) and are counted as lost.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::footprint::{Area, Footprint, Line, PadKind, PadShape};
use zap_geom::layers::{Rel, SideKind};
use zap_geom::poly::Shape;
use zap_model::ViaKind;

use crate::kicad::Loss;
use crate::kicad::sexpr::quote;
use crate::kicad::units::{kicad_deg, kicad_mm};

mod ring;

#[cfg(test)]
mod tests;

/// One placed part.
#[derive(Clone, Debug)]
pub struct Part<'a> {
    pub reference: String,
    pub value: String,
    pub footprint: &'a Footprint,
    /// The footprint origin on the board (Zap frame, +y up).
    pub at: Point2,
    /// Counterclockwise, applied after the bottom side's mirror.
    pub rotation: Angle,
    pub bottom: bool,
    /// Without it the part is marked `dnp` and left out of the lists KiCad makes for the assembly.
    pub is_fitted: bool,
    /// The net of each pad, by pad index.
    pub nets: Vec<Option<String>>,
}

/// A track: a polyline of round width on a copper layer, counted from the top (`0`, `F.Cu`) to the bottom
/// (`copper_layers - 1`, `B.Cu`); inner layers are `In1.Cu` and on.
#[derive(Clone, Debug)]
pub struct Track {
    pub layer: u8,
    pub points: Vec<Point2>,
    pub width: Nm,
    pub net: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Via {
    pub at: Point2,
    pub drill: Nm,
    pub diameter: Nm,
    pub kind: ViaKind,
    /// The first and the last copper layer, from the top.
    pub layers: (usize, usize),
    pub net: Option<String>,
}

/// The layer of a drawn shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeLayer {
    /// Counted from the top, as for a [`Track`].
    Copper(u8),
    /// A layer of one side that is no copper.
    Side { kind: SideKind, bottom: bool },
}

/// A filled area: stated copper, a logo, an opening of the mask.
#[derive(Clone, Debug)]
pub struct Drawing {
    pub layer: ShapeLayer,
    pub shape: Shape,
    /// Of copper only.
    pub net: Option<String>,
}

/// What a board export needs, in plain data.
#[derive(Clone, Debug, Default)]
pub struct Board<'a> {
    pub parts: Vec<Part<'a>>,
    pub tracks: Vec<Track>,
    pub vias: Vec<Via>,
    pub outline: Vec<Point2>,
    /// The holes of the outline.
    pub cutouts: Vec<Vec<Point2>>,
    pub drawings: Vec<Drawing>,

    pub thickness: Option<Nm>,
    /// Zones, which the caller cannot write.
    pub areas: usize,
    /// Copper layers of the stackup (2 when 0).
    pub copper_layers: usize,
}

/// The KiCad name of copper layer `i` (from the top) of `n`, and its number in the `layers` table.
fn copper_name(i: usize, n: usize) -> (String, usize) {
    if i == 0 {
        ("F.Cu".to_owned(), 0)
    } else if i + 1 >= n {
        ("B.Cu".to_owned(), 31)
    } else {
        (format!("In{i}.Cu"), i)
    }
}

/// The layer of KiCad without its side. What Zap calls assembly drawing is on KiCad's fabrication layer.
fn side_name(kind: SideKind) -> &'static str {
    match kind {
        SideKind::Copper => "Cu",
        SideKind::Mask => "Mask",
        SideKind::Paste => "Paste",
        SideKind::Silk => "SilkS",
        SideKind::Courtyard => "CrtYd",
        SideKind::Fab | SideKind::Assembly => "Fab",
        SideKind::Glue => "Adhes",
    }
}

fn xy(p: Point2) -> String {
    format!("{} {}", kicad_mm(p.x), kicad_mm(Nm(-p.y.0)))
}

/// A fraction in the form of a length, one being a millimeter, as KiCad's six digits have it.
fn ratio(of: Nm, whole: Nm) -> Nm {
    let whole = whole.0.max(1);
    Nm((of.0 * 1_000_000 + whole / 2) / whole)
}

/// A footprint-local Zap point as KiCad local coordinates of the footprint on its side.
fn local(p: Point2, bottom: bool) -> String {
    if bottom {
        format!("{} {}", kicad_mm(p.x), kicad_mm(p.y))
    } else {
        format!("{} {}", kicad_mm(p.x), kicad_mm(Nm(-p.y.0)))
    }
}

fn layer(name: &str, bottom: bool) -> String {
    let side = if bottom { "B" } else { "F" };
    quote(&format!("{side}.{name}"))
}

fn lines(out: &mut String, lines: &[Line], name: &str, bottom: bool) {
    for l in lines {
        let mut pts: Vec<Point2> = l.points.clone();
        if l.closed
            && pts.len() > 2
            && let Some(first) = pts.first().copied()
        {
            pts.push(first);
        }
        for w in pts.windows(2) {
            let _ = writeln!(
                out,
                "\t\t(fp_line (start {}) (end {}) (stroke (width {}) (type solid)) (layer {}))",
                local(w[0], bottom),
                local(w[1], bottom),
                kicad_mm(l.width),
                layer(name, bottom)
            );
        }
    }
}

fn areas(out: &mut String, areas: &[Area], bottom: bool) {
    for area in areas {
        let on = layer(side_name(area.kind), bottom != (area.rel == Rel::Far));
        for polygon in area.shape().iter().flat_map(|s| s.polygons()) {
            let points: Vec<String> = ring::closed_line(polygon)
                .into_iter()
                .map(|p| format!("(xy {})", local(p, bottom)))
                .collect();
            let _ = writeln!(
                out,
                "\t\t(fp_poly (pts {}) (stroke (width 0) (type solid)) (fill solid) (layer {on}))",
                points.join(" ")
            );
        }
    }
}
/// The board file, and what it could not hold.
pub fn board(b: &Board<'_>) -> (String, Vec<Loss>) {
    let mut losses = Vec::new();
    let mut nets: BTreeMap<&str, usize> = BTreeMap::new();
    let names = b
        .parts
        .iter()
        .flat_map(|p| p.nets.iter().flatten())
        .chain(b.tracks.iter().filter_map(|t| t.net.as_ref()))
        .chain(b.vias.iter().filter_map(|v| v.net.as_ref()))
        .chain(b.drawings.iter().filter_map(|d| d.net.as_ref()));
    for name in names {
        let n = nets.len() + 1;
        nets.entry(name.as_str()).or_insert(n);
    }
    let net = |name: &Option<String>| -> String {
        match name.as_deref().and_then(|n| nets.get(n).map(|i| (n, i))) {
            Some((n, i)) => format!(" (net {i} {})", quote(n)),
            None => String::new(),
        }
    };
    let mut out =
        String::from("(kicad_pcb (version 20240108) (generator \"zap\") (generator_version \"0\")\n");
    let _ = writeln!(
        out,
        "\t(general (thickness {}))\n\t(paper \"A4\")",
        kicad_mm(b.thickness.unwrap_or(Nm(1_600_000)))
    );
    let copper_layers = b.copper_layers.max(2);
    out.push_str("\t(layers");
    for i in 0..copper_layers {
        let (name, number) = copper_name(i, copper_layers);
        let _ = write!(out, " ({number} \"{name}\" signal)");
    }
    out.push_str(
        " (32 \"B.Adhes\" user \"B.Adhesive\") (33 \"F.Adhes\" user \"F.Adhesive\") (34 \"B.Paste\" user) (35 \"F.Paste\" user) \
         (36 \"B.SilkS\" user \"B.Silkscreen\") (37 \"F.SilkS\" user \"F.Silkscreen\") (38 \"B.Mask\" user) \
         (39 \"F.Mask\" user) (44 \"Edge.Cuts\" user) (46 \"B.CrtYd\" user \"B.Courtyard\") \
         (47 \"F.CrtYd\" user \"F.Courtyard\") (48 \"B.Fab\" user) (49 \"F.Fab\" user))\n",
    );
    out.push_str("\t(setup (pad_to_mask_clearance 0))\n\t(net 0 \"\")\n");
    let mut ordered: Vec<(&&str, &usize)> = nets.iter().collect();
    ordered.sort_by_key(|(_, i)| **i);
    for (name, i) in ordered {
        let _ = writeln!(out, "\t(net {i} {})", quote(name));
    }
    for part in &b.parts {
        let fp = part.footprint;
        let bottom = part.bottom;
        let angle = if bottom {
            Angle(part.rotation.0 - 180_000_000).normalized()
        } else {
            part.rotation.normalized()
        };
        // Pads carry the footprint's rotation in the file; a bottom pad is mirrored, which a half turn
        // and the flipped local frame give.
        let pad_angle = if bottom { part.rotation.normalized() } else { angle };
        let _ = writeln!(
            out,
            "\t(footprint {} (layer {})\n\t\t(at {} {})",
            quote(&format!("zap:{}", fp.name)),
            layer("Cu", bottom),
            xy(part.at),
            kicad_deg(angle)
        );
        let _ = writeln!(
            out,
            "\t\t(property \"Reference\" {} (at 0 0 0) (layer {}))\n\t\t(property \"Value\" {} (at 0 0 0) (layer {}))",
            quote(&part.reference),
            layer("SilkS", bottom),
            quote(&part.value),
            layer("Fab", bottom)
        );
        if !part.is_fitted {
            out.push_str("\t\t(attr exclude_from_pos_files exclude_from_bom dnp)\n");
        }
        lines(&mut out, &fp.silk, "SilkS", bottom);
        lines(&mut out, &fp.fab, "Fab", bottom);
        areas(&mut out, &fp.areas, bottom);
        if fp.courtyard.len() >= 3 {
            let court = Line {
                points: fp.courtyard.clone(),
                width: Nm(50_000),
                closed: true,
            };
            lines(&mut out, std::slice::from_ref(&court), "CrtYd", bottom);
        }
        for (i, pad) in fp.pads.iter().enumerate() {
            let (kind, layers) = match pad.kind {
                PadKind::Smd => {
                    let mut l = format!("{} {}", layer("Cu", bottom), layer("Mask", bottom));
                    if pad.paste.is_some() {
                        l.push(' ');
                        l.push_str(&layer("Paste", bottom));
                    }
                    ("smd", l)
                }
                PadKind::SmdFar => {
                    let mut l = format!("{} {}", layer("Cu", !bottom), layer("Mask", !bottom));
                    if pad.paste.is_some() {
                        l.push(' ');
                        l.push_str(&layer("Paste", !bottom));
                    }
                    ("smd", l)
                }
                PadKind::Plated(_) => ("thru_hole", "\"*.Cu\" \"*.Mask\"".to_owned()),
                PadKind::Hole(_) => ("np_thru_hole", "\"*.Cu\" \"*.Mask\"".to_owned()),
            };
            // A pad's own rotation turns it on top of the footprint's; mirrored on the bottom.
            let turned = if bottom {
                Angle(pad_angle.0 - pad.rotation.0).normalized()
            } else {
                Angle(pad_angle.0 + pad.rotation.0).normalized()
            };
            let (shape, mut extra) = match pad.shape {
                PadShape::Rect => ("rect", String::new()),
                shape @ (PadShape::RoundRect { .. } | PadShape::Rounded { .. }) => (
                    "roundrect",
                    format!(" (roundrect_rratio {})", {
                        let short = pad.size.0.min(pad.size.1);
                        kicad_mm(ratio(shape.radius(short), short))
                    }),
                ),
                PadShape::Oval if pad.size.0 == pad.size.1 => ("circle", String::new()),
                PadShape::Oval => ("oval", String::new()),
            };
            let mut size = pad.size;
            let mut shape = shape;
            if let Some(ring) = &pad.polygon {
                // A custom pad: a small round anchor and the outline as a polygon primitive, in the pad's frame.
                let pts: Vec<String> = ring
                    .iter()
                    .map(|q| {
                        let rel = Point2::new(Nm(q.x.0 - pad.center.x.0), Nm(q.y.0 - pad.center.y.0));
                        format!("(xy {})", local(rel, bottom))
                    })
                    .collect();
                shape = "custom";
                size = (Nm(100_000), Nm(100_000));
                extra = format!(
                    " (options (clearance outline) (anchor circle)) (primitives (gr_poly (pts {}) (width 0) (fill yes)))",
                    pts.join(" ")
                );
            }
            let drill = match pad.drill() {
                Some(d) if d.size.0 == d.size.1 => format!(" (drill {})", kicad_mm(d.size.0)),
                Some(d) => format!(" (drill oval {} {})", kicad_mm(d.size.0), kicad_mm(d.size.1)),
                None => String::new(),
            };
            let paste = match pad.paste {
                Some(p) if p != Nm::ZERO => format!(" (solder_paste_margin {})", kicad_mm(p)),
                _ => String::new(),
            };
            let _ = writeln!(
                out,
                "\t\t(pad {} {kind} {shape} (at {} {}) (size {} {}){drill} (layers {layers}){extra} (solder_mask_margin {}){paste}{})",
                quote(&pad.number),
                local(pad.center, bottom),
                kicad_deg(turned),
                kicad_mm(size.0),
                kicad_mm(size.1),
                kicad_mm(pad.mask),
                net(part.nets.get(i).unwrap_or(&None))
            );
        }
        out.push_str("\t)\n");
    }
    for t in &b.tracks {
        let (name, _) = copper_name(usize::from(t.layer), copper_layers);
        for w in t.points.windows(2) {
            if w[0] == w[1] {
                continue;
            }
            let _ = writeln!(
                out,
                "\t(segment (start {}) (end {}) (width {}) (layer \"{name}\"){})",
                xy(w[0]),
                xy(w[1]),
                kicad_mm(t.width),
                net(&t.net)
            );
        }
    }
    for v in &b.vias {
        // The file version written has one word for blind and buried.
        let kind = match v.kind {
            ViaKind::Through => "",
            ViaKind::Blind | ViaKind::Buried => " blind",
            ViaKind::Micro => " micro",
        };
        let (from, _) = copper_name(v.layers.0, copper_layers);
        let (to, _) = copper_name(v.layers.1, copper_layers);
        let _ = writeln!(
            out,
            "\t(via{kind} (at {}) (size {}) (drill {}) (layers \"{from}\" \"{to}\"){})",
            xy(v.at),
            kicad_mm(v.diameter),
            kicad_mm(v.drill),
            net(&v.net)
        );
    }
    for d in &b.drawings {
        let name = match d.layer {
            ShapeLayer::Copper(i) => quote(&copper_name(usize::from(i), copper_layers).0),
            ShapeLayer::Side { kind, bottom } => layer(side_name(kind), bottom),
        };
        for polygon in d.shape.polygons() {
            let points: Vec<String> = ring::closed_line(polygon)
                .into_iter()
                .map(|p| format!("(xy {})", xy(p)))
                .collect();
            // Unlike a pad, a drawing names its net by the number alone.
            let net = d.net.as_deref().and_then(|n| nets.get(n));
            let net = net.map(|i| format!(" (net {i})")).unwrap_or_default();
            let _ = writeln!(
                out,
                "\t(gr_poly (pts {}) (stroke (width 0) (type solid)) (fill solid) (layer {name}){net})",
                points.join(" ")
            );
        }
    }
    for ring in std::iter::once(&b.outline).chain(&b.cutouts) {
        let n = ring.len();
        for i in 0..n {
            let _ = writeln!(
                out,
                "\t(gr_line (start {}) (end {}) (stroke (width 0.05) (type default)) (layer \"Edge.Cuts\"))",
                xy(ring[i]),
                xy(ring[(i + 1) % n])
            );
        }
    }

    out.push_str(")\n");
    if b.areas > 0 {
        losses.push(Loss::new(
            "export.zone",
            format!(
                "{} copper areas (zones) are not written; KiCad pours its own",
                b.areas
            ),
        ));
    }
    (out, losses)
}
