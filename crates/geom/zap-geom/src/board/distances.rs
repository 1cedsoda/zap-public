//! The distances that the voltages between nets ask of copper (spec section 12.10): how far two pieces have to be apart by
//! the nets they belong to, through air and along the surface of the board. The rules, the routers and the pours read them
//! here, so all of them keep the same.

use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};
use zap_model::{ApartSpec, BoardLayout, Design};

use crate::board::apart::{Prepared, length_between};
use crate::board::footprint::{Footprints, parts_at};
use crate::board::zones::{TOLERANCE, pad_shapes};
use crate::board::{Board, near};
use crate::poly::Shape;

#[cfg(test)]
mod tests;

/// What copper keeps from other copper on one layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Apart {
    /// Straight, whatever is between.
    pub straight: Nm,
    /// Along the surface; nothing where that is not more.
    pub surface: Nm,
    /// Narrower slots do not count for `surface`.
    pub groove: Nm,
}

impl Apart {
    fn most(self, other: Apart) -> Apart {
        Apart {
            straight: self.straight.max(other.straight),
            surface: self.surface.max(other.surface),
            // The path is shorter where fewer slots count.
            groove: self.groove.max(other.groove),
        }
    }

    /// The distance that keeps both without a look at the slots.
    pub fn widest(&self) -> Nm {
        self.straight.max(self.surface)
    }
}

/// Where a piece of copper is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// Between two layers of laminate.
    Inside,
    /// Outside, under the solder mask.
    Covered,
    Bare,
    Pad,
}

/// The number of the nets for which the same is asked; 0 for those nothing names.
pub type Group = u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Distances {
    needs: Vec<ApartSpec>,
    groups: BTreeMap<String, Group>,
    /// By the two groups, the needs that hold between them.
    between: Vec<Vec<usize>>,
    count: usize,
    /// The copper layers, from the top.
    copper: Vec<usize>,
    widest: Nm,
    ground: Ground,
}

/// The board itself, as far as a need asks for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ground {
    /// By the width from which a slot counts: the board with the narrower ones filled.
    surfaces: BTreeMap<Nm, Surface>,
}

impl Distances {
    /// `None` where nothing is asked. The parts of `board` have to be placed.
    pub fn of(
        layout: &BoardLayout,
        design: &Design,
        board: &Board,
        footprints: &Footprints,
    ) -> Option<Distances> {
        let mut out = Distances::flat(&layout.apart, board.stackup.copper())?;
        let grooves: Vec<Nm> = layout
            .apart
            .iter()
            .filter(|n| n.creepage > Nm::ZERO)
            .map(|n| n.groove)
            .collect();
        if !grooves.is_empty() {
            let whole = body(design, board, footprints);
            for groove in grooves {
                let surface = || Surface::of(&whole, groove);
                out.ground.surfaces.entry(groove).or_insert_with(surface);
            }
        }
        Some(out)
    }

    /// On a board without edges and slots.
    pub fn flat(needs: &[ApartSpec], copper: Vec<usize>) -> Option<Distances> {
        if needs.is_empty() {
            return None;
        }
        let names = needs.iter().flat_map(|n| n.a.iter().chain(n.b.iter().flatten()));
        let mut sides: BTreeMap<&String, Vec<(bool, bool)>> = BTreeMap::new();
        for name in names {
            sides.entry(name).or_insert_with(|| {
                let of = |n: &ApartSpec| {
                    let a = n.a.contains(name);
                    (a, n.b.as_ref().map_or(!a, |b| b.contains(name)))
                };
                needs.iter().map(of).collect()
            });
        }
        // Group 0: on no side but the one of everything else.
        let mut kinds: Vec<Vec<(bool, bool)>> = vec![needs.iter().map(|n| (false, n.b.is_none())).collect()];
        let mut groups = BTreeMap::new();
        for (name, of) in sides {
            let at = kinds.iter().position(|k| *k == of).unwrap_or_else(|| {
                kinds.push(of);
                kinds.len() - 1
            });
            groups.insert(name.clone(), Group::try_from(at).unwrap_or(0));
        }
        let mut between = Vec::with_capacity(kinds.len() * kinds.len());
        for x in &kinds {
            for y in &kinds {
                let sides = x.iter().zip(y);
                let hold = sides.map(|(x, y)| (x.0 && y.1) || (x.1 && y.0));
                between.push(
                    hold.enumerate()
                        .filter(|(_, hold)| *hold)
                        .map(|(i, _)| i)
                        .collect(),
                );
            }
        }
        let widest = |n: &ApartSpec| [n.inner, n.covered, n.bare, n.lead, n.creepage].into_iter().max();
        Some(Distances {
            widest: needs.iter().filter_map(widest).max().unwrap_or(Nm::ZERO),
            needs: needs.to_vec(),
            groups,
            count: kinds.len(),
            between,
            copper,
            ground: Ground::default(),
        })
    }

