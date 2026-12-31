/// A symmetric positive definite matrix with `width` off-diagonals: the lower half by columns, factored in
/// place as `L D Lᵀ`.
pub(super) struct Banded {
    n: usize,
    width: usize,
    a: Vec<f64>,
}

impl Banded {
    pub(super) fn new(n: usize, width: usize) -> Banded {
        Banded {
            n,
            width,
            a: vec![0.0; n * (width + 1)],
        }
    }

    pub(super) fn add_diagonal(&mut self, i: usize, g: f64) {
        self.a[i * (self.width + 1)] += g;
    }

    /// A conductance between two unknowns at most `width` apart.
    pub(super) fn couple(&mut self, i: usize, j: usize, g: f64) {
        self.add_diagonal(i, g);
        self.add_diagonal(j, g);
        self.a[i.min(j) * (self.width + 1) + i.abs_diff(j)] -= g;
    }

    pub(super) fn factor(&mut self) {
        let stride = self.width + 1;
        for k in 0..self.n {
            let (head, rest) = self.a.split_at_mut((k + 1) * stride);
            let column = &mut head[k * stride..];
            let pivot = column[0];
            for (i, target) in (1..stride).zip(rest.chunks_exact_mut(stride)) {
                let l = column[i] / pivot;
                if l != 0.0 {
                    for (t, c) in target.iter_mut().zip(&column[i..]) {
                        *t -= l * c;
                    }
                }
            }
            for c in &mut column[1..] {
                *c /= pivot;
            }
        }
    }

    /// Replaces the right-hand side by the solution; the matrix must be factored.
    pub(super) fn solve(&self, v: &mut [f64]) {
        let stride = self.width + 1;
        for (k, column) in self.a.chunks_exact(stride).enumerate() {
            let x = v[k];
            for (t, l) in v[k + 1..].iter_mut().zip(&column[1..]) {
                *t -= l * x;
            }
        }
        for (k, column) in self.a.chunks_exact(stride).enumerate().rev() {
            let sum: f64 = v[k + 1..].iter().zip(&column[1..]).map(|(x, l)| x * l).sum();
            v[k] = v[k] / column[0] - sum;
        }
    }
}
