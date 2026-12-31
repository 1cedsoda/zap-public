//! The painter: items by layer, moved by a transform, with the glows and backdrops that let what lies
//! over lines fade what runs behind it.

use super::*;
use crate::Ring;
use zap_model::schematic::SymbolStyle;

/// Items per layer, in the order they were drawn, moved by the current transform.
#[derive(Debug, Default)]
pub(crate) struct Painter {
    pub layers: BTreeMap<LayerId, Vec<Item>>,
    /// Applied to every item pushed: symbols draw in their own frame.
    pub xf: Xf,
    /// While set, every item pushed gets a glow first: a backdrop in its own shape, grown by the first
    /// value and blurred by the second, that fades what lies below it. For what lies over lines:
    /// symbols, pins, labels, text.
    pub glow: Option<(i64, i64)>,
    /// While set, what is drawn in ink or in the gray of a block takes this look.
    pub look: SymbolStyle,
    /// What made the items pushed now, when their pick does not say it: a label at a pin shows its net, but
    /// the statement that connects the pin put it there.
    pub made_by: Option<SourceId>,
    /// What made items that neither [`Painter::made_by`] nor a pick speaks for.
    pub around: Option<SourceId>,
    /// What the ids of both stand for.
    pub sources: BTreeMap<SourceId, Source>,
}

/// Moves an item by `xf`; text stays readable (upright or reading upwards), its alignment turned with it.
fn moved(xf: Xf, item: Item) -> Item {
    if xf == Xf::default() {
        return item;
    }
    let mut item = if xf.mirror { mirrored(item) } else { item };
    turn_item(Xf { mirror: false, ..xf }, &mut item);
    item
}

/// `item` in a stated look: its own ink and lines, not what has the color of a net, a fill or a text of its own color.
fn looking(look: SymbolStyle, mut item: Item) -> Item {
    let ink = [style::INK, style::BLOCK].map(Some);
    if look == SymbolStyle::default() || !ink.contains(&item.style.color) {
        return item;
    }
    if let Some(width) = look.width {
        match &mut item.shape {
            crate::Shape::Polyline(l) => l.width = width,
            crate::Shape::Arc(a) => a.width = width,
            _ => {}
        }
        if let crate::Fill::Outline { width: w } = &mut item.style.fill {
            *w = width;
        }
    }
    item.style.color = look.color.or(item.style.color);
    item
}
/// Turns and moves by `xf` an item that is already mirrored, which may have left its text upside down.
fn turn_item(xf: Xf, item: &mut Item) {
    let at = |p: Point2| point(xf.apply((p.x.0, p.y.0)));
    let quarter = i64::from(xf.quarter % 4);
    match &mut item.shape {
        crate::Shape::Polyline(l) => l.points.iter_mut().for_each(|p| *p = at(*p)),
        crate::Shape::Polygon(poly) => {
            Ring::make_mut(&mut poly.outer)
                .iter_mut()
                .for_each(|p| *p = at(*p));
            for hole in &mut poly.holes {
                Ring::make_mut(hole).iter_mut().for_each(|p| *p = at(*p));
            }
        }
        crate::Shape::Circle(c) => c.center = at(c.center),
        crate::Shape::Arc(a) => {
            a.center = at(a.center);
            a.start = Angle(a.start.0 + quarter * 90_000_000);
        }
        crate::Shape::Text(t) => {
            t.anchor = at(t.anchor);
            let mut deg = (t.rotation.0 / 1_000_000 + quarter * 90).rem_euclid(360);
            if deg >= 180 {
                deg -= 180;
                t.h_align = match t.h_align {
                    HAlign::Left => HAlign::Right,
                    HAlign::Right => HAlign::Left,
                    HAlign::Center => HAlign::Center,
                };
                t.v_align = match t.v_align {
                    VAlign::Top => VAlign::Bottom,
                    VAlign::Bottom => VAlign::Top,
                    other => other,
                };
            }
            t.rotation = Angle(deg * 1_000_000);
        }
    }
}

impl Painter {
    /// The id of `source`, which the sheet then knows.
    pub fn know(&mut self, source: Source) -> SourceId {
        let id = source.id();
        self.sources.entry(id).or_insert(source);
        id
    }
    pub fn push(&mut self, layer: LayerId, item: Item, pick: Option<PickId>) {
        let mut item = moved(self.xf, looking(self.look, item));
        item.source = self.made_by.or(pick.map(SourceId::from)).or(self.around);
        if let Some((grow, blur)) = self.glow
            && item.style.cutout.is_none()
        {
            let source = item.source;
            let below = glow(&item, grow, blur)
                .into_iter()
                .map(|under| Item { source, ..under });
            // A symbol's glow lies under the whole symbol: its outline over the leads must not fade them.
            let to = if [
                crate::schematic::layers::SYMBOLS,
                crate::schematic::layers::PINS,
                crate::schematic::layers::OUTLINES,
            ]
            .contains(&layer)
            {
                crate::schematic::layers::GLOWS
            } else {
                layer
            };
            self.layers.entry(to).or_default().extend(below);
        }
        let item = match pick {
            Some(pick) => item.with_pick(pick),
            None => item,
        };
        self.layers.entry(layer).or_default().push(item);
    }
}

