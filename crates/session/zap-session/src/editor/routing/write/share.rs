//! Links of the router in one net run over each other's copper where that is shorter. Written as tracks every stretch
//! belongs to one of them: what is left of the others begins and ends on it.

use zap_base::num::{Nm, Point2};
use zap_solvers::route::interactive::tune::Medium;

use super::{Corner, Course, Drilled, is_on};

/// Where a piece of a course ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Side {
    /// Where the course does.
    Own,
    /// On the copper of another course, by its position among those asked about.
    On(usize),
}

/// What is left of a course.
#[derive(Clone, Debug)]
pub(in super::super) struct Piece {
    pub course: Course,
    pub sides: [Side; 2],
}

/// A straight line of a course, or a change of layers through a via.
#[derive(Clone, Copy, Debug)]
struct Step {
    a: Point2,
    b: Point2,
    /// The layers before and after it.
    layers: (usize, usize),
    width: Nm,
    via: Option<Drilled>,
    /// The course that has this copper already.
    on: Option<usize>,
}

impl Course {
    /// `open`: nothing with a name is at the end, so a via there is one of the course.
    fn steps(&self, open: bool) -> Vec<Step> {
        let mut out = Vec::new();
        for (i, corner) in self.corners.iter().enumerate() {
            let step = Step {
                a: corner.at,
                b: corner.at,
                layers: (corner.before, corner.layer),
                width: corner.width,
                via: corner.via,
                on: None,
            };
            let ends_in_via = corner.last && open;
            if i > 0 && corner.via.is_some() && (corner.before != corner.layer || ends_in_via) {
                out.push(step);
            }
            if let Some(next) = self.corners.get(i + 1).filter(|n| n.at != corner.at) {
                out.push(Step {
                    b: next.at,
                    layers: (corner.layer, corner.layer),
                    via: None,
                    ..step
                });
            }
        }
        out
    }

    /// Whether there is copper of the course at `at`, on one of `layers`.
    pub fn has(&self, at: Point2, layers: &[usize]) -> bool {
        self.steps(true)
            .iter()
            .any(|s| is_on(at, s.a, s.b) && (layers.contains(&s.layers.0) || layers.contains(&s.layers.1)))
    }

    /// Makes `at`, which lies on the course, a corner of it.
    pub fn mark(&mut self, at: Point2) {
        if self.corners.iter().any(|c| c.at == at) {
            return;
        }
        let mut lines = self.corners.windows(2);
        if let Some(i) = lines.position(|w| is_on(at, w[0].at, w[1].at)) {
            let corner = Corner {
                at,
                kept: None,
                via: None,
                before: self.corners[i].layer,
                last: false,
                ..self.corners[i]
            };
            self.corners.insert(i + 1, corner);
        }
    }

    /// How long the copper is, with the barrels of its vias, in nanometres.
    pub fn length(&self, medium: &Medium) -> f64 {
        let depth = |l: usize| medium.depth.get(l).map_or(0.0, |d| d.0 as f64);
        let long = |s: &Step| {
            let (x, y) = (s.b.x.0 - s.a.x.0, s.b.y.0 - s.a.y.0);
            (x as f64).hypot(y as f64) + (depth(s.layers.0) - depth(s.layers.1)).abs()
        };
        self.steps(false).iter().map(long).sum()
    }

    /// The pieces of the course that are not copper of `others` already. A narrower one does not stand in for it.
    pub fn without(&self, others: &[&Course], open: bool) -> Vec<Piece> {
        let known: Vec<Vec<Step>> = others.iter().map(|c| c.steps(true)).collect();
        let mut steps: Vec<Step> = Vec::new();
        for step in self.steps(open) {
            if step.via.is_some() {
                let on = known.iter().position(|k| k.iter().any(|s| s.holds(&step)));
                steps.push(Step { on, ..step });
                continue;
            }
            let mut cuts: Vec<Point2> = known
                .iter()
                .flatten()
                .flat_map(|s| [s.a, s.b])
                .filter(|p| *p != step.a && *p != step.b && is_on(*p, step.a, step.b))
                .collect();
            cuts.sort_by_key(|p| (p.x.0 - step.a.x.0).abs() + (p.y.0 - step.a.y.0).abs());
            cuts.dedup();
            cuts.push(step.b);
            let (mut a, mut free) = (step.a, false);
            for b in cuts {
                let part = Step { a, b, ..step };
                let on = known.iter().position(|k| k.iter().any(|s| s.holds(&part)));
                match steps.last_mut().filter(|_| free && on.is_none()) {
                    Some(last) => last.b = b,
                    None => steps.push(Step { on, ..part }),
                }
                free = on.is_none();
                a = b;
            }
        }
        if steps.iter().all(|s| s.on.is_none()) {
            return vec![Piece {
                course: self.clone(),
                sides: [Side::Own, Side::Own],
            }];
        }
        let mut out = Vec::new();
        let mut before = Side::Own;
        let mut rest = steps.as_slice();
        while let Some(first) = rest.first() {
            if let Some(on) = first.on {
                before = Side::On(on);
                rest = &rest[1..];
                continue;
            }
            let count = rest.iter().take_while(|s| s.on.is_none()).count();
            let (free, others) = rest.split_at(count);
            let after = others.first().and_then(|s| s.on).map_or(Side::Own, Side::On);
            out.push(Piece {
                course: Course::through(free, [before, after]),
                sides: [before, after],
            });
            rest = others;
        }
        out
    }

    /// The course of `steps`, which follow each other.
    fn through(steps: &[Step], sides: [Side; 2]) -> Course {
        let plain = |at: Point2, layer: usize, width: Nm| Corner {
            at,
            kept: None,
            layer,
            width,
            via: None,
            before: layer,
            last: false,
        };
        let mut corners: Vec<Corner> = Vec::new();
        for step in steps {
            if corners.is_empty() {
                corners.push(plain(step.a, step.layers.0, step.width));
            }
            if step.via.is_some() {
                // An end on other copper is no item of the path, so a via there is one of its own beside it.
                if corners.len() == 1 && sides[0] != Side::Own {
                    corners.push(plain(step.a, step.layers.0, step.width));
                }
                if let Some(last) = corners.last_mut() {
                    (last.via, last.before, last.layer) = (step.via, step.layers.0, step.layers.1);
                    last.width = step.width;
                }
                continue;
            }
            if let Some(last) = corners.last_mut() {
                last.width = step.width;
            }
            corners.push(plain(step.b, step.layers.1, step.width));
        }
        if let Some(last) = corners.last().copied().filter(|c| c.via.is_some())
            && sides[1] != Side::Own
        {
            corners.push(plain(last.at, last.layer, last.width));
        }
        if let Some(last) = corners.last_mut() {
            last.last = true;
        }
        Course { corners }
    }
}

impl Step {
    /// Whether this copper is there where `other` is.
    fn holds(&self, other: &Step) -> bool {
        if let (Some(via), Some(_)) = (&self.via, &other.via) {
            let span = via.span.0.min(via.span.1)..=via.span.0.max(via.span.1);
            return self.a == other.a && span.contains(&other.layers.0) && span.contains(&other.layers.1);
        }
        self.via.is_none()
            && other.via.is_none()
            && self.layers == other.layers
            && self.width >= other.width
            && is_on(other.a, self.a, self.b)
            && is_on(other.b, self.a, self.b)
    }
}

#[cfg(test)]
mod tests;
