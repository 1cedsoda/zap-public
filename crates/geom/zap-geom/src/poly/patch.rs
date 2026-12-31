//! Exchanging a few edges of a large shape, when it is known which ones an operation on the whole would change.

use std::collections::{BTreeMap, BTreeSet};

use i_overlay::core::fill_rule::FillRule;
use zap_base::num::Point2;

use crate::poly::shape::{resolve, to_int_ring};
use crate::poly::{Contour, Location, Polygon, Shape};

#[cfg(test)]
mod tests;

/// An edge of a ring in the direction of the ring.
pub(crate) type Edge = (Point2, Point2);

fn edges_of(ring: &Contour) -> impl Iterator<Item = Edge> + '_ {
    let points = ring.points();
    let next = points.iter().cycle().skip(1);
    points.iter().copied().zip(next.copied())
}

/// What of a polygon has to be put together anew.
#[derive(Clone, Debug, Default)]
struct Touched {
    outer: bool,
    holes: BTreeSet<usize>,
}

impl Shape {
    pub(crate) fn edges(&self) -> BTreeSet<Edge> {
        let rings = self.polygons().iter();
        let rings = rings.flat_map(|p| std::iter::once(p.outer()).chain(p.holes()));
        rings.flat_map(edges_of).collect()
    }

    /// The shape with the edges `come` in place of `gone`. `None` if it does not have all of `gone`, or the edges do not
    /// close.
    pub(crate) fn patched(&self, gone: &BTreeSet<Edge>, come: &BTreeSet<Edge>) -> Option<Shape> {
        if gone.is_empty() && come.is_empty() {
            return Some(self.clone());
        }
        let ends: BTreeSet<Point2> = gone.iter().chain(come).flat_map(|(a, b)| [*a, *b]).collect();
        // Points are ordered by x first: most are ruled out by it alone.
        let (first, last) = (*ends.first()?, *ends.last()?);
        let meets = |ring: &Contour| {
            let mut points = ring.points().iter();
            points.any(|p| first <= *p && *p <= last && ends.contains(p))
        };
        let mut touched: BTreeMap<usize, Touched> = BTreeMap::new();
        let mut loose: BTreeSet<Edge> = come.clone();
        let mut left = gone.len();
        for (i, polygon) in self.polygons().iter().enumerate() {
            let rings = std::iter::once(polygon.outer())
                .chain(polygon.holes())
                .enumerate();
            for (k, ring) in rings.filter(|(_, ring)| meets(ring)) {
                let of = touched.entry(i).or_default();
                match k.checked_sub(1) {
                    None => of.outer = true,
                    Some(hole) => {
                        of.holes.insert(hole);
                    }
                }
                for edge in edges_of(ring) {
                    if gone.contains(&edge) {
                        left -= 1;
                    } else if !loose.insert(edge) {
                        return None;
                    }
                }
            }
        }
        if left != 0 {
            return None;
        }
        let loops = loops(loose)?;
        for ring in &loops {
            // A hole that touches nothing: the polygon it is cut into has no other part in this.
            let start = *ring.first()?;
            for (i, polygon) in self.polygons().iter().enumerate() {
                if !touched.contains_key(&i) && has_inside(polygon, start) {
                    touched.insert(i, Touched::default());
                }
            }
        }
        let mut rings = loops
            .iter()
            .map(|ring| to_int_ring(ring).ok())
            .collect::<Option<Vec<_>>>()?;
        // A piece in a hole is filled over unless the hole is put together with it. A point of each ring that may be one.
        let within: Vec<Point2> = loops.iter().filter_map(|ring| ring.first().copied()).collect();
        let kept = touched.iter().filter(|(_, of)| !of.outer);
        let kept = kept.filter_map(|(&i, _)| self.polygons().get(i)?.outer().points().first().copied());
        let within: Vec<Point2> = within.into_iter().chain(kept).collect();
        // The holes nothing happens to, by the outer contour they are in.
        let mut untouched: BTreeMap<&Contour, Vec<&Contour>> = BTreeMap::new();
        for (&i, of) in &touched {
            let polygon = self.polygons().get(i)?;
            let holes = polygon.holes().iter().enumerate();
            let holes = holes.filter(|(k, _)| !of.holes.contains(k)).map(|(_, hole)| hole);
            if of.outer {
                for hole in holes {
                    rings.push(to_int_ring(hole.points()).ok()?);
                }
            } else {
                rings.push(to_int_ring(polygon.outer().points()).ok()?);
                let (around, holes): (Vec<_>, Vec<_>) = holes.partition(|hole| has_any(hole, &within));
                for hole in around {
                    rings.push(to_int_ring(hole.points()).ok()?);
                }
                untouched.insert(polygon.outer(), holes);
            }
        }
        let mut polygons = resolve(&rings, FillRule::NonZero).into_polygons();
        for polygon in &mut polygons {
            if let Some(holes) = untouched.remove(polygon.outer()) {
                *polygon = polygon.clone().with_holes(holes.into_iter().cloned());
            }
        }
        if !untouched.is_empty() {
            return None;
        }
        let others = self.polygons().iter().enumerate();
        let others = others.filter(|(i, _)| !touched.contains_key(i));
        polygons.extend(others.map(|(_, polygon)| polygon.clone()));
        Some(Shape::from_pieces(polygons))
    }
}

/// Whether one of `points` lies in `ring` or on it.
fn has_any(ring: &Contour, points: &[Point2]) -> bool {
    let of = || ring.points().iter();
    let (Some(left), Some(right)) = (of().map(|p| p.x).min(), of().map(|p| p.x).max()) else {
        return false;
    };
    let mut points = points.iter().filter(|p| left <= p.x && p.x <= right);
    points.any(|p| ring.locate(*p) != Location::Outside)
}

fn has_inside(polygon: &Polygon, p: Point2) -> bool {
    polygon.outer().locate(p) == Location::Inside
        && polygon
            .holes()
            .iter()
            .all(|hole| hole.locate(p) == Location::Outside)
}

/// Closed walks over all of `edges`; `None` if as many do not leave a point as arrive at it.
fn loops(edges: BTreeSet<Edge>) -> Option<Vec<Vec<Point2>>> {
    let mut out: BTreeMap<Point2, Vec<Point2>> = BTreeMap::new();
    for (a, b) in edges {
        out.entry(a).or_default().push(b);
    }
    let mut loops = Vec::new();
    while let Some((&start, _)) = out.first_key_value() {
        let mut ring = vec![start];
        let mut at = start;
        loop {
            let next = out.get_mut(&at)?;
            let to = next.pop()?;
            if next.is_empty() {
                out.remove(&at);
            }
            if to == start {
                break;
            }
            ring.push(to);
            at = to;
        }
        loops.push(ring);
    }
    Some(loops)
}
