//! A scene as SVG text, without a GPU: the 2D layers only (meshes and bodies are 3D and left out).
//!
//! The output is deterministic: layers in draw order (`(z, id)`), items in push order, every number an
//! exact decimal of millimeters from the integer nanometers (arc end points are the only computed
//! coordinates, rounded to whole nanometers). The scene's y axis points up; SVG's points down, so every y
//! is negated and the `viewBox` is the scene's 2D bounds plus a margin, flipped. One `<g>` per layer
//! (`id="layer-<id>"`, `data-name`, `data-role`); invisible layers are kept with `display="none"`.
//! Items with a picking id carry it as `data-pick` (16 hex digits), and with [`to_svg_sourced`] what they
//! are made by: the design path as `data-zap-path` and the place of the statement as `data-zap-src`.

use std::fmt::Write;

use zap_base::num::{Angle, Nm, Point2, math};

use crate::{Cap, Fill, HAlign, Item, Layer, LayerId, LayerRole, Scene, Shape, SourceId, Text, VAlign};
use zap_base::color::Rgba;

/// How [`to_svg_with`] writes a scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvgOptions {
    /// Space around the scene's bounds in the `viewBox`.
    pub margin: Nm,
    /// Paint the scene's background color behind everything.
    pub background: bool,
    /// The `viewBox` shows this box, corners `(min, max)`, instead of the scene's bounds: drawings of one board that
    /// lie on top of each other.
    pub frame: Option<(Point2, Point2)>,
}

impl SvgOptions {
    /// The upper left corner, width and height of the `viewBox` in nanometers, y down.
    pub fn view_box(&self, scene: &Scene) -> [i64; 4] {
        let m = self.margin.0.saturating_abs();
        let (lo, hi) = self
            .frame
            .or_else(|| scene.bounds_2d())
            .unwrap_or((Point2::ORIGIN, Point2::ORIGIN));
        let x0 = lo.x.0.saturating_sub(m);
        let y0 = hi.y.0.saturating_add(m).saturating_neg();
        let w = hi.x.0.saturating_add(m).saturating_sub(x0);
        let h = hi.y.0.saturating_sub(lo.y.0).saturating_add(m.saturating_mul(2));
        [x0, y0, w, h]
    }
}

impl Default for SvgOptions {
    fn default() -> SvgOptions {
        SvgOptions {
            margin: Nm(1_000_000),
            background: true,
            frame: None,
        }
    }
}

/// [`to_svg_with`] with the default options.
pub fn to_svg(scene: &Scene) -> String {
    to_svg_with(scene, &SvgOptions::default())
}

/// Where an item of a drawing comes from, as its attributes say it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SvgSource {
    /// The design path or net name.
    pub path: String,
    /// `src/main.zap:41:3`.
    pub src: String,
}

/// Finds what a [`SourceId`] of the scene stands for.
type Sources<'a> = &'a dyn Fn(SourceId) -> Option<SvgSource>;

/// The 2D layers of `scene` as a standalone SVG document, in millimeters. An empty scene gets a
/// `viewBox` of the margin around the origin.
pub fn to_svg_with(scene: &Scene, options: &SvgOptions) -> String {
    to_svg_sourced(scene, options, &|_| None)
}

