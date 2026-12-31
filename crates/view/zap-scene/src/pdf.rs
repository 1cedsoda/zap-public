//! A scene as a one-page vector PDF, without a GPU or a font file: the 2D layers only, the page the
//! scene's 2D bounds plus a margin at 1:1 (millimeters on paper), text in the standard Helvetica font
//! (one of PDF's 14 base fonts, so nothing is embedded), WinAnsi encoded.
//!
//! The output is deterministic: no dates, no ids, objects in a fixed order, every coordinate the integer
//! nanometers in points with three decimals (arc points and text matrices are the only computed numbers,
//! through `zap_base::num::math`). Visible layers are drawn in draw order (`(z, id)`), items in push order.
//! What a print does not need is left out: the grid, cutouts (fade masks), hatching (drawn solid) and
//! gradients (drawn in the start color); transparency is blended onto white.

use std::fmt::Write;

use zap_base::num::{Angle, Nm, Point2, math};

use crate::{Cap, Fill, HAlign, Item, Scene, Shape, Text, VAlign};
use zap_base::color::Rgba;

#[cfg(test)]
mod tests;

/// How [`to_pdf_with`] writes a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PdfOptions {
    /// Space around the scene's bounds on the page.
    pub margin: Nm,
    /// Paint the scene's background color behind everything.
    pub background: bool,
}

impl Default for PdfOptions {
    fn default() -> PdfOptions {
        PdfOptions {
            margin: Nm(5_000_000),
            background: false,
        }
    }
}

/// [`to_pdf_with`] with the default options.
pub fn to_pdf(scene: &Scene) -> Vec<u8> {
    to_pdf_with(scene, &PdfOptions::default())
}

/// Helvetica's cap height and descender in thousandths of the font size (its AFM).
const CAP_HEIGHT: i64 = 718;
const DESCENDER: i64 = 207;

/// The advance widths of Helvetica for the characters 32 to 126, in thousandths of the font size.
const WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556,
    556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278,
    500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469,
    556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500,
    278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// `text` as WinAnsi bytes and its width in thousandths of the font size: ASCII as is, `±`, `µ`, `°` and
/// the other Latin-1 letters by their code, `Ω` spelled `Ohm`, anything else `?`.
fn encode(text: &str) -> (Vec<u8>, i64) {
    let mut bytes = Vec::new();
    for c in text.chars() {
        match c {
            ' '..='~' => bytes.push(c as u8),
            'Ω' => bytes.extend_from_slice(b"Ohm"),
            '\u{a0}'..='\u{ff}' => bytes.push(u32::from(c) as u8),
            _ => bytes.push(b'?'),
        }
    }
    let width = bytes
        .iter()
        .map(|b| match b {
            32..=126 => i64::from(WIDTHS[usize::from(b - 32)]),
            0xB1 | 0xD7 => 584,
            0xB0 => 400,
            _ => 556,
        })
        .sum();
    (bytes, width)
}

/// Thousandths of a point of `nm` nanometers (72 points to 25.4 mm), rounded half away from zero.
fn milli_pt(nm: i64) -> i64 {
    let n = i128::from(nm) * 9;
    let d = 3175_i128;
    let q = if n >= 0 { (n + d / 2) / d } else { (n - d / 2) / d };
    i64::try_from(q).unwrap_or(if n >= 0 { i64::MAX } else { i64::MIN })
}

/// A number in thousandths as a decimal (`12.5`, `-0.003`, `7`).
fn dec(milli: i64) -> String {
    let sign = if milli < 0 { "-" } else { "" };
    let a = milli.unsigned_abs();
    let (int, frac) = (a / 1000, a % 1000);
    if frac == 0 {
        format!("{sign}{int}")
    } else {
        format!("{sign}{int}.{}", format!("{frac:03}").trim_end_matches('0'))
    }
}

/// A float with four decimals at most, for the computed numbers (text matrices).
fn float(x: f64) -> String {
    let scaled = zap_base::num::round::round_f64_to_i64(x * 10_000.0).unwrap_or(0);
    let sign = if scaled < 0 { "-" } else { "" };
    let a = scaled.unsigned_abs();
    let (int, frac) = (a / 10_000, a % 10_000);
    if frac == 0 {
        format!("{sign}{int}")
    } else {
        format!("{sign}{int}.{}", format!("{frac:04}").trim_end_matches('0'))
    }
}

