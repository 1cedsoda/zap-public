//! What a file draws ([`crate::drawing`]) as a value: curves in whole nanometres, and how they are painted.

use std::collections::{BTreeMap, HashSet};

use zap_base::abi::Segment;
use zap_base::num::{Angle, Nm, Point2, math};

use super::outline::gap;
use super::{Curve, GeomError, Motion, Region, TOLERANCE, snap, tolerance};
use crate::drawing::{Affine, Cap, DrawingError, FillRule, Join, MAX_STEPS, Mark, Path, Step, Xy, chords};
use crate::poly::{self, Shape, StrokeStyle, stroke, stroke_closed};

/// The curves of a drawing and what is painted of them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Drawn {
    /// Every line once; ends that meet are joined.
    curves: Vec<Curve>,
    paint: Vec<Paint>,
}

/// Curves that are painted together.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Paint {
    curves: Vec<Curve>,
    fill: Option<FillRule>,
    pen: Option<StrokeStyle>,
}

impl Drawn {
    /// The marks of a drawing after `place`, which has to keep circles round.
    pub(crate) fn new(marks: &[&Mark], place: &Affine) -> Result<Drawn, DrawingError> {
        let mut budget = MAX_STEPS;
        let (mut all, mut paint) = (Vec::new(), Vec::new());
        for mark in marks {
            let mut curves = Vec::with_capacity(mark.paths.len());
            for path in &mark.paths {
                curves.extend(curve(&path.map(place), &mut budget)?);
            }
            let pen = match mark.pen {
                Some(pen) => {
                    let width = snap(pen.width * place.factor(), 0.0)?.x;
                    (width.0 > 0).then(|| StrokeStyle {
                        width,
                        cap: match pen.cap {
                            Cap::Butt => poly::Cap::Butt,
                            Cap::Round => poly::Cap::Round,
                            Cap::Square => poly::Cap::Square,
                        },
                        join: match pen.join {
                            Join::Round => poly::Join::Round,
                            Join::Bevel => poly::Join::Bevel,
                            Join::Miter(limit) => poly::Join::Miter {
                                min_angle: least_angle(limit),
                            },
                        },
                    })
                }
                None => None,
            };
            all.extend(curves.iter().cloned());
            if (mark.fill.is_some() || pen.is_some()) && !curves.is_empty() {
                paint.push(Paint {
                    curves,
                    fill: mark.fill,
                    pen,
                });
            }
        }
        let curves = joined(all)?;
        if curves.is_empty() {
            return Err(DrawingError::empty(String::new()));
        }
        Ok(Drawn { curves, paint })
    }

    pub fn curves(&self) -> &[Curve] {
        &self.curves
    }

    /// Whether something is filled or has a width.
    pub fn is_painted(&self) -> bool {
        !self.paint.is_empty()
    }

    /// The curve of a drawing with exactly one.
    pub fn single(&self) -> Result<&Curve, DrawingError> {
        match self.curves.as_slice() {
            [one] => Ok(one),
            many => Err(DrawingError::several(many.len())),
        }
    }

    /// The area inside the outlines; one inside another is a hole. How they are painted does not matter.
    pub fn closed(&self) -> Result<Region, DrawingError> {
        let open = self.curves.iter().filter(|c| !c.is_closed());
        let ends: Vec<Point2> = open.flat_map(|c| [c.start(), c.end()]).collect();
        if !ends.is_empty() {
            let (from, to) = nearest(&ends);
            return Err(DrawingError::gap(from, to, ends.len() / 2));
        }
        let outlines: Vec<Curve> = self.curves.iter().filter(|c| has_area(c)).cloned().collect();
        let region = Region::from_outlines(outlines)?;
        let construction = self.curves.iter().any(Curve::is_construction);
        Ok(if construction {
            region.as_construction()
        } else {
            region
        })
    }

