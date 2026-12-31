//! What a DXF or SVG file shows, for whoever chooses a part of it, and what becomes of a picture ([`Query::Drawing`]).

use zap_base::num::{Angle, Nm, Point2};
use zap_geom::drawing::{Drawing, DrawingError, DrawingReader as _, Format, Pick, Size, Trace, TraceMode};
use zap_protocol::drawing::{DrawingLayer, DrawnLine};
use zap_protocol::{DrawingInfo, Query};

use crate::editor::codes;
use crate::editor::query::NoAnswer;
use crate::ops::text::decimal;

/// The most points of an answer: more cannot be told apart on a screen, and a message has an end.
const MAX_POINTS: usize = 200_000;

pub(super) const ONE_SOURCE: &str = "a drawing is a `path` in the project or `data`, one of the two";

fn refused(error: &DrawingError) -> NoAnswer {
    NoAnswer {
        code: codes::UNREADABLE,
        message: error.message(),
    }
}

fn size(unit: Option<i64>, fit: (Option<i64>, Option<i64>)) -> Result<Size, NoAnswer> {
    let bad = |message: &str| NoAnswer {
        code: codes::BAD_QUERY,
        message: message.to_owned(),
    };
    match (unit, fit) {
        (None, (None, None)) => Ok(Size::Own),
        (Some(unit), (None, None)) if unit > 0 => Ok(Size::Unit(unit as f64)),
        (None, (Some(w), Some(h))) if w > 0 && h > 0 => Ok(Size::Fit(Nm(w), Nm(h))),
        (None, (Some(_), None) | (None, Some(_))) => Err(bad("a box has a width and a height")),
        (Some(_), (Some(_), _) | (_, Some(_))) => Err(bad(
            "a drawing has the size of its unit or that of a box, one of the two",
        )),
        _ => Err(bad("a size is greater than zero")),
    }
}

/// How `query` wants a picture traced, with the defaults of `import_raster`.
fn tracing(query: &Query) -> Result<Trace, NoAnswer> {
    let bad = |message: &str| NoAnswer {
        code: codes::BAD_QUERY,
        message: message.to_owned(),
    };
    let Query::Drawing {
        width_nm,
        trace,
        threshold,
        invert,
        tolerance_nm,
        min_area_um2,
        pitch_nm,
        smallest_nm,
        angle,
        ..
    } = query
    else {
        return Err(bad("this asks for no drawing"));
    };
    let mode = match trace.as_deref() {
        None | Some("outline") => TraceMode::Outline,
        Some("centerline") => TraceMode::Centerline,
        Some("halftone") => TraceMode::Halftone {
            pitch: Nm(pitch_nm.ok_or_else(|| bad("a halftone needs `pitch_nm`"))?),
            smallest: Nm(smallest_nm.unwrap_or(160_000)),
            angle: Angle(angle.unwrap_or(45).rem_euclid(360) * 1_000_000),
        },
        Some(_) => return Err(bad("a picture is traced as outline, centerline or halftone")),
    };
    Ok(Trace {
        width: Nm(width_nm.ok_or_else(|| bad("a picture needs `width_nm`"))?),
        mode,
        threshold: threshold.unwrap_or(50) as f64 / 100.0,
        invert: invert.unwrap_or(false),
        tolerance: tolerance_nm.map(Nm),
        min_area: min_area_um2.unwrap_or(0) as f64 * 1e6,
    })
}

/// How many points still fit into the answer.
struct Room(usize);

impl Room {
    fn points(&mut self, of: &[Point2]) -> Option<Vec<(i64, i64)>> {
        self.0 = self.0.checked_sub(of.len())?;
        Some(of.iter().map(|p| (p.x.0, p.y.0)).collect())
    }
}

/// The part of the drawing in `bytes` that `query` picks.
pub(super) fn answer(bytes: &[u8], query: &Query) -> Result<DrawingInfo, NoAnswer> {
    let Query::Drawing {
        layer,
        block,
        unit_nm,
        fit_width_nm,
        fit_height_nm,
        ..
    } = query
    else {
        return Err(NoAnswer {
            code: codes::BAD_QUERY,
            message: "this asks for no drawing".to_owned(),
        });
    };
    let (drawing, pick) = if zap_io::raster::is_picture(bytes) {
        let how = tracing(query)?;
        (zap_io::drawing::Reader.trace(bytes, &how), Pick::default())
    } else {
        let pick = Pick {
            layer: layer.as_deref(),
            block: block.as_deref(),
            size: size(*unit_nm, (*fit_width_nm, *fit_height_nm))?,
        };
        (zap_io::drawing::Reader.read(bytes), pick)
    };
    let drawing = drawing.map_err(|e| refused(&e))?;
    let drawn = drawing.shape(&pick).map_err(|e| refused(&e))?;
    let format = match drawing.format {
        Format::Dxf => "dxf",
        Format::Svg => "svg",
        Format::Idx => "idx",
        Format::Png => "png",
        Format::Jpeg => "jpeg",
    };
    let layers = drawing.layers.iter().map(|l| DrawingLayer {
        name: l.name.clone(),
        label: l.label.clone(),
        shown: l.shown,
        group: l.group,
    });
    let unit = drawing.unit.unwrap_or(Drawing::DEFAULT_UNIT).round() as i64;
    let mut out = DrawingInfo {
        format: format.to_owned(),
        layers: layers.collect(),
        blocks: drawing.blocks.iter().map(|(name, _)| name.clone()).collect(),
        unit: decimal(unit, 1_000_000, 6, "mm"),
        unit_note: drawing.unit_note.clone(),
        notes: drawing.notes.iter().map(|n| n.text.clone()).collect(),
        not_closed: drawn.closed().err().map(|e| e.message()),
        ..DrawingInfo::default()
    };
    let mut room = Room(MAX_POINTS);
    let mut corners: Option<((i64, i64), (i64, i64))> = None;
    for curve in drawn.curves() {
        let points = curve.flatten().map_err(|e| refused(&e.into()))?;
        for (x, y) in points.iter().map(|p| (p.x.0, p.y.0)) {
            let (min, max) = corners.get_or_insert(((x, y), (x, y)));
            *min = (min.0.min(x), min.1.min(y));
            *max = (max.0.max(x), max.1.max(y));
        }
        match room.points(&points) {
            Some(points) => out.lines.push(DrawnLine {
                points,
                closed: curve.is_closed(),
            }),
            None => out.cut = true,
        }
    }
    (out.min, out.max) = corners.unwrap_or_default();
    match drawn.painted().and_then(|region| Ok(region.shape()?)) {
        Err(e) => out.not_painted = Some(e.message()),
        Ok(shape) => {
            for polygon in shape.polygons() {
                let rings = std::iter::once(polygon.outer()).chain(polygon.holes());
                match rings.map(|ring| room.points(ring.points())).collect() {
                    Some(rings) => out.painted.push(rings),
                    None => out.cut = true,
                }
            }
        }
    }
    Ok(out)
}
