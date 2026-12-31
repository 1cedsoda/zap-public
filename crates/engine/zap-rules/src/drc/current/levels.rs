//! A network of resistors, coarser and coarser: what a step of conjugate gradients does not see, a current from one end
//! of a plane to the other, is a matter of a few nodes on a coarse level. The steps then hardly grow with the network.
//!
//! Nodes with the strongest conductance between them become one, twice over, so a level has about a quarter of the nodes
//! of the one before it. On the way down and up each level is smoothed (Gauss-Seidel), and each coarse one is solved with
//! two steps of its own (the K-cycle of Notay, "An aggregation-based algebraic multigrid method", ETNA 37, 2010).

use std::ops::Range;

use zap_base::num::math;

use crate::drc::work;

/// A level of so few nodes is solved exactly.
const FEW: usize = 80;
/// Of the strongest conductance of a node, how much one must have to pair it.
const STRONG: f64 = 0.25;
/// Of the rest, how much may be left after one step on a coarse level without a second.
const ENOUGH: f64 = 0.25;
const NONE: usize = usize::MAX;

pub fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Conductances between nodes, and from each to where the potential is zero.
pub struct Matrix {
    start: Vec<usize>,
    columns: Vec<u32>,
    /// Positive; the entry of the matrix is the negative of it.
    values: Vec<f64>,
    /// To the potential zero. Kept apart, because as a difference of large sums it would drown.
    leak: Vec<f64>,
    /// The leak and all conductances of the node.
    diagonal: Vec<f64>,
    /// Where the columns after the node itself start in each row.
    after: Vec<usize>,
}

impl Matrix {
    pub fn new(leak: Vec<f64>, between: &[(usize, usize, f64)]) -> Matrix {
        let both = |&(a, b, g): &(usize, usize, f64)| [(a, b, g), (b, a, g)];
        Matrix::of_entries(leak, || between.iter().flat_map(both))
    }

    /// Of `(row, column, conductance)`, asked for twice. Entries for the same place are added up in the order they have.
    fn of_entries<I: Iterator<Item = (usize, usize, f64)>>(
        leak: Vec<f64>,
        entries: impl Fn() -> I,
    ) -> Matrix {
        let n = leak.len();
        // Where each row starts; while it is filled, where its next entry goes.
        let mut next = vec![0; n + 1];
        for (i, ..) in entries() {
            next[i + 1] += 1;
        }
        for i in 0..n {
            next[i + 1] += next[i];
        }
        let mut unsorted = vec![(0, 0.0); next[n]];
        for (i, j, g) in entries() {
            unsorted[next[i]] = (j, g);
            next[i] += 1;
        }
        let mut out = Matrix {
            start: Vec::with_capacity(n + 1),
            columns: Vec::with_capacity(unsorted.len()),
            values: Vec::with_capacity(unsorted.len()),
            diagonal: Vec::with_capacity(n),
            after: Vec::with_capacity(n),
            leak,
        };
        out.start.push(0);
        let mut begin = 0;
        for (i, &end) in next[..n].iter().enumerate() {
            let row = &mut unsorted[begin..end];
            begin = end;
            row.sort_by_key(|(j, _)| *j);
            let from = out.columns.len();
            for &mut (j, g) in row {
                let j = u32::try_from(j).unwrap_or(u32::MAX);
                if out.columns.len() > from && out.columns.last() == Some(&j) {
                    if let Some(last) = out.values.last_mut() {
                        *last += g;
                    }
                } else {
                    out.columns.push(j);
                    out.values.push(g);
                }
            }
            out.after
                .push(from + out.columns[from..].partition_point(|j| (*j as usize) < i));
            out.start.push(out.columns.len());
            let sum: f64 = out.values[from..].iter().sum();
            out.diagonal.push(out.leak[i] + sum);
        }
        out
    }

    pub fn len(&self) -> usize {
        self.diagonal.len()
    }

