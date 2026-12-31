use std::collections::BTreeMap;

use zap_base::num::Nm;
use zap_base::num::math::{exp, ln};

use super::{Rect, Role, Section, Wall};

/// Growth of the cell size per distance from an edge.
const GROWTH: f64 = 0.4;
/// Cell size at a conductor edge, as a part of the smallest feature.
const FINEST: f64 = 0.01;
/// Cell size at the edge of a dielectric, as a part of the smaller neighbouring interval.
const DIELECTRIC: f64 = 0.25;

pub(super) struct Grid {
    x: Vec<f64>,
    y: Vec<f64>,
    /// Nodes run along the shorter axis first, which keeps the matrix narrow.
    x_first: bool,
    /// Per cell, `x + y * (x cells)`.
    pub(super) er: Vec<f64>,
    /// Per node, what holds its potential.
    pub(super) fixed: Vec<Option<Role>>,
}

impl Grid {
    /// `None` if a rectangle has a coordinate that is no grid line, which a checked section excludes.
    pub(super) fn new(section: &Section, split: usize) -> Option<Grid> {
        let axis = |low: fn(&Rect) -> Nm, high: fn(&Rect) -> Nm| {
            let mut stops = BTreeMap::from([(low(&section.bounds), false), (high(&section.bounds), false)]);
            for r in &section.regions {
                stops.entry(low(&r.rect)).or_insert(false);
                stops.entry(high(&r.rect)).or_insert(false);
            }
            for c in &section.conductors {
                stops.insert(low(&c.rect), true);
                stops.insert(high(&c.rect), true);
            }
            stops
        };
        let xs = axis(|r| r.x0, |r| r.x1);
        let ys = axis(|r| r.y0, |r| r.y1);
        let feature = smallest(&xs).min(smallest(&ys));
        let (x, x_at) = lines(&xs, feature, split);
        let (y, y_at) = lines(&ys, feature, split);
        let (nx, ny) = (x.len(), y.len());
        let mut grid = Grid {
            x_first: nx <= ny,
            er: vec![1.0; (nx - 1) * (ny - 1)],
            fixed: vec![None; nx * ny],
            x,
            y,
        };
        let span = |r: &Rect| {
            Some((
                (*x_at.get(&r.x0)?, *x_at.get(&r.x1)?),
                (*y_at.get(&r.y0)?, *y_at.get(&r.y1)?),
            ))
        };
        for r in &section.regions {
            let ((x0, x1), (y0, y1)) = span(&r.rect)?;
            for j in y0..y1 {
                grid.er[j * (nx - 1) + x0..j * (nx - 1) + x1].fill(r.er);
            }
        }
        let mut hold = |(x0, x1): (usize, usize), (y0, y1): (usize, usize), role| {
            for j in y0..=y1 {
                for i in x0..=x1 {
                    let node = grid.node(i, j);
                    grid.fixed[node] = Some(role);
                }
            }
        };
        for c in &section.conductors {
            let (x, y) = span(&c.rect)?;
            hold(x, y, c.role);
        }
        let (right, top) = (nx - 1, ny - 1);
        if section.bottom == Wall::Ground {
            hold((0, right), (0, 0), Role::Ground);
        }
        if section.top == Wall::Ground {
            hold((0, right), (top, top), Role::Ground);
        }
        if section.sides == Wall::Ground {
            hold((0, 0), (0, top), Role::Ground);
            hold((right, right), (0, top), Role::Ground);
        }
        Some(grid)
    }

    fn node(&self, i: usize, j: usize) -> usize {
        if self.x_first {
            j * self.x.len() + i
        } else {
            i * self.y.len() + j
        }
    }

    pub(super) fn nodes(&self) -> usize {
        self.fixed.len()
    }

    pub(super) fn cells(&self) -> usize {
        self.er.len()
    }

    /// The largest distance of two coupled nodes.
    pub(super) fn inner(&self) -> usize {
        self.x.len().min(self.y.len())
    }

