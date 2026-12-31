//! The drill map: the board outline seen from the top, a symbol on every hole (one symbol per tool) and
//! the drill table beside it (symbol, size, plated or not, count), for the fab drawing. The drill files
//! are what the fab drills from; this is the check a person reads against them.

use std::collections::BTreeMap;

use super::BoardView;
use crate::{
    Cap, Circle, Fill, HAlign, Item, Layer, LayerId, LayerRole, Polyline, Scene, Source, SourceId, Style,
    Text, VAlign,
};
use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::footprint::PadKind;
use zap_model::{Design, Designators};

use zap_geom::board::Board;
use zap_geom::board::footprint::{Footprints, resolve};

#[cfg(test)]
mod tests;

const OUTLINE: LayerId = LayerId(1);
const SYMBOLS: LayerId = LayerId(2);
const TABLE: LayerId = LayerId(3);
const LINE: Nm = Nm(100_000);
const SYMBOL_LINE: Nm = Nm(80_000);
/// Half the symbol's size: 1.2 mm across, legible at print scale next to 0.3 mm vias.
const HALF: i64 = 600_000;
const TEXT_HEIGHT: Nm = Nm(1_200_000);
const ROW: i64 = 2_600_000;

/// One drill tool: plated or not and the hole's size, smaller side first (a slot when they differ).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tool {
    /// Plated holes first in the table.
    pub unplated: bool,
    pub size: (Nm, Nm),
}

/// Every hole of the board by tool: component pads, mounting holes and vias, in board coordinates, with what made it.
pub fn holes(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    designators: &Designators,
) -> BTreeMap<Tool, Vec<(Point2, Source)>> {
    let mut out: BTreeMap<Tool, Vec<(Point2, Source)>> = BTreeMap::new();
    for (path, _) in designators.iter() {
        let Some(world) = board.placements.world(path) else {
            continue;
        };
        let footprint = resolve(design, path, footprints).footprint;
        for pad in &footprint.pads {
            let (drill, unplated) = match pad.kind {
                PadKind::Smd | PadKind::SmdFar => continue,
                PadKind::Plated(d) => (d, false),
                PadKind::Hole(d) => (d, true),
            };
            let Some(at) = world.frame.apply_point(pad.center) else {
                continue;
            };
            let (a, b) = drill.size;
            let tool = Tool {
                unplated,
                size: (a.min(b), a.max(b)),
            };
            let part = Source::Instance(path.clone());
            out.entry(tool).or_default().push((at, part));
        }
    }
    for via in &board.vias {
        let tool = Tool {
            unplated: false,
            size: (via.drill, via.drill),
        };
        let made = Source::copper(&via.by, via.net.as_deref());
        out.entry(tool).or_default().push((via.at, made));
    }
    out
}

/// The outline with the symbol of its tool on every hole, on white, and how many holes each tool drills. The tool at an
/// index has the symbol of [`drill_symbol`].
pub fn drill_plan(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    designators: &Designators,
) -> (BoardView, Vec<(Tool, usize)>) {
    let mut scene = Scene::new(Rgba::WHITE);
    scene
        .layers
        .insert(OUTLINE, Layer::new("Outline", LayerRole::Outline, Rgba::BLACK, 1));
    scene.layers.insert(
        SYMBOLS,
        Layer::new("Drill symbols", LayerRole::DrillPlated, Rgba::BLACK, 2),
    );
    let whole = Source::Board.id();
    let mut sources = BTreeMap::from([(whole, Source::Board)]);
    let mut push_made = |layer: LayerId, item: Item, source: SourceId| {
        if let Some(l) = scene.layers.get_mut(&layer) {
            l.items.push(item.with_source(source));
        }
    };

    for ring in std::iter::once(&board.outline.outer).chain(board.outline.holes.iter()) {
        let line = Polyline {
            points: ring.clone(),
            width: LINE,
            cap: Cap::Round,
            closed: true,
        };
        push_made(OUTLINE, Item::new(line), whole);
    }
    let tools = holes(design, board, footprints, designators);
    for (i, points) in tools.values().enumerate() {
        for (at, source) in points {
            let id = source.id();
            sources.entry(id).or_insert_with(|| source.clone());
            for item in symbol(i, *at) {
                push_made(SYMBOLS, item, id);
            }
        }
    }
    let view = BoardView {
        scene,
        sources,
        ..BoardView::default()
    };
    let counts = tools.iter().map(|(tool, points)| (*tool, points.len()));
    (view, counts.collect())
}

/// The symbol of the tool at `index` alone.
pub fn drill_symbol(index: usize) -> Scene {
    let mut layer = Layer::new("Drill symbols", LayerRole::DrillPlated, Rgba::BLACK, 0);
    layer.items = symbol(index, Point2::ORIGIN).into_iter().collect();
    let mut scene = Scene::new(Rgba::WHITE);
    scene.layers.insert(SYMBOLS, layer);
    scene
}

