//! Reference designators on the silkscreen (`docs/06-production.typ`): each part's designator as stroke
//! text next to its courtyard, in a stroke font of upper-case letters and digits (the characters
//! designators use), placed where it keeps clear of every solder mask opening, of the other legends and of
//! the board edge. A designator with no such spot is left off the silkscreen (`board.legend_omitted`); the
//! assembly drawing still names it.
//!
//! Every test is on axis-aligned boxes that contain the strokes and the openings, so a legend placed here
//! passes the exact design rule check (`drc.silk_over_pad`) by construction.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::layers::{Side, SideKind};
use zap_base::diag::{Diagnostic, Span};
use zap_base::num::{Nm, Point2};
use zap_model::{Design, Designators, Path};

use crate::board::content::key_of;
use crate::board::footprint::{PartAt, parts_of};
use crate::board::near::{Area, Near, area_of};
use crate::board::{Board, Footprints, SilkCache, WorldPlacement};

#[cfg(test)]
mod tests;

/// One designator on the silkscreen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legend {
    /// The part it names.
    pub part: Path,
    pub text: String,
    /// The silkscreen it is on: the part's side.
    pub side: Side,
    /// The center of the text box in board coordinates.
    pub center: Point2,
    /// Turned a quarter counterclockwise (reads bottom to top), for a part whose free side is left or
    /// right.
    pub vertical: bool,
    /// Cap height.
    pub height: Nm,
    /// Stroke width.
    pub width: Nm,
    /// The strokes in board coordinates, mirrored on the bottom so they read from below.
    pub strokes: Vec<Vec<Point2>>,
}

/// Sizes and clearances of the legends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegendStyle {
    pub height: Nm,
    pub width: Nm,
    /// To any solder mask opening.
    pub pad_clearance: Nm,
    /// To the board edge.
    pub edge_clearance: Nm,
    /// Between the courtyard and the text.
    pub gap: Nm,
    /// To another designator before or after the text: well more than between two of its letters (0.18 mm), so that
    /// `R5` and `R4` never read as `R5R4`.
    pub word_gap: Nm,
    /// To another designator above or below the text, and to the lines of other parts.
    pub line_gap: Nm,
}

impl Default for LegendStyle {
    /// JLCPCB's smallest legible text: 1 mm high, 0.15 mm lines; 0.15 mm to openings, 0.3 mm to the edge.
    fn default() -> LegendStyle {
        LegendStyle {
            height: Nm(1_000_000),
            width: Nm(150_000),
            pad_clearance: Nm(150_000),
            edge_clearance: Nm(300_000),
            gap: Nm(150_000),
            word_gap: Nm(500_000),
            line_gap: Nm(300_000),
        }
    }
}

impl LegendStyle {
    /// The default style made at least as wide and as clear as a fab target asks.
    pub fn at_least(min_width: Nm, min_to_pad: Nm, min_to_edge: Nm) -> LegendStyle {
        let d = LegendStyle::default();
        LegendStyle {
            width: d.width.max(min_width),
            pad_clearance: d.pad_clearance.max(min_to_pad),
            edge_clearance: d.edge_clearance.max(min_to_edge),
            ..d
        }
    }
}

/// Font grid: a glyph is 4 units wide and 6 high and advances 6 units.
const GLYPH_W: i64 = 4;
const GLYPH_H: i64 = 6;
const ADVANCE: i64 = 6;

