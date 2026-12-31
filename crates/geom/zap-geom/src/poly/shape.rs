//! The `Shape` type: a set of polygons with holes on integer nanometers, and its conversion to the integer
//! types of `i_overlay`.
//!
//! # Coordinate range
//!
//! `i_overlay` 9.3 runs its boolean engine on `i64` directly and needs every coordinate in
//! `-2^62..2^62`. We store `Nm` (an `i64`) unchanged, with no scaling and no local origin, and accept only
//! coordinates in `-2^60..=2^60` ([`MAX_COORD`], about ±1150 km). The two spare bits are headroom for what
//! offsets, strokes and miter joins add before their result is checked again; a scale or tiling scheme
//! would only be needed for a 32-bit engine. Values outside the range are refused with
//! `poly.coordinate_out_of_range`, never clamped.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShapes};
use std::sync::Arc;
use zap_base::num::{Nm, Point2, Vec2};

use crate::poly::{PolyError, work};

#[cfg(test)]
mod tests;

/// The largest absolute coordinate (and offset, width or radius) the kernel accepts, in nanometers.
pub const MAX_COORD: i64 = 1 << 60;

/// `Ok` if both coordinates lie in `-MAX_COORD..=MAX_COORD`.
pub fn check_point(p: Point2) -> Result<(), PolyError> {
    if p.x.0.unsigned_abs() > MAX_COORD as u64 || p.y.0.unsigned_abs() > MAX_COORD as u64 {
        return Err(PolyError::coordinate_out_of_range(p.x.0, p.y.0));
    }
    Ok(())
}

/// `Ok` if a length (offset, width, radius) lies in `-MAX_COORD..=MAX_COORD`.
pub(crate) fn check_length(v: Nm) -> Result<(), PolyError> {
    if v.0.unsigned_abs() > MAX_COORD as u64 {
        return Err(PolyError::offset_out_of_range(v.0));
    }
    Ok(())
}

/// A closed ring of points; the edge from the last point back to the first is implied. In a [`Shape`] an
/// outer contour runs counter-clockwise and a hole clockwise (y pointing up), starts at its
/// lexicographically smallest point (x, then y), has no repeated or collinear consecutive points and at
/// least three points.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Contour {
    /// Shared by the clones: a poured plane has millions of points, and the board, its joins and every board kept hold it.
    points: Arc<[Point2]>,
}

impl Contour {
    pub fn points(&self) -> &[Point2] {
        &self.points
    }

    /// [`Contour::points`] for whoever keeps them longer than the contour.
    pub fn shared(&self) -> Arc<[Point2]> {
        Arc::clone(&self.points)
    }
    /// Points that need not go around an area, for measuring.
    pub(crate) fn open(points: &[Point2]) -> Contour {
        Contour {
            points: points.into(),
        }
    }

    /// Twice the signed area in nm², exact: positive for counter-clockwise rings.
    pub fn double_area(&self) -> i128 {
        double_area(&self.points)
    }

    /// Where `p` lies relative to this ring alone, by winding number.
    pub fn locate(&self, p: Point2) -> Location {
        match winding(&self.points, p) {
            None => Location::Boundary,
            Some(0) => Location::Outside,
            Some(_) => Location::Inside,
        }
    }

    fn canonical(mut points: Vec<Point2>) -> Contour {
        if let Some(start) = points.iter().enumerate().min_by_key(|(_, p)| **p).map(|(i, _)| i) {
            points.rotate_left(start);
        }
        Contour {
            points: points.into(),
        }
    }
}

/// One connected piece of copper: an outer contour and the holes inside it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Polygon {
    outer: Contour,
    holes: Vec<Contour>,
}

impl Polygon {
    pub fn outer(&self) -> &Contour {
        &self.outer
    }

    /// Sorted, so equal polygons compare equal.
    pub fn holes(&self) -> &[Contour] {
        &self.holes
    }

    /// Twice the area in nm² (outer minus holes), exact and non-negative.
    pub fn double_area(&self) -> i128 {
        self.holes.iter().fold(self.outer.double_area(), |acc, h| {
            acc.wrapping_add(h.double_area())
        })
    }
}