/// The page frame: board nanometers to page thousandths of a point.
#[derive(Clone, Copy)]
struct Page {
    x0: i64,
    y0: i64,
}

impl Page {
    fn x(&self, x: Nm) -> String {
        dec(milli_pt(x.0.saturating_sub(self.x0)))
    }
    fn y(&self, y: Nm) -> String {
        dec(milli_pt(y.0.saturating_sub(self.y0)))
    }
    fn point(&self, p: Point2) -> String {
        format!("{} {}", self.x(p.x), self.y(p.y))
    }
}

fn len(nm: Nm) -> String {
    dec(milli_pt(nm.0))
}

/// A color blended onto white by its alpha, as PDF's `r g b` in 0..1.
fn rgb(color: Rgba) -> String {
    let a = u32::from(color.a);
    let blend = |c: u8| (u32::from(c) * a + 255 * (255 - a) + 127) / 255;
    let part = |c: u32| dec(i64::from(c) * 1000 / 255);
    format!(
        "{} {} {}",
        part(blend(color.r)),
        part(blend(color.g)),
        part(blend(color.b))
    )
}

fn cap_code(cap: Cap) -> u8 {
    match cap {
        Cap::Butt => 0,
        Cap::Round => 1,
        Cap::Square => 2,
    }
}

/// A point on the circle of `radius` around `center` at `angle`, rounded to whole nanometers.
fn on_circle(center: Point2, radius: i64, angle: Angle) -> Point2 {
    let (s, c) = math::sin_cos(angle.to_radians_f64());
    let r = radius as f64;
    Point2::new(
        Nm(center
            .x
            .0
            .saturating_add(zap_base::num::round::round_f64_to_i64(r * c).unwrap_or(0))),
        Nm(center
            .y
            .0
            .saturating_add(zap_base::num::round::round_f64_to_i64(r * s).unwrap_or(0))),
    )
}

fn path(out: &mut String, page: &Page, points: &[Point2], closed: bool) {
    let mut iter = points.iter();
    let Some(first) = iter.next() else {
        return;
    };
    let _ = writeln!(out, "{} m", page.point(*first));
    for p in iter {
        let _ = writeln!(out, "{} l", page.point(*p));
    }
    if closed {
        out.push_str("h\n");
    }
}

/// A circle as four Bézier quarters (control points at 0.5523 of the radius).
fn circle_path(out: &mut String, page: &Page, center: Point2, radius: Nm) {
    let r = radius.0.saturating_abs();
    let k = (i128::from(r) * 5523 / 10_000) as i64;
    let (cx, cy) = (center.x.0, center.y.0);
    let p = |x: i64, y: i64| page.point(Point2::new(Nm(x), Nm(y)));
    let _ = writeln!(out, "{} m", p(cx + r, cy));
    let _ = writeln!(
        out,
        "{} {} {} c",
        p(cx + r, cy + k),
        p(cx + k, cy + r),
        p(cx, cy + r)
    );
    let _ = writeln!(
        out,
        "{} {} {} c",
        p(cx - k, cy + r),
        p(cx - r, cy + k),
        p(cx - r, cy)
    );
    let _ = writeln!(
        out,
        "{} {} {} c",
        p(cx - r, cy - k),
        p(cx - k, cy - r),
        p(cx, cy - r)
    );
    let _ = writeln!(
        out,
        "{} {} {} c",
        p(cx + k, cy - r),
        p(cx + r, cy - k),
        p(cx + r, cy)
    );
    out.push_str("h\n");
}

fn stroke_style(out: &mut String, width: Nm, cap: Cap, dash: Option<Nm>) {
    let _ = writeln!(out, "{} w {} J 1 j", len(width), cap_code(cap));
    match dash {
        Some(d) if d.0 > 0 => {
            let _ = writeln!(out, "[{} {}] 0 d", len(d), len(d));
        }
        _ => out.push_str("[] 0 d\n"),
    }
}

