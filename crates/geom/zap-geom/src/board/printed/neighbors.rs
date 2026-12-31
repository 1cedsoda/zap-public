//! Where the silkscreen of a part gives way to the solder mask openings of others: a fab leaves out what is printed that
//! close to a pad, or prints on the pad.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::{Nm, Point2};
use zap_model::Design;

use super::{TOLERANCE, segments};
use crate::board::content::key_of;
use crate::board::footprint::{PartAt, parts_at};
use crate::board::legend::Rooms;
use crate::board::memo::Memo;
use crate::board::near::{Area, Near, area_of, area_of_shape, grown};
use crate::board::relation::{cuts, part_way};
use crate::board::{Board, Footprints, WorldPlacement, codes};
use crate::footprint::{Area as Filled, Footprint, Line, PadKind};
use crate::layers::{Rel, Side, SideKind};
use crate::poly::Shape;
use crate::sketch::Frame;

#[cfg(test)]
mod tests;

/// What the arcs of a grown opening and of a stroked line may be off together.
const MARGIN: i64 = 2 * TOLERANCE.0;
/// How far a line may be off the mirror image of another.
const SAME: i64 = 10_000;

struct Opening {
    /// `None` for a stated shape.
    part: Option<usize>,
    of: Open,
}

/// An opening of the solder mask on one side.
#[derive(Clone, Debug)]
struct Open {
    is_bottom: bool,
    area: Area,
    shape: Arc<Shape>,
}

/// What the silkscreen keeps clear of at each part, kept between builds by its footprint and its place.
#[derive(Clone, Debug, Default)]
pub struct SilkCache {
    openings: Memo<Arc<[Open]>>,
    pub(crate) rooms: Memo<Arc<Rooms>>,
}

impl SilkCache {
    /// Ends a build.
    pub fn sweep(&mut self) {
        self.openings.sweep();
        self.rooms.sweep();
    }
}

/// Sets [`Board::silk_gaps`] for the parts where they are, `clearance` between silkscreen and opening. A part's own
/// openings are the matter of its footprint. The findings name the parts whose mark at pin 1 is no longer to be seen.
pub fn trim_silk(
    design: &Design,
    board: &mut Board,
    footprints: &Footprints,
    clearance: Nm,
    cache: &mut SilkCache,
) -> Vec<Diagnostic> {
    let parts = parts_at(design, &board.placements, footprints);
    let openings = openings(board, &parts, cache);
    let near = Near::of(openings.iter().map(|o| o.of.area));
    let mut cut_by: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    board.silk_gaps.clear();
    for (index, part) in parts.iter().enumerate() {
        let Some(world) = part.world else { continue };
        let mut found: BTreeSet<usize> = BTreeSet::new();
        for line in &part.part.footprint.silk {
            let Some(line) = placed(&world.frame, line) else {
                continue;
            };
            let reach = clearance.0 + line.width.0 / 2 + line.width.0 % 2 + MARGIN;
            for (a, b) in segments(&line) {
                near.any(grown(area_of([&a, &b]), reach), |i| {
                    let Some(opening) = openings.get(i) else {
                        return false;
                    };
                    let other =
                        opening.part != Some(index) && opening.of.is_bottom == (world.side == Side::Bottom);
                    if other && !found.contains(&i) && touches((a, b), &opening.of.shape, Nm(reach)) {
                        found.insert(i);
                    }
                    false
                });
            }
        }
        let areas = part.part.footprint.areas.iter();
        for area in areas.filter(|a| (a.kind, a.rel) == (SideKind::Silk, Rel::Near)) {
            let Some(shape) = area.placed(&world.frame).and_then(|(outer, holes)| {
                Filled {
                    outer,
                    holes,
                    ..*area
                }
                .shape()
            }) else {
                continue;
            };
            let reach = Nm(clearance.0 + MARGIN);
            near.any(grown(area_of_shape(&shape), reach.0), |i| {
                if let Some(opening) = openings.get(i)
                    && opening.part != Some(index)
                    && opening.of.is_bottom == (world.side == Side::Bottom)
                    && !found.contains(&i)
                    && let Ok(kept) = opening.of.shape.grow(reach, TOLERANCE)
                    && !shape.intersection(&kept).is_empty()
                {
                    found.insert(i);
                }
                false
            });
        }
        let gaps = found.iter().filter_map(|i| openings.get(*i));
        let gaps = gaps.filter_map(|o| o.of.shape.grow(Nm(clearance.0 + MARGIN), TOLERANCE).ok());
        let gaps: Vec<Shape> = gaps.collect();
        if !gaps.is_empty() {
            board.silk_gaps.insert(part.path.clone(), gaps);
            cut_by.insert(index, found);
        }
    }
    let lost = cut_by.iter().filter_map(|(index, found)| {
        let part = parts.get(*index)?;
        is_mark_lost(board, part).then(|| {
            let others = found.iter().filter_map(|i| openings.get(*i)?.part);
            let others: BTreeSet<usize> = others.collect();
            let names = others.iter().filter_map(|i| parts.get(*i));
            let names: Vec<String> = names.map(|p| format!("`{}`", p.path)).collect();
            let of = if names.is_empty() {
                "a stated opening of the solder mask".to_owned()
            } else {
                format!("the pads of {}", names.join(", "))
            };
            let span = design.instance(part.path).map_or(Span::DETACHED, |i| i.span);
            let path = part.path;
            let text =
                format!("the silkscreen mark at pin 1 of `{path}` is cut away by {of}; move the parts apart");
            Diagnostic::warning(codes::PIN_MARK_CUT, span, text)
        })
    });
    lost.collect()
}

