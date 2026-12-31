//! Paths in floats: lines, elliptic arcs, cubic Bézier curves and rational B-splines, all of which an affine map takes to
//! the same kind.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use zap_base::num::math;

pub type Xy = (f64, f64);

/// `(x, y) -> (a x + c y + e, b x + d y + f)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub const IDENTITY: Affine = Affine::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);

    pub const fn new(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> Affine {
        Affine { a, b, c, d, e, f }
    }

    pub fn scale(by: f64) -> Affine {
        Affine::new(by, 0.0, 0.0, by, 0.0, 0.0)
    }

    pub fn translate(x: f64, y: f64) -> Affine {
        Affine::new(1.0, 0.0, 0.0, 1.0, x, y)
    }

    /// Counter-clockwise where y is up. Quarter turns are exact.
    pub fn rotate_degrees(angle: f64) -> Affine {
        let (sin, cos) = sin_cos_degrees(angle);
        Affine::new(cos, sin, -sin, cos, 0.0, 0.0)
    }

    /// First this map, then `next`.
    pub fn then(&self, next: &Affine) -> Affine {
        let (a, b) = next.vector((self.a, self.b));
        let (c, d) = next.vector((self.c, self.d));
        let (e, f) = next.point((self.e, self.f));
        Affine::new(a, b, c, d, e, f)
    }

    pub fn point(&self, (x, y): Xy) -> Xy {
        let (u, v) = self.vector((x, y));
        (u + self.e, v + self.f)
    }

    pub fn vector(&self, (x, y): Xy) -> Xy {
        (self.a * x + self.c * y, self.b * x + self.d * y)
    }

    /// What lengths are multiplied with; the geometric mean where that depends on the direction.
    pub fn factor(&self) -> f64 {
        math::sqrt((self.a * self.d - self.b * self.c).abs())
    }

    /// Whether circles stay circles.
    pub fn is_similar(&self) -> bool {
        let (x, y) = (math::hypot(self.a, self.b), math::hypot(self.c, self.d));
        let dot = self.a * self.c + self.b * self.d;
        (x - y).abs() <= 1e-9 * x.max(y) && dot.abs() <= 1e-9 * x * y
    }

    pub fn is_finite(&self) -> bool {
        let all = [self.a, self.b, self.c, self.d, self.e, self.f];
        all.iter().all(|v| v.is_finite())
    }
}

/// Sine and cosine of an angle in degrees, exact at quarter turns.
pub(crate) fn sin_cos_degrees(angle: f64) -> (f64, f64) {
    let quarters = (angle / 90.0).round();
    let (sin, cos) = math::sin_cos((angle - quarters * 90.0) * (PI / 180.0));
    match (quarters - 4.0 * (quarters / 4.0).floor()) as u8 {
        0 => (sin, cos),
        1 => (cos, -sin),
        2 => (-sin, -cos),
        _ => (-cos, sin),
    }
}

/// `center + u cos t + v sin t` for `t` from `from` to `from + sweep`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    pub center: Xy,
    pub u: Xy,
    pub v: Xy,
    pub from: f64,
    pub sweep: f64,
}

impl Ellipse {
    /// A circular arc, from angles in degrees counter-clockwise.
    pub fn circle(center: Xy, radius: f64, from: f64, sweep: f64) -> Ellipse {
        let (sin, cos) = sin_cos_degrees(from);
        Ellipse {
            center,
            u: (radius * cos, radius * sin),
            v: (-radius * sin, radius * cos),
            from: 0.0,
            sweep: sweep * (PI / 180.0),
        }
    }

    pub fn at(&self, t: f64) -> Xy {
        let (sin, cos) = math::sin_cos(t);
        (
            self.center.0 + self.u.0 * cos + self.v.0 * sin,
            self.center.1 + self.u.1 * cos + self.v.1 * sin,
        )
    }

    pub fn start(&self) -> Xy {
        self.at(self.from)
    }