/// The strokes of one character on the font grid (x right, y up); a box for one the font lacks.
fn glyph(c: char) -> &'static [&'static [(i64, i64)]] {
    match c {
        '0' => &[&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 0), (4, 6)]],
        '1' => &[&[(1, 5), (2, 6), (2, 0)], &[(1, 0), (3, 0)]],
        '2' => &[&[(0, 5), (1, 6), (3, 6), (4, 5), (4, 4), (0, 0), (4, 0)]],
        '3' => &[&[
            (0, 6),
            (4, 6),
            (2, 4),
            (3, 4),
            (4, 3),
            (4, 1),
            (3, 0),
            (1, 0),
            (0, 1),
        ]],
        '4' => &[&[(3, 0), (3, 6), (0, 2), (4, 2)]],
        '5' => &[&[(4, 6), (0, 6), (0, 3), (3, 3), (4, 2), (4, 1), (3, 0), (0, 0)]],
        '6' => &[&[
            (4, 6),
            (1, 6),
            (0, 5),
            (0, 1),
            (1, 0),
            (3, 0),
            (4, 1),
            (4, 2),
            (3, 3),
            (0, 3),
        ]],
        '7' => &[&[(0, 6), (4, 6), (1, 0)]],
        '8' => &[&[
            (1, 3),
            (0, 4),
            (0, 5),
            (1, 6),
            (3, 6),
            (4, 5),
            (4, 4),
            (3, 3),
            (1, 3),
            (0, 2),
            (0, 1),
            (1, 0),
            (3, 0),
            (4, 1),
            (4, 2),
            (3, 3),
        ]],
        '9' => &[&[
            (4, 3),
            (1, 3),
            (0, 4),
            (0, 5),
            (1, 6),
            (3, 6),
            (4, 5),
            (4, 1),
            (3, 0),
            (0, 0),
        ]],
        'A' => &[&[(0, 0), (0, 4), (2, 6), (4, 4), (4, 0)], &[(0, 2), (4, 2)]],
        'B' => &[
            &[(0, 0), (0, 6), (3, 6), (4, 5), (4, 4), (3, 3), (0, 3)],
            &[(3, 3), (4, 2), (4, 1), (3, 0), (0, 0)],
        ],
        'C' => &[&[(4, 5), (3, 6), (1, 6), (0, 5), (0, 1), (1, 0), (3, 0), (4, 1)]],
        'D' => &[&[(0, 0), (0, 6), (2, 6), (4, 4), (4, 2), (2, 0), (0, 0)]],
        'E' => &[&[(4, 6), (0, 6), (0, 0), (4, 0)], &[(0, 3), (3, 3)]],
        'F' => &[&[(4, 6), (0, 6), (0, 0)], &[(0, 3), (3, 3)]],
        'G' => &[&[
            (4, 5),
            (3, 6),
            (1, 6),
            (0, 5),
            (0, 1),
            (1, 0),
            (3, 0),
            (4, 1),
            (4, 3),
            (2, 3),
        ]],
        'H' => &[&[(0, 0), (0, 6)], &[(4, 0), (4, 6)], &[(0, 3), (4, 3)]],
        'I' => &[&[(1, 6), (3, 6)], &[(2, 6), (2, 0)], &[(1, 0), (3, 0)]],
        'J' => &[&[(4, 6), (4, 1), (3, 0), (1, 0), (0, 1)]],
        'K' => &[&[(0, 0), (0, 6)], &[(4, 6), (0, 2)], &[(1, 3), (4, 0)]],
        'L' => &[&[(0, 6), (0, 0), (4, 0)]],
        'M' => &[&[(0, 0), (0, 6), (2, 3), (4, 6), (4, 0)]],
        'N' => &[&[(0, 0), (0, 6), (4, 0), (4, 6)]],
        'O' => &[&[
            (1, 0),
            (0, 1),
            (0, 5),
            (1, 6),
            (3, 6),
            (4, 5),
            (4, 1),
            (3, 0),
            (1, 0),
        ]],
        'P' => &[&[(0, 0), (0, 6), (3, 6), (4, 5), (4, 4), (3, 3), (0, 3)]],
        'Q' => &[
            &[
                (1, 0),
                (0, 1),
                (0, 5),
                (1, 6),
                (3, 6),
                (4, 5),
                (4, 1),
                (3, 0),
                (1, 0),
            ],
            &[(2, 2), (4, 0)],
        ],
        'R' => &[
            &[(0, 0), (0, 6), (3, 6), (4, 5), (4, 4), (3, 3), (0, 3)],
            &[(2, 3), (4, 0)],
        ],
        'S' => &[&[
            (4, 5),
            (3, 6),
            (1, 6),
            (0, 5),
            (0, 4),
            (1, 3),
            (3, 3),
            (4, 2),
            (4, 1),
            (3, 0),
            (1, 0),
            (0, 1),
        ]],
        'T' => &[&[(0, 6), (4, 6)], &[(2, 6), (2, 0)]],
        'U' => &[&[(0, 6), (0, 1), (1, 0), (3, 0), (4, 1), (4, 6)]],
        'V' => &[&[(0, 6), (2, 0), (4, 6)]],
        'W' => &[&[(0, 6), (1, 0), (2, 3), (3, 0), (4, 6)]],
        'X' => &[&[(0, 0), (4, 6)], &[(0, 6), (4, 0)]],
        'Y' => &[&[(0, 6), (2, 3), (4, 6)], &[(2, 3), (2, 0)]],
        'Z' => &[&[(0, 6), (4, 6), (0, 0), (4, 0)]],
        ' ' => &[],
        '(' => &[&[(3, 6), (2, 5), (2, 1), (3, 0)]],
        ')' => &[&[(1, 6), (2, 5), (2, 1), (1, 0)]],
        '-' => &[&[(1, 3), (3, 3)]],
        '_' => &[&[(0, 0), (4, 0)]],
        _ => &[&[(0, 0), (4, 0), (4, 6), (0, 6), (0, 0)]],
    }
}

