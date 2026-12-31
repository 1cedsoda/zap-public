use core::cmp::Ordering;
use core::fmt;

use zap_base::num::{Bound, Interval, Limits, math};

use crate::field::{FieldError, ValueSet};

#[cfg(test)]
mod tests;

/// How good a value is, from 0 (barely acceptable) to 1 (ideal). Dimensionless, so scores of different
/// fields can be weighed against each other. Never NaN and never `-0.0`, so the order is total.
#[derive(Clone, Copy, Debug)]
pub struct Score(f64);

impl Score {
    pub const ZERO: Score = Score(0.0);
    pub const ONE: Score = Score(1.0);

    /// Clamped to `0..=1`; NaN and `-0.0` become zero.
    pub fn new(value: f64) -> Score {
        if value.is_nan() || value <= 0.0 {
            Score::ZERO
        } else {
            Score(value.min(1.0))
        }
    }
    pub fn value(self) -> f64 {
        self.0
    }
    pub fn min(self, other: Score) -> Score {
        if other < self { other } else { self }
    }
}

impl Ord for Score {
    fn cmp(&self, other: &Score) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

impl PartialOrd for Score {
    fn partial_cmp(&self, other: &Score) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Score {
    fn eq(&self, other: &Score) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Score {}

impl core::hash::Hash for Score {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.0.to_bits().hash(state);
    }
}

/// By the bits of the parameters, as [`Hash`](core::hash::Hash).
impl PartialEq for Shape {
    fn eq(&self, other: &Shape) -> bool {
        match (self, other) {
            (Shape::Linear, Shape::Linear) | (Shape::Step, Shape::Step) => true,
            (Shape::Exp { rate: a }, Shape::Exp { rate: b })
            | (Shape::Asymptotic { knee: a }, Shape::Asymptotic { knee: b }) => a.to_bits() == b.to_bits(),
            _ => false,
        }
    }
}
impl Eq for Shape {}

/// By the bits of the parameters, as [`Hash`](core::hash::Hash).
impl PartialEq for Prefer {
    fn eq(&self, other: &Prefer) -> bool {
        match (self, other) {
            (Prefer::Any, Prefer::Any) => true,
            (Prefer::Lower(a), Prefer::Lower(b)) | (Prefer::Higher(a), Prefer::Higher(b)) => a == b,
            (Prefer::Toward { target: x, shape: a }, Prefer::Toward { target: y, shape: b })
            | (Prefer::AwayFrom { value: x, shape: a }, Prefer::AwayFrom { value: y, shape: b }) => {
                x == y && a == b
            }
            (Prefer::Band { ideal: x, shape: a }, Prefer::Band { ideal: y, shape: b }) => x == y && a == b,
            (Prefer::Steps(x), Prefer::Steps(y)) => x == y,
            _ => false,
        }
    }
}
impl Eq for Prefer {}
impl core::hash::Hash for Shape {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::mem::discriminant(self).hash(state);
        match self {
            Shape::Exp { rate: x } | Shape::Asymptotic { knee: x } => x.to_bits().hash(state),
            Shape::Linear | Shape::Step => {}
        }
    }
}

impl core::hash::Hash for Prefer {
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        core::mem::discriminant(self).hash(state);
        match self {
            Prefer::Any => {}
            Prefer::Lower(shape) | Prefer::Higher(shape) => shape.hash(state),
            Prefer::Toward { target: x, shape } | Prefer::AwayFrom { value: x, shape } => {
                x.hash(state);
                shape.hash(state);
            }
            Prefer::Band { ideal, shape } => {
                ideal.hash(state);
                shape.hash(state);
            }
            Prefer::Steps(steps) => {
                for (x, score) in steps {
                    x.hash(state);
                    score.hash(state);
                }
            }
        }
    }
}

impl fmt::Display for Score {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.3}", self.0)
    }
}

/// How fast a score falls from the ideal (1) to the far bound of the hard set (0).
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    Linear,
    /// Each step away costs less than the one before (`rate > 0`) or more (`rate < 0`).
    Exp {
        rate: f64,
    },
    /// Within `knee` (SI units) of the ideal there is almost nothing more to gain.
    Asymptotic {
        knee: f64,
    },
    /// All or nothing: only the ideal itself scores.
    Step,
}

