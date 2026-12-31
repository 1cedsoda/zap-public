//! Text items as filled glyph outlines, tessellated like polygons: labels, designators and pin names are
//! drawn by the GPU at any rotation, mirrored or not, with no font system of the host involved. One
//! embedded face (IBM Plex Sans, OFL: `crates/ui/zap-ui/assets/fonts/IBMPlex-OFL.txt`) for every target,
//! no hinting, advances without kerning: the same text gives the same triangles everywhere. Next to the
//! outlines a text gets one quad per glyph from the coverage atlas (`atlas`), which small text is drawn from.

use std::sync::OnceLock;

use crate::render::atlas::{Atlas, Lookup};
use crate::{HAlign, Text, VAlign};
use lyon_tessellation::math::{Point, point};
use lyon_tessellation::path::Path;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// The UI's sans face; the same bytes `zap_ui::kit` gives GPUI, so canvas text matches the panels.
static FONT: &[u8] = include_bytes!("../../../../ui/zap-ui/assets/fonts/IBMPlexSans-Regular.ttf");

pub(crate) fn face() -> Option<&'static Face<'static>> {
    static FACE: OnceLock<Option<Face<'static>>> = OnceLock::new();
    FACE.get_or_init(|| Face::parse(FONT, 0).ok()).as_ref()
}

/// Distance between baselines of a multi-line text, in cap heights.
const LINE_PITCH: f64 = 1.6;

/// The metrics of the face in font units.
struct Metrics {
    cap: f64,
    descender: f64,
}

/// The face's cap height in font units.
pub(crate) fn cap_height(face: &Face) -> f64 {
    metrics(face).cap
}

fn metrics(face: &Face) -> Metrics {
    let em = f64::from(face.units_per_em().max(1));
    Metrics {
        cap: face.capital_height().map_or(em * 0.7, f64::from).max(1.0),
        descender: f64::from(face.descender()),
    }
}

fn glyph(face: &Face, c: char) -> GlyphId {
    face.glyph_index(c).unwrap_or(GlyphId(0))
}

/// The advance width of one line in font units.
fn line_width(face: &Face, line: &str) -> f64 {
    line.chars()
        .map(|c| f64::from(face.glyph_hor_advance(glyph(face, c)).unwrap_or(0)))
        .sum()
}

/// The width of the widest line and the height from the first cap line to the last descender of `text`, in
/// nanometres as drawn before rotation; `None` without a font.
pub fn text_extent_nm(text: &Text) -> Option<(i64, i64)> {
    let face = face()?;
    let m = metrics(face);
    let scale = text.height.0.saturating_abs() as f64 / m.cap;
    let width = text.text.lines().map(|l| line_width(face, l)).fold(0.0, f64::max) * scale;
    let lines = text.text.lines().count().max(1) as f64;
    let height = (m.cap * (1.0 + LINE_PITCH * (lines - 1.0)) - m.descender) * scale;
    Some((width.round() as i64, height.round() as i64))
}

/// The glyphs of `text` where they are drawn: aligned at the anchor, mirrored when the text is read from the
/// other side, then turned by its rotation. Empty when there is nothing to draw.
fn glyphs(face: &Face, text: &Text) -> Vec<(GlyphId, Transform)> {
    if text.height.0 == 0 || text.text.trim().is_empty() {
        return Vec::new();
    }
    let m = metrics(face);
    let scale = text.height.0.saturating_abs() as f64 / 1e6 / m.cap;
    let lines: Vec<&str> = text.text.lines().collect();
    let pitch = m.cap * LINE_PITCH;
    let block = pitch * lines.len().saturating_sub(1) as f64;
    // The first baseline's height above the anchor, in font units.
    let first = match text.v_align {
        VAlign::Top => -m.cap,
        VAlign::Middle => (block - m.cap) / 2.0,
        VAlign::Baseline => 0.0,
        VAlign::Bottom => block - m.descender,
    };
    let angle = text.rotation.to_radians_f64();
    let (sin, cos) = (zap_base::num::math::sin(angle), zap_base::num::math::cos(angle));
    let mirror = if text.mirrored { -1.0 } else { 1.0 };
    let slant = if text.italic { crate::SLANT } else { 0.0 };
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let width = line_width(face, line);
        let mut pen = match text.h_align {
            HAlign::Left => 0.0,
            HAlign::Center => -width / 2.0,
            HAlign::Right => -width,
        };
        for c in line.chars() {
            let id = glyph(face, c);
            out.push((
                id,
                Transform {
                    scale,
                    sin,
                    cos,
                    mirror,
                    slant,
                    dx: pen,
                    dy: first - pitch * i as f64,
                },
            ));
            pen += f64::from(face.glyph_hor_advance(id).unwrap_or(0));
        }
    }
    out
}