/// The text box of `text` at cap height `height`, horizontal: width and height, strokes' centers only.
pub fn text_size(text: &str, height: Nm) -> (Nm, Nm) {
    let n = i64::try_from(text.chars().count()).unwrap_or(i64::MAX / ADVANCE);
    let units = (n * ADVANCE - (ADVANCE - GLYPH_W)).max(0);
    (Nm(units * height.0 / GLYPH_H), height)
}

/// The strokes of `text` centered on `center`: horizontal or turned a quarter counterclockwise, mirrored
/// left to right when `mirror` (bottom side).
pub fn text_strokes(
    text: &str,
    center: Point2,
    height: Nm,
    vertical: bool,
    mirror: bool,
) -> Vec<Vec<Point2>> {
    let (w, h) = text_size(text, height);
    let scale = |u: i64| u * height.0 / GLYPH_H;
    let mut out = Vec::new();
    for (i, c) in text.chars().enumerate() {
        let x0 = i64::try_from(i).unwrap_or(0) * ADVANCE;
        for stroke in glyph(c.to_ascii_uppercase()) {
            let points = stroke
                .iter()
                .map(|&(gx, gy)| {
                    // Local coordinates around the box center, x right and y up.
                    let mut x = scale(x0 + gx) - w.0 / 2;
                    let y = scale(gy) - h.0 / 2;
                    if mirror {
                        x = -x;
                    }
                    let (x, y) = if vertical { (-y, x) } else { (x, y) };
                    Point2::new(Nm(center.x.0 + x), Nm(center.y.0 + y))
                })
                .collect();
            out.push(points);
        }
    }
    out
}

/// `strokes` of a text around `center` leaning to the right as it is read, by a fifth of the height.
fn slanted(mut strokes: Vec<Vec<Point2>>, center: Point2, vertical: bool, mirror: bool) -> Vec<Vec<Point2>> {
    let lean = if mirror { -5 } else { 5 };
    for p in strokes.iter_mut().flatten() {
        if vertical {
            // Up is to the left here, and on is up.
            p.y.0 += (center.x.0 - p.x.0) / lean;
        } else {
            p.x.0 += (p.y.0 - center.y.0) / lean;
        }
    }
    strokes
}

type Rect = Area;

fn grow(r: Rect, d: i64) -> Rect {
    (r.0 - d, r.1 - d, r.2 + d, r.3 + d)
}

/// `r`, the box of a designator, with the room it keeps to others.
fn spaced(r: Rect, vertical: bool, style: &LegendStyle) -> Rect {
    let (along, across) = (style.word_gap.0, style.line_gap.0);
    let (x, y) = if vertical {
        (across, along)
    } else {
        (along, across)
    };
    (r.0 - x, r.1 - y, r.2 + x, r.3 + y)
}