impl Polygon {
    /// The polygon with `more` holes, which touch none of its rings.
    pub(crate) fn with_holes(mut self, more: impl IntoIterator<Item = Contour>) -> Polygon {
        self.holes.extend(more);
        self.holes.sort();
        self
    }
}
/// Where a point lies relative to a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Location {
    Inside,
    Boundary,
    Outside,
}

/// An axis-aligned box, both corners inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rect {
    pub min: Point2,
    pub max: Point2,
}

/// A region of the plane: disjoint polygons with holes, all coordinates within [`MAX_COORD`].
///
/// A `Shape` is always in canonical form: the output of the boolean engine (no overlaps, no self
/// intersections, collinear points removed), outer contours counter-clockwise and holes clockwise, each
/// ring starting at its smallest point, holes and polygons sorted. Two shapes that cover the same region
/// built the same way therefore compare equal and hash equal, which makes cached derived copper stable.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Shape {
    polygons: Vec<Polygon>,
}

impl Shape {
    pub fn empty() -> Shape {
        Shape::default()
    }

    pub fn is_empty(&self) -> bool {
        self.polygons.is_empty()
    }

    /// The shape made of one piece of another shape.
    pub fn from_polygon(polygon: Polygon) -> Shape {
        Shape {
            polygons: vec![polygon],
        }
    }

    /// The connected pieces, sorted by their outer contour.
    pub fn polygons(&self) -> &[Polygon] {
        &self.polygons
    }

    /// The region inside one closed ring of any orientation. A self-overlapping ring counts covered areas
    /// once (non-zero winding).
    pub fn polygon(points: &[Point2]) -> Result<Shape, PolyError> {
        let ring = to_int_ring(points)?;
        Ok(resolve(&[ring], FillRule::NonZero))
    }

    /// The region bounded by several rings with even-odd nesting: a ring inside another one is a hole,
    /// whatever its orientation. Overlapping separate pieces cancel where they overlap; merge those with
    /// [`Shape::union_all`] instead.
    pub fn from_contours(contours: &[Vec<Point2>]) -> Result<Shape, PolyError> {
        let rings = contours
            .iter()
            .map(|c| to_int_ring(c))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(resolve(&rings, FillRule::EvenOdd))
    }

    /// The region that several rings wind around, by the sum of their turns (non-zero winding): a ring inside another one
    /// is a hole only if it runs the other way.
    pub fn wound(contours: &[Vec<Point2>]) -> Result<Shape, PolyError> {
        let rings = contours
            .iter()
            .map(|c| to_int_ring(c))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(resolve(&rings, FillRule::NonZero))
    }
    /// The axis-aligned rectangle spanned by two opposite corners; empty if it has no area.
    pub fn rect(a: Point2, b: Point2) -> Result<Shape, PolyError> {
        let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
        let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
        Shape::polygon(&[
            Point2::new(x0, y0),
            Point2::new(x1, y0),
            Point2::new(x1, y1),
            Point2::new(x0, y1),
        ])
    }

    /// Twice the area in nm², exact.
    pub fn double_area(&self) -> i128 {
        self.polygons
            .iter()
            .fold(0i128, |acc, p| acc.wrapping_add(p.double_area()))
    }

    /// The area in nm², rounded half away from zero (polygon areas on an integer grid are multiples of
    /// 0.5 nm²).
    pub fn area(&self) -> i128 {
        // Half away from zero: truncating `(d ± 1) / 2` for odd `d`. `double_area` is at most
        // 2 * (2^61)^2 in magnitude, so adding one cannot overflow.
        let d = self.double_area();
        (d + d.signum()) / 2
    }

    /// The smallest box containing the shape; `None` for the empty shape.
    pub fn bbox(&self) -> Option<Rect> {
        let mut points = self.polygons.iter().flat_map(|p| p.outer.points.iter());
        let first = *points.next()?;
        let mut rect = Rect {
            min: first,
            max: first,
        };
        for p in points {
            rect.min = Point2::new(rect.min.x.min(p.x), rect.min.y.min(p.y));
            rect.max = Point2::new(rect.max.x.max(p.x), rect.max.y.max(p.y));
        }
        Some(rect)
    }