/// [`to_svg_with`], each item with what `sources` says of its [`Item::source`].
pub fn to_svg_sourced(scene: &Scene, options: &SvgOptions, sources: Sources<'_>) -> String {
    let [x0, y0, w, h] = options.view_box(scene);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\" width=\"{}mm\" height=\"{}mm\">",
        mm(x0),
        mm(y0),
        mm(w),
        mm(h),
        mm(w),
        mm(h)
    );
    if options.background {
        let _ = writeln!(
            out,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" {}/>",
            mm(x0),
            mm(y0),
            mm(w),
            mm(h),
            paint("fill", scene.background)
        );
    }
    if let Some(grid) = &scene.grid {
        write_grid(&mut out, grid, (x0, y0, w, h));
    }
    // The font attributes of every text element.
    let mut fonts = format!("font-family=\"{}\"", font_family(&scene.fonts));
    if let Some(weight) = scene.font_weight {
        let _ = write!(fonts, " font-weight=\"{weight}\"");
    }
    let mut gradients = 0usize;
    // Cutouts fade out everything drawn before them (never the grid, which is not a layer): each layer
    // gets a mask of the cutouts of the layers drawn after it.
    let order = scene.draw_order();
    let view = (x0, y0, w, h);
    // What a cutout fades shows the background, not the grid: every item that can be faded lies on an
    // opaque copy of itself in the background color, drawn over the grid and below all layers.
    let faded = |k: usize| {
        order[k + 1..]
            .iter()
            .any(|(_, above)| above.items.iter().any(|item| item.style.cutout.is_some()))
    };
    if (0..order.len()).any(faded) {
        out.push_str("<g data-name=\"underlay\">\n");
        for (k, (_, layer)) in order.iter().enumerate() {
            if !layer.visible || !faded(k) {
                continue;
            }
            for item in layer.items.iter().filter(|item| item.style.cutout.is_none()) {
                let mut under = item.clone();
                under.style.color = Some(scene.background);
                under.style.hatch = None;
                under.style.fade_to = None;
                under.pick = None;
                under.source = None;
                write_item(
                    &mut out,
                    scene.background,
                    &under,
                    &fonts,
                    &mut gradients,
                    sources,
                );
            }
        }
        out.push_str("</g>\n");
    }
    for (k, (id, layer)) in order.iter().enumerate() {
        let cuts: Vec<(Rgba, &Item)> = order[k + 1..]
            .iter()
            .flat_map(|(_, above)| above.items.iter().map(|item| (above.color, item)))
            .filter(|(_, item)| item.style.cutout.is_some())
            .collect();
        let mask = (!cuts.is_empty()).then(|| {
            let name = format!("cut-{}", id.0);
            write_mask(&mut out, &name, &cuts, view, &fonts);
            name
        });
        write_layer(
            &mut out,
            *id,
            layer,
            &fonts,
            &mut gradients,
            mask.as_deref(),
            sources,
        );
    }
    out.push_str("</svg>\n");
    out
}

fn write_layer(
    out: &mut String,
    id: LayerId,
    layer: &Layer,
    fonts: &str,
    gradients: &mut usize,
    mask: Option<&str>,
    sources: Sources<'_>,
) {
    let _ = write!(
        out,
        "<g id=\"layer-{}\" data-name=\"{}\" data-role=\"{}\" data-z=\"{}\"",
        id.0,
        escape(&layer.name),
        escape(&role_name(&layer.role)),
        layer.z
    );
    if !layer.visible {
        out.push_str(" display=\"none\"");
    }
    if let Some(mask) = mask {
        let _ = write!(out, " mask=\"url(#{mask})\"");
    }
    out.push_str(">\n");
    for item in layer.items.iter().filter(|item| item.style.cutout.is_none()) {
        write_item(out, layer.color, item, fonts, gradients, sources);
    }
    out.push_str("</g>\n");
}

