//! Static previews of symbols and footprints: the drawings of `web/resources/js/render` as SVG text, for
//! search results, MCP answers and READMEs. Colours, layer order and view boxes follow the web renderers;
//! when they change, these change with them. The same input gives the same bytes.

use std::fmt::Write;
use zs_ir::geom::{self, Bounds};
use zs_ir::*;

const CANVAS: &str = "#0b1220";
const TEXT: &str = "#e2e8f0";
const HOLE: &str = "#020617";
const RIM: &str = "#94a3b8";
const PIN_1: &str = "#f472b6";
const BODY: &str = "#fb7185";
const BODY_FILL: &str = "#2a1520";
const SANS: &str = "ui-sans-serif, system-ui, sans-serif";
const MONO: &str = "ui-monospace, monospace";

/// The layers a drawing shows by default, bottom first. Copper comes last, on top of them.
const SHOWN: [(Role, &str); 3] = [
    (Role::Silkscreen, "#f1f5f9"),
    (Role::Fabrication, "#60a5fa"),
    (Role::Courtyard, "#e879f9"),
];
const COPPER: &str = "#d4a017";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// Shapes only, readable at the size of an icon.
    Thumb,
    /// With pin names, numbers and texts.
    Full,
}

#[derive(Clone, Copy, Debug)]
pub struct Preview {
    pub detail: Detail,
    /// Width and height attributes in pixels; without them the drawing fills its container.
    pub size: Option<(u32, u32)>,
}

impl Preview {
    pub const THUMB: Preview = Preview {
        detail: Detail::Thumb,
        size: None,
    };
    pub const FULL: Preview = Preview {
        detail: Detail::Full,
        size: None,
    };
}

fn n(v: f64) -> String {
    let r = (v * 1e4).round() / 1e4;
    if r == 0.0 { "0".into() } else { r.to_string() }
}

fn escape(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .map(|c| match c {
            '&' => "&amp;".to_owned(),
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '"' => "&quot;".to_owned(),
            c => c.to_string(),
        })
        .collect()
}

struct Span {
    text: String,
    over: bool,
}

/// KiCad's text markup, as `web/resources/js/render/symbol/markup.ts` reads it: `~{RST}` has a bar over it,
/// `_{}` and `^{}` are read as plain text, `{slash}` and its like are the characters they name.
fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    read_markup(&text.chars().collect::<Vec<_>>(), false, &mut out);
    out
}

fn read_markup(source: &[char], over: bool, out: &mut Vec<Span>) {
    let push = |out: &mut Vec<Span>, text: &str| match out.last_mut() {
        Some(last) if last.over == over => last.text.push_str(text),
        _ => out.push(Span {
            text: text.to_owned(),
            over,
        }),
    };
    let mut i = 0;
    while i < source.len() {
        let mark = matches!(source[i], '~' | '_' | '^') && source.get(i + 1) == Some(&'{');
        let open = if mark { i + 1 } else { i };
        let close = (source[open] == '{').then(|| closing(source, open)).flatten();
        let Some(close) = close else {
            push(out, &source[i].to_string());
            i += 1;
            continue;
        };
        let inner = &source[open + 1..close];
        if mark {
            read_markup(inner, over || source[i] == '~', out);
        } else if let Some(named) = named_character(&inner.iter().collect::<String>()) {
            push(out, named);
        } else {
            push(out, &source[i].to_string());
            i += 1;
            continue;
        }
        i = close + 1;
    }
}