    /// Where `p` lies: on an edge or vertex of any ring is `Boundary`, otherwise by winding number (outer
    /// rings count +1, holes −1). Exact for every `i64` point.
    pub fn locate(&self, p: Point2) -> Location {
        let mut total = 0i64;
        for ring in self.rings() {
            match winding(&ring.points, p) {
                None => return Location::Boundary,
                Some(w) => total += i64::from(w),
            }
        }
        if total == 0 {
            Location::Outside
        } else {
            Location::Inside
        }
    }

    /// Inside or on the boundary.
    pub fn contains(&self, p: Point2) -> bool {
        self.locate(p) != Location::Outside
    }

    /// The same shape moved by `v`.
    pub fn translate(&self, v: Vec2) -> Result<Shape, PolyError> {
        let mut polygons = Vec::with_capacity(self.polygons.len());
        for polygon in &self.polygons {
            let shift = |c: &Contour| -> Result<Contour, PolyError> {
                let mut points = Vec::with_capacity(c.points.len());
                for p in c.points.iter() {
                    let q = Point2::new(Nm(p.x.0.saturating_add(v.x.0)), Nm(p.y.0.saturating_add(v.y.0)));
                    check_point(q)?;
                    points.push(q);
                }
                Ok(Contour {
                    points: points.into(),
                })
            };
            polygons.push(Polygon {
                outer: shift(&polygon.outer)?,
                holes: polygon.holes.iter().map(shift).collect::<Result<_, _>>()?,
            });
        }
        // A translation keeps order and starting points, so the result is still canonical.
        Ok(Shape { polygons })
    }

    /// The shape of `pieces`, polygons of shapes that do not touch one another.
    pub(crate) fn from_pieces(mut pieces: Vec<Polygon>) -> Shape {
        pieces.sort();
        Shape { polygons: pieces }
    }

    /// The shape without the polygons `keep` turns down, by their place in [`Shape::polygons`].
    pub fn retained(self, mut keep: impl FnMut(usize) -> bool) -> Shape {
        let polygons = self.into_polygons().into_iter().enumerate();
        Shape::from_pieces(polygons.filter(|(i, _)| keep(*i)).map(|(_, p)| p).collect())
    }

    pub(crate) fn into_polygons(self) -> Vec<Polygon> {
        self.polygons
    }
    /// Every ring: each outer contour followed by its holes.
    pub fn rings(&self) -> impl Iterator<Item = &Contour> {
        self.polygons
            .iter()
            .flat_map(|p| std::iter::once(&p.outer).chain(p.holes.iter()))
    }

    /// The same region within `window`, whatever is outside of it: boolean operations with something small beside a plane
    /// with thousands of corners need only the corners near by.
    pub fn near(&self, window: &Rect) -> Shape {
        let mut rings: Vec<IntContour<i64>> = Vec::new();
        for ring in self.rings() {
            let mut kept: IntContour<i64> = Vec::new();
            for p in ring.points.iter() {
                // A corner between two others beyond the same side of the window turns around nothing in it.
                while let [.., a, b] = kept.as_slice()
                    && beyond(window, a) & beyond(window, b) & beyond(window, &IntPoint::new(p.x.0, p.y.0))
                        != 0
                {
                    kept.pop();
                }
                kept.push(IntPoint::new(p.x.0, p.y.0));
            }
            if kept.len() > 2 && kept.iter().fold(u8::MAX, |all, p| all & beyond(window, p)) == 0 {
                rings.push(kept);
            }
        }
        if rings.is_empty() {
            return Shape::empty();
        }
        resolve(&rings, FillRule::NonZero)
    }
    /// In the engine's layout: one entry per polygon, outer ring first, then the holes.
    pub(crate) fn to_int(&self) -> IntShapes<i64> {
        self.polygons
            .iter()
            .map(|p| {
                std::iter::once(&p.outer)
                    .chain(p.holes.iter())
                    .map(|c| c.points.iter().map(|q| IntPoint::new(q.x.0, q.y.0)).collect())
                    .collect()
            })
            .collect()
    }