/// A mask over the `viewBox` that is opaque except where `cuts` fade it, each blurred by its radius.
fn write_mask(out: &mut String, name: &str, cuts: &[(Rgba, &Item)], view: (i64, i64, i64, i64), fonts: &str) {
    let radii: std::collections::BTreeSet<i64> = cuts
        .iter()
        .filter_map(|(_, item)| item.style.cutout.map(|r| r.0.saturating_abs()))
        .collect();
    let _ = write!(out, "<defs>");
    for r in &radii {
        let _ = write!(
            out,
            "<filter id=\"{name}-blur-{r}\" filterUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"><feGaussianBlur stdDeviation=\"{}\"/></filter>",
            mm(view.0),
            mm(view.1),
            mm(view.2),
            mm(view.3),
            mm(*r)
        );
    }
    let _ = write!(
        out,
        "<mask id=\"{name}\" maskUnits=\"userSpaceOnUse\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"><rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"white\"/>",
        mm(view.0),
        mm(view.1),
        mm(view.2),
        mm(view.3),
        mm(view.0),
        mm(view.1),
        mm(view.2),
        mm(view.3)
    );
    // One blur for everything of a radius: a blur is as large as the drawing, and a renderer that makes one for every
    // label takes minutes.
    for r in &radii {
        let _ = writeln!(out, "<g filter=\"url(#{name}-blur-{r})\">");
        let own = |item: &Item| item.style.cutout.is_some_and(|c| c.0.saturating_abs() == *r);
        for (layer_color, item) in cuts.iter().filter(|(_, item)| own(item)) {
            write_cut(out, *layer_color, item, fonts);
        }
        out.push_str("</g>\n");
    }
    let _ = writeln!(out, "</mask></defs>");
}

/// What `item` takes out of the layers below, in black on the white of the mask.
fn write_cut(out: &mut String, layer_color: Rgba, item: &Item, fonts: &str) {
    let color = item.style.color.unwrap_or(layer_color);
    let strength = decimal(i64::from(color.a) * 1000 / 255, 1000, 3);
    let _ = match &item.shape {
        Shape::Polyline(line) => writeln!(
            out,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"black\" stroke-opacity=\"{strength}\" stroke-width=\"{}\" stroke-linecap=\"{}\" stroke-linejoin=\"round\"/>",
            points(&line.points),
            mm(line.width.0),
            cap(line.cap)
        ),
        Shape::Polygon(polygon) => writeln!(
            out,
            "<path d=\"{}\" fill=\"black\" fill-opacity=\"{strength}\"/>",
            ring(&polygon.outer)
        ),
        Shape::Circle(circle) => writeln!(
            out,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"black\" fill-opacity=\"{strength}\"/>",
            mm(circle.center.x.0),
            mm(circle.center.y.0.saturating_neg()),
            mm(circle.radius.0.saturating_abs())
        ),
        // Text cuts out its own glyphs with a rim a quarter of its height wide.
        Shape::Text(text) => {
            let mut glyphs = String::new();
            let _ = write_text(&mut glyphs, Rgba::BLACK.with_alpha(color.a), text, "", fonts);
            let rim = format!(
                "<text stroke=\"black\" stroke-opacity=\"{strength}\" stroke-width=\"{}\" stroke-linejoin=\"round\" ",
                mm(text.height.0.saturating_abs() / 2)
            );
            write!(out, "{}", glyphs.replacen("<text ", &rim, 1))
        }
        Shape::Arc(_) => Ok(()),
    };
}

fn role_name(role: &LayerRole) -> String {
    match role {
        LayerRole::Custom(name) => name.clone(),
        other => format!("{other:?}"),
    }
}

