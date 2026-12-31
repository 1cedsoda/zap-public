//! Triangles covering a shape, for flat fills and 3D caps. The sweep-line triangulator of `i_triangle`
//! (pinned with `i_overlay`, whose integer types it shares) on the shape's own vertices: no Steiner points,
//! no rounding, the same triangles for the same shape on every platform.

use std::cmp::Ordering;

use i_overlay::i_shape::int::shape::IntShapes;
use i_triangle::int::triangulatable::IntTriangulatable;
use i_triangle::int::unchecked::IntUncheckedTriangulatable;
use zap_base::num::{Nm, Point2};

use crate::poly::{Contour, Shape};

#[cfg(test)]
mod tests;

/// Triangles over a shape's vertices: every three indices into `points` form one triangle, counter-clockwise
/// (y up). Together they cover the shape exactly once; holes stay uncovered.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Triangulation {
    pub points: Vec<Point2>,
    pub triangles: Vec<[u32; 3]>,
}

impl Triangulation {
    /// Twice the covered area in nm², exact (equals [`Shape::double_area`] of the source).
    pub fn double_area(&self) -> i128 {
        self.triangles.iter().fold(0i128, |acc, t| {
            let [a, b, c] = t.map(|i| self.points[i as usize]);
            let (ax, ay) = (i128::from(a.x.0), i128::from(a.y.0));
            let (bx, by) = (i128::from(b.x.0) - ax, i128::from(b.y.0) - ay);
            let (cx, cy) = (i128::from(c.x.0) - ax, i128::from(c.y.0) - ay);
            acc.wrapping_add(bx * cy - by * cx)
        })
    }
}

impl Shape {
    /// The shape as the engine gives it back when asked to clean it up, which takes longer than the triangles: outer
    /// contours begin a corner before their smallest one. The order of the corners is that of the points of the
    /// triangles. `None` where that is left to the engine: a single ring, which it takes as it is, and rings that begin at
    /// one point.
    fn as_the_engine_has_it(&self) -> Option<IntShapes<i64>> {
        self.rings().nth(1)?;
        let start = |ring: &Contour| ring.points().first().copied();
        let mut outer = self.polygons().windows(2);
        let mut holes = self.polygons().iter().flat_map(|p| p.holes().windows(2));
        let same = outer.any(|p| start(p[0].outer()) == start(p[1].outer()))
            || holes.any(|h| start(&h[0]) == start(&h[1]));
        if same {
            return None;
        }
        let mut shapes = self.to_int();
        for outer in shapes.iter_mut().filter_map(|shape| shape.first_mut()) {
            outer.rotate_right(1);
        }
        Some(shapes)
    }
    /// The triangles of this shape (empty for the empty shape). A shape with more vertices than a `u32`
    /// index can address gives no triangles.
    pub fn triangulate(&self) -> Triangulation {
        if self.is_empty() {
            return Triangulation::default();
        }
        let raw = match self.as_the_engine_has_it() {
            Some(shapes) => shapes.uncheck_triangulate(),
            None => self.to_int().triangulate(),
        };
        let points: Vec<Point2> = raw
            .points()
            .iter()
            .map(|p| Point2::new(Nm(p.x), Nm(p.y)))
            .collect();
        if u32::try_from(points.len()).is_err() {
            return Triangulation::default();
        }
        let indices: Vec<usize> = raw.triangle_indices();
        let triangles = indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|&[a, b, c]| {
                let tri = [a, b, c].map(|i| u32::try_from(i).unwrap_or(0));
                match Point2::orientation(points[a], points[b], points[c]) {
                    Ordering::Greater => Some(tri),
                    Ordering::Less => Some([tri[0], tri[2], tri[1]]),
                    Ordering::Equal => None,
                }
            })
            .collect();
        Triangulation { points, triangles }
    }
}