impl Shape {
    /// The score of a point at distance `distance >= 0` from the ideal when the score reaches zero at
    /// distance `span`. An infinite `span` (a hard set open on that side) is compressed with `scale`:
    /// `d = distance / (distance + scale)`.
    pub fn score(&self, distance: f64, span: f64, scale: f64) -> Score {
        if distance <= 0.0 || distance.is_nan() {
            return Score::ONE;
        }
        let d = normalized(distance, span, scale);
        match *self {
            Shape::Linear => Score::new(1.0 - d),
            Shape::Exp { rate } => {
                if rate.is_nan() || rate.abs() < 1e-9 {
                    Score::new(1.0 - d)
                } else {
                    let end = math::exp(-rate);
                    Score::new((math::exp(-rate * d) - end) / (1.0 - end))
                }
            }
            Shape::Asymptotic { knee } => {
                if knee.is_nan() || knee <= 0.0 {
                    return Score::new(1.0 - d);
                }
                let raw = |x: f64| if x <= knee { 1.0 } else { knee / x };
                let floor = if span.is_finite() { raw(span) } else { 0.0 };
                if floor >= 1.0 {
                    Score::new(1.0 - d)
                } else {
                    Score::new((raw(distance) - floor) / (1.0 - floor))
                }
            }
            Shape::Step => Score::ZERO,
        }
    }
}

fn normalized(distance: f64, span: f64, scale: f64) -> f64 {
    if span.is_finite() {
        if span > 0.0 {
            (distance / span).min(1.0)
        } else {
            1.0
        }
    } else {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        distance / (distance + scale)
    }
}

/// The *prefer* layer: a score function over the hard set (`docs/04-fields.typ`, "Preference is a
/// function"). Values are exact and in SI units of the field's dimension. `Custom` (a pure Zap function) comes with
/// the evaluator.
#[derive(Clone, Debug)]
pub enum Prefer {
    /// Flat: every acceptable value is equally good.
    Any,
    Lower(Shape),
    Higher(Shape),
    Toward {
        target: Bound,
        shape: Shape,
    },
    AwayFrom {
        value: Bound,
        shape: Shape,
    },
    Band {
        ideal: Limits,
        shape: Shape,
    },
    /// Thresholds: a value scores as the greatest threshold at or below it; below all thresholds it scores 0.
    Steps(Vec<(Bound, Score)>),
}

impl Prefer {
    /// The score of a candidate set (a part's own range) within the hard set, taking its worst point: a 5%
    /// part is scored at 5%, not at its nominal. A candidate not inside `hard` scores 0. Where the preferred
    /// side of `hard` is unbounded, the candidate's own bound stands in for the ideal, so the score is
    /// relative. A candidate unbounded on either side has an infinitely bad worst point and scores 0. When
    /// `hard` has gaps, distances are measured against its hull.
    pub fn score(&self, candidate: &ValueSet, hard: &ValueSet) -> Result<Score, FieldError> {
        if candidate.is_empty() {
            return Err(FieldError::empty_candidate());
        }
        if let Prefer::Any = self {
            return Ok(Score::ONE);
        }
        let c = quantity_hull(candidate)?;
        if hard.is_empty() {
            return Ok(Score::ZERO);
        }
        let h = quantity_hull(hard)?;
        if !candidate.is_subset(hard)? {
            return Ok(Score::ZERO);
        }
        // Scores are floats. Equal bounds become equal floats, so an ideal value has distance zero.
        let (c, h) = (nearest_floats(&c), nearest_floats(&h));
        if !c.lo().is_finite() || !c.hi().is_finite() {
            return Ok(Score::ZERO);
        }
        let scale = scale_of(&h);
        Ok(match self {
            Prefer::Any => Score::ONE,
            Prefer::Lower(shape) => {
                let ideal = finite_or(h.lo(), c.lo());
                shape.score(c.hi() - ideal, h.hi() - ideal, scale)
            }
            Prefer::Higher(shape) => {
                let ideal = finite_or(h.hi(), c.hi());
                shape.score(ideal - c.lo(), ideal - h.lo(), scale)
            }
            Prefer::Toward { target, shape } => toward(clamp(target.to_f64(), &h), shape, &c, &h, scale),
            Prefer::AwayFrom { value, shape } => {
                let v = value.to_f64();
                if c.contains(v) {
                    Score::ZERO
                } else if c.hi() < v {
                    Score::new(1.0 - shape.score(v - c.hi(), v - h.lo(), scale).value())
                } else {
                    Score::new(1.0 - shape.score(c.lo() - v, h.hi() - v, scale).value())
                }
            }
            Prefer::Band { ideal, shape } => {
                let ideal = nearest_floats(ideal);
                let band = ideal.intersect(&h);
                if band.is_empty() {
                    let t = if ideal.hi() < h.lo() { h.lo() } else { h.hi() };
                    toward(t, shape, &c, &h, scale)
                } else {
                    let below = if c.lo() < band.lo() {
                        shape.score(band.lo() - c.lo(), band.lo() - h.lo(), scale)
                    } else {
                        Score::ONE
                    };
                    let above = if c.hi() > band.hi() {
                        shape.score(c.hi() - band.hi(), h.hi() - band.hi(), scale)
                    } else {
                        Score::ONE
                    };
                    below.min(above)
                }
            }
            Prefer::Steps(steps) => steps_score(steps, &c),
        })
    }

