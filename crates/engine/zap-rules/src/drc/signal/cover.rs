//! The reference planes of a board by layer, ready to be asked by point and by segment.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_geom::poly::{Rect, Shape};

use super::{along, touch};

/// Edges lie in horizontal bands this high, so that a question meets only those near it: a plane with a thousand
/// antipads has a hundred thousand edges.
const BAND: i64 = 500_000;

#[derive(Debug)]
struct Edge {
    a: Point2,
    b: Point2,
    /// By position in [`Cover::areas`].
    area: usize,
}

/// The areas of the reference nets on one layer.
#[derive(Debug, Default)]
pub(super) struct Cover {
    bands: BTreeMap<i64, Vec<Edge>>,
    areas: Vec<(String, Rect)>,
}

impl Cover {
    fn add(&mut self, net: &str, shape: &Shape) {
        for polygon in shape.polygons() {
            let piece = Shape::from_polygon(polygon.clone());
            let Some(bbox) = piece.bbox() else { continue };
            let area = self.areas.len();
            self.areas.push((net.to_owned(), bbox));
            for ring in piece.rings() {
                let points = ring.points();
                for (i, a) in points.iter().enumerate() {
                    let b = points[(i + 1) % points.len()];
                    let (low, high) = (a.y.0.min(b.y.0), a.y.0.max(b.y.0));
                    for band in low.div_euclid(BAND)..=high.div_euclid(BAND) {
                        self.bands.entry(band).or_default().push(Edge { a: *a, b, area });
                    }
                }
            }
        }
    }

    /// The pieces of plane that hold a point.
    pub fn pieces(&self, p: Point2) -> BTreeSet<usize> {
        let mut inside = BTreeSet::new();
        for e in self.bands.get(&p.y.0.div_euclid(BAND)).into_iter().flatten() {
            if (e.a.y > p.y) == (e.b.y > p.y) {
                continue;
            }
            let wide = |v: Nm, w: Nm| i128::from(v.0) - i128::from(w.0);
            let dy = wide(e.b.y, e.a.y);
            let side = wide(p.y, e.a.y) * wide(e.b.x, e.a.x) - wide(p.x, e.a.x) * dy;
            // The ray to the right of `p` meets the edge.
            if (side > 0) == (dy > 0) && side != 0 && !inside.remove(&e.area) {
                inside.insert(e.area);
            }
        }
        inside
    }

    pub fn holds(&self, p: Point2) -> bool {
        !self.pieces(p).is_empty()
    }

    /// The nets with a plane whose box meets `r`.
    pub fn nets<'s>(&'s self, r: &'s Rect) -> impl Iterator<Item = &'s String> + 's {
        self.areas.iter().filter(|(_, b)| touch(b, r)).map(|(n, _)| n)
    }

    /// The parts of the segment `a b`, as fractions of it, that no area covers.
    pub fn open(&self, a: Point2, b: Point2) -> Vec<(f64, f64)> {
        let float = |v: Nm, w: Nm| (v.0 - w.0) as f64;
        let d = (float(b.x, a.x), float(b.y, a.y));
        let (left, right) = (a.x.min(b.x), a.x.max(b.x));
        let (low, high) = (a.y.0.min(b.y.0), a.y.0.max(b.y.0));
        let mut cuts = vec![0.0, 1.0];
        for (_, edges) in self.bands.range(low.div_euclid(BAND)..=high.div_euclid(BAND)) {
            for e in edges {
                if e.a.x.max(e.b.x) < left || e.a.x.min(e.b.x) > right {
                    continue;
                }
                let along_edge = (float(e.b.x, e.a.x), float(e.b.y, e.a.y));
                let to = (float(e.a.x, a.x), float(e.a.y, a.y));
                let area = d.0 * along_edge.1 - d.1 * along_edge.0;
                if area.abs() < 0.5 {
                    continue;
                }
                let t = (to.0 * along_edge.1 - to.1 * along_edge.0) / area;
                let s = (to.0 * d.1 - to.1 * d.0) / area;
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&s) {
                    cuts.push(t);
                }
            }
        }
        cuts.sort_by(f64::total_cmp);
        let mut out: Vec<(f64, f64)> = Vec::new();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            if to - from < 1e-12 || self.holds(along(a, b, (from + to) / 2.0)) {
                continue;
            }
            match out.last_mut() {
                Some(last) if from - last.1 < 1e-12 => last.1 = to,
                _ => out.push((from, to)),
            }
        }
        out
    }
}

/// The reference planes of a board.
#[derive(Debug)]
pub(super) struct Planes {
    /// The copper layers from the top.
    copper: Vec<usize>,
    pub layers: BTreeMap<usize, Cover>,
}

impl Planes {
    pub fn new<'s>(copper: Vec<usize>, areas: impl Iterator<Item = (usize, &'s str, &'s Shape)>) -> Planes {
        let mut layers: BTreeMap<usize, Cover> = BTreeMap::new();
        for (layer, net, shape) in areas {
            layers.entry(layer).or_default().add(net, shape);
        }
        Planes { copper, layers }
    }

    /// The first layer above and the first below `layer` whose planes are as wanted.
    fn next(&self, layer: usize, wanted: impl Fn(&Cover) -> bool) -> Vec<usize> {
        let is = |l: &&usize| self.layers.get(l).is_some_and(&wanted);
        let above = self.copper.iter().rev().filter(|l| **l < layer).find(is);
        let below = self.copper.iter().filter(|l| **l > layer).find(is);
        above.into_iter().chain(below).copied().collect()
    }

    /// The layers a signal on `layer` refers to at a point.
    pub fn at(&self, layer: usize, p: Point2) -> Vec<usize> {
        self.next(layer, |c| c.holds(p))
    }

    /// The layers a signal on `layer` would refer to around a place, whether or not there is a hole just there.
    pub fn around(&self, layer: usize, r: &Rect) -> Vec<usize> {
        self.next(layer, |c| c.nets(r).next().is_some())
    }
}
