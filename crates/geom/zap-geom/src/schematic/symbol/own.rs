//! Symbols a `symbol` module of the design draws: the marks of its strokes in the frame of a symbol, and the symbol of
//! a part whose module nobody but the design knows.

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::num::Point2;
use zap_model::Path;
use zap_model::schematic::{PassiveKind, Side, SymbolKind};

use super::{Field, PinIn, Shape, Sym, SymPin, reach, span};
use crate::schematic::drawing::{Anchor, Drawing, PartSymbol, SQUARE};
use crate::schematic::{Metrics, Xf, Xy, add, round_down, round_up, scale};

/// The drawing of a symbol in place of the one its shape has.
#[derive(Clone, Debug)]
pub struct Art {
    drawing: Arc<Drawing>,
    compact: Option<Arc<Drawing>>,
    /// The anchor of each pin of the symbol.
    anchors: Vec<usize>,
}

/// What a stroke leaves on the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub form: Form,
    /// Zero for an area without a line around it.
    pub width: i64,
    pub filled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    Circle {
        center: Xy,
        radius: i64,
    },
    /// The last point of a closed line is not its first one again.
    Line {
        points: Vec<Xy>,
        closed: bool,
    },
}

/// Lets `sym` show the drawing of `part`. Boxes, and symbols with a pin the drawing does not have, stay as they are.
pub fn dress(sym: &mut Sym, part: &PartSymbol, m: Metrics) {
    if !matches!(
        sym.shape,
        Shape::Two { .. } | Shape::Glyph { .. } | Shape::Own { .. }
    ) {
        return;
    }
    let anchors = sym.pins.iter().map(|pin| part.anchor(&pin.path));
    let Some(anchors) = anchors.collect::<Option<Vec<usize>>>() else {
        return;
    };
    // The leads of a glyph end where this drawing has its body; those of two pins end at the span of their kind.
    if matches!(sym.shape, Shape::Glyph { .. }) {
        for (pin, anchor) in sym.pins.iter_mut().zip(&anchors) {
            if let Some(anchor) = part.drawing.anchors.get(*anchor) {
                pin.attach = body_end(anchor, m);
            }
        }
    }
    sym.art = Some(Art {
        drawing: Arc::clone(&part.drawing),
        compact: part.compact.clone(),
        anchors,
    });
}

/// Where the lead of `anchor` ends on the body.
fn body_end(anchor: &Anchor, m: Metrics) -> Xy {
    let inward = scale(anchor.edge.outward(), -scaled(anchor.lead.0, m));
    add(sized(anchor.at, m), inward)
}

/// The symbol of a part as `part` draws it, its pins where the anchors are. `None` when a pin has no anchor or two
/// pins would connect at one point.
pub fn own(
    instance: Path,
    label: String,
    fields: Vec<Field>,
    part: &PartSymbol,
    pins: Vec<PinIn>,
    m: Metrics,
) -> Option<Sym> {
    let g = m.g;
    let mut out: Vec<SymPin> = Vec::with_capacity(pins.len());
    let (mut top, mut bottom) = (0, 0);
    for pin in pins {
        let anchor = part.drawing.anchors.get(part.anchor(&pin.path)?)?;
        let (at, attach) = seat(anchor, m);
        if out.iter().any(|p| p.at == at) {
            return None;
        }
        let reach = reach(&pin, true, m);
        match anchor.edge {
            Side::Top => top = top.max(reach),
            Side::Bottom => bottom = bottom.max(reach),
            Side::Left | Side::Right => {}
        }
        out.push(SymPin {
            path: pin.path,
            name: pin.name,
            number: None,
            side: anchor.edge,
            at,
            attach,
            upright: true,
            wide: true,
            bus: false,
            combed: false,
        });
    }
    let mut sym = Sym {
        instance,
        label,
        fields,
        kind: SymbolKind::Part,
        shape: Shape::Own {
            body: ((0, 0), (0, 0)),
        },
        art: None,
        pins: out,
        combs: Vec::new(),
        min: (0, 0),
        max: (0, 0),
    };
    dress(&mut sym, part, m);
    let points = sym.marks(m)?.into_iter().flat_map(|mark| match mark.form {
        Form::Circle { center, radius } => {
            vec![add(center, (-radius, -radius)), add(center, (radius, radius))]
        }
        Form::Line { points, .. } => points,
    });
    let around = |points: Vec<Xy>| -> (Xy, Xy) {
        let first = points.first().copied().unwrap_or((0, 0));
        points.into_iter().fold((first, first), |(lo, hi), p| {
            ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1)))
        })
    };
    let attached = sym.pins.iter().map(|p| p.attach);
    let (lo, hi) = around(points.chain(attached).collect());
    let body = (
        (round_down(lo.0, g), round_down(lo.1, g)),
        (round_up(hi.0, g), round_up(hi.1, g)),
    );
    let connected = sym.pins.iter().map(|p| p.at);
    let (lo, hi) = around([body.0, body.1].into_iter().chain(connected).collect());
    sym.shape = Shape::Own { body };
    sym.min = (lo.0, lo.1 - round_up(bottom, g) - g);
    sym.max = (hi.0, hi.1 + round_up(top, g) + g);
    Some(sym)
}