/// The outlines of `text` relative to its anchor, in mm. `None` when there is nothing to draw.
pub(crate) fn text_path(text: &Text) -> Option<Path> {
    let face = face()?;
    let mut builder = Path::builder();
    let mut drew = false;
    for (id, transform) in glyphs(face, text) {
        let mut sink = Sink {
            builder,
            open: false,
            transform,
            drew,
        };
        face.outline_glyph(id, &mut sink);
        sink.finish();
        (builder, drew) = (sink.builder, sink.drew);
    }
    drew.then(|| builder.build())
}

/// A corner of a glyph's quad: relative to the text's anchor in mm, and its texel in the atlas.
pub(crate) type Corner = ([f32; 2], [f32; 2]);

/// One quad per glyph of `text` with ink, corners in order around it; `None` when the atlas has no room for
/// one of them.
pub(crate) fn text_quads(text: &Text, atlas: &mut Atlas) -> Option<Vec<[Corner; 4]>> {
    let face = face()?;
    let cap = cap_height(face);
    let mut quads = Vec::new();
    for (id, transform) in glyphs(face, text) {
        let cell = match atlas.glyph(face, cap, id) {
            Lookup::Cell(cell) => cell,
            Lookup::Blank => continue,
            Lookup::Full => return None,
        };
        let ([l, b, r, t], [u0, v0, u1, v1]) = (cell.font, cell.texel);
        quads.push(
            [
                (l, b, [u0, v0]),
                (r, b, [u1, v0]),
                (r, t, [u1, v1]),
                (l, t, [u0, v1]),
            ]
            .map(|(x, y, texel)| (transform.apply(x, y).to_array(), texel)),
        );
    }
    Some(quads)
}
#[derive(Clone, Copy)]
struct Transform {
    scale: f64,
    sin: f64,
    cos: f64,
    mirror: f64,
    /// How far a point leans to the right for its height above the baseline.
    slant: f64,
    /// The glyph's origin in font units (pen position, baseline).
    dx: f64,
    dy: f64,
}

impl Transform {
    fn apply(&self, x: f32, y: f32) -> Point {
        let x = (f64::from(x) + self.slant * f64::from(y) + self.dx) * self.scale * self.mirror;
        let y = (f64::from(y) + self.dy) * self.scale;
        point(
            (x * self.cos - y * self.sin) as f32,
            (x * self.sin + y * self.cos) as f32,
        )
    }
}

struct Sink {
    builder: lyon_tessellation::path::path::Builder,
    open: bool,
    transform: Transform,
    drew: bool,
}

impl Sink {
    fn finish(&mut self) {
        if self.open {
            self.builder.end(true);
            self.open = false;
        }
    }
}

impl OutlineBuilder for Sink {
    fn move_to(&mut self, x: f32, y: f32) {
        self.finish();
        self.builder.begin(self.transform.apply(x, y));
        self.open = true;
        self.drew = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if self.open {
            self.builder.line_to(self.transform.apply(x, y));
        }
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        if self.open {
            let t = self.transform;
            self.builder.quadratic_bezier_to(t.apply(x1, y1), t.apply(x, y));
        }
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        if self.open {
            let t = self.transform;
            self.builder
                .cubic_bezier_to(t.apply(x1, y1), t.apply(x2, y2), t.apply(x, y));
        }
    }

    fn close(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests;