/// The drill map of `board` with its table beside it.
pub fn drill_drawing(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    designators: &Designators,
) -> BoardView {
    let (mut view, tools) = drill_plan(design, board, footprints, designators);
    let mut table = Layer::new("Drill table", LayerRole::Notes, Rgba::BLACK, 3);
    // The table is about the whole board.
    let whole = Source::Board.id();
    let mut push = |item: Item| table.items.push(item.with_source(whole));
    let corners = std::iter::once(&board.outline.outer).chain(board.outline.holes.iter());
    let corners = corners.flatten().map(|p| (p.x.0, p.y.0));
    let reach = corners.reduce(|a, b| (a.0.max(b.0), a.1.max(b.1)));
    let (right, top) = reach.unwrap_or((0, 0));
    let text = |anchor: Point2, text: String| {
        Item::new(Text {
            anchor,
            text,
            height: TEXT_HEIGHT,
            rotation: Angle::ZERO,
            h_align: HAlign::Left,
            v_align: VAlign::Middle,
            mirrored: false,
            italic: false,
        })
    };
    let x0 = right + 5_000_000;
    let column = |i: i64| Nm(x0 + i);
    let row_y = |r: i64| Nm(top - r * ROW);
    push(text(
        Point2::new(column(0), row_y(0)),
        "Drill table, seen from the top (mm)".to_owned(),
    ));
    for (label, x) in [
        ("Symbol", 0),
        ("Size", 9_000_000),
        ("Plating", 24_000_000),
        ("Count", 34_000_000),
    ] {
        push(text(Point2::new(column(x), row_y(1)), label.to_owned()));
    }
    let mut total = 0;
    for (i, (tool, count)) in tools.iter().enumerate() {
        let r = i64::try_from(i).unwrap_or(0) + 2;
        for item in symbol(i, Point2::new(column(HALF + 1_000_000), row_y(r))) {
            push(item);
        }
        let size = if tool.size.0 == tool.size.1 {
            mm(tool.size.0)
        } else {
            format!("{} x {} slot", mm(tool.size.0), mm(tool.size.1))
        };
        let plating = if tool.unplated { "NPTH" } else { "PTH" };
        push(text(Point2::new(column(9_000_000), row_y(r)), size));
        push(text(
            Point2::new(column(24_000_000), row_y(r)),
            plating.to_owned(),
        ));
        push(text(Point2::new(column(34_000_000), row_y(r)), count.to_string()));
        total += count;
    }
    let r = i64::try_from(tools.len()).unwrap_or(0) + 2;
    push(text(
        Point2::new(column(0), row_y(r)),
        format!("{total} holes, {} tools", tools.len()),
    ));
    view.scene.layers.insert(TABLE, table);
    view
}

/// `v` in millimeters with two decimals, three when the hundredths do not hold it.
fn mm(v: Nm) -> String {
    if v.0 % 10_000 == 0 {
        format!("{:.2}", v.0 as f64 / 1e6)
    } else {
        format!("{:.3}", v.0 as f64 / 1e6)
    }
}

/// Tool `index`'s symbol around `at`: six shapes, then the same with a circle around them.
fn symbol(index: usize, at: Point2) -> Vec<Item> {
    let p = |dx: i64, dy: i64| Point2::new(Nm(at.x.0 + dx), Nm(at.y.0 + dy));
    let line = |points: Vec<Point2>, closed: bool| {
        Item::new(Polyline {
            points,
            width: SYMBOL_LINE,
            cap: Cap::Round,
            closed,
        })
    };
    let circle = |radius: i64| {
        Item::new(Circle {
            center: at,
            radius: Nm(radius),
        })
        .with_style(Style {
            fill: Fill::Outline { width: SYMBOL_LINE },
            ..Style::default()
        })
    };
    let h = HALF;
    let mut items = match index % 6 {
        0 => vec![circle(h)],
        1 => vec![
            line(vec![p(-h, 0), p(h, 0)], false),
            line(vec![p(0, -h), p(0, h)], false),
        ],
        2 => vec![
            line(vec![p(-h, -h), p(h, h)], false),
            line(vec![p(-h, h), p(h, -h)], false),
        ],
        3 => vec![line(vec![p(-h, -h), p(h, -h), p(h, h), p(-h, h)], true)],
        4 => vec![line(vec![p(-h, -h), p(h, -h), p(0, h)], true)],
        _ => vec![line(vec![p(0, -h), p(h, 0), p(0, h), p(-h, 0)], true)],
    };
    if index >= 6 {
        items.push(circle(h + 300_000));
    }
    items
}