    pub fn needs(&self) -> &[ApartSpec] {
        &self.needs
    }

    /// No distance is larger.
    pub fn widest(&self) -> Nm {
        self.widest
    }

    /// How many groups there are.
    pub fn groups(&self) -> Group {
        Group::try_from(self.count).unwrap_or(Group::MAX)
    }

    /// Of the net or the pin `name`.
    pub fn group(&self, name: Option<&str>) -> Group {
        name.and_then(|n| self.groups.get(n)).copied().unwrap_or(0)
    }

    /// The needs between two groups, by position. Copper of one net has none, whatever this says.
    pub fn between(&self, a: Group, b: Group) -> &[usize] {
        let at = a as usize * self.count + b as usize;
        self.between.get(at).map_or(&[], Vec::as_slice)
    }

    pub fn is_inside(&self, layer: usize) -> bool {
        self.copper.first() != Some(&layer) && self.copper.last() != Some(&layer)
    }

    /// What the need asks between two pieces on one layer.
    pub fn asked(&self, need: usize, a: Place, b: Place) -> Apart {
        let Some(need) = self.needs.get(need) else {
            return Apart::default();
        };
        let of = |place: Place| match place {
            Place::Inside => need.inner,
            Place::Covered => need.covered,
            Place::Bare => need.bare,
            Place::Pad => need.lead,
        };
        let straight = of(a).max(of(b));
        let inside = a == Place::Inside || b == Place::Inside;
        let surface = if inside || need.creepage <= straight {
            Nm::ZERO
        } else {
            need.creepage
        };
        Apart {
            straight,
            surface,
            groove: if surface > Nm::ZERO { need.groove } else { Nm::ZERO },
        }
    }

    /// [`Distances::is_inside`] by the position of a layer among those of copper.
    pub fn is_inner(&self, position: usize) -> bool {
        position > 0 && position + 1 < self.copper.len()
    }

    /// What all needs ask between a track or a via of one group and copper of another on one layer. Both are taken
    /// for covered by the solder mask, as a tented via is.
    pub fn from_track(&self, track: Group, other: Group, is_inside: bool, is_pad: bool) -> Apart {
        let (own, there) = match (is_inside, is_pad) {
            (true, _) => (Place::Inside, Place::Inside),
            (false, true) => (Place::Covered, Place::Pad),
            (false, false) => (Place::Covered, Place::Covered),
        };
        let needs = self.between(track, other).iter();
        needs
            .map(|n| self.asked(*n, own, there))
            .fold(Apart::default(), Apart::most)
    }

    /// The surface on which slots narrower than `groove` do not count; `None` on a [flat](Distances::flat) board.
    pub fn surface(&self, groove: Nm) -> Option<&Surface> {
        self.ground.surfaces.get(&groove)
    }

    /// Whether two pieces are too close, each `margin` smaller than it is given.
    pub fn is_near(&self, asked: Apart, a: &Prepared, b: &Prepared, margin: Nm) -> bool {
        if !a.apart(b, Nm(asked.straight.0 + margin.0)) {
            return true;
        }
        let within = Nm(asked.surface.0 + margin.0);
        if asked.surface == Nm::ZERO || a.apart(b, within) {
            return false;
        }
        let surface = self.surface(asked.groove);
        surface.is_none_or(|s| s.way(a, b, within.0).is_some())
    }
}

/// The board without its cutouts and its holes without copper.
pub fn body(design: &Design, board: &Board, footprints: &Footprints) -> Shape {
    let mut rings = vec![board.outline.outer.clone()];
    rings.extend(board.outline.holes.iter().cloned());
    let whole = Shape::from_contours(&rings).unwrap_or_else(|_| Shape::empty());
    let holes = bare_holes(design, board, footprints);
    if holes.is_empty() {
        return whole;
    }
    whole.difference(&Shape::union_all(&holes))
}

