//! Large solids in tiles. A plane or the slab of a large board is one shape around thousands of holes, so any change
//! made all of it anew. Cut along a fixed grid, a tile is made again only if an edge in it changed ([`Cut::keys`]).
//!
//! No seam is seen, because both sides of a cut have the same corners on it: where an edge crosses a line of the grid
//! follows from that edge alone, not from what else is in the tile, and it becomes a corner before the tile is cut out.
//! Along a cut there is no wall, else there would be faces inside the copper.

use std::hash::Hash as _;
use std::sync::OnceLock;

use zap_base::num::{Nm, Point2};
use zap_geom::board::content::{ContentHasher, key_of};
use zap_geom::board::near::{Area, Near, Rings, area_of};
use zap_geom::poly::{Contour, Shape};

use crate::Mesh;
use crate::board::mesh;

#[cfg(test)]
mod tests;

/// The side of a tile. A drag changes copper over a few millimetres; a board has a few hundred tiles at most.
const TILE: i64 = 25_000_000;
/// Boards lie on round numbers: the lines of the grid do not, so an edge seldom runs along one.
const OFFSET: i64 = 377_123;
/// A shape with fewer corners is made as a whole, sooner than its tiles are told apart.
const FEW: usize = 4_000;

/// A tile by its place in the grid.
pub(super) type Tile = (i64, i64);

/// The tile, its edges included.
fn area(tile: Tile) -> Area {
    let at = |i: i64| i.saturating_mul(TILE).saturating_add(OFFSET);
    (at(tile.0), at(tile.1), at(tile.0 + 1), at(tile.1 + 1))
}

/// Whether what lies within `around` reaches over more than a few tiles.
pub(super) fn is_large(around: Area) -> bool {
    around.0 <= around.2 && (around.2 - around.0).max(around.3 - around.1) > 2 * TILE
}
/// The first and the last tile along an axis that `lo..=hi` touches.
fn along(lo: i64, hi: i64) -> (i64, i64) {
    let at = |v: i64| v.saturating_sub(OFFSET).div_euclid(TILE);
    (at(lo.saturating_sub(1)), at(hi))
}

/// The union of some shapes, to be made tile by tile.
#[derive(Debug)]
pub(super) struct Cut<'a> {
    shapes: Vec<&'a Shape>,
    /// The tiles from the first to the last along both axes.
    from: Tile,
    to: Tile,
    /// Of all shapes, with the boxes around them: only what is made anew asks for them.
    rings: OnceLock<(Vec<&'a Contour>, Near)>,
}

impl<'a> Cut<'a> {
    /// `None` for what is better made as a whole. `more` corners are in the drills that will go out of it.
    pub fn of(shapes: Vec<&'a Shape>, more: usize) -> Option<Cut<'a>> {
        let rings = || shapes.iter().flat_map(|s| s.rings());
        if more + rings().map(|r| r.points().len()).sum::<usize>() < FEW {
            return None;
        }
        let around = area_of(
            shapes
                .iter()
                .flat_map(|s| s.polygons())
                .flat_map(|p| p.outer().points()),
        );
        if !is_large(around) {
            return None;
        }
        let (x, y) = (along(around.0, around.2), along(around.1, around.3));
        Some(Cut {
            shapes,
            from: (x.0, y.0),
            to: (x.1, y.1),
            rings: OnceLock::new(),
        })
    }

    /// The tiles with something in them, in a fixed order, each with its box and the key of what is there: the edges
    /// that touch it, or which shapes cover it without an edge.
    pub fn keys(&self) -> Vec<(Tile, Area, u128)> {
        let columns = self.to.0 - self.from.0 + 1;
        let index = |(x, y): Tile| usize::try_from((y - self.from.1) * columns + x - self.from.0).ok();
        let rows = self.from.1..=self.to.1;
        let tiles: Vec<Tile> = rows
            .flat_map(|y| (self.from.0..=self.to.0).map(move |x| (x, y)))
            .collect();
        // Sums, so that the order of the rings says nothing.
        let mut keys = vec![0_u128; tiles.len()];
        let mut edges = vec![false; tiles.len()];
        for (which, shape) in self.shapes.iter().enumerate() {
            edges.fill(false);
            for ring in shape.rings() {
                for (a, b) in edges_of(ring.points()) {
                    let key = key_of(&(a, b));
                    let (x0, x1) = along(a.x.0.min(b.x.0), a.x.0.max(b.x.0));
                    let (y0, y1) = along(a.y.0.min(b.y.0), a.y.0.max(b.y.0));
                    for tile in (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))) {
                        let Some(i) = Some(tile).filter(|t| self.has(*t)).and_then(index) else {
                            continue;
                        };
                        keys[i] = keys[i].wrapping_add(key);
                        edges[i] = true;
                    }
                }
            }
            let of_shape = area_of(shape.polygons().iter().flat_map(|p| p.outer().points()));
            let mut rings = None;
            for (i, tile) in tiles.iter().enumerate().filter(|(i, _)| !edges[*i]) {
                let own = area(*tile);
                let is_beside =
                    own.2 < of_shape.0 || of_shape.2 < own.0 || own.3 < of_shape.1 || of_shape.3 < own.1;
                let corner = Point2::new(Nm(own.0), Nm(own.1));
                if !is_beside && rings.get_or_insert_with(|| Rings::of(shape)).contains(corner) {
                    keys[i] = keys[i].wrapping_add(key_of(&("covered", which)));
                }
            }
        }
        let with_something = tiles.into_iter().zip(keys).filter(|(_, key)| *key != 0);
        with_something
            .map(|(tile, key)| {
                let mut of = ContentHasher::default();
                (tile, key).hash(&mut of);
                (tile, area(tile), of.key())
            })
            .collect()
    }

    fn has(&self, (x, y): Tile) -> bool {
        (self.from.0..=self.to.0).contains(&x) && (self.from.1..=self.to.1).contains(&y)
    }

    /// The shapes in `tile` without the `drills`, extruded, with walls everywhere but along the cuts.
    pub fn mesh(&self, tile: Tile, drills: &[&Shape], lo: Nm, hi: Nm) -> Option<Mesh> {
        let (rings, near) = self.rings.get_or_init(|| {
            let rings: Vec<&Contour> = self.shapes.iter().flat_map(|s| s.rings()).collect();
            let near = Near::of(rings.iter().map(|r| area_of(r.points())));
            (rings, near)
        });
        let around = area(tile);
        let mut stated = Vec::new();
        let mut within = |rings: &mut dyn Iterator<Item = &Contour>| {
            let cut: Vec<Vec<Point2>> = rings
                .map(|ring| cut_out(ring.points(), around, &mut stated))
                .filter(|ring| ring.len() > 2)
                .collect();
            Shape::wound(&cut).unwrap_or_else(|_| Shape::empty())
        };
        let near = near.all(around);
        let mut copper = within(&mut near.iter().filter_map(|i| rings.get(*i).copied()));
        if !drills.is_empty() {
            copper = copper.difference(&within(&mut drills.iter().flat_map(|d| d.rings())));
        }
        mesh::extrude_with(&copper, lo, hi, |a, b| {
            let line = line_of(around, a, b)?;
            // The shape itself may end on a line of the grid.
            let on_line = stated
                .iter()
                .filter(|(p, q)| line_of(around, *p, *q) == Some(line));
            let (from, to) = (a.min(b), a.max(b));
            let shared = on_line.map(|(p, q)| (from.max(*p.min(q)), to.min(*p.max(q))));
            let shared = shared.filter(|(p, q)| p < q);
            Some(shared.map(|(p, q)| if a < b { (p, q) } else { (q, p) }).collect())
        })
    }
}

