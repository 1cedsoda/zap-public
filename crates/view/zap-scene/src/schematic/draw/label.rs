//! Net labels, rail symbols and no-connect marks at pins.

use super::items::away;
use super::*;

/// A label of `kind` on the point `at`, leaving along `d` (a unit axis vector); its stub starts `tail` before the
/// point, at the lead of a pin. Net labels are drawn in the net's `color`, rail symbols and crosses in ink. Returns
/// the far end of its stub.
#[allow(clippy::too_many_arguments)]
pub(crate) fn label(
    painter: &mut Painter,
    layer: LayerId,
    (at, tail): (Xy, i64),
    d: Xy,
    kind: LabelKind,
    name: &str,
    (upright, wide): (bool, bool),
    color: Rgba,
    m: Metrics,
    pick: Option<PickId>,
) -> Xy {
    let g = m.g;
    let w = m.line();
    let (vertical, _) = away(d);
    // `u` along `d`, `v` across it, towards the top of the text.
    let up: Xy = if vertical { (-1, 0) } else { (0, 1) };
    let uv = |u: i64, v: i64| add(at, add(scale(d, u), scale(up, v)));
    let tw = text_width(name, m.text());
    let (text_u, reach) = label_extent(kind, name, upright, m);
    match kind {
        LabelKind::Net => {
            // A half square of trace ending in a flag on its line, just long enough for its text.
            let (u0, u1) = (g / 2, g / 2 + tw + m.tenths(5));
            let (v0, v1) = (-half_cell(m), half_cell(m));
            painter.push(layer, line(&[uv(-tail, 0), uv(u0, 0)], w, color), pick);
            let (a, b) = (uv(u0, v0), uv(u1, v1));
            rounded_box(
                painter,
                layer,
                (a.0.min(b.0), a.1.min(b.1)),
                (a.0.max(b.0), a.1.max(b.1)),
                half_cell(m),
                m.label_line(),
                color,
                Some(color.with_alpha(28)),
                pick,
            );
            painter.push(
                layer,
                rotated_text(
                    uv((u0 + u1) / 2, (v0 + v1) / 2),
                    name,
                    m.text(),
                    vertical,
                    HAlign::Center,
                    VAlign::Middle,
                    color,
                ),
                pick,
            );
            uv(reach, 0)
        }
        LabelKind::Input | LabelKind::Output | LabelKind::Bidirectional => {
            painter.push(layer, line(&[uv(-tail, 0), uv(g / 2, 0)], w, color), pick);
            // Its points take half a cell at each end; the text just fits between.
            let (a, l) = (half_cell(m), tw + m.tenths(10));
            let (s, e) = (g / 2, g / 2 + l);
            let shape: Vec<Xy> = match kind {
                LabelKind::Input => vec![(s, 0), (s + a, a), (e, a), (e, -a), (s + a, -a)],
                LabelKind::Output => vec![(s, a), (e - a, a), (e, 0), (e - a, -a), (s, -a)],
                _ => vec![(s, 0), (s + a, a), (e - a, a), (e, 0), (e - a, -a), (s + a, -a)],
            };
            let shape: Vec<Xy> = shape.into_iter().map(|(u, v)| uv(u, v)).collect();
            painter.push(layer, filled(&shape, style::LABEL_FILL), pick);
            painter.push(layer, outline(&shape, m.label_line(), color), pick);
            painter.push(
                layer,
                rotated_text(
                    uv((s + e) / 2, 0),
                    name,
                    m.text(),
                    vertical,
                    HAlign::Center,
                    VAlign::Middle,
                    color,
                ),
                pick,
            );
            uv(g, 0)
        }
        LabelKind::NoConnect => {
            // A cross pressed flat along the pin, half as deep as it is wide, in a fine stroke (half a trace) and
            // without a glow: it sits on its pin and must not fade it. It begins where the lead ends, which goes on
            // to its middle: beside the lead stand the numbers of this pin and the next.
            let k = m.tenths(4);
            let (e, thin) = (k / 2 - g / 2, m.label_line());
            let glow = painter.glow.take();
            painter.push(layer, line(&[uv(-tail, 0), uv(e, 0)], w, color), pick);
            painter.push(
                layer,
                polyline(&[uv(e - k / 2, -k), uv(e + k / 2, k)], thin, style::NO_CONNECT),
                pick,
            );
            painter.push(
                layer,
                polyline(&[uv(e - k / 2, k), uv(e + k / 2, -k)], thin, style::NO_CONNECT),
                pick,
            );
            painter.glow = glow;
            uv(e, 0)
        }
        LabelKind::Supply | LabelKind::Ground => {
            // In the net's color, like any net: the stub, the bars and the name.
            let ink = color;
            painter.push(layer, line(&[uv(-tail, 0), uv(g, 0)], w, ink), pick);
            // Within the pin's square, or 1.7 squares wide where no pin is beside it; in thousandths of a
            // square, along the pin and half across.
            let bars: &[(i64, i64)] = match (kind == LabelKind::Supply, wide) {
                (true, false) => &[(1000, 400)],
                (true, true) => &[(1000, 850)],
                (false, false) => &[(1000, 400), (1300, 300), (1600, 200)],
                (false, true) => &[(1000, 850), (1300, 563), (1600, 282)],
            };
            for &(u, half) in bars {
                let (u, half) = (m.g * u / 1000, m.g * half / 1000);
                painter.push(layer, line(&[uv(u, -half), uv(u, half)], w, ink), pick);
            }
            let item = if vertical && upright {
                let v_align = if d.1 > 0 { VAlign::Bottom } else { VAlign::Top };
                text(uv(text_u, 0), name, m.text(), HAlign::Center, v_align, ink)
            } else {
                text_away(uv(text_u, 0), d, name, m.text(), ink)
            };
            painter.push(layer, item, pick);
            uv(g, 0)
        }
    }
}