fn write_item(
    out: &mut String,
    layer_color: Rgba,
    item: &Item,
    fonts: &str,
    gradients: &mut usize,
    sources: Sources<'_>,
) {
    let color = item.style.color.unwrap_or(layer_color);
    // A stroke that fades gets its gradient written just before it, from its first to its last point.
    let ends = match &item.shape {
        Shape::Polyline(line) => line.points.first().zip(line.points.last()).map(|(a, b)| (*a, *b)),
        Shape::Arc(arc) => {
            let r = arc.radius.0.saturating_abs();
            Some((
                on_circle(arc.center, r, arc.start),
                on_circle(arc.center, r, Angle(arc.start.0.saturating_add(arc.sweep.0))),
            ))
        }
        Shape::Polygon(_) | Shape::Circle(_) | Shape::Text(_) => None,
    };
    let stroke = match (item.style.fade_to, ends) {
        (Some(to), Some((a, b))) => {
            *gradients += 1;
            let id = format!("fade-{}", *gradients);
            let _ = writeln!(
                out,
                "<linearGradient id=\"{id}\" gradientUnits=\"userSpaceOnUse\" x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"><stop offset=\"0\" {}/><stop offset=\"1\" {}/></linearGradient>",
                mm(a.x.0),
                mm(a.y.0.saturating_neg()),
                mm(b.x.0),
                mm(b.y.0.saturating_neg()),
                paint("stop-color", color),
                paint("stop-color", to)
            );
            format!("stroke=\"url(#{id})\"")
        }
        _ => paint("stroke", color),
    };
    // A hatched stroke or area gets its stripe pattern written just before it.
    let mut hatch_url = None;
    let stroke = match item.style.hatch {
        Some((other, stripe)) => {
            *gradients += 1;
            let id = format!("hatch-{}", *gradients);
            let s = stripe.0.saturating_abs().max(1);
            let _ = writeln!(
                out,
                "<pattern id=\"{id}\" patternUnits=\"userSpaceOnUse\" width=\"{w}\" height=\"{w}\" patternTransform=\"rotate(45)\"><rect width=\"{s}\" height=\"{w}\" {}/><rect x=\"{s}\" width=\"{s}\" height=\"{w}\" {}/></pattern>",
                paint("fill", color),
                paint("fill", other),
                w = mm(2 * s),
                s = mm(s)
            );
            hatch_url = Some(format!("url(#{id})"));
            format!("stroke=\"url(#{id})\"")
        }
        None => stroke,
    };
    let stroke = match item.style.dash {
        Some(dash) => format!(
            "{stroke} stroke-dasharray=\"{d} {d}\"",
            d = mm(dash.0.saturating_abs())
        ),
        None => stroke,
    };
    let mut pick = item
        .pick
        .map(|p| format!(" data-pick=\"{:016x}\"", p.0))
        .unwrap_or_default();
    if let Some(source) = item.source.and_then(sources) {
        let _ = write!(
            pick,
            " data-zap-path=\"{}\" data-zap-src=\"{}\"",
            escape(&source.path),
            escape(&source.src)
        );
    }
    let _ = match &item.shape {
        Shape::Polyline(line) => {
            let tag = if line.closed { "polygon" } else { "polyline" };
            writeln!(
                out,
                "<{tag} points=\"{}\" fill=\"none\" {} stroke-width=\"{}\" stroke-linecap=\"{}\" stroke-linejoin=\"round\"{pick}/>",
                points(&line.points),
                stroke,
                mm(line.width.0),
                cap(line.cap)
            )
        }
        Shape::Polygon(polygon) => {
            let mut d = ring(&polygon.outer);
            for hole in &polygon.holes {
                d.push(' ');
                d.push_str(&ring(hole));
            }
            let area = match (item.style.fill, item.style.hatch) {
                (Fill::Outline { width }, Some(_)) => format!(
                    "fill=\"none\" {stroke} stroke-width=\"{}\" stroke-linejoin=\"round\"",
                    mm(width.0)
                ),
                (Fill::Solid, Some(_)) => match &hatch_url {
                    Some(url) => format!("fill=\"{url}\""),
                    None => area(item.style.fill, color),
                },
                _ => area(item.style.fill, color),
            };
            writeln!(
                out,
                "<path d=\"{d}\" fill-rule=\"evenodd\" {area}{}{pick}/>",
                dash_attr(item.style)
            )
        }
        Shape::Circle(circle) => writeln!(
            out,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" {}{pick}/>",
            mm(circle.center.x.0),
            mm(circle.center.y.0.saturating_neg()),
            mm(circle.radius.0.saturating_abs()),
            area(item.style.fill, color)
        ),
        Shape::Arc(arc) => {
            let r = arc.radius.0.saturating_abs();
            let sweep = arc.sweep.0;
            let d = if sweep.unsigned_abs() >= Angle::FULL_TURN.0.unsigned_abs() {
                // A full turn: two half arcs, since one SVG arc cannot end where it starts.
                let a = on_circle(arc.center, r, arc.start);
                let b = on_circle(
                    arc.center,
                    r,
                    Angle(arc.start.0.saturating_add(Angle::FULL_TURN.0 / 2)),
                );
                format!(
                    "M {} A {r} {r} 0 1 0 {} A {r} {r} 0 1 0 {}",
                    point(a),
                    point(b),
                    point(a),
                    r = mm(r)
                )
            } else {
                let a = on_circle(arc.center, r, arc.start);
                let b = on_circle(arc.center, r, Angle(arc.start.0.saturating_add(sweep)));
                let large = u8::from(sweep.unsigned_abs() > (Angle::FULL_TURN.0 / 2).unsigned_abs());
                // Counterclockwise in the scene is counterclockwise on screen, which is SVG's sweep flag 0
                // once y points down.
                let flag = u8::from(sweep < 0);
                format!(
                    "M {} A {r} {r} 0 {large} {flag} {}",
                    point(a),
                    point(b),
                    r = mm(r)
                )
            };
            writeln!(
                out,
                "<path d=\"{d}\" fill=\"none\" {} stroke-width=\"{}\" stroke-linecap=\"{}\"{pick}/>",
                stroke,
                mm(arc.width.0),
                cap(arc.cap)
            )
        }
        Shape::Text(text) => write_text(out, color, text, &pick, fonts),
    };
}

