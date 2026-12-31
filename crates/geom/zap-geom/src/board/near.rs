//! What lies near what on a board: a grid of boxes, and the rings of a large shape for many small questions. Both only
//! leave out what cannot matter, so an answer is the one of the whole.

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::IntShapes;
use zap_base::num::{Nm, Point2};
use zap_model::fast::FastMap;

use crate::poly::{Contour, Location, Polygon, Shape};

#[cfg(test)]
mod tests;

/// An axis-aligned box `(min x, min y, max x, max y)` in nanometers, its edges included.
pub type Area = (i64, i64, i64, i64);

/// The box that meets nothing.
const NOTHING: Area = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
/// The cells of the grid: a few parts wide.
const CELL: i64 = 2_000_000;
/// A box over more cells than this is looked at for every question.
const WIDE: i64 = 256;

/// The box around `points`; one that meets nothing without points.
pub fn area_of<'a>(points: impl IntoIterator<Item = &'a Point2>) -> Area {
    points.into_iter().fold(NOTHING, |a, p| {
        (a.0.min(p.x.0), a.1.min(p.y.0), a.2.max(p.x.0), a.3.max(p.y.0))
    })
}

/// The box around the outer contours of `shape`.
pub fn area_of_shape(shape: &Shape) -> Area {
    area_of(shape.polygons().iter().flat_map(|p| p.outer().points()))
}

/// `area` made larger by `by` on every side.
pub fn grown(area: Area, by: i64) -> Area {
    (
        area.0.saturating_sub(by),
        area.1.saturating_sub(by),
        area.2.saturating_add(by),
        area.3.saturating_add(by),
    )
}

fn meets(a: Area, b: Area) -> bool {
    a.0 <= b.2 && b.0 <= a.2 && a.1 <= b.3 && b.1 <= a.3
}

/// The cells of `area` and how many they are.
fn cells(area: Area) -> (Area, i64) {
    let c = (
        area.0.div_euclid(CELL),
        area.1.div_euclid(CELL),
        area.2.div_euclid(CELL),
        area.3.div_euclid(CELL),
    );
    (c, (c.2 - c.0 + 1).saturating_mul(c.3 - c.1 + 1))
}

/// Boxes by the number of their insertion, asked for those that meet a box.
#[derive(Clone, Debug, Default)]
pub struct Near {
    areas: Vec<Area>,
    cells: FastMap<(i64, i64), Vec<usize>>,
    wide: Vec<usize>,
}

impl Near {
    pub fn of(areas: impl IntoIterator<Item = Area>) -> Near {
        let mut near = Near::default();
        areas.into_iter().for_each(|a| near.push(a));
        near
    }

    pub fn push(&mut self, area: Area) {
        let index = self.areas.len();
        self.areas.push(area);
        if area.0 > area.2 || area.1 > area.3 {
            return;
        }
        let (c, count) = cells(area);
        if count > WIDE {
            self.wide.push(index);
            return;
        }
        for x in c.0..=c.2 {
            for y in c.1..=c.3 {
                self.cells.entry((x, y)).or_default().push(index);
            }
        }
    }

    /// Whether `test` holds for a box that meets `area`. It may be asked about one box more than once, in any order.
    pub fn any(&self, area: Area, mut test: impl FnMut(usize) -> bool) -> bool {
        if area.0 > area.2 || area.1 > area.3 {
            return false;
        }
        let mut hit = |i: &usize| self.areas.get(*i).is_some_and(|a| meets(*a, area)) && test(*i);
        let (c, count) = cells(area);
        if usize::try_from(count).map_or(true, |n| n > self.areas.len()) {
            return (0..self.areas.len()).any(|i| hit(&i));
        }
        self.wide.iter().any(&mut hit)
            || (c.0..=c.2).any(|x| {
                (c.1..=c.3).any(|y| {
                    self.cells
                        .get(&(x, y))
                        .is_some_and(|cell| cell.iter().any(&mut hit))
                })
            })
    }

    /// Whether a box shares area with `area`.
    pub fn overlaps(&self, area: Area) -> bool {
        self.overlaps_other(area, |_| false)
    }

    /// [`Near::overlaps`] without the boxes that are `own`.
    pub fn overlaps_other(&self, area: Area, own: impl Fn(usize) -> bool) -> bool {
        self.any(area, |i| {
            let shares = |a: &Area| a.0 < area.2 && area.0 < a.2 && a.1 < area.3 && area.1 < a.3;
            self.areas.get(i).is_some_and(shares) && !own(i)
        })
    }
    /// The boxes that meet `area`, in the order of their insertion.
    pub fn all(&self, area: Area) -> Vec<usize> {
        let mut out = Vec::new();
        self.any(area, |i| {
            out.push(i);
            false
        });
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// The rings of a shape, for many questions about small pieces of it.
#[derive(Debug)]

pub struct Rings<'a> {
    /// Whether it is a hole.
    rings: Vec<(&'a Contour, bool)>,
    near: Near,
}

impl<'a> Rings<'a> {
    pub fn of(shape: &'a Shape) -> Rings<'a> {
        Rings::of_polygons(shape.polygons())
    }

    pub fn of_polygons(polygons: &'a [Polygon]) -> Rings<'a> {
        let rings: Vec<(&Contour, bool)> = polygons
            .iter()
            .flat_map(|p| std::iter::once((p.outer(), false)).chain(p.holes().iter().map(|h| (h, true))))
            .collect();
        let near = Near::of(rings.iter().map(|(r, _)| area_of(r.points())));
        Rings { rings, near }
    }

    /// [`Shape::contains`]. A ring whose box does not have `p` in it does not go around `p`.
    pub fn contains(&self, p: Point2) -> bool {
        let mut inside = 0_i64;
        for i in self.near.all(point(p)) {
            let Some((ring, hole)) = self.rings.get(i) else {
                continue;
            };
            match ring.locate(p) {
                Location::Boundary => return true,
                Location::Inside => inside += if *hole { -1 } else { 1 },
                Location::Outside => {}
            }
        }
        inside != 0
    }

    /// `small` within the shape, [`Shape::intersection`]: rings that keep clear of the box of `small` neither cross nor
    /// surround it.
    pub fn intersection(&self, small: &Shape) -> Shape {
        let around = grown(area_of_shape(small), MARGIN);
        let rings: IntShapes<i64> = self
            .near
            .all(around)
            .into_iter()
            .filter_map(|i| self.rings.get(i))
            .map(|(ring, _)| {
                vec![
                    ring.points()
                        .iter()
                        .map(|q| IntPoint::new(q.x.0, q.y.0))
                        .collect(),
                ]
            })
            .collect();
        if rings.is_empty() {
            return Shape::empty();
        }
        let mut overlay = Overlay::<i64>::from_subj_and_clip(&small.to_int(), &rings);
        Shape::from_int(overlay.overlay(OverlayRule::Intersect, FillRule::NonZero))
    }

    /// [`Shape::overlaps`].
    pub fn overlaps(&self, small: &Shape) -> bool {
        !self.intersection(small).is_empty()
    }
}

/// More than the engine moves a point when it rounds a crossing.
const MARGIN: i64 = 1_000;

/// The point `p` as a box.
pub fn point(p: Point2) -> Area {
    let (Nm(x), Nm(y)) = (p.x, p.y);
    (x, y, x, y)
}
