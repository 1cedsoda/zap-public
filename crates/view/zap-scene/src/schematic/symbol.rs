//! Painting symbols: box bodies with their pins, names and numbers, the puzzle pieces of the hierarchy
//! (blocks and port tabs), drawn passives, and the fields set beside them.

use zap_base::color::Rgba;
use zap_geom::schematic::symbol::{self, Comb, Field, Form, Mark, Shape, Sym, SymPin, lead_end, line_pitch};
use zap_geom::schematic::{Metrics, Xy, add, scale, text_width};
use zap_model::Path;
use zap_model::schematic::Side;

use crate::schematic::draw::{self, Painter, dot, filled, line, outline, polyline, ring, text};
use crate::schematic::{bus, layers, style};
use crate::{HAlign, PickId, VAlign};

/// The lines of a field block and the color of the name.
fn field_lines(fields: &[Field], name_color: Rgba) -> Vec<(&Field, Rgba)> {
    fields
        .iter()
        .map(|f| (f, if f.name { name_color } else { style::MUTED }))
        .collect()
}

/// Draws a field block centered on `center`, upright.
pub(crate) fn draw_fields(
    painter: &mut Painter,
    fields: &[Field],
    center: Xy,
    name_color: Rgba,
    m: Metrics,
    pick: Option<PickId>,
    layer: crate::LayerId,
) {
    let pitch = line_pitch(m);
    let n = i64::try_from(fields.len()).unwrap_or(0);
    let top = center.1 + n * pitch / 2;
    for (k, (line, color)) in field_lines(fields, name_color).into_iter().enumerate() {
        let k = i64::try_from(k).unwrap_or(0);
        let mut item = text(
            (center.0, top - k * pitch - pitch / 2),
            &line.text,
            m.text(),
            HAlign::Center,
            VAlign::Middle,
            color,
        );
        if let crate::Shape::Text(text) = &mut item.shape {
            text.italic = line.italic;
        }
        painter.push(layer, item, pick);
    }
}

/// How a symbol's pins are picked.
pub(crate) type PinPick<'a> = &'a dyn Fn(&Path) -> Option<PickId>;
/// The color a hierarchy pin shows, if it has one.
pub(crate) type PinColor<'a> = &'a dyn Fn(&Path) -> Option<Rgba>;

/// Draws `sym` moved by `off`. `pin_pick` maps a pin path to its pick id.
pub(crate) fn draw(
    sym: &Sym,
    off: Xy,
    m: Metrics,
    painter: &mut Painter,
    pick: Option<PickId>,
    (pin_pick, pin_color): (PinPick<'_>, PinColor<'_>),
) {
    let lw = m.line();
    for comb in &sym.combs {
        bus::comb(painter, comb, off, m, (pin_pick, pin_color));
    }
    match sym.shape {
        Shape::Box { w, h, fields_at } => {
            draw::rounded_box(
                painter,
                layers::SYMBOLS,
                // The body's edges lie on the drawn grid lines, half a step outside the pins' grid.
                add(off, (-m.g / 2, m.g / 2)),
                add(off, (w + m.g / 2, -h - m.g / 2)),
                // Rounder than a trace's turn: a whole square.
                m.g,
                m.outline(),
                style::INK,
                Some(style::PART_FILL),
                pick,
            );
            let digits = number_height(sym, m);
            for pin in &sym.pins {
                // Numbers of pins side by side on the top or bottom stand upright, else they would touch.
                let crowded = matches!(pin.side, Side::Top | Side::Bottom)
                    && sym.pins.iter().any(|other| {
                        other.side == pin.side && other.at != pin.at && (other.at.0 - pin.at.0).abs() <= m.g
                    });
                if pin.combed {
                    continue;
                }
                let colors = (style::INK, style::PIN_NAME);
                draw_pin(
                    painter,
                    pin,
                    off,
                    m,
                    (colors, crowded, digits),
                    pin_pick(&pin.path),
                );
            }
            for comb in &sym.combs {
                gathered_pins(painter, sym, comb, off, m, pin_pick);
            }
            // Inside the body, like the pin names: no glow.
            let glow = painter.glow.take();
            draw_fields(
                painter,
                &sym.fields,
                add(off, fields_at),
                style::INK,
                m,
                pick,
                layers::SYMBOLS,
            );
            painter.glow = glow;
        }
        Shape::Block { fields_at, open, .. } => {
            let points: Vec<Xy> = symbol::outline(&sym.shape, m)
                .into_iter()
                .flatten()
                .map(|p| add(off, p))
                .collect();
            // An open block lies under its own sheet and what the glows there fade.
            let glow = if open { painter.glow.take() } else { painter.glow };
            let (layer, fill) = if open {
                (layers::FRAMES, style::OPEN_FILL)
            } else {
                (layers::SYMBOLS, style::BLOCK_FILL)
            };
            draw::area(
                painter,
                layer,
                &points,
                m.outline(),
                style::BLOCK,
                Some(fill),
                pick,
            );
            // Leads and names take the color of their nets.
            for pin in &sym.pins {
                if pin.combed {
                    continue;
                }
                let color = pin_color(&pin.path);
                let lead = color.unwrap_or(style::BLOCK);
                let pp = pin_pick(&pin.path);
                if open {
                    let ends = [add(off, lead_end(pin, m)), add(off, pin.attach)];
                    let width = if pin.bus { bus::width(m) } else { lw };
                    painter.push(layers::PINS, line(&ends, width, lead), pp);
                } else {
                    let colors = (lead, color.unwrap_or(style::PIN_NAME));
                    draw_pin(painter, pin, off, m, (colors, false, m.small_text()), pp);
                }
            }
            split_names(painter, sym, off, m, (pin_pick, pin_color));
            painter.glow = None;
            let at = add(off, fields_at);
            draw_fields(painter, &sym.fields, at, style::BLOCK, m, pick, layer);
            painter.glow = glow;
        }
        Shape::Tab { .. } => {
            let points: Vec<Xy> = symbol::outline(&sym.shape, m)
                .into_iter()
                .flatten()
                .map(|p| add(off, p))
                .collect();
            let fill = Some(style::BLOCK_FILL);
            draw::area(
                painter,
                layers::SYMBOLS,
                &points,
                m.outline(),
                style::BLOCK,
                fill,
                pick,
            );
            for pin in &sym.pins {
                if pin.combed {
                    continue;
                }
                let color = pin_color(&pin.path);
                let colors = (color.unwrap_or(style::BLOCK), color.unwrap_or(style::PIN_NAME));
                draw_pin(
                    painter,
                    pin,
                    off,
                    m,
                    (colors, false, m.small_text()),
                    pin_pick(&pin.path),
                );
            }
            split_names(painter, sym, off, m, (pin_pick, pin_color));
        }
        Shape::Two { .. } | Shape::Glyph { .. } | Shape::Own { .. } => {
            for pin in &sym.pins {
                painter.push(
                    layers::PINS,
                    line(
                        &[add(off, lead_end(pin, m)), add(off, pin.attach)],
                        lw,
                        style::INK,
                    ),
                    pin_pick(&pin.path),
                );
            }
            match sym.marks(m) {
                Some(marks) => draw_marks(marks, off, painter, pick),
                None => draw_stand_in(sym, off, m, painter, pick),
            }
        }
    }
}