/// The holes without copper, by the parts.
pub fn bare_holes(design: &Design, board: &Board, footprints: &Footprints) -> Vec<Shape> {
    let mut out = Vec::new();
    for part in parts_at(design, &board.placements, footprints) {
        let Some(world) = &part.world else { continue };
        let pads = pad_shapes(&part.part.footprint, world, board).into_iter();
        out.extend(
            pads.filter(|p| p.hole)
                .filter_map(|p| Some((*p.shape?.shape).clone())),
        );
    }
    out
}

/// A side of the board, on which a creeping current goes around what is cut out.
#[derive(Clone, Debug)]
pub struct Surface {
    shape: Shape,
    edges: Prepared,
    /// Where a shortest path may bend: the corners that stand into the board.
    corners: Vec<Point2>,
}

impl PartialEq for Surface {
    fn eq(&self, other: &Surface) -> bool {
        self.shape == other.shape
    }
}
impl Eq for Surface {}

/// A path along the surface, with its length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    pub length: Nm,
    pub points: Vec<Point2>,
}

/// The shortest paths from a piece of copper to the corners around it.
#[derive(Debug)]
pub struct Reach<'a> {
    surface: &'a Surface,
    from: &'a Prepared,
    within: i64,
    /// The corners in reach: where, how far, and over which one.
    corners: Vec<(Point2, i64, Option<usize>)>,
}

impl Surface {
    /// `body` with everything narrower than `groove` filled: there the path runs straight across.
    pub fn of(body: &Shape, groove: Nm) -> Surface {
        // A slot of exactly this width counts, also after rounding.
        let half = Nm(groove.0 / 2 - TOLERANCE.0);
        let closed = if half > Nm::ZERO {
            body.grow(half, TOLERANCE).and_then(|s| s.shrink(half, TOLERANCE))
        } else {
            Ok(body.clone())
        };
        let shape = closed.unwrap_or_else(|_| body.clone());
        let mut corners = Vec::new();
        for polygon in shape.polygons() {
            for (ring, is_hole) in
                std::iter::once((polygon.outer(), false)).chain(polygon.holes().iter().map(|h| (h, true)))
            {
                let points = ring.points();
                let n = points.len();
                let turns_left = ring.double_area() > 0;
                for i in 0..n {
                    let (a, p, b) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
                    let turn = i128::from(p.x.0 - a.x.0) * i128::from(b.y.0 - p.y.0)
                        - i128::from(p.y.0 - a.y.0) * i128::from(b.x.0 - p.x.0);
                    let bulges = if turns_left { turn > 0 } else { turn < 0 };
                    if turn != 0 && bulges == is_hole {
                        corners.push(p);
                    }
                }
            }
        }
        Surface {
            edges: Prepared::new(&shape),
            shape,
            corners,
        }
    }

    /// Whether nothing is cut out in the box around two points.
    pub fn is_whole(&self, a: Point2, b: Point2) -> bool {
        let mut whole = true;
        self.edges.edges_near(a, b, 0, &mut |_, _| whole = false);
        whole
    }
    /// The shortest path from `a` to `b`, if it is shorter than `within`.
    pub fn way(&self, a: &Prepared, b: &Prepared, within: i64) -> Option<Way> {
        let (p, q) = a.closest(b, within)?;
        if self.edges.joins(p, q) {
            return Some(Way {
                length: Nm(length_between(p, q)),
                points: vec![p, q],
            });
        }
        self.reach(a, within).way(b)
    }

    pub fn reach<'a>(&'a self, from: &'a Prepared, within: i64) -> Reach<'a> {
        // Never shorter than straight, so what is farther away than that is out of reach.
        let near = self.corners.iter().filter_map(|c| {
            let start = from.nearest(*c, within)?;
            Some((*c, length_between(start, *c), self.edges.joins(start, *c)))
        });
        let near: Vec<(Point2, i64, bool)> = near.collect();
        let mut best: Vec<(i64, Option<usize>)> = near
            .iter()
            .map(|(_, far, sees)| (if *sees { *far } else { i64::MAX }, None))
            .collect();
        let mut done = vec![false; near.len()];
        loop {
            let open = (0..near.len()).filter(|i| !done[*i] && best[*i].0 < within);
            let Some(i) = open.min_by_key(|i| (best[*i].0, *i)) else {
                break;
            };
            done[i] = true;
            for j in 0..near.len() {
                if done[j] {
                    continue;
                }
                let far = best[i].0.saturating_add(length_between(near[i].0, near[j].0));
                if far < best[j].0 && far < within && self.edges.joins(near[i].0, near[j].0) {
                    best[j] = (far, Some(i));
                }
            }
        }
        let corners = near.iter().zip(&best);
        Reach {
            surface: self,
            from,
            within,
            corners: corners.map(|((c, ..), (far, over))| (*c, *far, *over)).collect(),
        }
    }
}

