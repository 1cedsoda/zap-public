//! What of the lines of a footprint is printed: a connector at the edge has its body beyond the board, and silkscreen is
//! printed on the board only. A fab takes a drawing that leaves the outline for a mistake. Nor is it printed at the pads of
//! other parts ([`trim_silk`]).

use zap_base::num::{Nm, Point2};
use zap_model::Path;

use super::Board;
use super::apart::in_ring;
use super::near::{Area, area_of, grown};
use super::relation::{cuts, part_way};
use crate::footprint::{Area as Filled, Line};
use crate::layers::{Rel, SideKind};
use crate::poly::Shape;
use crate::sketch::Frame;

mod neighbors;
#[cfg(test)]
mod tests;

pub use neighbors::{SilkCache, trim_silk};

/// How far a rounded corner of the board shrunk by half a line may be off.
const TOLERANCE: Nm = Nm(1_000);

impl Board {
    /// `lines` of the footprint of `part` placed at `frame`, in board coordinates, without what would be printed beyond
    /// the outline, into a cutout or at the pads of others ([`Board::silk_gaps`]). `None` when a point leaves the
    /// coordinate range.
    pub fn printed(&self, part: &Path, frame: &Frame, lines: &[Line]) -> Option<Vec<Line>> {
        let gaps = self.silk_gaps.get(part).map_or(&[][..], Vec::as_slice);
        let mut out = Vec::with_capacity(lines.len());
        for line in lines {
            let points = line.points.iter().map(|p| frame.apply_point(*p));
            let placed = Line {
                points: points.collect::<Option<Vec<_>>>()?,
                ..line.clone()
            };
            let is_inland = self.is_inland(&placed);
            if is_inland && gaps.is_empty() {
                out.push(placed);
            } else {
                out.extend(self.cut(&placed, is_inland, gaps));
            }
        }
        Some(out)
    }

    /// An area of the footprint of `part` placed at `frame`, in board coordinates; silkscreen in the pieces that are
    /// printed: on the board and, beside the part, not at the pads of others. `None` when a point leaves the coordinate
    /// range.
    pub fn filled(&self, part: &Path, frame: &Frame, area: &Filled) -> Option<Vec<Filled>> {
        let (outer, holes) = area.placed(frame)?;
        let placed = Filled {
            outer,
            holes,
            ..*area
        };
        if area.kind != SideKind::Silk {
            return Some(vec![placed]);
        }
        // The gaps are those on the side of the part.
        let gaps = self.silk_gaps.get(part).filter(|_| area.rel == Rel::Near);
        let gaps = gaps.map_or(&[][..], Vec::as_slice);
        let is_inland = self.is_inland(&edge(&placed));
        if is_inland && gaps.is_empty() {
            return Some(vec![placed]);
        }
        let Some(mut shape) = placed.shape() else {
            return Some(vec![placed]);
        };
        if let Some(surface) = self.surface().filter(|_| !is_inland) {
            shape = shape.intersection(&surface);
        }
        for gap in gaps {
            shape = shape.difference(gap);
        }
        Some(Filled::of(area.kind, area.rel, &shape).collect())
    }

    /// Whether [`Board::filled`] reads nothing of the board but the gaps of the part and that `areas` are well inside.
    pub fn fills_whole(&self, frame: &Frame, areas: &[Filled]) -> bool {
        let silk = areas.iter().filter(|a| a.kind == SideKind::Silk);
        silk.filter_map(|a| {
            a.placed(frame)
                .map(|(outer, holes)| Filled { outer, holes, ..*a })
        })
        .all(|placed| self.is_inland(&edge(&placed)))
    }

    /// Whether [`Board::printed`] reads nothing of the board but the gaps of the part and that `lines` are well inside.
    pub fn prints_whole(&self, frame: &Frame, lines: &[Line]) -> bool {
        lines.iter().all(|line| {
            let points = line.points.iter().map(|p| frame.apply_point(*p));
            let points: Option<Vec<_>> = points.collect();
            points.is_none_or(|points| {
                self.is_inland(&Line {
                    points,
                    ..line.clone()
                })
            })
        })
    }

