//! Small dense linear algebra, written out so the result is bit-identical on every platform: only `+`, `-`,
//! `*`, `/` and `sqrt` (libm) in a fixed loop order, no SIMD dispatch, no fused multiply-add. Subsystems
//! after decomposition are small (tens of unknowns), so dense is enough.

use zap_base::num::math;

#[cfg(test)]
mod tests;

/// A row-major dense matrix.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mat {
    pub(crate) rows: usize,
    pub(crate) cols: usize,
    pub(crate) a: Vec<f64>,
}

impl Mat {
    pub(crate) fn zeros(rows: usize, cols: usize) -> Mat {
        Mat {
            rows,
            cols,
            a: vec![0.0; rows * cols],
        }
    }

    /// A matrix from rows of equal length (`cols` is taken from the argument, so zero rows are allowed).
    pub(crate) fn from_rows(rows: &[Vec<f64>], cols: usize) -> Mat {
        let mut m = Mat::zeros(rows.len(), cols);
        for (i, r) in rows.iter().enumerate() {
            for (j, v) in r.iter().enumerate().take(cols) {
                m.set(i, j, *v);
            }
        }
        m
    }

    pub(crate) fn at(&self, i: usize, j: usize) -> f64 {
        self.a.get(i * self.cols + j).copied().unwrap_or(0.0)
    }

    pub(crate) fn set(&mut self, i: usize, j: usize, v: f64) {
        if let Some(x) = self.a.get_mut(i * self.cols + j) {
            *x = v;
        }
    }

    pub(crate) fn max_abs(&self) -> f64 {
        self.a.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    pub(crate) fn transpose(&self) -> Mat {
        let mut t = Mat::zeros(self.cols, self.rows);
        for i in 0..self.rows {
            for j in 0..self.cols {
                t.set(j, i, self.at(i, j));
            }
        }
        t
    }

    fn swap_rows(&mut self, p: usize, q: usize) {
        if p == q {
            return;
        }
        for j in 0..self.cols {
            let (u, v) = (self.at(p, j), self.at(q, j));
            self.set(p, j, v);
            self.set(q, j, u);
        }
    }
}

/// The least-squares solution of `A x ≈ b` for `rows >= cols`, by Householder QR. A column whose diagonal
/// in `R` vanishes (relative to the largest) gets `0`, which makes the solution the minimum-change one in
/// that direction.
pub(crate) fn lstsq(a: &Mat, b: &[f64]) -> Vec<f64> {
    let (m, n) = (a.rows, a.cols);
    let mut r = a.clone();
    let mut y: Vec<f64> = (0..m).map(|i| b.get(i).copied().unwrap_or(0.0)).collect();
    let steps = n.min(m);
    let mut v = vec![0.0; m];
    for k in 0..steps {
        let mut s = 0.0;
        for i in k..m {
            let e = r.at(i, k);
            s += e * e;
        }
        let norm = math::sqrt(s);
        if norm <= 0.0 {
            continue;
        }
        let alpha = if r.at(k, k) > 0.0 { -norm } else { norm };
        let mut vv = 0.0;
        for i in k..m {
            let e = r.at(i, k) - if i == k { alpha } else { 0.0 };
            if let Some(slot) = v.get_mut(i) {
                *slot = e;
            }
            vv += e * e;
        }
        if vv <= 0.0 {
            continue;
        }
        for j in k..n {
            let mut dot = 0.0;
            for i in k..m {
                dot += v.get(i).copied().unwrap_or(0.0) * r.at(i, j);
            }
            let f = 2.0 * dot / vv;
            for i in k..m {
                let vi = v.get(i).copied().unwrap_or(0.0);
                r.set(i, j, r.at(i, j) - f * vi);
            }
        }
        let mut dot = 0.0;
        for i in k..m {
            dot += v.get(i).copied().unwrap_or(0.0) * y.get(i).copied().unwrap_or(0.0);
        }
        let f = 2.0 * dot / vv;
        for i in k..m {
            let vi = v.get(i).copied().unwrap_or(0.0);
            if let Some(yi) = y.get_mut(i) {
                *yi -= f * vi;
            }
        }
    }
    let scale = (0..steps).fold(0.0f64, |s, k| s.max(r.at(k, k).abs()));
    let mut x = vec![0.0; n];
    for k in (0..steps).rev() {
        let d = r.at(k, k);
        if d.abs() <= 1e-13 * scale || d.abs() <= 0.0 {
            continue;
        }
        let mut s = y.get(k).copied().unwrap_or(0.0);
        for j in (k + 1)..n {
            s -= r.at(k, j) * x.get(j).copied().unwrap_or(0.0);
        }
        if let Some(xk) = x.get_mut(k) {
            *xk = s / d;
        }
    }
    x
}

/// Reduced row echelon form by Gauss-Jordan elimination with partial pivoting. Entries at most
/// `tol_rel · max|A|` count as zero. Returns the reduced matrix and the pivot column of each of its first
/// rows; the number of pivots is the rank.
pub(crate) fn rref(a: &Mat, tol_rel: f64) -> (Mat, Vec<usize>) {
    let mut r = a.clone();
    let tol = tol_rel * a.max_abs();
    let mut pivots = Vec::new();
    let mut row = 0;
    for col in 0..r.cols {
        if row >= r.rows {
            break;
        }
        let mut best = row;
        let mut best_abs = r.at(row, col).abs();
        for i in (row + 1)..r.rows {
            let v = r.at(i, col).abs();
            if v > best_abs {
                best = i;
                best_abs = v;
            }
        }
        if best_abs <= tol || best_abs <= 0.0 {
            for i in row..r.rows {
                r.set(i, col, 0.0);
            }
            continue;
        }
        r.swap_rows(row, best);
        let p = r.at(row, col);
        for j in 0..r.cols {
            r.set(row, j, r.at(row, j) / p);
        }
        for i in 0..r.rows {
            if i == row {
                continue;
            }
            let f = r.at(i, col);
            if f.abs() > 0.0 {
                for j in 0..r.cols {
                    r.set(i, j, r.at(i, j) - f * r.at(row, j));
                }
            }
        }
        pivots.push(col);
        row += 1;
    }
    (r, pivots)
}

pub(crate) fn rank(a: &Mat, tol_rel: f64) -> usize {
    rref(a, tol_rel).1.len()
}

/// A basis of the null space `{x : A x = 0}`, one vector per free column, in column order.
pub(crate) fn null_space(a: &Mat, tol_rel: f64) -> Vec<Vec<f64>> {
    let (r, pivots) = rref(a, tol_rel);
    let mut is_pivot = vec![false; a.cols];
    for &c in &pivots {
        if let Some(p) = is_pivot.get_mut(c) {
            *p = true;
        }
    }
    let mut basis = Vec::new();
    for free in 0..a.cols {
        if is_pivot.get(free).copied().unwrap_or(false) {
            continue;
        }
        let mut v = vec![0.0; a.cols];
        if let Some(e) = v.get_mut(free) {
            *e = 1.0;
        }
        for (row, &pc) in pivots.iter().enumerate() {
            if let Some(e) = v.get_mut(pc) {
                *e = -r.at(row, free);
            }
        }
        basis.push(v);
    }
    basis
}