fn closing(source: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in source.iter().enumerate().skip(open) {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

fn named_character(name: &str) -> Option<&'static str> {
    Some(match name {
        "slash" => "/",
        "backslash" => "\\",
        "space" | "return" => " ",
        "lt" => "<",
        "gt" => ">",
        "colon" => ":",
        "dblquote" => "\"",
        "brace" => "{",
        _ => return None,
    })
}

fn plain(text: &str) -> String {
    spans(text).into_iter().map(|s| s.text).collect()
}

/// The content of a `<text>`: bars as `text-decoration`, everything else as it is.
fn markup(text: &str) -> String {
    spans(text)
        .iter()
        .map(|s| {
            let t = escape(&s.text);
            if s.over {
                format!("<tspan text-decoration=\"overline\">{t}</tspan>")
            } else {
                t
            }
        })
        .collect()
}
fn points(p: &[Pt]) -> String {
    p.iter()
        .map(|p| format!("{},{}", n(p.x), n(p.y)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// An unspecified width is one screen pixel instead of nothing.
fn stroke(colour: &str, width: f64) -> String {
    if width > 0.0 {
        format!("stroke=\"{colour}\" stroke-width=\"{}\"", n(width))
    } else {
        format!("stroke=\"{colour}\" stroke-width=\"1\" vector-effect=\"non-scaling-stroke\"")
    }
}

struct View {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

fn view(b: Bounds, margin: f64, min: f64) -> View {
    let (w, h) = (b.width().max(min), b.height().max(min));
    let m = w.max(h) * margin;
    let c = b.center();
    View {
        x: c.x - w / 2.0 - m,
        y: -c.y - h / 2.0 - m,
        w: w + 2.0 * m,
        h: h + 2.0 * m,
    }
}

fn open(v: &View, preview: Preview, label: &str) -> String {
    let size = preview
        .size
        .map(|(w, h)| format!(" width=\"{w}\" height=\"{h}\""))
        .unwrap_or_default();
    let (x, y, w, h) = (n(v.x), n(v.y), n(v.w), n(v.h));
    let label = escape(label);
    // The canvas is a style and not a rectangle, so it also covers what the aspect ratio adds.
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{x} {y} {w} {h}\"{size} \
         style=\"background:{CANVAS}\" role=\"img\" aria-label=\"{label}\">\n<title>{label}</title>\n"
    )
}

/// A shape in y-up coordinates. `closed` is how the two renderers differ on polygons.
fn shape(out: &mut String, g: &Graphic, colour: &str, fill: &str, closed: bool) {
    let line = stroke(colour, g.width());
    let fill = if g.filled() { fill } else { "none" };
    let _ = match g {
        Graphic::Line { a, b, .. } => writeln!(
            out,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" {line}/>",
            n(a.x),
            n(a.y),
            n(b.x),
            n(b.y)
        ),
        Graphic::Rect { a, b, .. } => writeln!(
            out,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{fill}\" {line}/>",
            n(a.x.min(b.x)),
            n(a.y.min(b.y)),
            n((b.x - a.x).abs()),
            n((b.y - a.y).abs())
        ),
        Graphic::Circle { center, radius, .. } => writeln!(
            out,
            "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"{fill}\" {line}/>",
            n(center.x),
            n(center.y),
            n(*radius)
        ),
        Graphic::Arc { start, mid, end, .. } => {
            let curve = geom::arc_curve(*start, *mid, *end);
            match geom::circle_through(*start, *mid, *end) {
                Some((_, r)) => writeln!(
                    out,
                    "<path d=\"M {} {} A {r} {r} 0 {} {} {} {}\" fill=\"none\" {line}/>",
                    n(start.x),
                    n(start.y),
                    u8::from(curve.abs() > 180.0),
                    u8::from(curve > 0.0),
                    n(end.x),
                    n(end.y),
                    r = n(r)
                ),
                None => writeln!(
                    out,
                    "<polyline points=\"{}\" fill=\"none\" {line}/>",
                    points(&[*start, *mid, *end])
                ),
            }
        }
        Graphic::Poly { points: p, .. } => {
            let tag = if closed { "polygon" } else { "polyline" };
            writeln!(
                out,
                "<{tag} points=\"{}\" fill=\"{fill}\" {line} stroke-linejoin=\"round\"/>",
                points(p)
            )
        }
        Graphic::Text { .. } => Ok(()),
    };
}

struct Label<'a> {
    at: Pt,
    size: f64,
    colour: &'a str,
    anchor: &'a str,
    font: &'a str,
    turned: bool,
    middle: bool,
}

/// Text is drawn outside the flipped group, so its position is flipped here.
fn label(out: &mut String, l: &Label, text: &str) {
    let (x, y) = (n(l.at.x), n(-l.at.y));
    let turn = if l.turned {
        format!(" transform=\"rotate(-90 {x} {y})\"")
    } else {
        String::new()
    };
    let base = if l.middle {
        " dominant-baseline=\"central\""
    } else {
        ""
    };
    let _ = writeln!(
        out,
        "<text x=\"{x}\" y=\"{y}\" font-size=\"{}\" fill=\"{}\" text-anchor=\"{}\"{base} font-family=\"{}\"{turn}>{}</text>",
        n(l.size),
        l.colour,
        l.anchor,
        l.font,
        markup(text)
    );
}

fn pad_shape(out: &mut String, p: &Pad, faded: bool) {
    let opacity = if faded { "0.5" } else { "0.9" };
    let paint = format!("fill=\"{COPPER}\" fill-opacity=\"{opacity}\"");
    let (w, h) = (p.size.x, p.size.y);
    let _ = write!(
        out,
        "<g transform=\"translate({} {}) rotate({})\">",
        n(p.at.x),
        n(p.at.y),
        n(p.rotation)
    );
    let _ = match &p.shape {
        PadShape::Circle => write!(out, "<circle r=\"{}\" {paint}/>", n(w.min(h) / 2.0)),
        PadShape::Trapezoid { .. } | PadShape::Polygon { .. } => {
            let outline = geom::flatten(&p.outline(0.0), true);
            write!(out, "<polygon points=\"{}\" {paint}/>", points(&outline))
        }
        _ => write!(
            out,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" {paint}/>",
            n(-w / 2.0),
            n(-h / 2.0),
            n(w),
            n(h),
            n(p.corner_radius())
        ),
    };
    if let Some(d) = &p.drill {
        let rim = if d.plated { "none" } else { RIM };
        let rim = format!("stroke=\"{rim}\" stroke-width=\"{}\"", n(d.diameter * 0.06));
        let r = d.diameter / 2.0;
        let _ = match d.slot.filter(|s| *s > d.diameter) {
            Some(s) => write!(
                out,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" rx=\"{}\" fill=\"{HOLE}\" {rim}/>",
                n(-s / 2.0),
                n(-r),
                n(s),
                n(d.diameter),
                n(r)
            ),
            None => write!(out, "<circle r=\"{}\" fill=\"{HOLE}\" {rim}/>", n(r)),
        };
    }
    out.push_str("</g>\n");
}

pub fn footprint(fp: &Footprint, preview: Preview) -> String {
    let full = preview.detail == Detail::Full;
    let shown = |r: Role| SHOWN.iter().find(|(s, _)| *s == r).map(|(_, c)| *c);
    let mut b = fp.pads.iter().fold(Bounds::EMPTY, |b, p| b.union(p.bounds()));
    for d in fp.graphics.iter().filter(|d| shown(d.layer.role).is_some()) {
        b = b.union(d.graphic.bounds());
    }
    if b.is_empty() {
        b = Bounds::of([Pt::new(-1.0, -1.0), Pt::new(1.0, 1.0)]);
    }
    let v = view(b, if full { 0.25 } else { 0.06 }, 1.0);
    let unit = v.w / 100.0;
    let mut out = open(&v, preview, &format!("Footprint {}", fp.name));
    out.push_str("<g transform=\"scale(1,-1)\" stroke-linecap=\"round\">\n");
    for (role, colour) in SHOWN {
        for d in fp.graphics.iter().filter(|d| d.layer.role == role) {
            shape(&mut out, &d.graphic, colour, colour, true);
        }
    }
    for p in fp
        .pads
        .iter()
        .filter(|p| p.has(Role::Copper) || p.kind == PadKind::NpThroughHole)
    {
        pad_shape(&mut out, p, p.layers.iter().all(|l| l.side == Side::Bottom));
    }
    if let Some(at) = fp.pin1 {
        let size = unit * 1.6;
        let _ = writeln!(
            out,
            "<g transform=\"translate({} {})\"><circle r=\"{}\" fill=\"none\" stroke=\"{PIN_1}\" stroke-width=\"{}\"/><circle r=\"{}\" fill=\"{PIN_1}\"/></g>",
            n(at.x),
            n(at.y),
            n(size / 2.0),
            n(size / 6.0),
            n(size / 8.0)
        );
    }
    out.push_str("</g>\n");
    if full {
        for p in fp.pads.iter().filter(|p| !p.number.is_empty()) {
            let l = Label {
                at: p.at,
                size: (p.size.x.min(p.size.y) * 0.5).max(0.2),
                colour: TEXT,
                anchor: "middle",
                font: MONO,
                turned: false,
                middle: true,
            };
            label(&mut out, &l, &p.number);
        }
        for d in &fp.graphics {
            if let (Graphic::Text { at, text, size }, Some(colour)) = (&d.graphic, shown(d.layer.role)) {
                let l = Label {
                    at: *at,
                    size: if *size > 0.0 { *size } else { 1.0 },
                    colour,
                    anchor: "middle",
                    font: SANS,
                    turned: false,
                    middle: true,
                };
                label(&mut out, &l, text);
            }
        }
    }
    out.push_str("</svg>\n");
    out
}

fn vector(d: Direction) -> Pt {
    match d {
        Direction::Right => Pt::new(1.0, 0.0),
        Direction::Left => Pt::new(-1.0, 0.0),
        Direction::Up => Pt::new(0.0, 1.0),
        Direction::Down => Pt::new(0.0, -1.0),
    }
}

fn pin_end(p: &Pin) -> Pt {
    let d = vector(p.direction);
    Pt::new(p.at.x + d.x * p.length, p.at.y + d.y * p.length)
}

fn pin_colour(t: PinType) -> &'static str {
    match t {
        PinType::Input => "#60a5fa",
        PinType::Output => "#fb923c",
        PinType::Bidirectional | PinType::TriState => "#c084fc",
        PinType::PowerIn | PinType::PowerOut => "#f87171",
        PinType::OpenCollector | PinType::OpenEmitter => "#34d399",
        PinType::NoConnect => "#64748b",
        PinType::Passive | PinType::Unspecified | PinType::Free => "#cbd5e1",
    }
}

const NAME_SIZE: f64 = 0.8;
/// Width of a character and height of a capital, as shares of the font size.
const CHAR: f64 = 0.6;
const CAP: f64 = 0.72;
const CLEAR: f64 = 0.25;

/// Where a pin's name goes. The web renderer's `labels.ts` places names by the same rules and numbers;
/// change both.
#[derive(Clone, Copy)]
struct NameLabel {
    at: Pt,
    anchor: &'static str,
    middle: bool,
    bounds: Bounds,
}

fn has_name(p: &Pin) -> bool {
    !p.name.is_empty() && p.name != "~"
}

fn name_width(p: &Pin) -> f64 {
    plain(&p.name).chars().count() as f64 * CHAR * NAME_SIZE
}

fn name_inside(p: &Pin) -> NameLabel {
    let (end, d, w) = (pin_end(p), vector(p.direction), name_width(p));
    let at = Pt::new(end.x + d.x * 0.5, end.y + d.y * 0.5);
    let half = NAME_SIZE / 2.0;
    let (ax, ay) = if d.x == 0.0 { (half, 0.0) } else { (0.0, half) };
    NameLabel {
        at,
        anchor: if d.x + d.y > 0.0 { "start" } else { "end" },
        middle: true,
        bounds: Bounds::of([
            Pt::new(at.x - ax, at.y - ay),
            Pt::new(at.x + d.x * w + ax, at.y + d.y * w + ay),
        ]),
    }
}

/// Beside the pin line, across from the number. It ends at the body and grows away from it, so a long name
/// never runs into the drawing.
fn name_beside(p: &Pin) -> NameLabel {
    let (end, d, w) = (pin_end(p), vector(p.direction), name_width(p));
    let cap = NAME_SIZE * CAP;
    let (at, corner, far) = if d.x == 0.0 {
        let at = Pt::new(end.x + CLEAR + cap, end.y - d.y * 0.1);
        (at, Pt::new(end.x + CLEAR, at.y), Pt::new(at.x, at.y - d.y * w))
    } else {
        let at = Pt::new(end.x - d.x * 0.1, end.y - CLEAR - cap);
        (at, at, Pt::new(at.x - d.x * w, at.y + cap))
    };
    NameLabel {
        at,
        anchor: if d.x + d.y > 0.0 { "end" } else { "start" },
        middle: false,
        bounds: Bounds::of([corner, far]),
    }
}

/// Inside the body when it has room for the name. A diode or a transistor has none: its names would lie on
/// the drawing and on each other.
fn name_labels(pins: &[&Pin], body: &[Graphic]) -> Vec<Option<NameLabel>> {
    let inner: Vec<NameLabel> = pins.iter().map(|p| name_inside(p)).collect();
    let stacked = |a: &Pin, b: &Pin| a.name == b.name && a.at == b.at;
    let overlap =
        |a: Bounds, b: Bounds| a.lo.x < b.hi.x && b.lo.x < a.hi.x && a.lo.y < b.hi.y && b.lo.y < a.hi.y;
    let fits: Vec<bool> = pins
        .iter()
        .enumerate()
        .map(|(i, p)| {
            has_name(p)
                && body.iter().any(|g| holds(g, inner[i].bounds))
                && !pins.iter().enumerate().any(|(j, o)| {
                    j != i && has_name(o) && !stacked(p, o) && overlap(inner[i].bounds, inner[j].bounds)
                })
        })
        .collect();
    // In an open symbol one name inside and one outside would look like two kinds of pin.
    let open = !body.iter().any(|g| matches!(g, Graphic::Rect { .. }));
    let move_all = open && pins.iter().zip(&fits).any(|(p, fits)| has_name(p) && !fits);
    pins.iter()
        .enumerate()
        .map(|(i, p)| {
            has_name(p).then(|| {
                if fits[i] && !move_all {
                    inner[i]
                } else {
                    name_beside(p)
                }
            })
        })
        .collect()
}

fn holds(g: &Graphic, b: Bounds) -> bool {
    match g {
        Graphic::Rect { a, b: c, .. } => {
            let r = Bounds::of([*a, *c]);
            r.lo.x <= b.lo.x && r.hi.x >= b.hi.x && r.lo.y <= b.lo.y && r.hi.y >= b.hi.y
        }
        Graphic::Poly { points, .. } => [b.lo, Pt::new(b.hi.x, b.lo.y), b.hi, Pt::new(b.lo.x, b.hi.y)]
            .iter()
            .all(|p| within(*p, points)),
        _ => false,
    }
}

fn within(p: Pt, polygon: &[Pt]) -> bool {
    let mut odd = false;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            odd = !odd;
        }
    }
    odd
}