fn write_text(out: &mut String, color: Rgba, text: &Text, pick: &str, fonts: &str) -> std::fmt::Result {
    let anchor = match text.h_align {
        HAlign::Left => "start",
        HAlign::Center => "middle",
        HAlign::Right => "end",
    };
    let baseline = match text.v_align {
        VAlign::Top => "hanging",
        VAlign::Middle => "central",
        VAlign::Baseline => "alphabetic",
        VAlign::Bottom => "text-after-edge",
    };
    // SVG rotates clockwise on screen; the scene's rotation is counterclockwise.
    let mut transform = format!(
        "translate({} {}) rotate({})",
        mm(text.anchor.x.0),
        mm(text.anchor.y.0.saturating_neg()),
        degrees(Angle(text.rotation.0.saturating_neg()))
    );
    if text.mirrored {
        transform.push_str(" scale(-1 1)");
    }
    let style = if text.italic { " font-style=\"italic\"" } else { "" };
    writeln!(
        out,
        "<text transform=\"{transform}\" font-size=\"{}\" {fonts}{style} text-anchor=\"{anchor}\" dominant-baseline=\"{baseline}\" {}{pick}>{}</text>",
        mm(text.height.0.saturating_abs()),
        paint("fill", color),
        escape(&text.text)
    )
}

/// The `font-family` value: the scene's fonts quoted, then the generic family the first one suggests.
fn font_family(fonts: &[String]) -> String {
    let mut list: Vec<String> = fonts
        .iter()
        .map(|f| format!("'{}'", escape(f).replace('\'', "")))
        .collect();
    let mono = fonts
        .first()
        .is_some_and(|f| f.to_ascii_lowercase().contains("mono") || f.to_ascii_lowercase().contains("code"));
    list.push(if mono { "monospace" } else { "sans-serif" }.to_owned());
    list.join(", ")
}

/// The grid over the `viewBox` `(x, y, w, h)`, as a pattern anchored at the grid's origin.
fn write_grid(out: &mut String, grid: &crate::Grid, view: (i64, i64, i64, i64)) {
    let p = grid.pitch.0.saturating_abs().max(1);
    let width = grid.width.0.saturating_abs();
    let tile = if grid.dots {
        // A dot on each corner of the tile: the tile clips each to a quarter, and the four quarters of
        // neighbouring tiles make up the whole dot.
        [(0, 0), (p, 0), (0, p), (p, p)]
            .iter()
            .map(|&(x, y)| {
                format!(
                    "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" {}/>",
                    mm(x),
                    mm(y),
                    mm(width),
                    paint("fill", grid.color)
                )
            })
            .collect::<String>()
    } else {
        format!(
            "<path d=\"M 0 0 H {p} M 0 0 V {p}\" fill=\"none\" {} stroke-width=\"{}\"/>",
            paint("stroke", grid.color),
            mm(width.saturating_mul(2)),
            p = mm(p)
        )
    };
    let _ = writeln!(
        out,
        "<defs><pattern id=\"grid\" x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" patternUnits=\"userSpaceOnUse\">{tile}</pattern></defs>",
        mm(grid.origin.x.0),
        mm(grid.origin.y.0.saturating_neg()),
        mm(p),
        mm(p),
    );
    let _ = writeln!(
        out,
        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"url(#grid)\"/>",
        mm(view.0),
        mm(view.1),
        mm(view.2),
        mm(view.3)
    );
}