/// The openings of the solder mask by pads and stated shapes, as the rule check takes them.
fn openings(board: &Board, parts: &[PartAt<'_>], cache: &mut SilkCache) -> Vec<Opening> {
    let mut out = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let Some(world) = part.world else { continue };
        let key = key_of(&(part.footprint_key, world.frame, world.side));
        let of_part = cache.openings.get(key, || openings_of(part, &world).into());
        out.extend(of_part.iter().map(|of| Opening {
            part: Some(index),
            of: of.clone(),
        }));
    }
    let stated = board.markings.iter().filter(|m| m.kind == SideKind::Mask);
    out.extend(stated.map(|m| Opening {
        part: None,
        of: Open {
            is_bottom: m.side == Side::Bottom,
            area: area_of_shape(&m.shape),
            shape: Arc::new(m.shape.clone()),
        },
    }));
    out
}

fn openings_of(part: &PartAt<'_>, world: &WorldPlacement) -> Vec<Open> {
    let is_bottom = world.side == Side::Bottom;
    let mut out = Vec::new();
    for pad in &part.part.footprint.pads {
        let outline = pad.outline(pad.mask).into_iter();
        let outline: Option<Vec<Point2>> = outline.map(|p| world.frame.apply_point(p)).collect();
        let Some(shape) = outline.and_then(|ring| Shape::polygon(&ring).ok()) else {
            continue;
        };
        let sides: &[bool] = match pad.kind {
            PadKind::Smd => &[is_bottom],
            PadKind::SmdFar => &[!is_bottom],
            PadKind::Plated(_) | PadKind::Hole(_) => &[false, true],
        };
        let (area, shape) = (area_of_shape(&shape), Arc::new(shape));
        out.extend(sides.iter().map(|&is_bottom| Open {
            is_bottom,
            area,
            shape: Arc::clone(&shape),
        }));
    }
    out
}

fn placed(frame: &Frame, line: &Line) -> Option<Line> {
    let points = line.points.iter().map(|p| frame.apply_point(*p));
    Some(Line {
        points: points.collect::<Option<Vec<_>>>()?,
        ..line.clone()
    })
}