fn bbox(points: &[Point2]) -> Option<Rect> {
    let first = points.first()?;
    let mut r = (first.x.0, first.y.0, first.x.0, first.y.0);
    for p in points {
        r = (r.0.min(p.x.0), r.1.min(p.y.0), r.2.max(p.x.0), r.3.max(p.y.0));
    }
    Some(r)
}

/// Whether `p` lies inside the closed polygon `outer` (even-odd).
fn inside(outer: &[Point2], p: (i64, i64)) -> bool {
    let n = outer.len();
    let mut odd = false;
    for i in 0..n {
        let (a, b) = (outer[i], outer[(i + n - 1) % n]);
        let (ax, ay, bx, by) = (a.x.0 as i128, a.y.0 as i128, b.x.0 as i128, b.y.0 as i128);
        let (px, py) = (p.0 as i128, p.1 as i128);
        if (ay > py) != (by > py) {
            // x of the edge at py, compared without division: (px - ax) * (by - ay) < (bx - ax) * (py - ay).
            let lhs = (px - ax) * (by - ay);
            let rhs = (bx - ax) * (py - ay);
            if (by > ay && lhs < rhs) || (by < ay && lhs > rhs) {
                odd = !odd;
            }
        }
    }
    odd
}

/// What a legend must keep clear of, per side (`0` top, `1` bottom).
#[derive(Default)]
struct Obstacles {
    openings: [Near; 2],
    /// Those of [`Obstacles::owners`], in the same order.
    courtyards: [Near; 2],
    owners: [Vec<Path>; 2],
    /// The designators that have their place, and with the room each keeps to others.
    legends: [Near; 2],
    around_legends: [Near; 2],
    /// Drawings on the silkscreen.
    markings: [Near; 2],
    /// The lines of the parts on it, with the room a designator keeps to them, and whose they are.
    lines: [Near; 2],
    line_owners: [Vec<Path>; 2],
}

fn side_index(side: Side) -> usize {
    usize::from(side == Side::Bottom)
}

/// What a designator keeps clear of at a part.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rooms {
    openings: [Vec<Rect>; 2],
    /// Areas on the silkscreen.
    drawings: [Vec<Rect>; 2],
    /// The lines of the part on its side, with the room a designator keeps to them.
    lines: Vec<Rect>,
    courtyard: Option<Rect>,
    /// The courtyard, else the box around the pads: its designator goes beside it.
    whole: Option<Rect>,
}