/// Where a trace meets a pin stated at `at`. Traces run on the grid, and their last half square before the connection
/// point belongs to them: the point moves out until both hold.
fn connection(at: Xy, attach: Xy, d: Xy, g: i64) -> Xy {
    let along = |p: Xy| p.0 * d.0 + p.1 * d.1;
    let out = round_up(along(at).max(along(attach) + g / 2), g);
    let nearest = |v: i64| round_down(v + g / 2, g);
    if d.0 == 0 {
        (nearest(at.0), d.1 * out)
    } else {
        (d.0 * out, nearest(at.1))
    }
}

/// Whether a part drawn with these anchors keeps its drawing on a sheet: each pin meets its trace at a place of its own.
pub fn has_places(anchors: &[Anchor], m: Metrics) -> bool {
    let places: BTreeSet<Xy> = anchors.iter().map(|a| seat(a, m).0).collect();
    places.len() == anchors.len()
}

/// Where the trace meets the pin of an anchor, and where its lead meets the body.
fn seat(anchor: &Anchor, m: Metrics) -> (Xy, Xy) {
    let attach = body_end(anchor, m);
    let at = connection(sized(anchor.at, m), attach, anchor.edge.outward(), m.g);
    (at, attach)
}

/// A length of a drawing on a sheet with another grid.
fn scaled(v: i64, m: Metrics) -> i64 {
    if m.g == SQUARE.0 {
        return v;
    }
    let v = i128::from(v) * i128::from(m.g) / i128::from(SQUARE.0);
    i64::try_from(v).unwrap_or(0)
}

fn sized(p: Point2, m: Metrics) -> Xy {
    (scaled(p.x.0, m), scaled(p.y.0, m))
}

impl Sym {
    /// The marks of the symbol's own drawing in its frame, without the leads of its pins; `None` for a symbol without.
    pub fn marks(&self, m: Metrics) -> Option<Vec<Mark>> {
        let art = self.art.as_ref()?;
        let drawing = match (&self.shape, &art.compact) {
            (Shape::Two { compact: true, .. }, Some(compact)) => compact,
            _ => &art.drawing,
        };
        let frame = self.drawn_in(art, m);
        let has = |name: &String| {
            let mut anchors = art.anchors.iter().filter_map(|a| drawing.anchors.get(*a));
            anchors.any(|a| a.name == *name)
        };
        let strokes = drawing.strokes.iter().filter(|s| s.pin.as_ref().is_none_or(has));
        let marks = strokes.filter_map(|stroke| {
            // A curve with a value has its chords.
            let mut points: Vec<Xy> = stroke
                .shape
                .flatten()
                .ok()?
                .into_iter()
                .map(|p| frame.apply(sized(p, m)))
                .collect();
            let closed = stroke.shape.is_closed();
            let form = match stroke.shape.center().filter(|_| closed) {
                Some(center) => {
                    let start = stroke.shape.start();
                    let (x, y) = (start.x.0.abs_diff(center.x.0), start.y.0.abs_diff(center.y.0));
                    let radius = (u128::from(x).pow(2) + u128::from(y).pow(2)).isqrt();
                    Form::Circle {
                        center: frame.apply(sized(center, m)),
                        radius: scaled(i64::try_from(radius).ok()?, m),
                    }
                }
                None => {
                    if closed && points.len() > 1 && points.first() == points.last() {
                        points.pop();
                    }
                    Form::Line { points, closed }
                }
            };
            Some(Mark {
                form,
                width: scaled(stroke.width.0, m),
                filled: stroke.filled,
            })
        });
        Some(marks.collect())
    }

    /// The frame of the drawing in that of the symbol. A drawing of two pins lies with its first anchor at the origin;
    /// one whose pins differ is mirrored, not turned, when the other pin leads, so what lies beside its axis (a plus
    /// sign, arrows of light) stays on its side.
    fn drawn_in(&self, art: &Art, m: Metrics) -> Xf {
        let Shape::Two { kind, vertical, .. } = self.shape else {
            return Xf::default();
        };
        let first = self.pins.iter().zip(&art.anchors).find(|(p, _)| p.at == (0, 0));
        let first = first.and_then(|(_, a)| art.drawing.anchors.get(*a));
        let polar = matches!(
            kind,
            PassiveKind::PolarizedCapacitor
                | PassiveKind::Diode
                | PassiveKind::Schottky
                | PassiveKind::Zener
                | PassiveKind::Tvs
                | PassiveKind::Led
        );
        let mirror = polar && first.is_some_and(|a| a.at.x.0 != 0);
        let length = if mirror { span(kind) * m.g } else { 0 };
        Xf {
            mirror,
            quarter: if vertical { 3 } else { 0 },
            off: if vertical { (0, -length) } else { (length, 0) },
        }
    }
}

#[cfg(test)]
mod tests;
