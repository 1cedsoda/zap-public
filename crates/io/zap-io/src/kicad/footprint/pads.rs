//! The pads of a KiCad footprint. KiCad says for each pad which layers it is on, and has pads that are nothing but an
//! opening; here a pad has copper with openings on its sides, and what is left over are areas of the footprint.

use zap_base::num::{Angle, Nm, Point2, Vec2, math, round::round_f64_to_i64};
use zap_geom::footprint::{Area, Drill, Pad, PadKind, PadShape};
use zap_geom::layers::{Rel, SideKind};
use zap_geom::poly::{Shape, StrokeStyle, stroke, stroke_closed};

use super::{Defaults, drawings, p};
use crate::kicad::geom;
use crate::kicad::sch::Pt;
use crate::kicad::sexpr::Sexpr;

/// How far chords may lie from their arc.
const ARC: i64 = 2_000;

/// What is reported as lost: a kind and a sentence about the footprint.
pub(super) type Loss<'l> = &'l mut dyn FnMut(&'static str, String);

/// Fractions are read as lengths, one being a millimeter, to keep them exact.
fn part(of: Nm, ratio: Nm) -> Nm {
    Nm((i128::from(of.0) * i128::from(ratio.0) / 1_000_000) as i64)
}

/// The corners of a rectangle in KiCad's frame (+y down), those named in `cut` chamfered by `c`, the others rounded by `r`.
fn cornered((hx, hy): (i64, i64), cut: &dyn Fn(&str) -> bool, c: i64, r: i64) -> Vec<Pt> {
    let mut ring = Vec::new();
    for (name, (x, y), (ax, ay), (bx, by)) in [
        ("top_left", (-hx, -hy), (0, 1), (1, 0)),
        ("top_right", (hx, -hy), (-1, 0), (0, 1)),
        ("bottom_right", (hx, hy), (0, -1), (-1, 0)),
        ("bottom_left", (-hx, hy), (1, 0), (0, -1)),
    ] {
        let on = |d: i64| {
            (
                Pt::new(Nm(x + ax * d), Nm(y + ay * d)),
                Pt::new(Nm(x + bx * d), Nm(y + by * d)),
            )
        };
        match cut(name) {
            true if c > 0 => ring.extend(<[Pt; 2]>::from(on(c))),
            false if r > 0 => {
                let (from, to) = on(r);
                // The middle of the arc is this far from the corner along both axes.
                let inset = round_f64_to_i64(r as f64 * (1.0 - math::sqrt(0.5))).unwrap_or(0);
                let mid = Pt::new(Nm(x + (ax + bx) * inset), Nm(y + (ay + by) * inset));
                ring.push(from);
                ring.extend(geom::arc(from, mid, to, ARC));
            }
            _ => ring.push(Pt::new(Nm(x), Nm(y))),
        }
    }
    ring.dedup();
    ring
}

fn up(ring: Vec<Pt>) -> Vec<Point2> {
    ring.into_iter().map(|q| Point2::new(Nm(q.x), Nm(-q.y))).collect()
}

/// An area as outlines without holes: it is cut through the middle of a hole until none is left. The pieces touch.
fn whole(area: &Shape, out: &mut Vec<Vec<Point2>>) -> Option<()> {
    for piece in area.polygons() {
        let Some(hole) = piece.holes().first() else {
            out.push(piece.outer().points().to_vec());
            continue;
        };
        let piece = Shape::from_polygon(piece.clone());
        let (all, inner) = (piece.bbox()?, Shape::polygon(hole.points()).ok()?.bbox()?);
        let at = Nm(inner.min.x.0.midpoint(inner.max.x.0));
        let left = Shape::rect(all.min, Point2::new(at, all.max.y)).ok()?;
        let right = Shape::rect(Point2::new(at, all.min.y), all.max).ok()?;
        for half in [left, right] {
            whole(&piece.intersection(&half), out)?;
        }
    }
    Some(())
}

/// The copper of a custom pad: its anchor and every primitive as one outline.
fn custom(pad: &Sexpr, (w, h): (Nm, Nm)) -> Option<Vec<Vec<Point2>>> {
    let (hx, hy) = (w.0 / 2, h.0 / 2);
    let is_rect = pad.child("options").and_then(|o| o.value("anchor")) == Some("rect");
    let anchor = match is_rect {
        true => cornered((hx, hy), &|_| false, 0, 0),
        false => geom::circle(Pt::new(Nm(0), Nm(0)), Pt::new(Nm(hx), Nm(0)), ARC),
    };
    let mut shapes = Vec::new();
    shapes.extend(Shape::polygon(&up(anchor)).ok());
    let mut own = None;
    for item in pad.child("primitives")?.items().iter().skip(1) {
        let kind = item.head()?.strip_prefix("gr_")?;
        let (points, closed) = drawings::points(kind, item)?;
        let points = up(points);
        let width = drawings::width(item).unwrap_or(Nm::ZERO);
        // A polygon is filled unless it says otherwise.
        if closed && drawings::is_filled(item).unwrap_or(kind == "poly") {
            shapes.push(Shape::polygon(&points).ok()?);
            own = Some(points.clone());
        }
        if width > Nm::ZERO {
            let style = StrokeStyle::track(width);
            let line = match closed {
                true => stroke_closed(&points, style, Nm(ARC)),
                false => stroke(&points, style, Nm(ARC)),
            };
            shapes.push(line.ok()?);
        }
    }
    let all = Shape::union_all(&shapes);
    // A polygon that covers the rest stays as it is written.
    if let Some(own) = own
        && Shape::polygon(&own).is_ok_and(|s| s.area() == all.area())
    {
        return Some(vec![own]);
    }
    let mut out = Vec::new();
    for piece in all.polygons() {
        whole(&Shape::from_polygon(piece.clone()), &mut out)?;
    }
    (!out.is_empty()).then_some(out)
}

/// The copper outline of a pad that is no rectangle, oval or rounded rectangle, relative to its center in Zap orientation
/// (+y up) and before its rotation: a trapezoid (`rect_delta`), a rectangle with chamfered corners, a custom pad. `None`
/// for the other shapes and for a custom pad that is not one outline.
fn outline(pad: &Sexpr, shape: &str, (w, h): (Nm, Nm)) -> Option<Vec<Vec<Point2>>> {
    let (hx, hy) = (w.0 / 2, h.0 / 2);
    match shape {
        "trapezoid" => {
            let delta = pad.child("rect_delta");
            let dx = delta.and_then(|d| d.mm(0)).unwrap_or(Nm::ZERO).0 / 2;
            let dy = delta.and_then(|d| d.mm(1)).unwrap_or(Nm::ZERO).0 / 2;
            // KiCad's corners (`PAD::BuildPadPolygon`): `rect_delta` x narrows the right side and widens
            // the left one, y narrows the top and widens the bottom.
            let corners = [
                (-hx - dy, hy + dx),
                (-hx + dy, -hy - dx),
                (hx - dy, -hy + dx),
                (hx + dy, hy - dx),
            ];
            Some(vec![up(corners.map(|(x, y)| Pt::new(Nm(x), Nm(y))).to_vec())])
        }
        "custom" => custom(pad, (w, h)),
        "rect" | "roundrect" => {
            let corners = pad.child("chamfer")?;
            let cut = |name: &str| corners.items().iter().skip(1).any(|s| s.text() == Some(name));
            let ratio = |head: &str, default| pad.child(head).and_then(|r| r.mm(0)).unwrap_or(default);
            let short = w.min(h);
            let chamfer = part(short, ratio("chamfer_ratio", Nm(200_000)));
            let radius = match shape {
                "roundrect" => part(short, ratio("roundrect_rratio", Nm(250_000))),
                _ => Nm::ZERO,
            };
            Some(vec![up(cornered((hx, hy), &cut, chamfer.0, radius.0))])
        }
        _ => None,
    }
}

/// The outline of a pad grown by `by`, with finer arcs than [`Pad::outline`] has.
fn grown(pad: &Pad, by: Nm) -> Vec<Point2> {
    let (hx, hy) = (pad.size.0.0 / 2 + by.0, pad.size.1.0 / 2 + by.0);
    let radius = match pad.shape {
        _ if pad.polygon.is_some() => return pad.outline(by),
        PadShape::Rect => return pad.outline(by),
        PadShape::Oval => hx.min(hy),
        shape => shape.radius(pad.size.0.min(pad.size.1)).0 + by.0,
    };
    if hx <= 0 || hy <= 0 {
        return Vec::new();
    }
    let ring = up(cornered((hx, hy), &|_| false, 0, radius.clamp(0, hx.min(hy))));
    let placed = |q: Point2| {
        let v = Vec2::new(q.x, q.y).rotate(pad.rotation)?;
        pad.center.checked_add(v)
    };
    ring.into_iter().filter_map(placed).collect()
}

/// A margin that leaves nothing of the opening of a pad.
fn closed(pad: &Pad) -> Nm {
    let b = pad.bounds();
    let long = (b.max.x.0 - b.min.x.0).max(b.max.y.0 - b.min.y.0);
    // Whole micrometers, so that the number in the source is short.
    Nm(-(long / 2_000 + 1) * 1_000)
}

fn named(number: &str) -> String {
    match number {
        "" => "an unnumbered pad".to_owned(),
        n => format!("pad {n}"),
    }
}

/// The pads of a footprint, and the openings that are not those of a pad's copper on its own side.
pub(super) fn read(node: &Sexpr, defaults: Defaults, loss: Loss<'_>) -> (Vec<Pad>, Vec<Area>) {
    let mut pads = Vec::new();
    let mut areas = Vec::new();
    for item in node.children("pad") {
        let Some(at) = item.child("at") else { continue };
        let (Some(x), Some(y)) = (at.mm(0), at.mm(1)) else {
            continue;
        };
        let rot = at.angle(2).unwrap_or(Angle::ZERO);
        let number = item.arg(0).unwrap_or("").to_owned();
        let word = item.arg(2).unwrap_or("rect");
        let size = item.child("size");
        let width = size.and_then(|s| s.mm(0)).unwrap_or(Nm::ZERO);
        let height = size.and_then(|s| s.mm(1)).unwrap_or(width);
        let mut pieces = outline(item, word, (width, height));
        let is_apart = pieces.as_ref().is_some_and(|p| p.len() > 1);
        if (word == "custom" && pieces.is_none()) || (is_apart && item.child("drill").is_some()) {
            let pad = named(&number);
            loss(
                "footprint.pad_shape",
                format!("{pad} has a shape that no pad here has; it is drawn as its anchor"),
            );
            pieces = None;
        }
        let drill = item.child("drill");
        // The position of a pad is that of its hole; the copper may be beside it.
        let offset = drill.and_then(|d| d.point("offset")).unwrap_or_default();
        if offset != (Nm::ZERO, Nm::ZERO) {
            let plain = || {
                let short = width.min(height);
                let ratio = item.child("roundrect_rratio").and_then(|r| r.mm(0));
                let radius = match word {
                    "circle" | "oval" => Nm(short.0 / 2),
                    "roundrect" => part(short, ratio.unwrap_or(Nm(250_000))),
                    _ => Nm::ZERO,
                };
                up(cornered((width.0 / 2, height.0 / 2), &|_| false, 0, radius.0))
            };
            let moved = |q: Point2| Point2::new(Nm(q.x.0 + offset.0.0), Nm(q.y.0 - offset.1.0));
            let rings = pieces.unwrap_or_else(|| vec![plain()]);
            let rings = rings
                .into_iter()
                .map(|ring| ring.into_iter().map(moved).collect());
            pieces = Some(rings.collect());
        }
        // A pad turned by quarter turns becomes an axis-aligned one of swapped size; any other turn (and any
        // custom outline) keeps its own rotation.
        let quarter = rot.quarter_turns();
        let is_odd = pieces.is_none() && quarter.is_some_and(|q| q % 2 == 1);
        let swapped = |(a, b): (Nm, Nm)| if is_odd { (b, a) } else { (a, b) };
        let drill = drill.and_then(|d| {
            let first = usize::from(d.arg(0) == Some("oval"));
            let dx = d.mm(first)?;
            let dy = d.mm(first + 1).filter(|_| first == 1).unwrap_or(dx);
            (dx > Nm::ZERO && dy > Nm::ZERO).then(|| Drill {
                size: swapped((dx, dy)),
            })
        });
        let shape = match word {
            "roundrect" => {
                let ratio = item.child("roundrect_rratio").and_then(|r| r.mm(0));
                let short = width.min(height);
                let radius = part(short, ratio.unwrap_or(Nm(250_000)));
                // KiCad keeps six digits of the ratio: 0.25 mm of 7 mm come here as 0.249998 mm.
                let radius = Nm((radius.0 + 50) / 100 * 100);
                PadShape::rounded(short, radius)
            }
            "circle" | "oval" => PadShape::Oval,
            "custom" if item.child("options").and_then(|o| o.value("anchor")) != Some("rect") => {
                PadShape::Oval
            }
            _ => PadShape::Rect,
        };
        let layers: Vec<&str> = item
            .child("layers")
            .map(|l| l.items().iter().skip(1).filter_map(Sexpr::text).collect())
            .unwrap_or_default();
        let has = |rel: Rel, of: &str| {
            let side = if rel == Rel::Near { "F" } else { "B" };
            let on = layers.iter().filter_map(|l| l.split_once('.'));
            on.filter(|(_, what)| *what == of)
                .any(|(sides, _)| sides == side || matches!(sides, "*" | "F&B"))
        };
        let both = [Rel::Near, Rel::Far];
        let [near, far] = both.map(|rel| has(rel, "Cu"));
        let has_copper = near || far;
        let kind = match (item.arg(1), drill) {
            (Some("np_thru_hole"), Some(d)) => {
                let (w, h) = swapped((width, height));
                if has_copper && (w > d.size.0 || h > d.size.1) {
                    let pad = named(&number);
                    loss(
                        "footprint.npth_copper",
                        format!("{pad} is an unplated hole with a copper ring; the ring is dropped"),
                    );
                }
                PadKind::Hole(d)
            }
            (_, Some(d)) if has_copper => {
                if near != far {
                    let pad = named(&number);
                    loss(
                        "footprint.pad_side",
                        format!("{pad} has copper on one side of a plated hole; it gets it on both"),
                    );
                }
                PadKind::Plated(d)
            }
            _ if far && !near => PadKind::SmdFar,
            _ => PadKind::Smd,
        };
        let margin = |own: &str, all: &[&str]| {
            let of = item.child(own).and_then(|c| c.mm(0));
            of.or_else(|| all.iter().find_map(|head| node.child(head)?.mm(0)))
        };
        // A shape with a hole or in pieces is several pads of one number.
        let pieces = pieces.map_or_else(|| vec![None], |rings| rings.into_iter().map(Some).collect());
        for ring in pieces {
            let mut pad = Pad {
                number: number.clone(),
                signal: None,
                center: p(x, y),
                size: swapped((width, height)),
                shape,
                kind,
                mask: margin("solder_mask_margin", &["solder_mask_margin"]).unwrap_or(defaults.mask),
                paste: None,
                rotation: if ring.is_some() || quarter.is_none() {
                    rot
                } else {
                    Angle::ZERO
                },
                polygon: ring.map(|ring| {
                    let moved = |q: Point2| Point2::new(Nm(x.0 + q.x.0), Nm(q.y.0 - y.0));
                    ring.into_iter().map(moved).collect()
                }),
            };
            // Margins are for pads with copper; an opening alone is drawn as large as it is.
            let is_hole = matches!(kind, PadKind::Hole(_));
            let is_bare = !has_copper && !is_hole;
            let mut open = |pad: &Pad, kind, rel, by| {
                let shape = Shape::polygon(&grown(pad, by));
                areas.extend(shape.iter().flat_map(|s| Area::of(kind, rel, s)));
            };
            let by = if is_bare { Nm::ZERO } else { pad.mask };
            let masks = both.map(|rel| has(rel, "Mask"));
            let own = match kind {
                PadKind::Smd => [has_copper && masks[0], false],
                PadKind::SmdFar => [false, masks[1]],
                PadKind::Plated(_) => [masks[0] && masks[1]; 2],
                PadKind::Hole(_) => [false; 2],
            };
            for (i, rel) in both.into_iter().enumerate() {
                if masks[i] && !own[i] {
                    open(&pad, SideKind::Mask, rel, by);
                }
            }
            let paste = margin("solder_paste_margin", &["solder_paste_margin"]).unwrap_or(defaults.paste);
            let ratio = margin(
                "solder_paste_margin_ratio",
                &["solder_paste_margin_ratio", "solder_paste_ratio"],
            );
            let ratio = ratio.unwrap_or(Nm::ZERO);
            let reach = [pad.size.0, pad.size.1].map(|side| Nm(paste.0 + part(side, ratio).0));
            for (rel, of) in [(Rel::Near, PadKind::Smd), (Rel::Far, PadKind::SmdFar)] {
                if !has(rel, "Paste") {
                    continue;
                }
                if is_bare {
                    open(&pad, SideKind::Paste, rel, Nm::ZERO);
                } else if reach[0] == reach[1] && kind == of {
                    pad.paste = Some(reach[0]);
                } else {
                    // Each side by its own share: a pad of another size.
                    let mut other = pad.clone();
                    other.size = (
                        Nm(pad.size.0.0 + 2 * reach[0].0),
                        Nm(pad.size.1.0 + 2 * reach[1].0),
                    );
                    let by = if pad.polygon.is_some() { reach[0] } else { Nm::ZERO };
                    open(&other, SideKind::Paste, rel, by);
                }
            }
            if is_bare {
                continue;
            }
            if !own.contains(&true) && !is_hole {
                pad.mask = closed(&pad);
            }
            pads.push(pad);
        }
    }
    (pads, areas)
}