fn write_text(out: &mut String, page: &Page, text: &Text, color: Rgba) {
    if text.text.is_empty() || text.height.0 <= 0 {
        return;
    }
    let (bytes, width) = encode(&text.text);
    // Font size in nanometers: the cap height is 0.718 of it.
    let size = text.height.0.saturating_mul(1000) / CAP_HEIGHT;
    let w = width.saturating_mul(size) / 1000;
    let dx = match text.h_align {
        HAlign::Left => 0,
        HAlign::Center => -w / 2,
        HAlign::Right => -w,
    };
    let dy = match text.v_align {
        VAlign::Top => -text.height.0,
        VAlign::Middle => -text.height.0 / 2,
        VAlign::Baseline => 0,
        VAlign::Bottom => DESCENDER.saturating_mul(size) / 1000,
    };
    let (s, c) = math::sin_cos(text.rotation.to_radians_f64());
    let mirror = if text.mirrored { -1.0 } else { 1.0 };
    let slant = if text.italic { crate::SLANT } else { 0.0 };
    // The aligned start in text space, turned about the anchor.
    let (ox, oy) = (dx as f64 * mirror, dy as f64);
    let start = Point2::new(
        Nm(text.anchor.x.0 + zap_base::num::round::round_f64_to_i64(ox * c - oy * s).unwrap_or(0)),
        Nm(text.anchor.y.0 + zap_base::num::round::round_f64_to_i64(ox * s + oy * c).unwrap_or(0)),
    );
    let mut escaped = String::new();
    for b in bytes {
        match b {
            b'(' | b')' | b'\\' => {
                escaped.push('\\');
                escaped.push(char::from(b));
            }
            32..=126 => escaped.push(char::from(b)),
            _ => {
                let _ = write!(escaped, "\\{b:03o}");
            }
        }
    }
    let _ = writeln!(
        out,
        "BT {} rg /F1 {} Tf {} {} {} {} {} Tm ({escaped}) Tj ET",
        rgb(color),
        len(Nm(size)),
        float(c * mirror),
        float(s * mirror),
        float(slant * c * mirror - s),
        float(slant * s * mirror + c),
        page.point(start)
    );
}

fn write_item(out: &mut String, page: &Page, layer_color: Rgba, item: &Item) {
    if item.style.cutout.is_some() {
        return;
    }
    let color = item.style.color.unwrap_or(layer_color);
    match &item.shape {
        Shape::Polyline(line) => {
            if line.points.is_empty() {
                return;
            }
            let _ = writeln!(out, "{} RG", rgb(color));
            stroke_style(out, line.width, line.cap, item.style.dash);
            path(out, page, &line.points, line.closed);
            out.push_str("S\n");
        }
        Shape::Polygon(polygon) => {
            if polygon.outer.len() < 2 {
                return;
            }
            match item.style.fill {
                Fill::Solid => {
                    let _ = writeln!(out, "{} rg", rgb(color));
                    path(out, page, &polygon.outer, true);
                    for hole in &polygon.holes {
                        path(out, page, hole, true);
                    }
                    out.push_str("f*\n");
                }
                Fill::Outline { width } => {
                    let _ = writeln!(out, "{} RG", rgb(color));
                    stroke_style(out, width, Cap::Round, item.style.dash);
                    path(out, page, &polygon.outer, true);
                    for hole in &polygon.holes {
                        path(out, page, hole, true);
                    }
                    out.push_str("S\n");
                }
            }
        }
        Shape::Circle(circle) => match item.style.fill {
            Fill::Solid => {
                let _ = writeln!(out, "{} rg", rgb(color));
                circle_path(out, page, circle.center, circle.radius);
                out.push_str("f\n");
            }
            Fill::Outline { width } => {
                let _ = writeln!(out, "{} RG", rgb(color));
                stroke_style(out, width, Cap::Round, item.style.dash);
                circle_path(out, page, circle.center, circle.radius);
                out.push_str("S\n");
            }
        },
        Shape::Arc(arc) => {
            let r = arc.radius.0.saturating_abs();
            // At most 5 degrees a segment.
            let steps = (arc.sweep.0.unsigned_abs() / 5_000_000).clamp(1, 72) as i64;
            let points: Vec<Point2> = (0..=steps)
                .map(|i| on_circle(arc.center, r, Angle(arc.start.0 + arc.sweep.0 * i / steps)))
                .collect();
            let _ = writeln!(out, "{} RG", rgb(color));
            stroke_style(out, arc.width, arc.cap, item.style.dash);
            path(out, page, &points, false);
            out.push_str("S\n");
        }
        Shape::Text(text) => write_text(out, page, text, color),
    }
}