    /// The area that is painted: what is filled, by the rule of each object, and every line with its width.
    pub fn painted(&self) -> Result<Region, DrawingError> {
        if let [one] = self.paint.as_slice()
            && one.pen.is_none()
            && (one.fill == Some(FillRule::EvenOdd) || one.curves.len() == 1)
        {
            // Without a set operation arcs stay arcs.
            let closed = one.curves.iter().map(closed).collect::<Result<_, _>>()?;
            return Ok(Region::from_outlines(closed)?);
        }
        let mut shapes = Vec::new();
        for paint in &self.paint {
            let points = paint.curves.iter().map(Curve::flatten);
            let points = points.collect::<Result<Vec<_>, _>>()?;
            match paint.fill {
                Some(FillRule::EvenOdd) => {
                    shapes.push(Shape::from_contours(&points).map_err(GeomError::from)?)
                }
                Some(FillRule::NonZero) => shapes.push(Shape::wound(&points).map_err(GeomError::from)?),
                None => {}
            }
            if let Some(pen) = paint.pen {
                let fine = tolerance(pen.width.0 as f64 / 2.0);
                for (curve, points) in paint.curves.iter().zip(&points) {
                    let line = if curve.is_closed() {
                        stroke_closed(&points[1..], pen, fine)
                    } else {
                        stroke(points, pen, fine)
                    };
                    shapes.push(line.map_err(GeomError::from)?);
                }
            }
        }
        if self.paint.is_empty() {
            return Err(DrawingError::unpainted());
        }
        let shape = Shape::union_all(&shapes);
        if shape.is_empty() {
            return Err(GeomError::no_area().into());
        }
        // Chords of the curves and chords of the pen around them.
        let slack = Nm(2 * TOLERANCE.0);
        Ok(Region::from_shape(&shape, slack)?)
    }

    pub fn map(&self, motion: &Motion) -> Result<Drawn, GeomError> {
        let all = |curves: &[Curve]| curves.iter().map(|c| c.map(motion)).collect::<Result<_, _>>();
        let paint = self.paint.iter().map(|p| {
            Ok(Paint {
                curves: all(&p.curves)?,
                ..p.clone()
            })
        });
        Ok(Drawn {
            curves: all(&self.curves)?,
            paint: paint.collect::<Result<_, GeomError>>()?,
        })
    }

    pub fn as_construction(self) -> Drawn {
        let curves = self.curves.into_iter().map(Curve::as_construction);
        Drawn {
            curves: curves.collect(),
            paint: Vec::new(),
        }
    }
}

fn closed(curve: &Curve) -> Result<Curve, GeomError> {
    if curve.is_closed() {
        return Ok(curve.clone());
    }
    let mut segments = curve.segments().to_vec();
    segments.push(Segment::Line { end: curve.start() });
    Ok(Curve::new(curve.start(), &segments, true)?.with(curve.slack(), curve.is_construction()))
}

/// A line drawn forth and back is no outline.
fn has_area(curve: &Curve) -> bool {
    let flat = curve
        .flatten()
        .ok()
        .and_then(|points| Point2::ring_area2(&points));
    flat != Some(0)
}

/// The smallest angle with a miter of at most `limit` times the width.
fn least_angle(limit: f64) -> Angle {
    let half = math::asin((1.0 / limit.max(1.0)).min(1.0));
    Angle((half * 2.0 * 180.0 / core::f64::consts::PI * 1e6) as i64)
}

/// The pair of ends of different outlines, or of one, with the smallest gap.
fn nearest(ends: &[Point2]) -> (Point2, Point2) {
    /// More ends than this are compared with their own other end only.
    const FEW: usize = 2_000;
    let mut best = (f64::INFINITY, (ends[0], ends[1]));
    let mut offer = |a: Point2, b: Point2| {
        let d = gap(a, b);
        // Ends within reach of each other are joined already, where more than two meet.
        if d < best.0 && d > JOIN as f64 {
            best = (d, (a, b));
        }
    };
    if ends.len() > FEW {
        ends.as_chunks().0.iter().for_each(|&[a, b]| offer(a, b));
    } else {
        for (i, a) in ends.iter().enumerate() {
            ends[i + 1..].iter().for_each(|b| offer(*a, *b));
        }
    }
    best.1
}