fn edges_of(ring: &[Point2]) -> impl Iterator<Item = (Point2, Point2)> {
    let next = ring.iter().skip(1).chain(ring.first());
    ring.iter().copied().zip(next.copied())
}

/// Which side of `around` the edge from `a` to `b` runs along: the ones across x first.
fn line_of(around: Area, a: Point2, b: Point2) -> Option<usize> {
    let sides = [
        (true, around.0),
        (true, around.2),
        (false, around.1),
        (false, around.3),
    ];
    sides.into_iter().position(|(is_x, at)| {
        let on = |p: Point2| if is_x { p.x.0 == at } else { p.y.0 == at };
        on(a) && on(b)
    })
}

/// The part of `ring` in `around`: it follows the border where it is outside. `along` gets the edges of the ring that run
/// along the border themselves.
fn cut_out(ring: &[Point2], around: Area, along: &mut Vec<(Point2, Point2)>) -> Vec<Point2> {
    let mut points = Vec::with_capacity(ring.len());
    for (a, b) in edges_of(ring) {
        points.push(a);
        crossings(a, b, around, &mut points);
        along.extend(line_of(around, a, b).map(|_| (a, b)));
    }
    // Every crossing is a corner now, so nothing is rounded here.
    points.retain(|p| around.0 <= p.x.0 && p.x.0 <= around.2);
    // Beside the tile it goes along a side now, past the corners.
    let mut passed = Vec::with_capacity(points.len() + 4);
    for (a, b) in edges_of(&points) {
        passed.push(a);
        if a.x == b.x {
            crossings(a, b, around, &mut passed);
        }
    }
    passed.retain(|p| around.1 <= p.y.0 && p.y.0 <= around.3);
    passed.dedup();
    passed
}

/// Adds where the edge from `a` to `b` crosses the lines of the borders of `around`, in its direction.
fn crossings(a: Point2, b: Point2, around: Area, out: &mut Vec<Point2>) {
    let first = out.len();
    let between = |u: i64, v: i64, at: i64| u.min(v) < at && at < u.max(v);
    // The same from both ends.
    let (p, q) = (a.min(b), a.max(b));
    let on = |u: (i64, i64), v: (i64, i64), at: i64| {
        let (du, dv) = (i128::from(u.1 - u.0), i128::from(v.1 - v.0));
        let n = (i128::from(at) - i128::from(u.0)) * dv;
        let (n, d) = if du < 0 { (-n, -du) } else { (n, du) };
        i128::from(v.0) + (2 * n + d).div_euclid(2 * d)
    };
    let (x, y) = ((p.x.0, q.x.0), (p.y.0, q.y.0));
    let to_nm = |v: i128| Nm(i64::try_from(v).unwrap_or(i64::MAX));
    for at in [around.0, around.2] {
        if between(x.0, x.1, at) {
            out.push(Point2::new(Nm(at), to_nm(on(x, y, at))));
        }
    }
    for at in [around.1, around.3] {
        if between(y.0, y.1, at) {
            out.push(Point2::new(to_nm(on(y, x, at)), Nm(at)));
        }
    }
    let (right, up) = ((b.x.0 - a.x.0).signum(), (b.y.0 - a.y.0).signum());
    if let Some(added) = out.get_mut(first..) {
        added.sort_unstable_by_key(|p| (p.x.0 * right, p.y.0 * up));
    }
}