    fn row(&self, i: usize) -> impl Iterator<Item = (usize, f64)> {
        self.entries(self.start[i]..self.start[i + 1])
    }

    fn entries(&self, of: Range<usize>) -> impl Iterator<Item = (usize, f64)> {
        self.columns[of.clone()]
            .iter()
            .map(|j| *j as usize)
            .zip(self.values[of].iter().copied())
    }

    pub fn times(&self, x: &[f64], out: &mut [f64]) {
        work::entries(self.columns.len());
        for (i, out) in out.iter_mut().enumerate() {
            let beside: f64 = self.row(i).map(|(j, g)| g * x[j]).sum();
            *out = self.diagonal[i] * x[i] - beside;
        }
    }

    /// Pairs each node with the free neighbour it has the strongest conductance to, or adds it to that one's pair. Gives
    /// the group of each node and how many there are. A node without a neighbour is in none: smoothing solves it.
    fn paired(&self) -> (Vec<usize>, usize) {
        let mut group = vec![NONE; self.len()];
        let mut count = 0;
        for i in 0..self.len() {
            if group[i] != NONE {
                continue;
            }
            let strongest = |found: Option<(usize, f64)>, (j, g): (usize, f64)| match found {
                Some((_, most)) if most >= g => found,
                _ => Some((j, g)),
            };
            let Some((nearest, most)) = self.row(i).fold(None, strongest) else {
                continue;
            };
            let free = self
                .row(i)
                .filter(|(j, g)| group[*j] == NONE && *g >= most * STRONG);
            match free.fold(None, strongest) {
                Some((j, _)) => {
                    (group[i], group[j]) = (count, count);
                    count += 1;
                }
                // Weakly joined ones are free still, but the strongest is taken.
                None => group[i] = group[nearest],
            }
        }
        (group, count)
    }

    /// The network with each group as one node.
    fn coarser(&self, group: &[usize], count: usize) -> Matrix {
        let mut leak = vec![0.0; count];
        let grouped = || (0..self.len()).filter(|i| group[*i] != NONE);
        for i in grouped() {
            leak[group[i]] += self.leak[i];
        }
        Matrix::of_entries(leak, || {
            grouped().flat_map(|i| {
                let out = self.row(i).filter(move |(j, _)| group[*j] != group[i]);
                out.map(move |(j, g)| (group[i], group[j], g))
            })
        })
    }
}

struct Level {
    matrix: Matrix,
    /// The node of the next level that each one is part of.
    group: Vec<usize>,
}

pub struct Levels {
    fine: Vec<Level>,
    last: Matrix,
    /// The lower triangle `L` of the last level as `L L'`, row by row.
    factor: Vec<f64>,
}

impl Levels {
    pub fn of(matrix: Matrix) -> Levels {
        let mut fine = Vec::new();
        let mut last = matrix;
        while last.len() > FEW {
            let (first, count) = last.paired();
            let half = last.coarser(&first, count);
            let (second, count) = half.paired();
            // Two that are alone together have no neighbour left, but may leak.
            let mut count = count;
            let second: Vec<usize> = second
                .into_iter()
                .map(|g| {
                    if g == NONE {
                        count += 1;
                        count - 1
                    } else {
                        g
                    }
                })
                .collect();
            let next = half.coarser(&second, count);
            let group = first.iter().map(|g| if *g == NONE { NONE } else { second[*g] });
            let group = group.collect();
            let matrix = std::mem::replace(&mut last, next);
            fine.push(Level { matrix, group });
        }
        let factor = factor(&last);
        Levels { fine, last, factor }
    }

    pub fn finest(&self) -> &Matrix {
        self.fine.first().map_or(&self.last, |l| &l.matrix)
    }

    /// About what solves the finest level for `rest`.
    pub fn better(&self, rest: &[f64]) -> Vec<f64> {
        self.cycle(0, rest)
    }

