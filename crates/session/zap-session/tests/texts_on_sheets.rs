//! Every text of a sheet can be read: on every sheet of every design of the corpora and the examples no text lies
//! on another one, on a symbol or on a wire, measured by the widths of the font that draws it.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::schematic::text_width;
use zap_lang::outcome::Elaborated;
use zap_model::Path;
use zap_model::schematic::Options;
use zap_scene::schematic::{PickTarget, Schematic, layers};
use zap_scene::{Fill, HAlign, Item, LayerId, Shape, Text, VAlign};
use zap_session::schematic::Realizer;

use crate::designs;

type Xy = (i64, i64);
type Rect = (Xy, Xy);

/// What the letters of `text` cover, from the baseline to the height of capitals.
fn letters(text: &Text) -> Rect {
    let (w, h) = (text_width(&text.text, text.height.0), text.height.0);
    let along = match text.h_align {
        HAlign::Left => (0, w),
        HAlign::Center => (-w / 2, w / 2),
        HAlign::Right => (-w, 0),
    };
    let up = match text.v_align {
        VAlign::Top => (-h, 0),
        VAlign::Middle => (-h / 2, h / 2),
        VAlign::Baseline | VAlign::Bottom => (0, h),
    };
    let (x, y) = (text.anchor.x.0, text.anchor.y.0);
    match text.rotation.0 {
        0 => ((x + along.0, y + up.0), (x + along.1, y + up.1)),
        90_000_000 => ((x - up.1, y + along.0), (x - up.0, y + along.1)),
        other => panic!("`{}` is turned by {other}", text.text),
    }
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.0.0 < b.1.0 && b.0.0 < a.1.0 && a.0.1 < b.1.1 && b.0.1 < a.1.1
}

/// Where the box of `item` lies, from the lower left corner of `rect`, in hundredths of a millimetre.
fn place(item: &Item, rect: Rect) -> String {
    let (a, b) = item.bounds().unwrap();
    let part = |v: i64, from: i64| (v - from) / 10_000;
    let x = (
        part(a.x.0, rect.0.0),
        part(b.x.0, rect.0.0),
        part(rect.1.0, rect.0.0),
    );
    let y = (
        part(a.y.0, rect.0.1),
        part(b.y.0, rect.0.1),
        part(rect.1.1, rect.0.1),
    );
    format!("x {}..{} of {}, y {}..{} of {}", x.0, x.1, x.2, y.0, y.1, y.2)
}

/// Whether `item` goes around `rect`, as the flag of a label does around its name.
fn frames(item: &Item, rect: Rect) -> bool {
    let (a, b) = item.bounds().unwrap();
    a.x.0 <= rect.0.0 && a.y.0 <= rect.0.1 && b.x.0 >= rect.1.0 && b.y.0 >= rect.1.1
}

/// Whether the stroke from `a` to `b`, `half` wide to each side, runs through `rect`.
#[allow(clippy::cast_precision_loss)]
fn strikes(a: Xy, b: Xy, half: i64, rect: Rect) -> bool {
    // Liang and Barsky's cut of the middle line by the rectangle, grown by the stroke.
    let (dx, dy) = ((b.0 - a.0) as f64, (b.1 - a.1) as f64);
    // The ends are flat: a stroke along an axis reaches no further than its end points.
    let (gx, gy) = (
        if b.1 == a.1 { 0 } else { half },
        if b.0 == a.0 { 0 } else { half },
    );
    let sides = [
        (-dx, a.0 - (rect.0.0 - gx)),
        (dx, rect.1.0 + gx - a.0),
        (-dy, a.1 - (rect.0.1 - gy)),
        (dy, rect.1.1 + gy - a.1),
    ];
    let (mut from, mut to) = (0.0f64, 1.0f64);
    for (p, q) in sides {
        if p == 0.0 {
            if q <= 0 {
                return false;
            }
        } else if p < 0.0 {
            from = from.max(q as f64 / p);
        } else {
            to = to.min(q as f64 / p);
        }
    }
    from < to
}

/// Whether `rect` is touched by what `item` draws; an area that holds all of `rect` counts only when `inside`.
fn touches(item: &Item, rect: Rect, inside: bool) -> bool {
    let points =
        |list: &[zap_base::num::Point2]| -> Vec<Xy> { list.iter().map(|p| (p.x.0, p.y.0)).collect() };
    let ring = |list: &[Xy], half: i64| {
        let next = list.iter().cycle().skip(1);
        list.iter().zip(next).any(|(a, b)| strikes(*a, *b, half, rect))
    };
    match &item.shape {
        Shape::Polyline(l) => {
            let (list, half) = (points(&l.points), l.width.0 / 2);
            if l.closed {
                return ring(&list, half);
            }
            list.windows(2).any(|w| strikes(w[0], w[1], half, rect))
        }
        Shape::Polygon(p) => {
            let list = points(&p.outer);
            let half = match item.style.fill {
                Fill::Solid => 0,
                Fill::Outline { width } => width.0 / 2,
            };
            let lo = |f: fn(&Xy) -> i64| list.iter().map(f).min().unwrap_or(0);
            let hi = |f: fn(&Xy) -> i64| list.iter().map(f).max().unwrap_or(0);
            let area = ((lo(|p| p.0), lo(|p| p.1)), (hi(|p| p.0), hi(|p| p.1)));
            let holds =
                area.0.0 <= rect.0.0 && area.0.1 <= rect.0.1 && area.1.0 >= rect.1.0 && area.1.1 >= rect.1.1;
            ring(&list, half) || (inside && item.style.fill == Fill::Solid && holds)
        }
        Shape::Circle(c) => {
            let r = c.radius.0;
            overlap(
                (
                    (c.center.x.0 - r, c.center.y.0 - r),
                    (c.center.x.0 + r, c.center.y.0 + r),
                ),
                rect,
            )
        }
        Shape::Arc(_) | Shape::Text(_) => false,
    }
}

