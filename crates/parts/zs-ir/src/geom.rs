//! Geometry shared by targets, checks and previews. Everything is in IR coordinates (y up). An outline is a
//! list of [`Vertex`]: the curve of a vertex is the signed angle in degrees (counter-clockwise positive) of
//! the edge to the next one, which is how Eagle and LibrePCB both store arcs.

use crate::{Drawn, Footprint, Graphic, Pad, PadShape, Pt, Role, Side};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub at: Pt,
    pub curve: f64,
}

impl Vertex {
    pub fn line(at: Pt) -> Vertex {
        Vertex { at, curve: 0.0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub lo: Pt,
    pub hi: Pt,
}

impl Bounds {
    pub const EMPTY: Bounds = Bounds {
        lo: Pt {
            x: f64::INFINITY,
            y: f64::INFINITY,
        },
        hi: Pt {
            x: f64::NEG_INFINITY,
            y: f64::NEG_INFINITY,
        },
    };

    pub fn of(points: impl IntoIterator<Item = Pt>) -> Bounds {
        let mut b = Bounds::EMPTY;
        for p in points {
            b.add(p);
        }
        b
    }
    pub fn add(&mut self, p: Pt) {
        self.lo = Pt::new(self.lo.x.min(p.x), self.lo.y.min(p.y));
        self.hi = Pt::new(self.hi.x.max(p.x), self.hi.y.max(p.y));
    }
    pub fn union(mut self, o: Bounds) -> Bounds {
        if !o.is_empty() {
            self.add(o.lo);
            self.add(o.hi);
        }
        self
    }
    pub fn is_empty(&self) -> bool {
        self.lo.x > self.hi.x || self.lo.y > self.hi.y
    }
    pub fn width(&self) -> f64 {
        self.hi.x - self.lo.x
    }
    pub fn height(&self) -> f64 {
        self.hi.y - self.lo.y
    }
    pub fn center(&self) -> Pt {
        Pt::new((self.lo.x + self.hi.x) / 2.0, (self.lo.y + self.hi.y) / 2.0)
    }
}

pub fn rotate(p: Pt, degrees: f64) -> Pt {
    let (s, c) = degrees.to_radians().sin_cos();
    Pt::new(p.x * c - p.y * s, p.x * s + p.y * c)
}

impl Pad {
    pub fn on(&self, role: Role, side: Side) -> bool {
        self.layers.iter().any(|l| l.role == role && l.side == side)
    }

    pub fn has(&self, role: Role) -> bool {
        self.layers.iter().any(|l| l.role == role)
    }

    /// Radius of the rounded corners in millimetres (0 for square corners).
    pub fn corner_radius(&self) -> f64 {
        let short = self.size.x.min(self.size.y);
        match self.shape {
            PadShape::RoundRect { ratio } => ratio.clamp(0.0, 0.5) * short,
            PadShape::Circle | PadShape::Oval => short / 2.0,
            _ => 0.0,
        }
    }

    /// The outline in the pad's own frame, grown by `grow` on every side (a mask or paste margin).
    pub fn outline(&self, grow: f64) -> Vec<Vertex> {
        let (w, h) = match self.shape {
            PadShape::Circle => {
                let d = self.size.x.min(self.size.y);
                (d, d)
            }
            _ => (self.size.x, self.size.y),
        };
        let (w, h) = (w + 2.0 * grow, h + 2.0 * grow);
        match &self.shape {
            PadShape::Rect => rounded(w, h, 0.0),
            PadShape::RoundRect { .. } | PadShape::Circle | PadShape::Oval => {
                rounded(w, h, (self.corner_radius() + grow).max(0.0))
            }
            PadShape::Trapezoid { delta } => {
                let (w, h) = (self.size.x / 2.0, self.size.y / 2.0);
                let (dx, dy) = (delta.x / 2.0, delta.y / 2.0);
                let points = [
                    Pt::new(-w + dy, -h - dx),
                    Pt::new(w - dy, -h + dx),
                    Pt::new(w + dy, h - dx),
                    Pt::new(-w - dy, h + dx),
                ];
                offset_polygon(&points, grow)
                    .into_iter()
                    .map(Vertex::line)
                    .collect()
            }
            PadShape::Polygon { points } => offset_polygon(points, grow)
                .into_iter()
                .map(Vertex::line)
                .collect(),
        }
    }

    /// The same pad described in a frame turned by 90°. Formats disagree on which axis a slot runs along;
    /// [`crate::Drill`] fixes it to x.
    pub fn quarter_turned(mut self) -> Pad {
        if !matches!(
            self.shape,
            PadShape::Rect | PadShape::RoundRect { .. } | PadShape::Circle | PadShape::Oval
        ) {
            let points = flatten(&self.outline(0.0), true);
            self.shape = PadShape::Polygon {
                points: points.into_iter().map(|p| rotate(p, -90.0)).collect(),
            };
        }
        self.size = Pt::new(self.size.y, self.size.x);
        self.rotation = (self.rotation + 90.0).rem_euclid(360.0);
        self
    }

    pub fn to_footprint(&self, p: Pt) -> Pt {
        let r = rotate(p, self.rotation);
        Pt::new(self.at.x + r.x, self.at.y + r.y)
    }

    /// The outline in footprint coordinates.
    pub fn placed_outline(&self, grow: f64) -> Vec<Vertex> {
        self.outline(grow)
            .into_iter()
            .map(|v| Vertex {
                at: self.to_footprint(v.at),
                curve: v.curve,
            })
            .collect()
    }

    /// The outline in footprint coordinates with arcs sampled.
    pub fn polygon(&self, grow: f64) -> Vec<Pt> {
        flatten(&self.placed_outline(grow), true)
    }

    pub fn bounds(&self) -> Bounds {
        Bounds::of(self.polygon(0.0))
    }
}

/// A rectangle around the origin, counter-clockwise, with quarter arcs of radius `r` at the corners.
fn rounded(w: f64, h: f64, r: f64) -> Vec<Vertex> {
    let (x, y) = (w / 2.0, h / 2.0);
    let r = r.min(x).min(y);
    if r <= 1e-9 {
        return [(-x, -y), (x, -y), (x, y), (-x, y)]
            .map(|(x, y)| Vertex::line(Pt::new(x, y)))
            .to_vec();
    }
    let v = |x: f64, y: f64, curve: f64| Vertex {
        at: Pt::new(x, y),
        curve,
    };
    let all = [
        v(-x + r, -y, 0.0),
        v(x - r, -y, 90.0),
        v(x, -y + r, 0.0),
        v(x, y - r, 90.0),
        v(x - r, y, 0.0),
        v(-x + r, y, 90.0),
        v(-x, y - r, 0.0),
        v(-x, -y + r, 90.0),
    ];
    // Ovals and circles have no straight part on some sides; zero-length edges upset polygon readers.
    let mut out: Vec<Vertex> = Vec::new();
    for (i, a) in all.iter().enumerate() {
        let next = all[(i + 1) % all.len()];
        if a.curve != 0.0 || a.at.dist(next.at) > 1e-9 {
            out.push(*a);
        }
    }
    out
}

/// Twice the signed area is positive for counter-clockwise polygons.
pub fn signed_area(points: &[Pt]) -> f64 {
    let n = points.len();
    (0..n)
        .map(|i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        / 2.0
}

/// Moves every edge outwards by `d` with mitred corners.
pub fn offset_polygon(points: &[Pt], d: f64) -> Vec<Pt> {
    let n = points.len();
    if d == 0.0 || n < 3 {
        return points.to_vec();
    }
    let sign = signed_area(points).signum();
    let normal = |a: Pt, b: Pt| {
        let l = a.dist(b).max(1e-12);
        Pt::new(sign * (b.y - a.y) / l, -sign * (b.x - a.x) / l)
    };
    (0..n)
        .map(|i| {
            let (a, p, b) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
            let (m, k) = (normal(a, p), normal(p, b));
            // Near-reversals would shoot the mitre to infinity.
            let f = d / (1.0 + m.x * k.x + m.y * k.y).max(0.2);
            Pt::new(p.x + (m.x + k.x) * f, p.y + (m.y + k.y) * f)
        })
        .collect()
}

/// The circle through three points, or `None` when they are collinear.
pub fn circle_through(a: Pt, b: Pt, c: Pt) -> Option<(Pt, f64)> {
    let d = 2.0 * (a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y));
    if d.abs() < 1e-12 {
        return None;
    }
    let sq = |p: Pt| p.x * p.x + p.y * p.y;
    let center = Pt::new(
        (sq(a) * (b.y - c.y) + sq(b) * (c.y - a.y) + sq(c) * (a.y - b.y)) / d,
        (sq(a) * (c.x - b.x) + sq(b) * (a.x - c.x) + sq(c) * (b.x - a.x)) / d,
    );
    Some((center, a.dist(center)))
}

/// The signed angle in degrees of the arc from `start` through `mid` to `end`; 0 for a straight line.
pub fn arc_curve(start: Pt, mid: Pt, end: Pt) -> f64 {
    let Some((c, _)) = circle_through(start, mid, end) else {
        return 0.0;
    };
    let ccw = (mid.x - start.x) * (end.y - start.y) - (mid.y - start.y) * (end.x - start.x) > 0.0;
    let angle = |p: Pt| (p.y - c.y).atan2(p.x - c.x).to_degrees();
    let span = (angle(end) - angle(start)).rem_euclid(360.0);
    if ccw { span } else { span - 360.0 }
}

/// The point halfway along the arc from `a` to `b` with the given curve.
pub fn arc_mid(a: Pt, b: Pt, curve: f64) -> Pt {
    let m = Pt::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    // The sagitta is the half chord times tan(curve/4), to the right of a→b for counter-clockwise arcs.
    let t = (curve.to_radians() / 4.0).tan() / 2.0;
    Pt::new(m.x + (b.y - a.y) * t, m.y - (b.x - a.x) * t)
}

/// Points of an outline with arcs sampled every 15° or finer. A closed outline includes the edge from the
/// last vertex to the first, without repeating the first point.
pub fn flatten(outline: &[Vertex], closed: bool) -> Vec<Pt> {
    let n = outline.len();
    let mut out = Vec::with_capacity(n);
    for (i, v) in outline.iter().enumerate() {
        out.push(v.at);
        if v.curve == 0.0 || (i + 1 == n && !closed) {
            continue;
        }
        let b = outline[(i + 1) % n].at;
        let Some((c, _)) = circle_through(v.at, arc_mid(v.at, b, v.curve), b) else {
            continue;
        };
        let steps = (v.curve.abs() / 15.0).ceil() as usize;
        for k in 1..steps {
            let r = rotate(
                Pt::new(v.at.x - c.x, v.at.y - c.y),
                v.curve * k as f64 / steps as f64,
            );
            out.push(Pt::new(c.x + r.x, c.y + r.y));
        }
    }
    out
}

/// Joins edges `(from, to, curve)` end to end into paths; `true` marks a closed one. Libraries draw
/// courtyards as loose lines, while LibrePCB and the clearance checks need the area.
pub fn chain(edges: &[(Pt, Pt, f64)]) -> Vec<(Vec<Vertex>, bool)> {
    const JOIN: f64 = 1e-3;
    let mut left: Vec<(Pt, Pt, f64)> = edges.to_vec();
    let mut out = Vec::new();
    while !left.is_empty() {
        let (a, b, curve) = left.remove(0);
        let mut path = vec![Vertex { at: a, curve }, Vertex::line(b)];
        loop {
            let end = path[path.len() - 1].at;
            if path.len() > 2 && end.dist(a) < JOIN {
                path.pop();
                out.push((path, true));
                break;
            }
            let next = left
                .iter()
                .position(|(p, q, _)| p.dist(end) < JOIN || q.dist(end) < JOIN);
            let Some(i) = next else {
                out.push((path, false));
                break;
            };
            let (p, q, c) = left.remove(i);
            let (to, c) = if p.dist(end) < JOIN { (q, c) } else { (p, -c) };
            path.last_mut().expect("path has a start").curve = c;
            path.push(Vertex::line(to));
        }
    }
    out
}

/// The drawn edges of a graphic, in order. Circles are two half arcs; text has none.
/// Polygons are closed in footprints and, unless their ends meet, open in symbols.
pub fn edges(g: &Graphic, close_polygons: bool) -> Vec<(Pt, Pt, f64)> {
    match g {
        Graphic::Line { a, b, .. } => vec![(*a, *b, 0.0)],
        Graphic::Rect { a, b, .. } => {
            let c = [*a, Pt::new(b.x, a.y), *b, Pt::new(a.x, b.y)];
            (0..4).map(|i| (c[i], c[(i + 1) % 4], 0.0)).collect()
        }
        Graphic::Circle { center, radius, .. } => {
            let (l, r) = (
                Pt::new(center.x - radius, center.y),
                Pt::new(center.x + radius, center.y),
            );
            vec![(r, l, 180.0), (l, r, 180.0)]
        }
        Graphic::Arc { start, mid, end, .. } => vec![(*start, *end, arc_curve(*start, *mid, *end))],
        Graphic::Poly { points, .. } => {
            let mut v: Vec<_> = points.windows(2).map(|w| (w[0], w[1], 0.0)).collect();
            if let (true, Some(a), Some(b)) = (close_polygons, points.last(), points.first())
                && a.dist(*b) > 1e-6
            {
                v.push((*a, *b, 0.0));
            }
            v
        }
        Graphic::Text { .. } => vec![],
    }
}

impl Graphic {
    pub fn width(&self) -> f64 {
        match self {
            Graphic::Line { width, .. }
            | Graphic::Rect { width, .. }
            | Graphic::Circle { width, .. }
            | Graphic::Arc { width, .. }
            | Graphic::Poly { width, .. } => *width,
            Graphic::Text { .. } => 0.0,
        }
    }

    pub fn filled(&self) -> bool {
        matches!(
            self,
            Graphic::Rect { fill: true, .. }
                | Graphic::Circle { fill: true, .. }
                | Graphic::Poly { fill: true, .. }
        )
    }

    /// Bounds of the drawn path, without the line width; a text counts with its anchor.
    pub fn bounds(&self) -> Bounds {
        if let Graphic::Text { at, .. } = self {
            return Bounds::of([*at]);
        }
        Bounds::of(edges(self, false).into_iter().flat_map(|(a, b, curve)| {
            let mut p = flatten(&[Vertex { at: a, curve }, Vertex::line(b)], false);
            p.push(b);
            p
        }))
    }
}

/// The closed areas a role outlines on one side: drawn polygons, and lines and arcs joined end to end.
pub fn areas(fp: &Footprint, role: Role, side: Side) -> Vec<Vec<Vertex>> {
    let drawn: Vec<&Drawn> = fp
        .graphics
        .iter()
        .filter(|d| d.layer.role == role && d.layer.side == side)
        .collect();
    let e: Vec<_> = drawn.iter().flat_map(|d| edges(&d.graphic, true)).collect();
    chain(&e)
        .into_iter()
        .filter_map(|(v, closed)| closed.then_some(v))
        .collect()
}

pub fn contains(polygon: &[Pt], p: Pt) -> bool {
    let n = polygon.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (polygon[i], polygon[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

fn point_segment(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l = dx * dx + dy * dy;
    let t = if l > 0.0 {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.dist(Pt::new(a.x + t * dx, a.y + t * dy))
}

pub fn segment_distance(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    let side = |p: Pt, q: Pt, r: Pt| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    if side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0 {
        return 0.0;
    }
    point_segment(a, c, d)
        .min(point_segment(b, c, d))
        .min(point_segment(c, a, b))
        .min(point_segment(d, a, b))
}

/// Distance from a segment to a filled polygon; 0 when they touch or the segment lies inside.
pub fn segment_polygon_distance(a: Pt, b: Pt, polygon: &[Pt]) -> f64 {
    if contains(polygon, a) || contains(polygon, b) {
        return 0.0;
    }
    let n = polygon.len();
    (0..n)
        .map(|i| segment_distance(a, b, polygon[i], polygon[(i + 1) % n]))
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Layer, PadKind};

    fn pad(shape: PadShape, w: f64, h: f64, rotation: f64) -> Pad {
        Pad {
            number: "1".into(),
            kind: PadKind::Smd,
            shape,
            at: Pt::new(2.0, 1.0),
            size: Pt::new(w, h),
            rotation,
            layers: vec![Layer::top(Role::Copper)],
            drill: None,
            mask_margin: None,
            paste_margin: None,
        }
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    #[test]
    fn pad_bounds_follow_rotation_and_shape() {
        for shape in [
            PadShape::Rect,
            PadShape::RoundRect { ratio: 0.25 },
            PadShape::Oval,
        ] {
            let b = pad(shape, 2.0, 1.0, 90.0).bounds();
            near(b.width(), 1.0);
            near(b.height(), 2.0);
            near(b.center().x, 2.0);
        }
        let c = pad(PadShape::Circle, 1.0, 1.0, 0.0);
        assert_eq!(c.outline(0.0).len(), 4);
        near(c.bounds().width(), 1.0);
    }

    #[test]
    fn growing_moves_every_edge() {
        let square = [
            Pt::new(0.0, 0.0),
            Pt::new(1.0, 0.0),
            Pt::new(1.0, 1.0),
            Pt::new(0.0, 1.0),
        ];
        let mut cw = square;
        cw.reverse();
        for p in [square, cw] {
            let b = Bounds::of(offset_polygon(&p, 0.1));
            near(b.width(), 1.2);
            near(b.lo.y, -0.1);
        }
    }

    #[test]
    fn arcs_convert_both_ways() {
        let (a, m, b) = (Pt::new(1.0, 0.0), Pt::new(0.0, 1.0), Pt::new(-1.0, 0.0));
        near(arc_curve(a, m, b), 180.0);
        near(arc_curve(b, m, a), -180.0);
        let mid = arc_mid(a, b, 180.0);
        near(mid.x, 0.0);
        near(mid.y, 1.0);
        let long = arc_curve(a, Pt::new(-1.0, 0.0), Pt::new(0.0, -1.0));
        near(long, 270.0);
        near(arc_mid(a, Pt::new(0.0, -1.0), 270.0).dist(Pt::new(0.0, 0.0)), 1.0);
    }

    #[test]
    fn loose_lines_join_into_an_area() {
        let p = |x: f64, y: f64| Pt::new(x, y);
        let loops = chain(&[
            (p(0.0, 0.0), p(1.0, 0.0), 0.0),
            (p(1.0, 1.0), p(1.0, 0.0), 0.0),
            (p(1.0, 1.0), p(0.0, 0.0), 90.0),
            (p(5.0, 5.0), p(6.0, 5.0), 0.0),
        ]);
        assert_eq!(loops.len(), 2);
        assert!(loops[0].1 && loops[0].0.len() == 3);
        assert!(!loops[1].1);
    }

    #[test]
    fn segment_to_polygon() {
        let sq = [
            Pt::new(0.0, 0.0),
            Pt::new(1.0, 0.0),
            Pt::new(1.0, 1.0),
            Pt::new(0.0, 1.0),
        ];
        near(
            segment_polygon_distance(Pt::new(2.0, -1.0), Pt::new(2.0, 3.0), &sq),
            1.0,
        );
        near(
            segment_polygon_distance(Pt::new(-1.0, 0.5), Pt::new(3.0, 0.5), &sq),
            0.0,
        );
    }
}