    /// Whether no edge of the board comes near the line and it lies on the board. A board without an outline has no edge.
    fn is_inland(&self, line: &Line) -> bool {
        let outer = &self.outline.outer;
        let Some(first) = line.points.first().filter(|_| outer.len() >= 3) else {
            return true;
        };
        let area = grown(area_of(&line.points), line.width.0 / 2 + 1);
        let clear = |ring: &[Point2]| {
            let mut edges = ring.iter().zip(ring.iter().cycle().skip(1));
            edges.all(|(a, b)| !meets(area_of([a, b]), area))
        };
        let holes = &self.outline.holes;
        clear(outer)
            && holes.iter().all(|ring| clear(ring))
            && in_ring(*first, outer)
            && !holes.iter().any(|ring| in_ring(*first, ring))
    }

    fn surface(&self) -> Option<Shape> {
        let mut shape = Shape::polygon(&self.outline.outer).ok()?;
        for hole in &self.outline.holes {
            shape = shape.difference(&Shape::polygon(hole).ok()?);
        }
        Some(shape)
    }

    fn cut(&self, line: &Line, is_inland: bool, gaps: &[Shape]) -> Vec<Line> {
        // By half a line, so that the ink ends at the edge and not the middle of it.
        let half = Nm(line.width.0 / 2 + line.width.0 % 2);
        let surface = (!is_inland)
            .then(|| self.surface()?.shrink(half, TOLERANCE).ok())
            .flatten();
        let gaps: Vec<Shape> = gaps.iter().filter_map(|g| g.grow(half, TOLERANCE).ok()).collect();
        let is_free = |p: Point2| {
            surface.as_ref().is_none_or(|s| s.contains(p)) && !gaps.iter().any(|gap| gap.contains(p))
        };
        let rings: Vec<Vec<Point2>> = surface
            .iter()
            .chain(&gaps)
            .flat_map(Shape::polygons)
            .flat_map(|p| std::iter::once(p.outer()).chain(p.holes()))
            .map(|ring| ring.points().to_vec())
            .collect();
        let mut whole = true;
        let mut runs: Vec<Vec<Point2>> = Vec::new();
        for (a, b) in segments(line) {
            for w in cuts(a, b, &rings).windows(2).filter(|w| w[0] < w[1]) {
                if !is_free(part_way(a, b, f64::midpoint(w[0], w[1]))) {
                    whole = false;
                    continue;
                }
                let (from, to) = (part_way(a, b, w[0]), part_way(a, b, w[1]));
                match runs.last_mut().filter(|run| run.last() == Some(&from)) {
                    Some(run) => run.push(to),
                    None => runs.push(vec![from, to]),
                }
            }
        }
        if whole {
            return vec![line.clone()];
        }
        // A closed line that was cut elsewhere goes on through its first point.
        if line.closed
            && runs.len() > 1
            && runs.last().and_then(|run| run.last()) == runs[0].first()
            && let Some(mut last) = runs.pop()
        {
            last.extend(runs[0].iter().skip(1));
            runs[0] = last;
        }
        // What is shorter than the line is wide would be a dot.
        let long = |run: &Vec<Point2>| {
            let area = area_of(run);
            (area.2 - area.0).max(area.3 - area.1) >= line.width.0
        };
        let line = |points| Line {
            points,
            width: line.width,
            closed: false,
        };
        runs.into_iter().filter(long).map(line).collect()
    }
}

fn edge(area: &Filled) -> Line {
    Line {
        points: area.outer.clone(),
        width: Nm::ZERO,
        closed: true,
    }
}
/// The ways between the points of `line`, the one back to the first included where it is closed.
fn segments(line: &Line) -> Vec<(Point2, Point2)> {
    let next = line.points.iter().skip(1);
    let mut out: Vec<(Point2, Point2)> = line.points.iter().copied().zip(next.copied()).collect();
    if let (true, Some(first), Some(last)) = (line.closed, line.points.first(), line.points.last()) {
        out.push((*last, *first));
    }
    out
}

fn meets(a: Area, b: Area) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}