// ---- from floats ----------------------------------------------------------------------------------------------------

/// Chords keep a little of the tolerance for the rounding of their ends.
const CHORD: f64 = TOLERANCE.0 as f64 - 2.0;

/// `None` if the path is only a point.
fn curve(path: &Path, budget: &mut usize) -> Result<Option<Curve>, DrawingError> {
    let nm = |(x, y): Xy| snap(x, y);
    let start = nm(path.start)?;
    let mut segments = Vec::with_capacity(path.steps.len() + 1);
    let mut slack = Nm::ZERO;
    let (mut at, mut here) = (path.start, start);
    for step in &path.steps {
        let end = nm(step.end())?;
        match arcs(here, step, end) {
            Some(found) => segments.extend(found),
            None => {
                let points = chords(at, step, CHORD, *budget).ok_or_else(GeomError::too_fine)?;
                if points.len() > 1 {
                    slack = TOLERANCE;
                }
                for p in points {
                    segments.push(Segment::Line { end: nm(p)? });
                }
            }
        }
        *budget = budget.checked_sub(1).ok_or_else(GeomError::too_fine)?;
        (at, here) = (step.end(), end);
    }
    *budget = budget
        .checked_sub(segments.len().saturating_sub(path.steps.len()))
        .ok_or_else(GeomError::too_fine)?;
    if path.closed && here != start {
        segments.push(Segment::Line { end: start });
        here = start;
    }
    let moves = |s: &Segment| matches!(s, Segment::Arc { .. }) || s.end() != start;
    if !segments.iter().any(moves) {
        return Ok(None);
    }
    let curve = Curve::new(start, &segments, here == start && segments.len() > 1)?;
    Ok(Some(curve.with(slack, false)))
}

/// A circular arc as such; `None` for everything else, and where its centre or the rounding of its ends does not allow it.
fn arcs(from: Point2, step: &Step, end: Point2) -> Option<Vec<Segment>> {
    let Step::Arc(e, _) = step else {
        return None;
    };
    e.radius()?;
    let center = snap(e.center.0, e.center.1).ok()?;
    let ccw = e.is_ccw();
    let arc = |end| Segment::Arc { end, center, ccw };
    let round = |p: Point2| {
        let (a, b) = (gap(center, from), gap(center, p));
        a >= 1.0 && b >= 1.0 && (a - b).abs() <= 2.9
    };
    if from == end && e.sweep.abs() > core::f64::consts::PI {
        let v = center.checked_sub(from)?;
        let across = center.checked_add(v)?;
        return round(across).then(|| vec![arc(across), arc(from)]);
    }
    if from == end {
        return Some(Vec::new());
    }
    round(end).then(|| vec![arc(end)])
}

// ---- ends that meet -------------------------------------------------------------------------------------------------

/// Ends at most this many nanometres apart are one point: programs write six digits of a millimetre or an inch.
const JOIN: i64 = 1_000;

