//! The measure tool: what lies under the pointer as a feature with a size of its own, and what is between two of them. It
//! reads the scene of this window and writes nothing, neither to the design nor to the server.

use std::collections::BTreeMap;

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};
use zap_protocol::ViewKey;
use zap_protocol::scene::SceneSnapshot;
use zap_scene::{Fill, Item, Shape};

use crate::view::{Shown, item_at};

#[cfg(test)]
mod tests;

/// What a measurement starts or ends at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    /// A corner, an end, the middle of an area, or a free place.
    Point(Point2),
    /// A straight edge, or the middle line of a track.
    Edge(Point2, Point2),
    /// A circle or an arc.
    Round { center: Point2, radius: Nm },
}

/// What two features, or one alone, are apart. Lengths are in nanometers, angles in microdegrees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measured {
    /// Between the points, the middles of round things, or the nearest places of an edge.
    pub distance: Option<Nm>,
    /// The step in x and in y, without a sign.
    pub step: Option<(Nm, Nm)>,
    /// From edge to edge, where something round is one end; negative where they overlap.
    pub gap: Option<Nm>,
    /// Between two edges that are not parallel, at most 90 degrees.
    pub angle: Option<i64>,
    /// Of a single edge.
    pub length: Option<Nm>,
    /// Of a single round thing.
    pub radius: Option<Nm>,
}

/// A measurement with the line that shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measurement {
    pub from: Feature,
    pub to: Option<Feature>,
    pub line: (Point2, Point2),
    pub measured: Measured,
}

/// The measurements of this window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measuring {
    /// Those that stay on a view until they are taken away.
    pinned: BTreeMap<ViewKey, Vec<Measurement>>,
    first: Option<(ViewKey, Feature)>,
    under: Option<(ViewKey, Feature)>,
}

impl Measuring {
    pub fn pinned(&self, view: &ViewKey) -> &[Measurement] {
        self.pinned.get(view).map_or(&[], Vec::as_slice)
    }

    /// What the pointer would measure now: from the feature that was clicked to the one under it, or that one alone.
    pub fn live(&self, view: &ViewKey) -> Option<Measurement> {
        let of =
            |known: &Option<(ViewKey, Feature)>| known.as_ref().filter(|(v, _)| v == view).map(|(_, f)| *f);
        match (of(&self.first), of(&self.under)) {
            (Some(first), Some(under)) if first != under => Some(between(first, under)),
            (Some(one), _) | (None, Some(one)) => alone(one),
            (None, None) => None,
        }
    }

    /// The feature under the pointer and the one that was clicked, to be marked.
    pub fn features(&self, view: &ViewKey) -> impl Iterator<Item = Feature> {
        let known = [&self.first, &self.under].map(|f| f.as_ref().filter(|(v, _)| v == view));
        known.into_iter().flatten().map(|(_, f)| *f)
    }

    pub fn point(&mut self, view: &ViewKey, under: Option<Feature>) {
        self.under = under.map(|f| (view.clone(), f));
    }

    /// A click: the first one takes a feature, the second one pins what is between them. The same feature twice pins its
    /// own size.
    pub fn click(&mut self, view: &ViewKey, feature: Feature) {
        self.under = Some((view.clone(), feature));
        let first = self.first.take().filter(|(v, _)| v == view);
        let Some((_, first)) = first else {
            self.first = Some((view.clone(), feature));
            return;
        };
        let made = if first == feature {
            alone(first)
        } else {
            Some(between(first, feature))
        };
        self.pinned.entry(view.clone()).or_default().extend(made);
    }

    /// Lets go of one thing: the feature that was clicked, else every measurement. `false` when there was nothing.
    pub fn cancel(&mut self) -> bool {
        self.under = None;
        self.first.take().is_some() || !std::mem::take(&mut self.pinned).is_empty()
    }

    /// The tool is left: what is pinned stays.
    pub fn put_down(&mut self) {
        (self.first, self.under) = (None, None);
    }
}

fn step(a: Point2, b: Point2) -> (Nm, Nm) {
    let apart = |a: Nm, b: Nm| Nm(a.0.saturating_sub(b.0).saturating_abs());
    (apart(a.x, b.x), apart(a.y, b.y))
}