const SYMBOLS: [LayerId; 4] = [layers::SYMBOLS, layers::OUTLINES, layers::PINS, layers::LABELS];
const WIRES: [LayerId; 5] = [
    layers::WIRES,
    layers::JUNCTIONS,
    layers::HOPS,
    layers::TWISTS,
    layers::BUMPS,
];

/// The texts of `sheet` that lie on something, each with what it lies on. The name of a net or a bus member stands on
/// its own wire, which fades behind it, and a pin's number on its lead.
fn covered(sheet: &Schematic) -> BTreeSet<String> {
    let items = |layer: LayerId| {
        let items = sheet.scene.layers.get(&layer).map(|l| &l.items);
        items
            .into_iter()
            .flat_map(|l| l.iter())
            .filter(|i| i.style.cutout.is_none())
    };
    let all = sheet.scene.layers.keys().copied();
    let texts: Vec<(LayerId, &Item, &str, Rect)> = all
        .flat_map(|layer| items(layer).map(move |item| (layer, item)))
        .filter_map(|(layer, item)| match &item.shape {
            Shape::Text(t) if !t.text.is_empty() => Some((layer, item, t.text.as_str(), letters(t))),
            _ => None,
        })
        .collect();
    let mut out = BTreeSet::new();
    for (k, &(layer, item, text, rect)) in texts.iter().enumerate() {
        for &(.., other, area) in &texts[k + 1..] {
            if overlap(rect, area) {
                let (dx, dy) = ((area.0.0 - rect.0.0) / 10_000, (area.0.1 - rect.0.1) / 10_000);
                out.insert(format!("text `{text}` on `{other}`, {dx} {dy} away"));
            }
        }
        let outside = [layers::FIELDS, layers::LABELS].contains(&layer);
        // The name of a member at a pin is picked as the pin, its wire as the net; a port can be all the net's name says.
        let nets = |item: &Item| -> Vec<String> {
            match item.pick.and_then(|pick| sheet.picks.get(&pick)) {
                Some(PickTarget::Pin(path) | PickTarget::Port(path)) => {
                    let entries = sheet.buses.iter().flat_map(|b| &b.entries);
                    let own = entries.filter(|e| e.pin.as_ref() == Some(path));
                    own.filter_map(|e| e.net.clone())
                        .chain([path.to_string()])
                        .collect()
                }
                Some(PickTarget::Net(name)) => vec![name.clone()],
                Some(PickTarget::Instance(_) | PickTarget::Bus(_)) | None => Vec::new(),
            }
        };
        let named = nets(item);
        let own = |other: &Item| {
            let same = other.pick.is_some() && other.pick == item.pick;
            layer == layers::FIELDS && (same || nets(other).iter().any(|n| named.contains(n)))
        };
        for what in SYMBOLS {
            let hit = items(what).find(|x| {
                let on_wire = what == layers::PINS && own(x);
                let around = what == layers::LABELS && x.pick == item.pick && frames(x, rect);
                !on_wire && !around && touches(x, rect, outside && what == layers::SYMBOLS)
            });
            if let Some(x) = hit {
                out.insert(format!(
                    "symbol under `{text}` ({:?}): {} {:?}",
                    item.pick.and_then(|p| sheet.picks.get(&p)),
                    place(x, rect),
                    x.pick.and_then(|p| sheet.picks.get(&p))
                ));
            }
        }
        for what in WIRES {
            if let Some(x) = items(what).find(|x| !own(x) && touches(x, rect, false)) {
                out.insert(format!(
                    "wire under `{text}` ({:?}): {} {:?}",
                    item.pick.and_then(|p| sheet.picks.get(&p)),
                    place(x, rect),
                    x.pick.and_then(|p| sheet.picks.get(&p))
                ));
            }
        }
    }
    out
}

fn sheets(e: &Elaborated) -> BTreeSet<Path> {
    let parents = e.design.instances().keys().filter_map(Path::scope);
    std::iter::once(Path::root()).chain(parents).collect()
}

fn sweep(designs: impl IntoIterator<Item = (String, Elaborated)>, at_least: usize) {
    let (mut found, mut count) = (Vec::new(), 0);
    for (name, e) in designs {
        let stated = zap_session::editor::views::schematic_options(&e, None);
        let free = Options {
            placements: BTreeMap::new(),
            near: BTreeMap::new(),
            wires: Vec::new(),
            ..stated.clone()
        };
        let realizer = Realizer::new(&e.design);
        for (how, options) in [("stated", &stated), ("arranged", &free)] {
            for sheet in sheets(&e) {
                count += 1;
                let wrong = covered(&realizer.realize(&sheet, options));
                found.extend(
                    wrong
                        .iter()
                        .map(|w| format!("{name}, sheet `{sheet}`, {how}: {w}")),
                );
            }
        }
    }
    assert!(
        found.is_empty(),
        "{} in {count} sheets\n{}",
        found.len(),
        found.join("\n")
    );
    assert!(count >= at_least, "only {count} sheets");
}

#[test]
fn every_text_of_the_corpus_can_be_read() {
    sweep(designs::corpus(), 200);
}

#[test]
fn every_text_of_the_examples_can_be_read() {
    let examples = ["divider", "hdi-flex", "sensor-node"];
    let design = |name: &str| (name.to_owned(), designs::clean(&designs::example(name)));
    sweep(examples.map(design), 8);
}

/// Many wires of one net enter the bus side by side, or have labels.
#[test]
fn every_text_of_a_bus_with_many_blocks_can_be_read() {
    sweep([52, 104].map(designs::on_one_bus), 100);
}