    /// Every pair of neighbouring nodes with its conductance: the permittivity of the half cells on both sides
    /// times their breadth over the length.
    pub(super) fn edges(&self, er: &[f64]) -> Vec<(usize, usize, f64)> {
        let (nx, ny) = (self.x.len(), self.y.len());
        let cell = |i: usize, j: usize| er[j * (nx - 1) + i];
        let dx = |i: usize| self.x[i + 1] - self.x[i];
        let dy = |j: usize| self.y[j + 1] - self.y[j];
        let mut edges = Vec::with_capacity(2 * nx * ny);
        for j in 0..ny {
            for i in 0..nx {
                if i + 1 < nx {
                    let low = if j > 0 { cell(i, j - 1) * dy(j - 1) } else { 0.0 };
                    let high = if j + 1 < ny { cell(i, j) * dy(j) } else { 0.0 };
                    edges.push((self.node(i, j), self.node(i + 1, j), 0.5 * (low + high) / dx(i)));
                }
                if j + 1 < ny {
                    let left = if i > 0 { cell(i - 1, j) * dx(i - 1) } else { 0.0 };
                    let right = if i + 1 < nx { cell(i, j) * dx(i) } else { 0.0 };
                    edges.push((self.node(i, j), self.node(i, j + 1), 0.5 * (left + right) / dy(j)));
                }
            }
        }
        edges
    }
}

/// The shortest interval that ends at a conductor edge.
fn smallest(stops: &BTreeMap<Nm, bool>) -> f64 {
    stops
        .iter()
        .zip(stops.iter().skip(1))
        .filter(|((_, a), (_, b))| **a || **b)
        .map(|((a, _), (b, _))| nm(*a, *b))
        .fold(f64::INFINITY, f64::min)
}

/// Lengths are far below 2^53 nm, so the conversion is exact.
fn nm(from: Nm, to: Nm) -> f64 {
    (to.0 - from.0) as f64
}

/// Grid coordinates relative to the first stop, and the index of the line at each stop.
fn lines(stops: &BTreeMap<Nm, bool>, feature: f64, split: usize) -> (Vec<f64>, BTreeMap<Nm, usize>) {
    let at: Vec<(Nm, bool)> = stops.iter().map(|(p, c)| (*p, *c)).collect();
    let last = at.len() - 1;
    let size = |k: usize| {
        let (p, conductor) = at[k];
        if conductor {
            return Some(FINEST * feature);
        }
        // The field is smooth at the walls of the box.
        (k > 0 && k < last).then(|| DIELECTRIC * nm(at[k - 1].0, p).min(nm(p, at[k + 1].0)))
    };
    let mut x = vec![0.0];
    let mut index = BTreeMap::from([(at[0].0, 0)]);
    for k in 0..last {
        let start = nm(at[0].0, at[k].0);
        let length = nm(at[k].0, at[k + 1].0);
        x.extend(
            graded(length, size(k), size(k + 1), split)
                .into_iter()
                .map(|d| start + d),
        );
        x.push(nm(at[0].0, at[k + 1].0));
        index.insert(at[k + 1].0, x.len() - 1);
    }
    (x, index)
}

/// Inner points of an interval whose cells have about the given sizes at its ends and grow linearly away from
/// them. `split` divides each cell of the grid with `split = 1` in the same mapping, so grids are nested.
fn graded(length: f64, left: Option<f64>, right: Option<f64>, split: usize) -> Vec<f64> {
    // From an end with cell size s, the number of cells within the distance d is ln(1 + g d / s) / g.
    let count = |d: f64, s: f64| ln(1.0 + GROWTH * d / s) / GROWTH;
    let distance = |c: f64, s: f64| (exp(GROWTH * c) - 1.0) * s / GROWTH;
    let (from_left, from_right, middle) = match (left, right) {
        (Some(l), Some(r)) => (l, r, (0.5 * (length + (r - l) / GROWTH)).clamp(0.0, length)),
        (Some(l), None) => (l, 1.0, length),
        (None, Some(r)) => (1.0, r, 0.0),
        // Two walls with nothing between: uniform.
        (None, None) => {
            let cells = 16 * split;
            return (1..cells).map(|i| length * i as f64 / cells as f64).collect();
        }
    };
    let (a, b) = (count(middle, from_left), count(length - middle, from_right));
    let cells = (a + b).ceil().max(2.0) as usize * split;
    (1..cells)
        .map(|i| {
            let c = (a + b) * i as f64 / cells as f64;
            if c <= a {
                distance(c, from_left)
            } else {
                length - distance(a + b - c, from_right)
            }
        })
        .collect()
}