/// Every curve once, and open curves joined where exactly two ends meet.
fn joined(curves: Vec<Curve>) -> Result<Vec<Curve>, GeomError> {
    let mut seen = HashSet::new();
    let mut nodes = Nodes::default();
    let (mut out, mut open) = (Vec::new(), Vec::new());
    for curve in curves {
        if seen.contains(&curve) || seen.contains(&curve.reversed()) {
            continue;
        }
        seen.insert(curve.clone());
        if curve.is_closed() {
            // Its place keeps the order of the file.
            out.push(Some(curve));
        } else {
            let ends = (nodes.at(curve.start()), nodes.at(curve.end()));
            nodes.degree[ends.0] += 1;
            nodes.degree[ends.1] += 1;
            open.push((out.len(), curve, ends));
            out.push(None);
        }
    }
    let mut at_node: Vec<Vec<usize>> = vec![Vec::new(); nodes.degree.len()];
    for (i, (_, _, ends)) in open.iter().enumerate() {
        at_node[ends.0].push(i);
        at_node[ends.1].push(i);
    }
    let mut used = vec![false; open.len()];
    // Chains with loose ends first, from an end, then the rings, from their first curve.
    for rings in [false, true] {
        for first in 0..open.len() {
            let (a, b) = open[first].2;
            let loose = |n: usize| nodes.degree[n] != 2;
            if used[first] || (!rings && !loose(a) && !loose(b)) {
                continue;
            }
            let forward = rings || loose(a);
            let origin = if forward { a } else { b };
            let mut chain = Chain::default();
            let (mut i, mut node) = (first, origin);
            let mut place = open[first].0;
            loop {
                used[i] = true;
                let (slot, curve, (a, b)) = &open[i];
                place = place.min(*slot);
                let ahead = *a == node;
                chain.add(&if ahead { curve.clone() } else { curve.reversed() });
                node = if ahead { *b } else { *a };
                if node == origin || loose(node) {
                    break;
                }
                match at_node[node].iter().find(|n| !used[**n]) {
                    Some(next) => i = *next,
                    None => break,
                }
            }
            let closes = node == origin && !loose(origin);
            out[place] = chain.finish(closes)?;
        }
    }
    Ok(out.into_iter().flatten().collect())
}

/// Points, those within [`JOIN`] of an earlier one taken for it.
#[derive(Default)]
struct Nodes {
    cells: BTreeMap<(i64, i64), Vec<usize>>,
    points: Vec<Point2>,
    degree: Vec<u32>,
}

impl Nodes {
    fn at(&mut self, p: Point2) -> usize {
        let cell = (p.x.0.div_euclid(JOIN), p.y.0.div_euclid(JOIN));
        for x in cell.0 - 1..=cell.0 + 1 {
            for y in cell.1 - 1..=cell.1 + 1 {
                let near = |i: &&usize| gap(self.points[**i], p) <= JOIN as f64;
                if let Some(found) = self.cells.get(&(x, y)).and_then(|c| c.iter().find(near)) {
                    return *found;
                }
            }
        }
        let new = self.points.len();
        self.points.push(p);
        self.degree.push(0);
        self.cells.entry(cell).or_default().push(new);
        new
    }
}

/// Curves one after the other. Where an end and the next start are not the same point a line is moved, else one is added,
/// so that arcs keep their circles.
#[derive(Default)]
struct Chain {
    start: Option<Point2>,
    segments: Vec<Segment>,
    slack: Nm,
}

impl Chain {
    fn add(&mut self, next: &Curve) {
        let mut segments = next.segments().iter().copied();
        if self.start.is_none() {
            self.start = Some(next.start());
        } else if self.segments.last().map(Segment::end) != Some(next.start()) {
            match (self.segments.last_mut(), next.segments().first()) {
                // It starts where the chain is.
                (_, Some(Segment::Line { end })) => {
                    segments.next();
                    self.segments.push(Segment::Line { end: *end });
                }
                (Some(Segment::Line { end }), _) => *end = next.start(),
                _ => self.segments.push(Segment::Line { end: next.start() }),
            }
        }
        self.segments.extend(segments);
        self.slack = self.slack.max(next.slack());
    }

    fn finish(mut self, closed: bool) -> Result<Option<Curve>, GeomError> {
        let Some(start) = self.start else {
            return Ok(None);
        };
        if closed && self.segments.last().map(Segment::end) != Some(start) {
            match self.segments.last_mut() {
                Some(Segment::Line { end }) => *end = start,
                _ => self.segments.push(Segment::Line { end: start }),
            }
        }
        let curve = Curve::new(start, &self.segments, closed)?;
        Ok(Some(curve.with(self.slack, false)))
    }
}
