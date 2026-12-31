//! A network of resistors: conjugate gradients, made better by the network itself drawn coarser and coarser
//! ([`Levels`]). Only sums, products, quotients and square roots of doubles in a fixed order, so every platform gets the
//! same bits.

use super::levels::{Levels, Matrix, dot};

/// Of the sum of what is drawn, how much may be left over.
const LEFT: f64 = 1e-10;
const MOST_STEPS: usize = 2_000;

/// The equations of the nodes whose potential is not given.
pub struct Network {
    /// The row of each node; `None` where the potential is zero.
    rows: Vec<Option<usize>>,
    levels: Levels,
}

impl Network {
    /// Over `nodes` nodes with the conductances `edges`. A node of `held` has the potential zero, one that is not
    /// `reached` from there is left out.
    pub fn new(nodes: usize, edges: &[(usize, usize, f64)], held: &[bool], reached: &[bool]) -> Network {
        let mut next = 0;
        let rows: Vec<Option<usize>> = (0..nodes)
            .map(|n| {
                (reached[n] && !held[n]).then(|| {
                    next += 1;
                    next - 1
                })
            })
            .collect();
        let mut leak = vec![0.0; next];
        let mut between = Vec::with_capacity(edges.len());
        // What joins a node to itself carries nothing.
        for &(a, b, g) in edges.iter().filter(|(a, b, _)| a != b) {
            match (rows[a], rows[b]) {
                (Some(i), Some(j)) => between.push((i, j, g)),
                (Some(i), None) | (None, Some(i)) => leak[i] += g,
                (None, None) => {}
            }
        }
        Network {
            rows,
            levels: Levels::of(Matrix::new(leak, &between)),
        }
    }

    /// The potential of every node where `drawn` leaves it; `None` if the steps do not end.
    pub fn solve(&self, drawn: &[f64]) -> Option<Vec<f64>> {
        self.solve_counting(drawn).map(|(potential, _)| potential)
    }

    fn solve_counting(&self, drawn: &[f64]) -> Option<(Vec<f64>, usize)> {
        let matrix = self.levels.finest();
        let n = matrix.len();
        let mut rest = vec![0.0; n];
        for (node, row) in self.rows.iter().enumerate() {
            if let Some(row) = row {
                rest[*row] -= drawn[node];
            }
        }
        let goal = dot(&rest, &rest) * LEFT * LEFT;
        let mut x = vec![0.0; n];
        let mut along = self.levels.better(&rest);
        let mut rho = dot(&rest, &along);
        let mut image = vec![0.0; n];
        let mut steps = 0;
        while dot(&rest, &rest) > goal {
            steps += 1;
            if steps > MOST_STEPS {
                return None;
            }
            matrix.times(&along, &mut image);
            let step = rho / dot(&along, &image);
            if !step.is_finite() {
                return None;
            }
            for i in 0..n {
                x[i] += step * along[i];
                rest[i] -= step * image[i];
            }
            let better = self.levels.better(&rest);
            // Against the change of the rest, as the levels do not do exactly the same in every step.
            let turn = -step * dot(&better, &image) / rho;
            rho = dot(&rest, &better);
            for i in 0..n {
                along[i] = better[i] + turn * along[i];
            }
        }
        let of = |row: &Option<usize>| row.map_or(0.0, |r| x[r]);
        Some((self.rows.iter().map(of).collect(), steps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square of `side` by `side` nodes, held along its left edge, with a slot that leaves one bridge, and a rod of a
    /// thousandth of the resistance across it.
    fn plate(side: usize) -> (Vec<(usize, usize, f64)>, Vec<bool>) {
        let mut edges = Vec::new();
        for (y, x) in (0..side).flat_map(|y| (0..side).map(move |x| (y, x))) {
            let at = y * side + x;
            let g = if y == side / 3 { 1e3 } else { 1.0 };
            if x + 1 < side && (x != side / 2 || y == side / 4) {
                edges.push((at, at + 1, g));
            }
            if y + 1 < side {
                edges.push((at, at + side, 1.0));
            }
        }
        (edges, (0..side * side).map(|i| i % side == 0).collect())
    }

    #[test]
    fn what_is_drawn_arrives_in_few_steps_at_any_size() {
        for side in [8, 40, 160] {
            let (edges, held) = plate(side);
            let nodes = side * side;
            let network = Network::new(nodes, &edges, &held, &vec![true; nodes]);
            let mut drawn = vec![0.0; nodes];
            drawn[nodes - 1] = 2.0;
            drawn[side - 1] = 1.0;
            let (potential, steps) = network.solve_counting(&drawn).unwrap();
            assert!(steps <= 40, "{steps} steps for {nodes} nodes");
            let mut left = drawn.clone();
            for (a, b, g) in &edges {
                let flows = (potential[*a] - potential[*b]) * g;
                left[*a] += flows;
                left[*b] -= flows;
            }
            for (node, left) in left.iter().enumerate().filter(|(n, _)| !held[*n]) {
                assert!(left.abs() < 1e-8, "{left} A too much at {node}");
            }
        }
    }

    /// 1 Ω each: a star with a long arm, a node beside the held one, and one that nothing reaches.
    #[test]
    fn stars_and_lone_nodes_are_as_by_hand() {
        let arms = 500;
        let mut edges: Vec<(usize, usize, f64)> = (2..arms).map(|n| (1, n, 1.0)).collect();
        edges.extend([(0, 1, 1.0), (0, arms, 1.0), (arms - 1, arms + 1, 1.0)]);
        let nodes = arms + 3;
        let mut reached = vec![true; nodes];
        reached[nodes - 1] = false;
        let held: Vec<bool> = (0..nodes).map(|n| n == 0).collect();
        let network = Network::new(nodes, &edges, &held, &reached);
        let mut drawn = vec![0.0; nodes];
        (drawn[arms], drawn[arms + 1]) = (2.0, 1.0);
        let potential = network.solve(&drawn).unwrap();
        for (node, expected) in [
            (0, 0.0),
            (1, -1.0),
            (2, -1.0),
            (arms - 1, -2.0),
            (arms, -2.0),
            (arms + 1, -3.0),
        ] {
            assert!(
                (potential[node] - expected).abs() < 1e-8,
                "{node}: {}",
                potential[node]
            );
        }
    }
}