/// `item` mirrored left to right about its frame's vertical axis. Text keeps reading forwards: its anchor
/// moves, its direction mirrors, and its alignment across the direction flips (along it the turn to
/// readable flips the rest, in [`turn_item`]).
fn mirrored(mut item: Item) -> Item {
    let m = |p: &mut Point2| p.x = Nm(-p.x.0);
    match &mut item.shape {
        crate::Shape::Polyline(l) => l.points.iter_mut().for_each(m),
        crate::Shape::Polygon(poly) => {
            // Mirroring reverses the winding; reversing the order keeps it.
            for ring in std::iter::once(&mut poly.outer).chain(&mut poly.holes) {
                let ring = Ring::make_mut(ring);
                ring.iter_mut().for_each(m);
                ring.reverse();
            }
        }
        crate::Shape::Circle(c) => m(&mut c.center),
        crate::Shape::Arc(a) => {
            m(&mut a.center);
            // The arc from `start` through `sweep` mirrors to the one from `180° - start - sweep`.
            a.start = Angle((180_000_000 - a.start.0 - a.sweep.0).rem_euclid(360_000_000));
        }
        crate::Shape::Text(t) => {
            m(&mut t.anchor);
            t.rotation = Angle((180_000_000 - t.rotation.0).rem_euclid(360_000_000));
            t.v_align = match t.v_align {
                VAlign::Top => VAlign::Bottom,
                VAlign::Bottom => VAlign::Top,
                other => other,
            };
        }
    }
    item
}
/// The glow under `item`: its own shape, strokes `grow` wider on each side (open ones a blur short of
/// their ends, so a line connected there does not fade), areas with a `grow` wide rim, text as itself
/// (the renderer gives it a rim), all as backdrops blurred by `blur`.
pub(super) fn glow(item: &Item, grow: i64, blur: i64) -> Vec<Item> {
    let color = style::BACKGROUND.with_alpha(BACKDROP);
    let cut = |shape: Shape| {
        Item::new(shape).with_style(Style {
            color: Some(color),
            cutout: Some(Nm(blur)),
            ..Style::default()
        })
    };
    let xy = |p: &Point2| (p.x.0, p.y.0);
    match &item.shape {
        Shape::Polyline(l) => {
            let points: Vec<Xy> = l.points.iter().map(xy).collect();
            let points = if l.closed { points } else { trimmed(&points, blur) };
            if points.len() < 2 {
                return Vec::new();
            }
            vec![cut(Shape::Polyline(Polyline {
                points: points.into_iter().map(point).collect(),
                width: Nm(l.width.0 + 2 * grow),
                cap: Cap::Butt,
                closed: l.closed,
            }))]
        }
        Shape::Polygon(p) => vec![
            cut(Shape::Polygon(p.clone())),
            cut(Shape::Polyline(Polyline {
                points: p.outer.to_vec(),
                width: Nm(2 * grow),
                cap: Cap::Butt,
                closed: true,
            })),
        ],
        Shape::Circle(c) => vec![cut(Shape::Circle(Circle {
            radius: Nm(c.radius.0 + grow),
            ..*c
        }))],
        Shape::Text(_) => vec![cut(item.shape.clone())],
        Shape::Arc(_) => Vec::new(),
    }
}

/// A backdrop: fades out whatever lies below it (never the grid) within a rounded box, half
/// transparent, its edges blurred.
pub(crate) fn backdrop(painter: &mut Painter, layer: LayerId, min: Xy, max: Xy, r: i64, m: Metrics) {
    let r = r.min((max.0 - min.0) / 2).min((max.1 - min.1) / 2).max(0);
    let item = filled(
        &rounded_outline(min, max, r),
        style::BACKGROUND.with_alpha(BACKDROP),
    );
    let style = item.style;
    painter.push(
        layer,
        item.with_style(Style {
            cutout: Some(Nm(blur(m))),
            ..style
        }),
        None,
    );
}

/// The glow under what lies over lines (see [`Painter::glow`]): a tenth of a square around its shape,
/// blurred like a backdrop.
pub(crate) fn glow_of(m: Metrics) -> (i64, i64) {
    (m.tenths(1), blur(m))
}

/// How much a backdrop fades what lies below it, out of 255.
pub(super) const BACKDROP: u8 = 215;

/// How much the glow under a hop fades what it crosses.
pub(crate) const HOP_BACKDROP: u8 = 170;

/// The blur radius of backdrops.
pub(super) fn blur(m: Metrics) -> i64 {
    (m.g / 14).max(1)
}