impl Reach<'_> {
    /// Whether a path to `p` is shorter than `within`, which is not more than the reach was made for.
    pub fn is_within(&self, p: Point2, within: i64) -> bool {
        let edges = &self.surface.edges;
        let Some(start) = self.from.nearest(p, within) else {
            return false;
        };
        edges.joins(start, p)
            || self
                .corners
                .iter()
                .any(|(c, far, _)| far.saturating_add(length_between(*c, p)) < within && edges.joins(*c, p))
    }

    fn way(&self, to: &Prepared) -> Option<Way> {
        let mut best: Option<(i64, usize, Point2)> = None;
        for (i, (c, far, _)) in self.corners.iter().enumerate() {
            let left = best.map_or(self.within, |b| b.0).saturating_sub(*far);
            if left <= 0 {
                continue;
            }
            if let Some(end) = to.nearest(*c, left)
                && self.surface.edges.joins(*c, end)
            {
                best = Some((far + length_between(*c, end), i, end));
            }
        }
        let (length, last, end) = best?;
        let mut points = vec![end];
        let mut at = Some(last);
        let mut first = end;
        while let Some(i) = at {
            first = self.corners[i].0;
            points.push(first);
            at = self.corners[i].2;
        }
        points.extend(self.from.nearest(first, self.within));
        points.reverse();
        Some(Way {
            length: Nm(length),
            points,
        })
    }
}

/// The shortest way from copper on one side of the board to copper on the other, over an edge of `body` and down it, if it is
/// shorter than `within`. What is cut out beside that way is not looked at, so it may be longer than this says.
pub fn over_edge(body: &Prepared, thickness: Nm, a: &Prepared, b: &Prepared, within: i64) -> Option<Way> {
    let left = within - thickness.0;
    let (p, q) = a.closest(b, left)?;
    let mut best: (i64, Option<[Point2; 3]>) = (left, None);
    body.edges_near(p, q, left, &mut |from, to| {
        let whole = length_between(from, to);
        let at = |t: i64| {
            let on = |a: Nm, b: Nm| {
                let step = i128::from(b.0 - a.0) * i128::from(t) / i128::from(whole.max(1));
                Nm(a.0 + i64::try_from(step).unwrap_or(0))
            };
            Point2::new(on(from.x, to.x), on(from.y, to.y))
        };
        let far = |t: i64| {
            let e = at(t);
            let (s, t) = (a.nearest(e, i64::MAX / 8)?, b.nearest(e, i64::MAX / 8)?);
            Some((length_between(s, e) + length_between(e, t), [s, e, t]))
        };
        let cost = |t: i64| far(t).map_or(i64::MAX, |f| f.0);
        // The sum has one valley along an edge as long as the pieces are convex; the ends are looked at in any case.
        let (mut low, mut high) = (0, whole);
        while high - low > 2 {
            let third = (high - low) / 3;
            if cost(low + third.max(1)) <= cost(high - third.max(1)) {
                high -= third.max(1);
            } else {
                low += third.max(1);
            }
        }
        for t in [0, low, i64::midpoint(low, high), high, whole] {
            if let Some((length, points)) = far(t)
                && length < best.0
            {
                best = (length, Some(points));
            }
        }
    });
    let points = best.1?;
    Some(Way {
        length: Nm(best.0 + thickness.0),
        points: points.to_vec(),
    })
}

/// The box around the points of a path.
pub fn around(points: &[Point2]) -> Option<crate::poly::Rect> {
    let first = points.first()?;
    let (x0, y0, x1, y1) = near::area_of(points);
    Some(crate::poly::Rect {
        min: Point2::new(Nm(x0.min(first.x.0)), Nm(y0.min(first.y.0))),
        max: Point2::new(Nm(x1), Nm(y1)),
    })
}