/// The names and numbers of the pins of a part that `comb` gathers; it drew their leads.
fn gathered_pins(painter: &mut Painter, sym: &Sym, comb: &Comb, off: Xy, m: Metrics, pin_pick: PinPick<'_>) {
    let Some(bus) = sym.pins.iter().find(|pin| pin.path == comb.port) else {
        return;
    };
    let digits = number_height(sym, m);
    let owner = sym.instance.to_string();
    for entry in &comb.entries {
        let path = entry.path.to_string();
        let within = path.strip_prefix(owner.as_str()).unwrap_or(&path);
        let pin = SymPin {
            path: entry.path.clone(),
            name: within.trim_start_matches('.').to_owned(),
            number: entry.number,
            at: entry.tip,
            attach: entry.attach.unwrap_or(entry.tip),
            ..bus.clone()
        };
        let crowded = matches!(bus.side, Side::Top | Side::Bottom);
        pin_text(
            painter,
            &pin,
            off,
            m,
            (style::PIN_NAME, crowded, digits),
            pin_pick(&pin.path),
        );
    }
}

/// The names of the ports of a block or a port tab whose buses are taken apart beside it.
fn split_names(
    painter: &mut Painter,
    sym: &Sym,
    off: Xy,
    m: Metrics,
    (pin_pick, pin_color): (PinPick<'_>, PinColor<'_>),
) {
    for comb in sym.combs.iter().filter(|comb| comb.split) {
        let owner = sym.instance.to_string();
        let path = comb.port.to_string();
        let within = path.strip_prefix(owner.as_str()).unwrap_or(&path);
        let at = add(off, add(comb.spine[2], scale(comb.out, -m.g / 2)));
        let color = pin_color(&comb.port).unwrap_or(style::PIN_NAME);
        let inward = (-comb.out.0, -comb.out.1);
        let name = within.trim_start_matches('.');
        let glow = painter.glow.take();
        let item = draw::text_away(at, inward, name, m.text(), color);
        painter.push(layers::PINS, item, pin_pick(&comb.port));
        painter.glow = glow;
    }
}