    fn cycle(&self, at: usize, rest: &[f64]) -> Vec<f64> {
        let Some(Level { matrix, group }) = self.fine.get(at) else {
            return self.solve_last(rest);
        };
        let n = matrix.len();
        // Half of them on the way down, all on the way up.
        work::entries(matrix.columns.len() + matrix.columns.len() / 2);
        let mut x = vec![0.0; n];
        for i in 0..n {
            let before = matrix.start[i]..matrix.after[i];
            let sum: f64 = matrix.entries(before).map(|(j, g)| g * x[j]).sum();
            x[i] = (rest[i] + sum) / matrix.diagonal[i];
        }
        let mut image = vec![0.0; n];
        matrix.times(&x, &mut image);
        let coarse = self.fine.get(at + 1).map_or(&self.last, |l| &l.matrix);
        let mut sums = vec![0.0; coarse.len()];
        for i in (0..n).filter(|i| group[*i] != NONE) {
            sums[group[i]] += rest[i] - image[i];
        }
        let correction = self.two_steps(at + 1, &sums);
        for i in (0..n).filter(|i| group[*i] != NONE) {
            x[i] += correction[group[i]];
        }
        for i in (0..n).rev() {
            let sum: f64 = matrix.row(i).map(|(j, g)| g * x[j]).sum();
            x[i] = (rest[i] + sum) / matrix.diagonal[i];
        }
        x
    }

    /// At most two steps of conjugate gradients on a level, with the levels below it.
    fn two_steps(&self, at: usize, rest: &[f64]) -> Vec<f64> {
        let mut x = self.cycle(at, rest);
        let Some(Level { matrix, .. }) = self.fine.get(at) else {
            return x;
        };
        let mut image = vec![0.0; x.len()];
        matrix.times(&x, &mut image);
        let bent = dot(&x, &image);
        // Nothing is drawn here.
        if bent <= 0.0 {
            return x;
        }
        let step = dot(&x, rest) / bent;
        let left: Vec<f64> = rest.iter().zip(&image).map(|(r, v)| r - step * v).collect();
        if dot(&left, &left) <= ENOUGH * ENOUGH * dot(rest, rest) {
            x.iter_mut().for_each(|x| *x *= step);
            return x;
        }
        let second = self.cycle(at, &left);
        let across = dot(&second, &image);
        matrix.times(&second, &mut image);
        let bent_second = dot(&second, &image) - across * across / bent;
        if bent_second <= 0.0 {
            x.iter_mut().for_each(|x| *x *= step);
            return x;
        }
        let step_second = dot(&second, &left) / bent_second;
        let step = step - across * step_second / bent;
        for (x, y) in x.iter_mut().zip(&second) {
            *x = *x * step + y * step_second;
        }
        x
    }

    fn solve_last(&self, rest: &[f64]) -> Vec<f64> {
        let n = self.last.len();
        let l = &self.factor;
        let mut x = rest.to_vec();
        for i in 0..n {
            let sum = dot(&l[i * n..i * n + i], &x[..i]);
            x[i] = (x[i] - sum) / l[i * n + i];
        }
        for i in (0..n).rev() {
            x[i] /= l[i * n + i];
            for j in 0..i {
                x[j] -= l[i * n + j] * x[i];
            }
        }
        x
    }
}

/// Cholesky's factor of a small network.
fn factor(of: &Matrix) -> Vec<f64> {
    let n = of.len();
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for (j, g) in of.row(i).filter(|(j, _)| *j < i) {
            l[i * n + j] = -g;
        }
        for j in 0..i {
            let sum = dot(&l[i * n..i * n + j], &l[j * n..j * n + j]);
            l[i * n + j] = (l[i * n + j] - sum) / l[j * n + j];
        }
        let sum = dot(&l[i * n..i * n + i], &l[i * n..i * n + i]);
        // Every node reaches the potential zero, so something is left; rounding may eat a tiny leak.
        let least = of.diagonal[i] * 1e-15;
        l[i * n + i] = math::sqrt((of.diagonal[i] - sum).max(least));
    }
    l
}
