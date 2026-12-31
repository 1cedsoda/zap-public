//! Single scene items (lines, areas, dots, text) and boxes with rounded corners.

use super::*;

pub(super) fn colored(item: Item, color: Rgba) -> Item {
    let style = item.style;
    item.with_style(Style {
        color: Some(color),
        ..style
    })
}

/// A stroke with flat ends.
pub(crate) fn line(points: &[Xy], width: i64, color: Rgba) -> Item {
    colored(
        Item::new(Polyline {
            points: points.iter().copied().map(point).collect(),
            width: Nm(width),
            cap: Cap::Butt,
            closed: false,
        }),
        color,
    )
}

/// A stroke for small drawn shapes: round joins, flat ends. Round ends are reserved for the pin that meets
/// a trace.
pub(crate) fn polyline(points: &[Xy], width: i64, color: Rgba) -> Item {
    colored(
        Item::new(Polyline {
            points: points.iter().copied().map(point).collect(),
            width: Nm(width),
            cap: Cap::Butt,
            closed: false,
        }),
        color,
    )
}

/// A closed outline (not filled).
pub(crate) fn outline(points: &[Xy], width: i64, color: Rgba) -> Item {
    Item::new(Polygon {
        outer: points.iter().copied().map(point).collect(),
        holes: Vec::new(),
    })
    .with_style(Style {
        color: Some(color),
        fill: Fill::Outline { width: Nm(width) },
        fade_to: None,
        dash: None,
        hatch: None,
        cutout: None,
    })
}

pub(crate) fn filled(points: &[Xy], color: Rgba) -> Item {
    colored(
        Item::new(Polygon {
            outer: points.iter().copied().map(point).collect(),
            holes: Vec::new(),
        }),
        color,
    )
}

/// A circle drawn as a ring of `width`.
pub(crate) fn ring(at: Xy, radius: i64, width: i64, color: Rgba) -> Item {
    Item::new(Circle {
        center: point(at),
        radius: Nm(radius),
    })
    .with_style(Style {
        color: Some(color),
        fill: Fill::Outline { width: Nm(width) },
        fade_to: None,
        dash: None,
        hatch: None,
        cutout: None,
    })
}
pub(crate) fn dot(at: Xy, radius: i64, color: Rgba) -> Item {
    colored(
        Item::new(Circle {
            center: point(at),
            radius: Nm(radius),
        }),
        color,
    )
}

pub(crate) fn text(
    at: Xy,
    content: &str,
    height: i64,
    h_align: HAlign,
    v_align: VAlign,
    color: Rgba,
) -> Item {
    rotated_text(at, content, height, false, h_align, v_align, color)
}

/// Text, turned a quarter counterclockwise (reading upwards) when `vertical`.
pub(crate) fn rotated_text(
    at: Xy,
    content: &str,
    height: i64,
    vertical: bool,
    h_align: HAlign,
    v_align: VAlign,
    color: Rgba,
) -> Item {
    colored(
        Item::new(Text {
            anchor: point(at),
            text: content.to_owned(),
            height: Nm(height),
            rotation: if vertical { Angle(90_000_000) } else { Angle::ZERO },
            h_align,
            v_align,
            mirrored: false,
            italic: false,
        }),
        color,
    )
}

/// Text starting at `at` and reading away from it along `d` (a unit axis vector).
pub(crate) fn text_away(at: Xy, d: Xy, content: &str, height: i64, color: Rgba) -> Item {
    let (vertical, h_align) = away(d);
    rotated_text(at, content, height, vertical, h_align, VAlign::Middle, color)
}

/// Whether text along `d` is vertical, and the alignment that makes it read away from its anchor.
pub(crate) fn away(d: Xy) -> (bool, HAlign) {
    match d {
        (x, _) if x < 0 => (false, HAlign::Right),
        (x, _) if x > 0 => (false, HAlign::Left),
        (_, y) if y < 0 => (true, HAlign::Right),
        _ => (true, HAlign::Left),
    }
}

/// A box from `min` to `max` with corners rounded by `r`: a filled area (when `fill` is given) and its
/// outline as one closed smooth stroke.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rounded_box(
    painter: &mut Painter,
    layer: LayerId,
    min: Xy,
    max: Xy,
    r: i64,
    width: i64,
    stroke: Rgba,
    fill: Option<Rgba>,
    pick: Option<PickId>,
) {
    // Callers pass opposite corners in any order.
    let (min, max) = (
        (min.0.min(max.0), min.1.min(max.1)),
        (min.0.max(max.0), min.1.max(max.1)),
    );
    let r = r.min((max.0 - min.0) / 2).min((max.1 - min.1) / 2).max(0);
    area(
        painter,
        layer,
        &rounded_outline(min, max, r),
        width,
        stroke,
        fill,
        pick,
    );
}

/// A closed area: filled (when `fill` is given), its outline one closed smooth stroke.
pub(crate) fn area(
    painter: &mut Painter,
    layer: LayerId,
    points: &[Xy],
    width: i64,
    stroke: Rgba,
    fill: Option<Rgba>,
    pick: Option<PickId>,
) {
    if let Some(fill) = fill {
        painter.push(layer, filled(points, fill), pick);
    }
    if width > 0 {
        let item = colored(
            Item::new(Polyline {
                points: points.iter().copied().map(point).collect(),
                width: Nm(width),
                cap: Cap::Butt,
                closed: true,
            }),
            stroke,
        );
        // A symbol's outline lies over the leads of its pins, which end on it.
        let outline_layer = if layer == crate::schematic::layers::SYMBOLS {
            crate::schematic::layers::OUTLINES
        } else {
            layer
        };
        painter.push(outline_layer, item, pick);
    }
}