fn distance(a: Point2, b: Point2) -> Nm {
    let (x, y) = step(a, b);
    let square = i128::from(x.0).pow(2) + i128::from(y.0).pow(2);
    // To the nearest nanometer: `isqrt` rounds down.
    let root = square.isqrt();
    let rounded = if square - root * root > root {
        root + 1
    } else {
        root
    };
    Nm(i64::try_from(rounded).unwrap_or(i64::MAX))
}

/// The place on the segment nearest to `p`.
fn nearest_on(p: Point2, (a, b): (Point2, Point2)) -> Point2 {
    crate::layout::routing::nearest_on(p, a, b)
}

/// The nearest places of two segments.
fn nearest(one: (Point2, Point2), other: (Point2, Point2)) -> (Point2, Point2) {
    if let Some(cross) = crossing(one, other) {
        return (cross, cross);
    }
    let candidates = [
        (one.0, nearest_on(one.0, other)),
        (one.1, nearest_on(one.1, other)),
        (nearest_on(other.0, one), other.0),
        (nearest_on(other.1, one), other.1),
    ];
    let mut best = candidates[0];
    for pair in candidates {
        if distance(pair.0, pair.1) < distance(best.0, best.1) {
            best = pair;
        }
    }
    best
}

/// Where two segments cross.
fn crossing((a, b): (Point2, Point2), (c, d): (Point2, Point2)) -> Option<Point2> {
    let along = |p: Point2, q: Point2| (i128::from(q.x.0 - p.x.0), i128::from(q.y.0 - p.y.0));
    let cross = |u: (i128, i128), v: (i128, i128)| u.0 * v.1 - u.1 * v.0;
    let (r, s, w) = (along(a, b), along(c, d), along(a, c));
    let whole = cross(r, s);
    if whole == 0 {
        return None;
    }
    let (t, u) = (cross(w, s), cross(w, r));
    let inside = |v: i128| (0..=whole.abs()).contains(&(v * whole.signum()));
    (inside(t) && inside(u))
        .then(|| a.lerp(b, t * whole.signum(), whole.abs()))
        .flatten()
}

/// The sharp angle between two lines in microdegrees; `None` for parallel ones.
fn angle((a, b): (Point2, Point2), (c, d): (Point2, Point2)) -> Option<i64> {
    let along = |p: Point2, q: Point2| ((q.x.0 - p.x.0) as f64, (q.y.0 - p.y.0) as f64);
    let (u, v) = (along(a, b), along(c, d));
    let cross = (u.0 * v.1 - u.1 * v.0).abs();
    let dot = (u.0 * v.0 + u.1 * v.1).abs();
    // Corners are whole nanometers, so an edge turned by some degrees is a little off its angle.
    let degrees = math::atan2(cross, dot).to_degrees();
    round_f64_to_i64(degrees * 1e3)
        .filter(|milli| *milli > 0)
        .map(|milli| milli * 1000)
}

/// The size of one feature; a point has none.
pub fn alone(of: Feature) -> Option<Measurement> {
    let (line, measured) = match of {
        Feature::Point(_) => return None,
        Feature::Edge(a, b) => {
            let measured = Measured {
                length: Some(distance(a, b)),
                step: Some(step(a, b)),
                ..Measured::default()
            };
            ((a, b), measured)
        }
        Feature::Round { center, radius } => {
            let rim = |sign: i64| Point2::new(Nm(center.x.0.saturating_add(sign * radius.0)), center.y);
            let measured = Measured {
                radius: Some(radius),
                ..Measured::default()
            };
            ((rim(-1), rim(1)), measured)
        }
    };
    Some(Measurement {
        from: of,
        to: None,
        line,
        measured,
    })
}

pub fn between(from: Feature, to: Feature) -> Measurement {
    let middle = |f: Feature| match f {
        Feature::Point(p) => Some((p, None)),
        Feature::Round { center, radius } => Some((center, Some(radius))),
        Feature::Edge(..) => None,
    };
    let (line, radii, turned) = match (from, to) {
        (Feature::Edge(a, b), Feature::Edge(c, d)) => {
            (nearest((a, b), (c, d)), Vec::new(), angle((a, b), (c, d)))
        }
        (Feature::Edge(a, b), other) | (other, Feature::Edge(a, b)) => {
            let (p, radius) = middle(other).unwrap_or((a, None));
            ((p, nearest_on(p, (a, b))), radius.into_iter().collect(), None)
        }
        (a, b) => {
            let ((a, r), (b, s)) = (
                middle(a).unwrap_or((Point2::ORIGIN, None)),
                middle(b).unwrap_or((Point2::ORIGIN, None)),
            );
            ((a, b), r.into_iter().chain(s).collect(), None)
        }
    };
    let apart = distance(line.0, line.1);
    let gap = (!radii.is_empty()).then(|| Nm(apart.0 - radii.iter().map(|r| r.0).sum::<i64>()));
    Measurement {
        from,
        to: Some(to),
        line,
        measured: Measured {
            distance: Some(apart),
            step: Some(step(line.0, line.1)),
            gap,
            angle: turned,
            ..Measured::default()
        },
    }
}