    /// Where it starts if it is a whole turn.
    pub fn end(&self) -> Xy {
        if self.is_whole() {
            self.start()
        } else {
            self.at(self.from + self.sweep)
        }
    }

    pub fn is_whole(&self) -> bool {
        self.sweep.abs() >= TAU - 1e-9
    }

    /// The radius if it is a circle.
    pub fn radius(&self) -> Option<f64> {
        let (u, v) = (math::hypot(self.u.0, self.u.1), math::hypot(self.v.0, self.v.1));
        let dot = self.u.0 * self.v.0 + self.u.1 * self.v.1;
        ((u - v).abs() <= 1e-9 * u.max(v) && dot.abs() <= 1e-9 * u * v).then_some((u + v) / 2.0)
    }

    /// Whether it runs counter-clockwise.
    pub fn is_ccw(&self) -> bool {
        (self.u.0 * self.v.1 - self.u.1 * self.v.0 > 0.0) == (self.sweep > 0.0)
    }

    fn map(&self, by: &Affine) -> Ellipse {
        Ellipse {
            center: by.point(self.center),
            u: by.vector(self.u),
            v: by.vector(self.v),
            ..*self
        }
    }
}

/// A B-spline with a weight per point; none means that all are 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Nurbs {
    degree: usize,
    knots: Vec<f64>,
    points: Vec<Xy>,
    weights: Vec<f64>,
}

impl Nurbs {
    /// `None` if the numbers do not make a spline: `points + degree + 1` rising knots, positive weights, degree 1 to 15.
    pub fn new(degree: usize, knots: Vec<f64>, points: Vec<Xy>, weights: Vec<f64>) -> Option<Nurbs> {
        let sound = (1..=15).contains(&degree)
            && points.len() > degree
            && knots.len() == points.len() + degree + 1
            && knots.windows(2).all(|w| w[0] <= w[1])
            && knots[degree] < knots[points.len()]
            && (weights.is_empty() || weights.len() == points.len())
            && weights.iter().all(|w| *w > 0.0);
        sound.then_some(Nurbs {
            degree,
            knots,
            points,
            weights,
        })
    }

    /// The parameters between which it is smooth, from its start to its end.
    fn spans(&self) -> Vec<f64> {
        let mut out = self.knots[self.degree..=self.points.len()].to_vec();
        out.dedup_by(|a, b| *a <= *b);
        out
    }

    /// De Boor's algorithm.
    fn at(&self, t: f64) -> Xy {
        let (p, n) = (self.degree, self.points.len());
        let k = self.knots[p + 1..n].partition_point(|k| *k <= t) + p;
        let mut d: Vec<[f64; 3]> = (k - p..=k)
            .map(|i| {
                let w = self.weights.get(i).copied().unwrap_or(1.0);
                [self.points[i].0 * w, self.points[i].1 * w, w]
            })
            .collect();
        for r in 1..=p {
            for j in (r..=p).rev() {
                let (low, high) = (self.knots[j + k - p], self.knots[j + 1 + k - r]);
                let a = if high > low { (t - low) / (high - low) } else { 0.0 };
                for i in 0..3 {
                    d[j][i] = d[j - 1][i] * (1.0 - a) + d[j][i] * a;
                }
            }
        }
        let [x, y, w] = d[p];
        (x / w, y / w)
    }

    fn end(&self) -> Xy {
        self.at(self.knots[self.points.len()])
    }

    pub fn start(&self) -> Xy {
        self.at(self.knots[self.degree])
    }
}

/// From where the path is to the last point named.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Line(Xy),
    Arc(Ellipse, Xy),
    Cubic(Xy, Xy, Xy),
    Spline(Nurbs, Xy),
}

impl Step {
    /// An arc whose end follows from it.
    pub fn arc(ellipse: Ellipse) -> Step {
        Step::Arc(ellipse, ellipse.end())
    }

    pub fn spline(nurbs: Nurbs) -> Step {
        let end = nurbs.end();
        Step::Spline(nurbs, end)
    }