    /// From an engine result, checking the range (offsets and strokes can grow past it).
    pub(crate) fn from_int_checked(shapes: IntShapes<i64>) -> Result<Shape, PolyError> {
        for p in shapes.iter().flatten().flatten() {
            check_point(Point2::new(Nm(p.x), Nm(p.y)))?;
        }
        Ok(Shape::from_int(shapes))
    }

    /// From the result of a boolean operation on in-range inputs: its vertices are input vertices or
    /// intersections of input edges, so they stay within the inputs' bounding box.
    pub(crate) fn from_int(shapes: IntShapes<i64>) -> Shape {
        let mut polygons: Vec<Polygon> = shapes
            .into_iter()
            .filter_map(|shape| {
                let mut rings = shape.into_iter().map(|ring| {
                    Contour::canonical(ring.into_iter().map(|q| Point2::new(Nm(q.x), Nm(q.y))).collect())
                });
                let outer = rings.next()?;
                let mut holes: Vec<Contour> = rings.collect();
                holes.sort();
                Some(Polygon { outer, holes })
            })
            .collect();
        polygons.sort();
        Shape { polygons }
    }
}

/// The sides of `window` that a point lies beyond, one bit for each.
fn beyond(window: &Rect, p: &IntPoint<i64>) -> u8 {
    u8::from(p.x < window.min.x.0)
        | u8::from(p.x > window.max.x.0) << 1
        | u8::from(p.y < window.min.y.0) << 2
        | u8::from(p.y > window.max.y.0) << 3
}
/// Resolves raw rings into a canonical shape under a fill rule.
pub(crate) fn resolve(rings: &[IntContour<i64>], fill: FillRule) -> Shape {
    work::did(rings.iter().map(Vec::len).sum());
    let shapes = Overlay::<i64>::from_subj(rings).overlay(OverlayRule::Subject, fill);
    Shape::from_int(shapes)
}

pub(crate) fn to_int_ring(points: &[Point2]) -> Result<IntContour<i64>, PolyError> {
    points
        .iter()
        .map(|&p| {
            check_point(p)?;
            Ok(IntPoint::new(p.x.0, p.y.0))
        })
        .collect()
}

fn double_area(points: &[Point2]) -> i128 {
    let Some(&origin) = points.first() else {
        return 0;
    };
    let (ox, oy) = (i128::from(origin.x.0), i128::from(origin.y.0));
    let mut acc = 0i128;
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        let (ax, ay) = (i128::from(a.x.0) - ox, i128::from(a.y.0) - oy);
        let (bx, by) = (i128::from(b.x.0) - ox, i128::from(b.y.0) - oy);
        // Relative to the first point each term is below 2^124 for in-range input; partial sums may wrap,
        // the total (at most twice the bounding-box area) does not.
        acc = acc.wrapping_add(ax * by - ay * bx);
    }
    acc
}

/// The winding number of the ring around `p`, or `None` if `p` lies on the ring.
fn winding(points: &[Point2], p: Point2) -> Option<i32> {
    // Rings lie within the kernel range, so a point beyond it is outside; inside it every difference
    // below is at most 2^61 and every product fits i128.
    if check_point(p).is_err() {
        return Some(0);
    }
    let (px, py) = (i128::from(p.x.0), i128::from(p.y.0));
    let mut w = 0i32;
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        let (ax, ay) = (i128::from(a.x.0), i128::from(a.y.0));
        let (bx, by) = (i128::from(b.x.0), i128::from(b.y.0));
        let side = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
        if side == 0 && px >= ax.min(bx) && px <= ax.max(bx) && py >= ay.min(by) && py <= ay.max(by) {
            return None;
        }
        if ay <= py {
            if by > py && side > 0 {
                w += 1;
            }
        } else if by <= py && side < 0 {
            w -= 1;
        }
    }
    Some(w)
}