/// The feature of `scene` at `at`: a corner or an end within `tolerance`, else the edge or the circle there, else the
/// middle of the area it lies in, else the place itself, `free`, as the grid has it.
pub fn feature_at(
    scene: &SceneSnapshot,
    at: Point2,
    free: Point2,
    tolerance: Nm,
    shown: Shown<'_>,
) -> Feature {
    let item = item_at(scene, at, tolerance, shown);
    item.and_then(|item| feature_of(item, at, tolerance))
        .unwrap_or(Feature::Point(free))
}

fn feature_of(item: &Item, at: Point2, tolerance: Nm) -> Option<Feature> {
    let near = |p: Point2| distance(at, p) <= tolerance;
    let corner = |points: &[Point2]| {
        let within = points.iter().copied().filter(|p| near(*p));
        within.min_by_key(|p| distance(at, *p)).map(Feature::Point)
    };
    let edge = |points: &[Point2], closed: bool, reach: Nm| {
        let back = points.last().zip(points.first()).filter(|_| closed);
        let edges = points.windows(2).map(|w| (w[0], w[1]));
        let edges = edges.chain(back.map(|(a, b)| (*a, *b)));
        let of = |e: &(Point2, Point2)| distance(at, nearest_on(at, *e));
        let found = edges.filter(|e| of(e) <= reach).min_by_key(of);
        found.map(|(a, b)| Feature::Edge(a, b))
    };
    match &item.shape {
        Shape::Circle(c) => Some(Feature::Round {
            center: c.center,
            radius: c.radius,
        }),
        Shape::Arc(a) => Some(Feature::Round {
            center: a.center,
            radius: a.radius,
        }),
        Shape::Polyline(line) => {
            let reach = Nm((line.width.0 / 2).saturating_add(tolerance.0));
            corner(&line.points).or_else(|| edge(&line.points, line.closed, reach))
        }
        Shape::Polygon(polygon) => {
            let rings = || std::iter::once(&polygon.outer).chain(&polygon.holes);
            // A circle comes as a polygon where it is copper with thermal gaps or a hole.
            if let Some(round) = round(&polygon.outer) {
                return Some(round);
            }
            let found = rings()
                .find_map(|r| corner(r))
                .or_else(|| rings().find_map(|r| edge(r, true, tolerance)));
            found.or_else(|| {
                let is_area =
                    item.style.fill == Fill::Solid && polygon.holes.is_empty() && polygon.outer.len() <= 64;
                is_area.then(|| middle(&polygon.outer)).flatten()
            })
        }
        Shape::Text(_) => None,
    }
}

/// The middle of the box around `ring`.
fn middle(ring: &[Point2]) -> Option<Feature> {
    let ends = |of: fn(&Point2) -> i64| {
        let values = ring.iter().map(of);
        Some((values.clone().min()?, values.max()?))
    };
    let ((x0, x1), (y0, y1)) = (ends(|p| p.x.0)?, ends(|p| p.y.0)?);
    let half = zap_base::num::round::midpoint_i64;
    Some(Feature::Point(Point2::new(Nm(half(x0, x1)), Nm(half(y0, y1)))))
}

/// A ring of many corners equally far from its middle.
fn round(ring: &[Point2]) -> Option<Feature> {
    if ring.len() < 12 {
        return None;
    }
    let Some(Feature::Point(center)) = middle(ring) else {
        return None;
    };
    let radii = ring.iter().map(|p| distance(center, *p).0);
    let (least, most) = (radii.clone().min()?, radii.max()?);
    (most - least <= most / 200 + 2).then_some(Feature::Round {
        center,
        radius: Nm(most),
    })
}