/// Whether the way from `a` to `b` comes closer to `shape` than `reach`.
fn touches((a, b): (Point2, Point2), shape: &Shape, reach: Nm) -> bool {
    let Ok(area) = shape.grow(reach, TOLERANCE) else {
        return false;
    };
    let rings: Vec<Vec<Point2>> = area
        .polygons()
        .iter()
        .map(|p| p.outer().points().to_vec())
        .collect();
    cuts(a, b, &rings)
        .windows(2)
        .any(|w| w[0] < w[1] && area.contains(part_way(a, b, f64::midpoint(w[0], w[1]))))
}

/// Whether less than half of the mark at pin 1 is printed in one piece.
fn is_mark_lost(board: &Board, part: &PartAt<'_>) -> bool {
    let (Some(mark), Some(world)) = (pin_mark(&part.part.footprint), part.world) else {
        return false;
    };
    let left = board.printed(part.path, &world.frame, std::slice::from_ref(mark));
    let left = left.iter().flatten().map(length).fold(0.0, f64::max);
    left < length(mark) / 2.0
}

fn length(line: &Line) -> f64 {
    let along = |(a, b): (Point2, Point2)| ((b.x.0 - a.x.0) as f64).hypot((b.y.0 - a.y.0) as f64);
    segments(line).into_iter().map(along).sum()
}

/// The line that marks pin 1, for a footprint says no more than what is drawn: it reaches beyond the other lines, its end
/// is nearest to pad 1, and the footprint has no mirror image of it. The sides of a body have one.
fn pin_mark(footprint: &Footprint) -> Option<&Line> {
    let first = footprint.pads.iter().position(|p| p.number == "1")?;
    let boxes: Vec<Area> = footprint
        .pads
        .iter()
        .map(|p| area_of(&p.bounds().corners()))
        .collect();
    let all = area_of(
        footprint
            .pads
            .iter()
            .flat_map(|p| p.bounds().corners())
            .collect::<Vec<_>>()
            .iter(),
    );
    // Twice the center, which is on the grid.
    let middle = (all.0 + all.2, all.1 + all.3);
    let is_first = |p: Point2| {
        let nearest = (0..boxes.len()).min_by_key(|i| (distance(p, boxes[*i]), *i != first));
        nearest == Some(first)
    };
    let lines = &footprint.silk;
    lines.iter().enumerate().find_map(|(i, line)| {
        let others = lines.iter().enumerate().filter(|(k, _)| *k != i);
        let others = area_of(others.flat_map(|(_, l)| &l.points));
        let is_beyond = |p: &Point2| distance(*p, others) > i128::from(SAME).pow(2);
        let is_mark = others.0 <= others.2
            && line.points.iter().any(|p| is_beyond(p) && is_first(*p))
            && ![(true, false), (false, true), (true, true)].iter().any(|flip| {
                lines
                    .iter()
                    .enumerate()
                    .any(|(k, l)| k != i && is_mirrored(line, l, middle, *flip))
            });
        is_mark.then_some(line)
    })
}

/// The square of the distance of `p` from the box.
fn distance(p: Point2, to: Area) -> i128 {
    let dx = (to.0 - p.x.0).max(p.x.0 - to.2).max(0);
    let dy = (to.1 - p.y.0).max(p.y.0 - to.3).max(0);
    i128::from(dx).pow(2) + i128::from(dy).pow(2)
}

fn is_mirrored(a: &Line, b: &Line, middle: (i64, i64), flip: (bool, bool)) -> bool {
    let mirrored = |p: &Point2| {
        let x = if flip.0 { middle.0 - p.x.0 } else { p.x.0 };
        let y = if flip.1 { middle.1 - p.y.0 } else { p.y.0 };
        Point2::new(Nm(x), Nm(y))
    };
    let (a, b) = (
        area_of(&a.points.iter().map(mirrored).collect::<Vec<_>>()),
        area_of(&b.points),
    );
    let near = |a: i64, b: i64| (a - b).abs() <= SAME;
    near(a.0, b.0) && near(a.1, b.1) && near(a.2, b.2) && near(a.3, b.3)
}