impl Rooms {
    fn of(board: &Board, part: &PartAt<'_>, world: &WorldPlacement, style: &LegendStyle) -> Rooms {
        let (side, footprint) = (world.side, &part.part.footprint);
        let mut out = Rooms::default();
        for pad in &footprint.pads {
            let placed: Option<Vec<Point2>> = pad
                .outline(pad.mask)
                .into_iter()
                .map(|p| world.frame.apply_point(p))
                .collect();
            let Some(r) = placed.as_deref().and_then(bbox) else {
                continue;
            };
            out.whole = Some(match out.whole {
                Some(b) => (b.0.min(r.0), b.1.min(r.1), b.2.max(r.2), b.3.max(r.3)),
                None => r,
            });
            match pad.kind {
                crate::footprint::PadKind::Smd => out.openings[side_index(side)].push(r),
                _ => out.openings.iter_mut().for_each(|on| on.push(r)),
            }
        }
        for line in board
            .printed(part.path, &world.frame, &footprint.silk)
            .unwrap_or_default()
        {
            let ends = line.points.iter().zip(line.points.iter().skip(1));
            let last = line
                .points
                .last()
                .zip(line.points.first())
                .filter(|_| line.closed);
            for (a, b) in ends.chain(last) {
                out.lines
                    .push(grow(area_of([a, b]), line.width.0 / 2 + style.line_gap.0));
            }
        }
        for area in &footprint.areas {
            let placed = area.placed(&world.frame);
            let Some(r) = placed.and_then(|(outer, _)| bbox(&outer)) else {
                continue;
            };
            let on = side_index(area.rel.on(side));
            match area.kind {
                SideKind::Mask => out.openings[on].push(r),
                SideKind::Silk => out.drawings[on].push(r),
                _ => {}
            }
        }
        let courtyard: Option<Vec<Point2>> = footprint
            .courtyard
            .iter()
            .map(|p| world.frame.apply_point(*p))
            .collect();
        out.courtyard = courtyard.as_deref().and_then(bbox);
        out.whole = out.courtyard.or(out.whole);
        out
    }
}
/// The legends of every designated part on `board`, in path order, and a `board.legend_omitted` note for
/// each designator that found no room.
pub fn place_legends(
    design: &Design,
    board: &Board,
    footprints: &Footprints,
    designators: &Designators,
    style: &LegendStyle,
    cache: &mut SilkCache,
) -> (Vec<Legend>, Vec<Diagnostic>) {
    let mut obstacles = Obstacles::default();
    let mut parts: BTreeMap<Path, (Side, Rect)> = BTreeMap::new();
    let outline = key_of(&(&board.outline.outer, &board.outline.holes));
    for part in &parts_of(
        design,
        designators.iter().map(|(path, _)| path),
        &board.placements,
        footprints,
    ) {
        let Some(world) = &part.world else { continue };
        let (side, path) = (side_index(world.side), part.path);
        let gaps = board.silk_gaps.get(path);
        let key = key_of(&(
            part.footprint_key,
            world.frame,
            world.side,
            gaps,
            outline,
            style.line_gap,
        ));
        let rooms = cache
            .rooms
            .get(key, || Arc::new(Rooms::of(board, part, world, style)));
        for on in 0..2 {
            rooms.openings[on]
                .iter()
                .for_each(|r| obstacles.openings[on].push(*r));
            rooms.drawings[on]
                .iter()
                .for_each(|r| obstacles.legends[on].push(*r));
        }
        for room in &rooms.lines {
            obstacles.lines[side].push(*room);
            obstacles.line_owners[side].push(path.clone());
        }
        if let Some(r) = rooms.courtyard {
            obstacles.courtyards[side].push(r);
            obstacles.owners[side].push(path.clone());
        }
        if let Some(r) = rooms.whole {
            parts.insert(path.clone(), (world.side, r));
        }
    }
    for via in &board.vias {
        let r = via.diameter.0 / 2;
        let b = (via.at.x.0 - r, via.at.y.0 - r, via.at.x.0 + r, via.at.y.0 + r);
        obstacles.openings[0].push(b);
        obstacles.openings[1].push(b);
    }
    for marking in board.markings.iter().filter(|m| m.kind == SideKind::Silk) {
        for polygon in marking.shape.polygons() {
            if let Some(r) = bbox(polygon.outer().points()) {
                obstacles.markings[side_index(marking.side)].push(r);
            }
        }
    }
    let outline = &board.outline.outer;
    let mut legends = Vec::new();
    let mut omitted = Vec::new();
    for (path, designator) in designators.iter() {
        let Some(&(side, part)) = parts.get(path) else {
            continue;
        };
        match spot(path, designator, side, part, &obstacles, outline, style) {
            Some((center, vertical, rect)) => {
                obstacles.legends[side_index(side)].push(rect);
                obstacles.around_legends[side_index(side)].push(spaced(rect, vertical, style));
                let mirror = side == Side::Bottom;
                let mut strokes = text_strokes(designator, center, style.height, vertical, mirror);
                if designators.is_provisional() {
                    strokes = slanted(strokes, center, vertical, mirror);
                }
                legends.push(Legend {
                    part: path.clone(),
                    text: designator.to_owned(),
                    side,
                    center,
                    vertical,
                    height: style.height,
                    width: style.width,
                    strokes,
                });
            }
            None => omitted.push((path.clone(), designator.to_owned())),
        }
    }
    let diagnostics = omitted
        .into_iter()
        .map(|(path, designator)| {
            let span = design.instance(&path).map_or(Span::DETACHED, |i| i.span);
            Diagnostic::info(
                crate::board::codes::LEGEND_OMITTED,
                span,
                format!(
                    "no room on the silkscreen for `{designator}` (`{path}`); the assembly drawing names it"
                ),
            )
        })
        .collect();
    (legends, diagnostics)
}