fn pin_labels(out: &mut String, p: &Pin, name: Option<&NameLabel>) {
    let end = pin_end(p);
    let vertical = vector(p.direction).x == 0.0;
    if let Some(name) = name {
        let l = Label {
            at: name.at,
            size: NAME_SIZE,
            colour: TEXT,
            anchor: name.anchor,
            font: SANS,
            turned: vertical,
            middle: name.middle,
        };
        label(out, &l, &p.name);
    }
    let mid = Pt::new((p.at.x + end.x) / 2.0, (p.at.y + end.y) / 2.0);
    let l = Label {
        at: if vertical {
            Pt::new(mid.x - 0.25, mid.y)
        } else {
            Pt::new(mid.x, mid.y + 0.25)
        },
        size: 0.6,
        colour: RIM,
        anchor: "middle",
        font: MONO,
        turned: vertical,
        middle: false,
    };
    label(out, &l, &p.number);
}

/// One unit of a symbol; an index past the last unit draws the last one.
pub fn symbol(sym: &Symbol, unit: usize, preview: Preview) -> String {
    let full = preview.detail == Detail::Full;
    let u = sym.units.get(unit).or(sym.units.last());
    let pins: Vec<&Pin> = u
        .into_iter()
        .flat_map(|u| &u.pins)
        .filter(|p| !p.hidden)
        .collect();
    let body: &[Graphic] = u.map_or(&[], |u| &u.body);
    let mut b = body.iter().fold(Bounds::EMPTY, |b, g| b.union(g.bounds()));
    for p in &pins {
        b.add(p.at);
        b.add(pin_end(p));
    }
    if b.is_empty() {
        b = Bounds::of([Pt::new(-2.0, -2.0), Pt::new(2.0, 2.0)]);
    }
    let names = if full { name_labels(&pins, body) } else { vec![] };
    b = names.iter().flatten().fold(b, |b, l| b.union(l.bounds));
    let v = view(b, if full { 0.2 } else { 0.05 }, 4.0);
    let mut out = open(&v, preview, &format!("Symbol {}", sym.name));
    out.push_str("<g transform=\"scale(1,-1)\">\n");
    for g in body {
        shape(&mut out, g, BODY, BODY_FILL, false);
    }
    for p in &pins {
        let (end, colour) = (pin_end(p), pin_colour(p.pin_type));
        let _ = writeln!(
            out,
            "<line x1=\"{x}\" y1=\"{y}\" x2=\"{}\" y2=\"{}\" stroke=\"{colour}\" stroke-width=\"0.1\"/><circle cx=\"{x}\" cy=\"{y}\" r=\"0.12\" fill=\"none\" stroke=\"{colour}\" stroke-width=\"0.05\"/>",
            n(end.x),
            n(end.y),
            x = n(p.at.x),
            y = n(p.at.y)
        );
    }
    out.push_str("</g>\n");
    if full {
        for (p, name) in pins.iter().zip(&names) {
            pin_labels(&mut out, p, name.as_ref());
        }
        for g in body {
            if let Graphic::Text { at, text, size } = g {
                let l = Label {
                    at: *at,
                    size: if *size > 0.0 { *size } else { 0.8 },
                    colour: TEXT,
                    anchor: "middle",
                    font: SANS,
                    turned: false,
                    middle: true,
                };
                label(&mut out, &l, text);
            }
        }
        let title = if sym.value.is_empty() {
            &sym.name
        } else {
            &sym.value
        };
        let l = Label {
            at: Pt::new(b.lo.x, b.hi.y + 0.6),
            size: 0.8,
            colour: TEXT,
            anchor: "start",
            font: SANS,
            turned: false,
            middle: false,
        };
        label(&mut out, &l, &format!("{}? {title}", sym.reference));
    }
    out.push_str("</svg>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(number: &str, name: &str, x: f64, direction: Direction) -> Pin {
        Pin {
            number: number.into(),
            name: name.into(),
            pin_type: PinType::Passive,
            at: Pt::new(x, 0.0),
            direction,
            length: 2.0,
            hidden: false,
            alternates: vec![],
        }
    }

    #[test]
    fn bars_are_drawn_and_not_written() {
        assert_eq!(
            markup("~{RST}/A<"),
            "<tspan text-decoration=\"overline\">RST</tspan>/A&lt;"
        );
        assert_eq!(plain("V_{CC}{slash}~{A{slash}B}"), "VCC/A/B");
        assert_eq!(plain("~{open"), "~{open");
    }

    #[test]
    fn names_move_out_of_a_body_without_room() {
        let pins = [
            pin("1", "K", -3.0, Direction::Right),
            pin("2", "A", 3.0, Direction::Left),
        ];
        let pins: Vec<&Pin> = pins.iter().collect();
        let diode = [Graphic::Line {
            a: Pt::new(-1.0, 1.0),
            b: Pt::new(-1.0, -1.0),
            width: 0.2,
        }];
        let l = name_labels(&pins, &diode);
        let (k, a) = (l[0].unwrap(), l[1].unwrap());
        assert!(k.bounds.hi.x <= -1.0 && a.bounds.lo.x >= 1.0);
        assert!(k.bounds.hi.y < 0.0, "below the line, the number is above");

        let chip = [Graphic::Rect {
            a: Pt::new(-1.0, 1.0),
            b: Pt::new(1.0, -1.0),
            width: 0.2,
            fill: true,
        }];
        assert!(name_labels(&pins, &chip)[0].unwrap().bounds.lo.x > -1.0);
    }
}
