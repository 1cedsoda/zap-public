//! The drawings of a KiCad footprint: silkscreen, fab drawing, courtyard, and shapes on the mask and the stencil.

use zap_base::num::{Nm, Point2};
use zap_geom::footprint::{Area, Line};
use zap_geom::layers::{Rel, SideKind};
use zap_geom::poly::{Shape, StrokeStyle, stroke, stroke_closed};

use super::pads::Loss;
use super::zpt;
use crate::kicad::geom;
use crate::kicad::sch::Pt;
use crate::kicad::sexpr::Sexpr;

/// How far chords may lie from their arc.
const ARC: i64 = 5_000;

#[derive(Debug, Default)]
pub(super) struct Drawings {
    pub silk: Vec<Line>,
    pub fab: Vec<Line>,
    pub areas: Vec<Area>,
    /// The lines of the courtyard, in KiCad's frame.
    pub court: Vec<Vec<Pt>>,
}

pub(super) fn width(item: &Sexpr) -> Option<Nm> {
    let stroke = item.child("stroke").and_then(|s| s.child("width"));
    stroke.or_else(|| item.child("width")).and_then(|w| w.mm(0))
}

/// What a drawing says about its fill, if anything.
pub(super) fn is_filled(item: &Sexpr) -> Option<bool> {
    let fill = item.child("fill")?;
    let word = fill.arg(0).or_else(|| fill.value("type"))?;
    Some(matches!(word, "yes" | "solid"))
}

/// The outline of a drawing in KiCad coordinates, and whether it is closed.
pub(super) fn points(kind: &str, item: &Sexpr) -> Option<(Vec<Pt>, bool)> {
    let pt = |h: &str| item.point(h).map(|(x, y)| Pt::new(x, y));
    let corners = || -> Option<Vec<Pt>> {
        let all = item.child("pts")?.children("xy");
        all.map(|q| Some(Pt::new(q.mm(0)?, q.mm(1)?))).collect()
    };
    Some(match kind {
        "line" => (vec![pt("start")?, pt("end")?], false),
        "rect" => {
            let (a, c) = (pt("start")?, pt("end")?);
            (vec![a, Pt { x: c.x, y: a.y }, c, Pt { x: a.x, y: c.y }], true)
        }
        "poly" => {
            let mut ring = Vec::new();
            for step in item.child("pts")?.items().iter().skip(1) {
                match step.head() {
                    Some("xy") => ring.push(Pt::new(step.mm(0)?, step.mm(1)?)),
                    Some("arc") => {
                        let at = |head| step.point(head).map(|(x, y)| Pt::new(x, y));
                        let from = at("start")?;
                        ring.push(from);
                        ring.extend(geom::arc(from, at("mid")?, at("end")?, ARC));
                    }
                    _ => return None,
                }
            }
            (ring, true)
        }
        "circle" => (geom::circle(pt("center")?, pt("end")?, ARC), true),
        "arc" => {
            let start = pt("start")?;
            let mut pts = vec![start];
            pts.extend(geom::arc(start, pt("mid")?, pt("end")?, ARC));
            (pts, false)
        }
        "curve" => (geom::bezier(corners()?.try_into().ok()?), false),
        _ => return None,
    })
}

/// The areas of a drawing that is no line of the part's own silkscreen: its inside and its stroke.
fn areas((points, closed): (&[Point2], bool), width: Nm, filled: bool) -> Vec<Shape> {
    let inside = (filled && closed).then(|| Shape::polygon(points).ok()).flatten();
    let line = || {
        let style = StrokeStyle::track(width);
        match closed {
            true => stroke_closed(points, style, Nm(ARC)).ok(),
            false => stroke(points, style, Nm(ARC)).ok(),
        }
    };
    let line = (width > Nm::ZERO).then(line).flatten();
    match (inside, line) {
        (Some(inside), Some(line)) => vec![inside.union(&line)],
        (inside, line) => inside.or(line).into_iter().collect(),
    }
}

pub(super) fn read(node: &Sexpr, loss: Loss<'_>) -> Drawings {
    let mut out = Drawings::default();
    for item in node.items().iter().skip(1) {
        let layer = item.value("layer").unwrap_or("");
        let head = item.head().unwrap_or("");
        if head == "zone" {
            loss(
                "footprint.zone",
                "it has an area to keep free or to fill; that is left out".to_owned(),
            );
        }
        let Some(kind) = head.strip_prefix("fp_") else {
            continue;
        };
        let (side, on) = layer.split_once('.').unwrap_or(("", layer));
        let rel = if side == "B" { Rel::Far } else { Rel::Near };
        if kind.starts_with("text") {
            let is_own = matches!(item.arg(0), Some("reference" | "value"));
            let is_filled_in = item
                .items()
                .iter()
                .filter_map(Sexpr::text)
                .any(|t| t.starts_with("${"));
            if matches!(on, "SilkS" | "Silkscreen") && !is_own && !is_filled_in && !item.flag("hide") {
                loss(
                    "footprint.text",
                    "a text on its silkscreen is left out".to_owned(),
                );
            }
            continue;
        }
        let kind_of = match on {
            "SilkS" | "Silkscreen" => Some(SideKind::Silk),
            "Mask" => Some(SideKind::Mask),
            "Paste" => Some(SideKind::Paste),
            _ => None,
        };
        let is_drawn = kind_of.is_some() || matches!(on, "CrtYd" | "Courtyard" | "Fab" | "Cu");
        if !is_drawn {
            if layer == "Edge.Cuts" {
                loss(
                    "footprint.edge",
                    "it draws an edge of the board; that is left out".to_owned(),
                );
            }
            continue;
        }
        let Some((points, closed)) = points(kind, item) else {
            loss("footprint.drawing", format!("a `{head}` on {layer} is left out"));
            continue;
        };
        let width = width(item).unwrap_or(Nm(120_000));
        if on == "Cu" {
            loss(
                "footprint.copper",
                format!("it draws copper on {layer}; that is left out"),
            );
            continue;
        }
        if matches!(on, "CrtYd" | "Courtyard") {
            if rel == Rel::Near {
                let mut points = points;
                points.extend(points.first().copied().filter(|_| closed));
                out.court.push(points);
            }
            continue;
        }
        let mut points: Vec<Point2> = points.into_iter().map(zpt).collect();
        points.dedup();
        if closed && points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        if let ([dot], true) = (&points[..], width > Nm::ZERO) {
            // A line without a length is a dot of its pen.
            let dot = Shape::circle(*dot, Nm(width.0 / 2), Nm(ARC));
            let of = |kind| dot.iter().flat_map(move |s| Area::of(kind, rel, s));
            out.areas.extend(kind_of.into_iter().flat_map(of));
            continue;
        }
        let filled = is_filled(item).unwrap_or(kind == "poly");
        match (kind_of, rel) {
            (Some(SideKind::Silk), Rel::Near) => {
                if filled && closed {
                    let inside = Shape::polygon(&points);
                    out.areas
                        .extend(inside.iter().flat_map(|s| Area::of(SideKind::Silk, rel, s)));
                }
                if width > Nm::ZERO {
                    out.silk.push(Line {
                        points,
                        width,
                        closed,
                    });
                }
            }
            (Some(kind), _) => {
                let shapes = areas((&points, closed), width, filled);
                out.areas
                    .extend(shapes.iter().flat_map(|s| Area::of(kind, rel, s)));
            }
            (None, Rel::Near) => out.fab.push(Line {
                points,
                width,
                closed,
            }),
            (None, Rel::Far) => {}
        }
    }
    out
}