    pub fn end(&self) -> Xy {
        match self {
            Step::Line(end) | Step::Arc(_, end) | Step::Cubic(_, _, end) | Step::Spline(_, end) => *end,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub start: Xy,
    pub steps: Vec<Step>,
    /// It returns to its start, by a line where the last step does not.
    pub closed: bool,
}

/// The box around points; empty at first.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds(Option<(Xy, Xy)>);

impl Bounds {
    pub fn add(&mut self, (x, y): Xy) {
        let (min, max) = self.0.get_or_insert(((x, y), (x, y)));
        *min = (min.0.min(x), min.1.min(y));
        *max = (max.0.max(x), max.1.max(y));
    }

    pub fn corners(&self) -> Option<(Xy, Xy)> {
        self.0
    }
}

fn mix(a: Xy, b: Xy, t: f64) -> Xy {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn cubic(p: [Xy; 4], t: f64) -> Xy {
    let (a, b, c) = (mix(p[0], p[1], t), mix(p[1], p[2], t), mix(p[2], p[3], t));
    mix(mix(a, b, t), mix(b, c, t), t)
}

/// Where the derivative of a cubic in one coordinate is zero, between its ends.
fn turns([a, b, c, d]: [f64; 4]) -> Vec<f64> {
    let (u, v, w) = (b - a, c - b, d - c);
    // u (1-t)^2 + 2 v t (1-t) + w t^2 = 0
    let (qa, qb, qc) = (u - 2.0 * v + w, 2.0 * (v - u), u);
    let mut found = Vec::new();
    if qa.abs() <= 1e-12 * (u.abs() + v.abs() + w.abs()) {
        found.push(-qc / qb);
    } else {
        let root = math::sqrt(qb * qb - 4.0 * qa * qc);
        // The sum without cancellation, then the other root from the product.
        let q = -0.5 * (qb + if qb < 0.0 { -root } else { root });
        found.extend([q / qa, qc / q]);
    }
    // Comparisons with NaN are false.
    found.retain(|t| *t > 0.0 && *t < 1.0);
    found
}

impl Path {
    pub fn lines(points: &[Xy], closed: bool) -> Option<Path> {
        let (start, rest) = points.split_first()?;
        Some(Path {
            start: *start,
            steps: rest.iter().map(|p| Step::Line(*p)).collect(),
            closed,
        })
    }

    pub fn ellipse(ellipse: Ellipse) -> Path {
        Path {
            start: ellipse.start(),
            steps: vec![Step::arc(ellipse)],
            closed: ellipse.is_whole(),
        }
    }

    pub fn end(&self) -> Xy {
        self.steps.last().map_or(self.start, Step::end)
    }

    pub fn map(&self, by: &Affine) -> Path {
        let steps = self.steps.iter().map(|step| match step {
            Step::Line(p) => Step::Line(by.point(*p)),
            Step::Arc(e, p) => Step::Arc(e.map(by), by.point(*p)),
            Step::Cubic(a, b, p) => Step::Cubic(by.point(*a), by.point(*b), by.point(*p)),
            Step::Spline(s, p) => {
                let points = s.points.iter().map(|p| by.point(*p)).collect();
                Step::Spline(Nurbs { points, ..s.clone() }, by.point(*p))
            }
        });
        Path {
            start: by.point(self.start),
            steps: steps.collect(),
            closed: self.closed,
        }
    }

    /// Grows `bounds` around the path.
    pub fn extend(&self, bounds: &mut Bounds) {
        let mut from = self.start;
        bounds.add(from);
        for step in &self.steps {
            match step {
                Step::Line(_) => {}
                Step::Cubic(a, b, to) => {
                    let p = [from, *a, *b, *to];
                    let xs = turns(p.map(|p| p.0));
                    for t in xs.into_iter().chain(turns(p.map(|p| p.1))) {
                        bounds.add(cubic(p, t));
                    }
                }
                Step::Arc(e, _) => {
                    let (low, high) = (e.from.min(e.from + e.sweep), e.from.max(e.from + e.sweep));
                    for t in [math::atan2(e.v.0, e.u.0), math::atan2(e.v.1, e.u.1)] {
                        let mut t = t + ((low - t) / PI).ceil() * PI;
                        while t < high {
                            bounds.add(e.at(t));
                            t += PI;
                        }
                    }
                }
                Step::Spline(s, _) => {
                    // The box of a dense sample; a spline is drawn from samples as well.
                    for w in s.spans().windows(2) {
                        (1..64).for_each(|i| bounds.add(s.at(w[0] + (w[1] - w[0]) * f64::from(i) / 64.0)));
                    }
                }
            }
            from = step.end();
            bounds.add(from);
        }
    }
}

/// The points after `from` that stand for `step` with chords at most `tolerance` away, its end included; `None` where
/// they would be more than `most`.
pub(crate) fn chords(from: Xy, step: &Step, tolerance: f64, most: usize) -> Option<Vec<Xy>> {
    let mut out = Vec::new();
    // The chord of a step `h` of the parameter is `h² |r''| / 8` away at most.
    let count = |bend: f64| {
        let n = math::sqrt(bend / (8.0 * tolerance)).ceil().max(1.0);
        (n <= most as f64).then_some(n as u32)
    };
    match step {
        Step::Line(_) => {}
        Step::Cubic(a, b, to) => {
            let p = [from, *a, *b, *to];
            let bend = |i: usize| {
                let of = |a: f64, b: f64, c: f64| a - 2.0 * b + c;
                let (a, b, c) = (p[i], p[i + 1], p[i + 2]);
                math::hypot(of(a.0, b.0, c.0), of(a.1, b.1, c.1))
            };
            let n = count(6.0 * bend(0).max(bend(1)))?;
            out.extend((1..n).map(|k| cubic(p, f64::from(k) / f64::from(n))));
        }
        Step::Arc(e, _) => {
            let reach = math::hypot(math::hypot(e.u.0, e.u.1), math::hypot(e.v.0, e.v.1));
            let n = count(reach * e.sweep * e.sweep)?.max((e.sweep.abs() / FRAC_PI_2).ceil() as u32);
            out.extend((1..n).map(|k| e.at(e.from + e.sweep * f64::from(k) / f64::from(n))));
        }
        Step::Spline(s, _) => {
            for (i, w) in s.spans().windows(2).enumerate() {
                if i > 0 {
                    out.push(s.at(w[0]));
                }
                halve(s, (w[0], s.at(w[0])), (w[1], s.at(w[1])), tolerance, 0, &mut out);
                if out.len() > most {
                    return None;
                }
            }
        }
    }
    out.push(step.end());
    (out.len() <= most).then_some(out)
}

/// Halves a span until three points inside each part lie near its chord; at least four parts, so that no symmetric bend
/// is taken for a line.
fn halve(s: &Nurbs, a: (f64, Xy), b: (f64, Xy), tolerance: f64, depth: u32, out: &mut Vec<Xy>) {
    let t = (a.0 + b.0) / 2.0;
    let middle = (t, s.at(t));
    let (dx, dy) = (b.1.0 - a.1.0, b.1.1 - a.1.1);
    let length = math::hypot(dx, dy);
    let away = |p: Xy| {
        let (x, y) = (p.0 - a.1.0, p.1 - a.1.1);
        if length > 0.0 {
            (x * dy - y * dx).abs() / length
        } else {
            math::hypot(x, y)
        }
    };
    let near = |p: Xy| away(p) <= tolerance / 2.0;
    let quarter = |x: f64, y: f64| s.at((x + y) / 2.0);
    let flat = depth >= 2 && near(middle.1) && near(quarter(a.0, t)) && near(quarter(t, b.0));
    if flat || depth >= 14 {
        return;
    }
    halve(s, a, middle, tolerance, depth + 1, out);
    out.push(middle.1);
    halve(s, middle, b, tolerance, depth + 1, out);
}