/// The strokes of a drawing the design has for a part.
fn draw_marks(marks: Vec<Mark>, off: Xy, painter: &mut Painter, pick: Option<PickId>) {
    let ink = style::INK;
    for mark in marks {
        let mut push = |item| painter.push(layers::SYMBOLS, item, pick);
        let width = mark.width;
        match mark.form {
            Form::Circle { center, radius } => {
                let center = add(off, center);
                if mark.filled {
                    push(dot(center, radius, ink));
                }
                if width > 0 {
                    push(ring(center, radius, width, ink));
                }
            }
            Form::Line { mut points, closed } => {
                for p in &mut points {
                    *p = add(off, *p);
                }
                if mark.filled {
                    push(filled(&points, ink));
                }
                if width > 0 {
                    push(if closed {
                        outline(&points, width, ink)
                    } else {
                        polyline(&points, width, ink)
                    });
                }
            }
        }
    }
}
/// A pin of a box: its lead in the first color, its name in the second (see [`pin_text`]).
fn draw_pin(
    painter: &mut Painter,
    pin: &SymPin,
    off: Xy,
    m: Metrics,
    ((lead, name), crowded, digits): ((Rgba, Rgba), bool, i64),
    pick: Option<PickId>,
) {
    let ends = [add(off, lead_end(pin, m)), add(off, pin.attach)];
    let width = if pin.bus { bus::width(m) } else { m.line() };
    painter.push(layers::PINS, line(&ends, width, lead), pick);
    pin_text(painter, pin, off, m, (name, crowded, digits), pick);
}

/// The height of the pin numbers of `sym`: the widest ends with the lead it stands on, for beyond that wires turn.
fn number_height(sym: &Sym, m: Metrics) -> i64 {
    let gathered = sym
        .combs
        .iter()
        .flat_map(|comb| &comb.entries)
        .filter_map(|e| e.number);
    let numbers = sym.pins.iter().filter_map(|pin| pin.number).chain(gathered);
    let widest = numbers
        .map(|n| text_width(&n.to_string(), m.small_text()))
        .max()
        .unwrap_or(0);
    let room = m.g * 3 / 4;
    if widest <= room {
        m.small_text()
    } else {
        m.small_text() * room / widest
    }
}
/// The number (next to the body's edge, lighter) and the name of a box pin, reading along the pin.
fn pin_text(
    painter: &mut Painter,
    pin: &SymPin,
    off: Xy,
    m: Metrics,
    (color, crowded, digits): (Rgba, bool, i64),
    pick: Option<PickId>,
) {
    // The name starts half a square inside the body's edge and reads into the body.
    let out = pin.side.outward();
    let inward = (-out.0, -out.1);
    let at = add(off, add(pin.attach, scale(inward, m.g / 2)));
    // The number, small, on the lead outside the body: above a horizontal lead, left of a vertical one,
    // aligned to the body's outer edge, as far from it as from the lead.
    if let Some(number) = pin.number {
        let edge = add(off, pin.attach);
        // Right against the lead: digits stand on their baseline, so just over half its width clears it.
        let gap = m.line() * 3 / 4;
        // The clear space between digits and lead, kept between digits and outline too.
        let clear = gap - m.line() / 2;
        let out = m.outline() / 2 + clear;
        let text = number.to_string();
        let (at, vertical, h, v) = match (pin.side, crowded) {
            (Side::Right, _) => (
                (edge.0 + out, edge.1 + gap),
                false,
                HAlign::Left,
                VAlign::Baseline,
            ),
            (Side::Left, _) => (
                (edge.0 - out, edge.1 + gap),
                false,
                HAlign::Right,
                VAlign::Baseline,
            ),
            // Upright, reading upwards: from the edge up on top, up to the edge below.
            (Side::Top, true) => ((edge.0 - gap, edge.1 + out), true, HAlign::Left, VAlign::Baseline),
            (Side::Bottom, true) => (
                (edge.0 - gap, edge.1 - out),
                true,
                HAlign::Right,
                VAlign::Baseline,
            ),
            (Side::Top, false) => ((edge.0 - gap, edge.1 + out), false, HAlign::Right, VAlign::Bottom),
            (Side::Bottom, false) => ((edge.0 - gap, edge.1 - out), false, HAlign::Right, VAlign::Top),
        };
        let item = draw::rotated_text(at, &text, digits, vertical, h, v, style::PIN_NUMBER);
        painter.push(layers::PINS, item, pick);
    }
    // Inside the body nothing runs behind the name: no glow needed.
    let glow = painter.glow.take();
    painter.push(
        layers::PINS,
        draw::text_away(at, inward, &pin.name, m.text(), color),
        pick,
    );
    painter.glow = glow;
}
/// A rectangle between the leads: the body of a part that states no drawing.
fn draw_stand_in(sym: &Sym, off: Xy, m: Metrics, painter: &mut Painter, pick: Option<PickId>) {
    let ends = || sym.pins.iter().map(|pin| lead_end(pin, m));
    let reach = |of: fn(Xy) -> i64| {
        let (a, b) = (ends().map(of).min()?, ends().map(of).max()?);
        // Leads on one line leave it no height.
        let (middle, half) = (i64::midpoint(a, b), (m.g * 17 / 20).max((b - a) / 2));
        Some((middle - half, middle + half))
    };
    let Some(((x0, x1), (y0, y1))) = reach(|p| p.0).zip(reach(|p| p.1)) else {
        return;
    };
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|p| add(off, p));
    painter.push(layers::SYMBOLS, outline(&corners, m.line(), style::INK), pick);
}
