//! The sheet for the parts somebody solders by hand: the board from each side that has some, with those parts drawn
//! out among the pale others, and the table of what goes where.

use std::collections::BTreeMap;

use crate::{Cap, HAlign, Item, Layer, LayerId, LayerRole, Polyline, Scene, Text, VAlign};
use zap_base::color::Rgba;
use zap_base::num::{Angle, Nm, Point2};
use zap_geom::board::footprint::{Footprints, resolve};
use zap_geom::board::{Board, text_strokes};
use zap_geom::layers::Side;
use zap_model::{Design, Path};

#[cfg(test)]
mod tests;

const OUTLINE: LayerId = LayerId(1);
const OTHERS: LayerId = LayerId(2);
const PARTS: LayerId = LayerId(3);
const TABLE: LayerId = LayerId(4);
const LINE: Nm = Nm(100_000);
const BOLD: Nm = Nm(200_000);
const DESIGNATOR_HEIGHT: Nm = Nm(1_000_000);
const TEXT_HEIGHT: Nm = Nm(1_200_000);
const ROW: i64 = 2_600_000;
/// The advance of an average character at [`TEXT_HEIGHT`], and the space between two columns.
const CHARACTER: i64 = 1_050_000;
const COLUMN_GAP: i64 = 2_500_000;
const GAP: i64 = 8_000_000;

/// One part of the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandRow {
    pub path: Path,
    /// What the table says of it, by column.
    pub cells: Vec<String>,
    /// Its designator, drawn on the part.
    pub designator: String,
}

/// The sheet of `rows`, on white. `columns` are the headings of their cells.
pub fn hand_sheet(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    title: &str,
    columns: &[&str],
    rows: &[HandRow],
) -> Scene {
    let mut scene = Scene::new(Rgba::WHITE);
    for (order, (id, name, role, color)) in [
        (OUTLINE, "Outline", LayerRole::Outline, Rgba::BLACK),
        (
            OTHERS,
            "Other parts",
            LayerRole::Assembly,
            Rgba::opaque(200, 200, 200),
        ),
        (PARTS, "Parts by hand", LayerRole::Assembly, Rgba::BLACK),
        (TABLE, "Parts table", LayerRole::Notes, Rgba::BLACK),
    ]
    .into_iter()
    .enumerate()
    {
        let order = i32::try_from(order).unwrap_or(0) + 1;
        scene.layers.insert(id, Layer::new(name, role, color, order));
    }
    let mut push = |layer: LayerId, item: Item| {
        if let Some(l) = scene.layers.get_mut(&layer) {
            l.items.push(item);
        }
    };
    let (lo, hi) = extent(board);
    let by_hand: BTreeMap<&Path, &HandRow> = rows.iter().map(|r| (&r.path, r)).collect();
    let has = |side: Side| {
        let mut worlds = rows.iter().filter_map(|r| board.placements.world(&r.path));
        worlds.any(|w| w.side == side)
    };
    let mut sides = vec![Side::Top, Side::Bottom];
    sides.retain(|side| has(*side));
    if sides.is_empty() {
        sides.push(Side::Top);
    }
    let text = |x: i64, y: i64, text: &str| {
        Item::new(Text {
            italic: false,
            anchor: Point2::new(Nm(x), Nm(y)),
            text: text.to_owned(),
            height: TEXT_HEIGHT,
            rotation: Angle::ZERO,
            h_align: HAlign::Left,
            v_align: VAlign::Middle,
            mirrored: false,
        })
    };
    let height = hi.y.0 - lo.y.0;
    for (i, side) in sides.iter().enumerate() {
        let down = i64::try_from(i).unwrap_or(0) * (height + GAP);
        // The bottom is seen from below, in the same place on the sheet.
        let onto = |p: Point2| {
            let x = if side.is_bottom() {
                lo.x.0 + hi.x.0 - p.x.0
            } else {
                p.x.0
            };
            Point2::new(Nm(x), Nm(p.y.0 - down))
        };
        let line = |points: Vec<Point2>, width: Nm, closed: bool| {
            Item::new(Polyline {
                points: points.into_iter().map(onto).collect(),
                width,
                cap: Cap::Round,
                closed,
            })
        };
        let name = if side.is_bottom() {
            "Bottom, seen from below"
        } else {
            "Top"
        };
        push(TABLE, text(lo.x.0, hi.y.0 - down + GAP / 4, name));
        for ring in std::iter::once(&board.outline.outer).chain(board.outline.holes.iter()) {
            push(OUTLINE, line(ring.clone(), LINE, true));
        }
        for path in design.instances().keys() {
            let Some(world) = board.placements.world(path).filter(|w| w.side == *side) else {
                continue;
            };
            let row = by_hand.get(path);
            let (layer, width) = if row.is_some() {
                (PARTS, BOLD)
            } else {
                (OTHERS, LINE)
            };
            for shape in &resolve(design, path, footprints).footprint.fab {
                let points = shape.points.iter().map(|p| world.frame.apply_point(*p));
                if let Some(points) = points.collect::<Option<Vec<Point2>>>() {
                    push(layer, line(points, width, shape.closed));
                }
            }
            if let (Some(row), Some(at)) = (row, world.frame.apply_point(Point2::ORIGIN)) {
                for stroke in text_strokes(&row.designator, onto(at), DESIGNATOR_HEIGHT, false, false) {
                    push(
                        PARTS,
                        Item::new(Polyline {
                            points: stroke,
                            width: LINE,
                            cap: Cap::Round,
                            closed: false,
                        }),
                    );
                }
            }
        }
    }
    let x0 = hi.x.0 + GAP;
    let y = |row: usize| hi.y.0 - i64::try_from(row).unwrap_or(0) * ROW;
    push(TABLE, text(x0, y(0), title));
    let mut x = x0;
    for (c, heading) in columns.iter().enumerate() {
        let cells = || rows.iter().map(|r| r.cells.get(c).map_or("", String::as_str));
        push(TABLE, text(x, y(2), heading));
        for (r, cell) in cells().enumerate() {
            if !cell.is_empty() {
                push(TABLE, text(x, y(r + 3), cell));
            }
        }
        let longest = cells().chain([*heading]).map(|t| t.chars().count()).max();
        x += i64::try_from(longest.unwrap_or(0)).unwrap_or(0) * CHARACTER + COLUMN_GAP;
    }
    scene
}

/// The corners of the board; the origin twice without an outline.
fn extent(board: &Board) -> (Point2, Point2) {
    let xs = || board.outline.outer.iter().map(|p| p.x);
    let ys = || board.outline.outer.iter().map(|p| p.y);
    let of = |x: Option<Nm>, y: Option<Nm>| Point2::new(x.unwrap_or(Nm::ZERO), y.unwrap_or(Nm::ZERO));
    (of(xs().min(), ys().min()), of(xs().max(), ys().max()))
}