/// The first free spot for a designator around `part`: above, below, right and left horizontally, then
/// right, left, above and below turned; then flush with a side's end, at the corners and further out;
/// clear of other courtyards first, then over them if need be.
fn spot(
    path: &Path,
    text: &str,
    side: Side,
    part: Rect,
    obstacles: &Obstacles,
    outline: &[Point2],
    style: &LegendStyle,
) -> Option<(Point2, bool, Rect)> {
    let (w, h) = text_size(text, style.height);
    let half_stroke = style.width.0 / 2;
    let gap = style.gap.0 + half_stroke;
    let (cx, cy) = ((part.0 + part.2) / 2, (part.1 + part.3) / 2);
    let mut candidates = Vec::new();
    for vertical in [false, true] {
        let (bw, bh) = if vertical { (h.0, w.0) } else { (w.0, h.0) };
        let above = (cx, part.3 + gap + bh / 2);
        let below = (cx, part.1 - gap - bh / 2);
        let right = (part.2 + gap + bw / 2, cy);
        let left = (part.0 - gap - bw / 2, cy);
        let order = if vertical {
            [right, left, above, below]
        } else {
            [above, below, right, left]
        };
        for (x, y) in order {
            let rect = grow((x - bw / 2, y - bh / 2, x + bw / 2, y + bh / 2), half_stroke);
            candidates.push((Point2::new(Nm(x), Nm(y)), vertical, rect));
        }
    }
    // Then, for a crowded part: the text flush with a side's end, at the corners, and further out
    // (up to three text heights), horizontal before turned. Text below JLCPCB's standard 1 mm needs its
    // high-precision legend option, so the height stays.
    for vertical in [false, true] {
        let (bw, bh) = if vertical { (h.0, w.0) } else { (w.0, h.0) };
        let (above, below) = (part.3 + gap + bh / 2, part.1 - gap - bh / 2);
        let (right, left) = (part.2 + gap + bw / 2, part.0 - gap - bw / 2);
        let mut more = vec![
            (part.0 + bw / 2, above),
            (part.2 - bw / 2, above),
            (part.0 + bw / 2, below),
            (part.2 - bw / 2, below),
            (left, above),
            (right, above),
            (left, below),
            (right, below),
        ];
        for k in 1..=3 {
            let d = k * style.height.0;
            more.extend([(cx, above + d), (cx, below - d), (right + d, cy), (left - d, cy)]);
        }
        for (x, y) in more {
            let rect = grow((x - bw / 2, y - bh / 2, x + bw / 2, y + bh / 2), half_stroke);
            candidates.push((Point2::new(Nm(x), Nm(y)), vertical, rect));
        }
    }
    let s = side_index(side);
    let fits = |rect: Rect, vertical: bool, over_parts: bool| -> bool {
        let edge = grow(rect, style.edge_clearance.0);
        let corners = [
            (edge.0, edge.1),
            (edge.2, edge.1),
            (edge.2, edge.3),
            (edge.0, edge.3),
        ];
        if !corners.iter().all(|c| inside(outline, *c)) {
            return false;
        }
        let near_pad = grow(rect, style.pad_clearance.0);
        if obstacles.openings[s].overlaps(near_pad) {
            return false;
        }
        if obstacles.markings[s].overlaps(grow(rect, style.width.0)) {
            return false;
        }
        // Over the box of another part it would not be read, even where it may lie over its courtyard.
        if obstacles.lines[s].overlaps_other(rect, |i| obstacles.line_owners[s].get(i) == Some(path)) {
            return false;
        }
        // The room of either counts: that of a text is larger at its ends than above it.
        if obstacles.legends[s].overlaps(spaced(rect, vertical, style))
            || obstacles.around_legends[s].overlaps(rect)
        {
            return false;
        }
        over_parts
            || !obstacles.courtyards[s].overlaps_other(rect, |i| obstacles.owners[s].get(i) == Some(path))
    };
    [false, true].into_iter().find_map(|over_parts| {
        candidates
            .iter()
            .copied()
            .find(|(_, vertical, rect)| fits(*rect, *vertical, over_parts))
    })
}