/// The bounds of what the page shows: the scene's own bounds for shapes, and each text's box from the
/// Helvetica widths it is set in (the scene's bounds allow a square of the text's length for any font).
fn page_bounds(scene: &Scene) -> Option<(Point2, Point2)> {
    let mut shapes = scene.clone();
    let mut corners = Vec::new();
    for layer in shapes.layers.values_mut() {
        if !layer.visible {
            continue;
        }
        layer.items.retain(|item| match &item.shape {
            Shape::Text(text) => {
                corners.extend(text_corners(text));
                false
            }
            _ => true,
        });
    }
    let mut out = shapes.bounds_2d();
    for p in corners {
        out = Some(match out {
            None => (p, p),
            Some((lo, hi)) => (
                Point2::new(lo.x.min(p.x), lo.y.min(p.y)),
                Point2::new(hi.x.max(p.x), hi.y.max(p.y)),
            ),
        });
    }
    out
}

/// The corners of `text`'s box as [`write_text`] sets it: advance width by cap height plus descender.
fn text_corners(text: &Text) -> Vec<Point2> {
    if text.text.is_empty() || text.height.0 <= 0 {
        return Vec::new();
    }
    let (_, width) = encode(&text.text);
    let size = text.height.0.saturating_mul(1000) / CAP_HEIGHT;
    let w = width.saturating_mul(size) / 1000;
    let x0 = match text.h_align {
        HAlign::Left => 0,
        HAlign::Center => -w / 2,
        HAlign::Right => -w,
    };
    let y0 = match text.v_align {
        VAlign::Top => -text.height.0,
        VAlign::Middle => -text.height.0 / 2,
        VAlign::Baseline => 0,
        VAlign::Bottom => DESCENDER.saturating_mul(size) / 1000,
    };
    let descender = DESCENDER.saturating_mul(size) / 1000;
    let (s, c) = math::sin_cos(text.rotation.to_radians_f64());
    let mirror = if text.mirrored { -1.0 } else { 1.0 };
    [
        (x0, y0 - descender),
        (x0 + w, y0 - descender),
        (x0 + w, y0 + text.height.0),
        (x0, y0 + text.height.0),
    ]
    .into_iter()
    .map(|(x, y)| {
        let (ox, oy) = (x as f64 * mirror, y as f64);
        Point2::new(
            Nm(text.anchor.x.0 + zap_base::num::round::round_f64_to_i64(ox * c - oy * s).unwrap_or(0)),
            Nm(text.anchor.y.0 + zap_base::num::round::round_f64_to_i64(ox * s + oy * c).unwrap_or(0)),
        )
    })
    .collect()
}

/// The 2D layers of `scene` as a PDF document. An empty scene gets a page of the margin around the
/// origin.
pub fn to_pdf_with(scene: &Scene, options: &PdfOptions) -> Vec<u8> {
    let m = options.margin.0.saturating_abs();
    let (lo, hi) = page_bounds(scene).unwrap_or((Point2::ORIGIN, Point2::ORIGIN));
    let page = Page {
        x0: lo.x.0.saturating_sub(m),
        y0: lo.y.0.saturating_sub(m),
    };
    let w = hi.x.0.saturating_add(m).saturating_sub(page.x0);
    let h = hi.y.0.saturating_add(m).saturating_sub(page.y0);

    let mut content = String::new();
    if options.background {
        let _ = writeln!(
            content,
            "{} rg 0 0 {} {} re f",
            rgb(scene.background),
            len(Nm(w)),
            len(Nm(h))
        );
    }
    for (_, layer) in scene.draw_order() {
        if !layer.visible {
            continue;
        }
        for item in &layer.items {
            write_item(&mut content, &page, layer.color, item);
        }
    }

    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
            len(Nm(w)),
            len(Nm(h))
        ),
        format!("<< /Length {} >>\nstream\n{content}endstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_owned(),
    ];
    let mut pdf = String::from("%PDF-1.4\n%\u{e2}\u{e3}\u{cf}\u{d3}\n");
    let mut offsets = Vec::with_capacity(objects.len());
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        let _ = write!(pdf, "{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let xref = pdf.len();
    let _ = write!(pdf, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        let _ = writeln!(pdf, "{offset:010} 00000 n ");
    }
    let _ = write!(
        pdf,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
        objects.len() + 1
    );
    pdf.into_bytes()
}