/// ` stroke-dasharray=".."` for a dashed outline, else nothing.
fn dash_attr(style: crate::Style) -> String {
    match (style.fill, style.dash) {
        (Fill::Outline { .. }, Some(dash)) => {
            format!(" stroke-dasharray=\"{d} {d}\"", d = mm(dash.0.saturating_abs()))
        }
        _ => String::new(),
    }
}

fn area(fill: Fill, color: Rgba) -> String {
    match fill {
        Fill::Solid => paint("fill", color),
        Fill::Outline { width } => format!(
            "fill=\"none\" {} stroke-width=\"{}\" stroke-linejoin=\"round\"",
            paint("stroke", color),
            mm(width.0)
        ),
    }
}

fn cap(cap: Cap) -> &'static str {
    match cap {
        Cap::Round => "round",
        Cap::Square => "square",
        Cap::Butt => "butt",
    }
}

/// `fill="#rrggbb"`, plus `fill-opacity` when the color is not opaque.
fn paint(attr: &str, color: Rgba) -> String {
    let mut s = format!("{attr}=\"#{:02x}{:02x}{:02x}\"", color.r, color.g, color.b);
    if color.a != 255 {
        // Three decimals, rounded half up, from integers.
        let milli = (u32::from(color.a) * 1000 + 127) / 255;
        let _ = write!(s, " {attr}-opacity=\"{}\"", decimal(i64::from(milli), 1000, 3));
    }
    s
}

fn point(p: Point2) -> String {
    format!("{} {}", mm(p.x.0), mm(p.y.0.saturating_neg()))
}

fn points(ps: &[Point2]) -> String {
    ps.iter()
        .map(|p| format!("{},{}", mm(p.x.0), mm(p.y.0.saturating_neg())))
        .collect::<Vec<_>>()
        .join(" ")
}

fn ring(ps: &[Point2]) -> String {
    let mut d = String::new();
    for (i, p) in ps.iter().enumerate() {
        d.push_str(if i == 0 { "M " } else { " L " });
        d.push_str(&point(*p));
    }
    if !ps.is_empty() {
        d.push_str(" Z");
    }
    d
}

/// The point at `angle` on the circle, rounded to whole nanometers.
fn on_circle(center: Point2, radius: i64, angle: Angle) -> Point2 {
    let t = angle.to_radians_f64();
    let r = radius as f64;
    let dx = (r * math::cos(t)).round() as i64;
    let dy = (r * math::sin(t)).round() as i64;
    Point2::new(
        Nm(center.x.0.saturating_add(dx)),
        Nm(center.y.0.saturating_add(dy)),
    )
}

/// Nanometers as millimeters, trailing zeros dropped: `1_250_000` is `1.25`.
fn mm(v: i64) -> String {
    decimal(v, 1_000_000, 6)
}

/// Microdegrees as degrees.
fn degrees(a: Angle) -> String {
    decimal(a.0, 1_000_000, 6)
}

fn decimal(v: i64, scale: u64, digits: usize) -> String {
    let a = v.unsigned_abs();
    let (int, frac) = (a / scale, a % scale);
    let sign = if v < 0 { "-" } else { "" };
    if frac == 0 {
        format!("{sign}{int}")
    } else {
        let f = format!("{frac:0digits$}");
        format!("{sign}{int}.{}", f.trim_end_matches('0'))
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests;
