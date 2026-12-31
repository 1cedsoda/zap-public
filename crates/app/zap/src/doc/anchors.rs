//! Where the nets and symbols of a module's canvas are (`anchors.json`): what a document needs to cut the canvas into
//! pages and to say on each where a net goes on. Which page that is only the document knows.

use serde::Serialize;
use zap_base::num::Point2;
use zap_model::schematic::{LabelKind, Side, SymbolKind};
use zap_scene::Shape;
use zap_scene::schematic::{NetLabel, Schematic};

/// A point from the upper left corner of the drawing, in micrometers, like a [`Mark`](super::Mark).
type At = [i64; 2];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Anchors {
    symbols: Vec<Symbol>,
    labels: Vec<Label>,
    wires: Vec<Wire>,
    /// The boxes no cut goes through: symbols with everything around them, and every text.
    keep: Vec<[i64; 4]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Symbol {
    path: String,
    /// `part`, `block` (a module with a canvas of its own) or `port` (the tab of the module's own ports).
    kind: &'static str,
    #[serde(rename = "box")]
    area: [i64; 4],
    /// Those on a net.
    pins: Vec<Pin>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Pin {
    path: String,
    net: Option<String>,
    at: At,
    side: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Label {
    net: String,
    text: String,
    kind: &'static str,
    /// What it is attached to.
    on: At,
    /// The end of its stub, away from `on`.
    at: At,
    /// Around its text.
    #[serde(rename = "box")]
    area: [i64; 4],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Wire {
    /// The net, or the port a bus is called by. Where a member leaves its bus the line is slanted.
    net: String,
    from: At,
    to: At,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    bus: bool,
}

fn kind_of(kind: LabelKind) -> &'static str {
    match kind {
        LabelKind::Net => "net",
        LabelKind::Input => "input",
        LabelKind::Output => "output",
        LabelKind::Bidirectional => "bidirectional",
        LabelKind::NoConnect => "nc",
        LabelKind::Supply => "supply",
        LabelKind::Ground => "ground",
    }
}

fn side_of(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
        Side::Top => "top",
        Side::Bottom => "bottom",
    }
}

impl Anchors {
    /// Those of `drawn`, whose drawing has its upper left corner at (`left`, -`top`) of the canvas.
    pub(super) fn of(drawn: &Schematic, [left, top]: [i64; 2]) -> Anchors {
        let at = |p: Point2| [(p.x.0 - left).div_euclid(1000), (-p.y.0 - top).div_euclid(1000)];
        let area = |lo: Point2, hi: Point2| {
            let ([left, bottom], [right, top]) = (at(lo), at(hi));
            [left, top, right, bottom]
        };
        let symbols: Vec<Symbol> = drawn
            .symbols
            .iter()
            .map(|s| Symbol {
                path: s.instance.to_string(),
                kind: match s.kind {
                    SymbolKind::Block => "block",
                    SymbolKind::Port => "port",
                    _ => "part",
                },
                area: area(s.min, s.max),
                pins: (s.pins.iter().filter(|p| p.net.is_some() || p.bus))
                    .map(|p| Pin {
                        path: p.path.to_string(),
                        net: p.net.clone(),
                        at: at(p.at),
                        side: side_of(p.side),
                    })
                    .collect(),
            })
            .collect();
        let labels = drawn.labels.iter().filter(|l| l.kind != LabelKind::NoConnect);
        let wire = |net: &str, from, to, bus| Wire {
            net: net.to_owned(),
            from: at(from),
            to: at(to),
            bus,
        };
        let wires = drawn.wires.iter().map(|w| wire(&w.net, w.from, w.to, false));
        let buses = drawn.buses.iter().flat_map(|bus| {
            let port = bus.port.to_string();
            let pieces = bus.wires.iter();
            let entries = (bus.entries.iter())
                .filter_map(|e| Some((e.net.as_deref()?, e.at, e.on)))
                .map(|(net, from, to)| wire(net, from, to, false));
            pieces
                .map(move |(from, to)| wire(&port, *from, *to, true))
                .chain(entries)
        });
        let items = drawn.scene.layers.values().flat_map(|l| &l.items);
        let texts: Vec<(&str, [i64; 4])> = items
            .filter_map(|item| match &item.shape {
                Shape::Text(text) => {
                    let (lo, hi) = text.bounds();
                    Some((text.text.as_str(), area(lo, hi)))
                }
                _ => None,
            })
            .collect();
        // A label does not know its text; of those that say the same it is the nearest.
        let text_of = |label: &NetLabel| {
            let [x, y] = at(label.at);
            let away = |[left, top, right, bottom]: [i64; 4]| {
                (left - x).max(x - right).max(0) + (top - y).max(y - bottom).max(0)
            };
            let same = texts.iter().filter(|(text, _)| *text == label.text);
            let nearest = same.map(|(_, area)| *area).min_by_key(|area| away(*area));
            nearest.unwrap_or([x, y, x, y])
        };
        Anchors {
            labels: labels
                .map(|l| Label {
                    net: l.net.clone(),
                    text: l.text.clone(),
                    kind: kind_of(l.kind),
                    on: at(l.on),
                    at: at(l.at),
                    area: text_of(l),
                })
                .collect(),
            wires: wires.chain(buses).collect(),
            keep: (symbols.iter().map(|s| s.area))
                .chain(texts.iter().map(|(_, area)| *area))
                .collect(),
            symbols,
        }
    }
}