    /// The preference moved inside `must` when it points outside (a target or band beyond the hard set),
    /// or `None` when it already lies inside. A clipped preference is a lint, not an error.
    pub fn clipped_to(&self, must: &ValueSet) -> Option<Prefer> {
        let ValueSet::Quantity(q) = must else {
            return None;
        };
        let h = q.hull();
        match self {
            Prefer::Toward { target, shape } if !q.contains(*target) => Some(Prefer::Toward {
                target: q.nearest(*target),
                shape: *shape,
            }),
            Prefer::Band { ideal, shape } if !h.contains_limits(ideal) => {
                let band = ideal.intersect(&h);
                if !band.is_empty() {
                    return Some(Prefer::Band {
                        ideal: band,
                        shape: *shape,
                    });
                }
                let nearest = if ideal.all_lt(&h) { h.lower() } else { h.upper() };
                nearest.map(|target| Prefer::Toward {
                    target,
                    shape: *shape,
                })
            }
            _ => None,
        }
    }
}

fn quantity_hull(set: &ValueSet) -> Result<Limits, FieldError> {
    match set {
        ValueSet::Any => Ok(Limits::ENTIRE),
        ValueSet::Quantity(q) => Ok(q.hull()),
        other => Err(FieldError::prefer_kind(other.to_string())),
    }
}

fn nearest_floats(set: &Limits) -> Interval {
    if set.is_empty() {
        return Interval::EMPTY;
    }
    Interval::new(
        set.lower().map_or(f64::NEG_INFINITY, |b| b.to_f64()),
        set.upper().map_or(f64::INFINITY, |b| b.to_f64()),
    )
}
fn toward(target: f64, shape: &Shape, c: &Interval, h: &Interval, scale: f64) -> Score {
    let below = if c.lo() < target {
        shape.score(target - c.lo(), target - h.lo(), scale)
    } else {
        Score::ONE
    };
    let above = if c.hi() > target {
        shape.score(c.hi() - target, h.hi() - target, scale)
    } else {
        Score::ONE
    };
    below.min(above)
}

fn clamp(x: f64, h: &Interval) -> f64 {
    if x < h.lo() {
        h.lo()
    } else if x > h.hi() {
        h.hi()
    } else {
        x
    }
}

fn finite_or(preferred: f64, fallback: f64) -> f64 {
    if preferred.is_finite() {
        preferred
    } else {
        fallback
    }
}

/// The magnitude that compresses distances on an unbounded side: the larger finite bound of the hard set.
fn scale_of(h: &Interval) -> f64 {
    let mut scale: f64 = 0.0;
    for bound in [h.lo(), h.hi()] {
        if bound.is_finite() {
            scale = scale.max(bound.abs());
        }
    }
    if scale > 0.0 { scale } else { 1.0 }
}

fn steps_score(steps: &[(Bound, Score)], c: &Interval) -> Score {
    let mut sorted: Vec<(f64, Score)> = steps.iter().map(|(x, score)| (x.to_f64(), *score)).collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let at = |x: f64| {
        let mut score = Score::ZERO;
        for (threshold, value) in &sorted {
            if *threshold <= x {
                score = *value;
            }
        }
        score
    };
    let mut worst = at(c.lo());
    for (threshold, _) in &sorted {
        if *threshold > c.lo() && *threshold <= c.hi() {
            worst = worst.min(at(*threshold));
        }
    }
    worst
}
