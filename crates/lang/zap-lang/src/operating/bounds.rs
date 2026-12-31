//! What is known about a network for all its values at once: what can have an influence, and proven bounds.

use zap_base::num::Interval;

use super::linear::{Number, Residue};
use super::network::{Network, Output, Place, Sum, Variable};

/// How often the bound on an error is improved before it is given up.
const STEPS: usize = 60;

/// The inverse of the matrix and the unknowns, for one choice of values or for all of them.
pub trait Known {
    type N: Number;
    fn at(&self, variable: usize) -> Self::N;
    /// How far the sum `of` moves per unit in the rows where the variable enters the equations.
    fn transfer(&self, of: &Sum, variable: usize) -> Self::N;
    /// The sum itself.
    fn sum(&self, of: &Sum) -> Self::N;

    fn output(&self, out: &Output) -> Self::N {
        let of = self.sum(&out.of);
        let of = match out.times {
            Some(t) => self.at(t).mul(&of),
            None => of,
        };
        let plus = out.plus.iter();
        plus.fold(of, |all, (v, sign)| {
            all.add(&Self::N::whole(*sign).mul(&self.at(*v)))
        })
    }

    fn derivative(&self, network: &Network, out: &Output, variable: usize) -> Self::N {
        let whole = Self::N::whole;
        let plus = out.plus.iter().filter(|(v, _)| *v == variable);
        let plus = plus.fold(whole(0), |all, (_, sign)| all.add(&whole(*sign)));
        let transfer = self.transfer(&out.of, variable);
        let moved = match &network.variables[variable].place {
            Place::Right { .. } => transfer,
            Place::Matrix { w, .. } => {
                let across = self.sum(w);
                if out.times == Some(variable) {
                    // `t * (w' x)`, whose own `t` counts too; as one product, which keeps its bounds close.
                    let share = whole(1).sub(&self.at(variable).mul(&transfer));
                    return across.mul(&share).add(&plus);
                }
                whole(0).sub(&transfer.mul(&across))
            }
        };
        match out.times {
            Some(t) => self.at(t).mul(&moved).add(&plus),
            None => moved.add(&plus),
        }
    }
}

fn dot<N: Number>(sum: &Sum, x: &[N]) -> N {
    sum.iter().fold(N::whole(0), |all, (i, sign)| {
        all.add(&N::whole(*sign).mul(&x[*i]))
    })
}

/// `of' * inverse * rows`
fn through<N: Number>(inverse: &[Vec<N>], of: &Sum, rows: &Sum) -> N {
    of.iter().fold(N::whole(0), |all, (i, sign)| {
        all.add(&N::whole(*sign).mul(&dot(rows, &inverse[*i])))
    })
}

/// The network with numbers without a pattern: what is zero here is zero for every choice.
pub struct Structure<'n> {
    network: &'n Network,
    inverse: Vec<Vec<Residue>>,
    x: Vec<Residue>,
}

impl<'n> Structure<'n> {
    /// `None` if the equations are singular whatever the values are.
    pub fn new(network: &'n Network) -> Option<Structure<'n>> {
        let at = Residue::drawn;
        let inverse = network.inverse(&at).ok()?;
        let right = network.right(&at);
        let row = |row: &Vec<Residue>| {
            let parts = row.iter().zip(&right);
            parts.fold(Residue::whole(0), |all, (z, b)| all.add(&z.mul(b)))
        };
        let x = inverse.iter().map(row).collect();
        Some(Structure { network, inverse, x })
    }

    /// How far a unit into `rows` moves the sum `of`.
    pub fn moves(&self, of: &Sum, rows: &Sum) -> Residue {
        through(&self.inverse, of, rows)
    }
}

impl Known for Structure<'_> {
    type N = Residue;
    fn at(&self, variable: usize) -> Residue {
        Residue::drawn(variable)
    }
    fn transfer(&self, of: &Sum, variable: usize) -> Residue {
        self.moves(of, self.network.variables[variable].place.rows())
    }
    fn sum(&self, of: &Sum) -> Residue {
        dot(of, &self.x)
    }
}

/// Bounds over every choice of values, which also prove that there is a solution for each.
///
/// Around the matrix `A0` of the middle values every other one is `A0 + U D W'`, with the distance of each value from
/// its middle on the diagonal of `D`. Then `inv(A) = inv(A0) - inv(A0) U D Z` with `(1 + T D) Z = W' inv(A0)` and
/// `T = W' inv(A0) U`. So each value counts once, as the change it is, and not once per entry of the matrix, and a long
/// chain of resistors stays bounded.
pub struct Everywhere<'n> {
    network: &'n Network,
    /// Of `A0`.
    inverse: Vec<Vec<Interval>>,
    /// By variable, for a unit into its rows: `|D Z|` as a bound for each variable of the matrix.
    moved: Vec<Vec<(usize, Interval)>>,
}

/// A variable of the matrix with a range, and its largest distance from the middle.
struct Branch<'n> {
    variable: usize,
    u: &'n Sum,
    w: &'n Sum,
    radius: Interval,
}

impl<'n> Everywhere<'n> {
    pub fn new(network: &'n Network) -> Option<Everywhere<'n>> {
        let middle = |i: usize| Interval::point(hull(&network.variables[i]).mid().unwrap_or(0.0));
        let inverse = inverse_of(network, &middle)?;
        let variables = network.variables.iter().enumerate();
        let branches: Vec<Branch<'n>> = variables
            .filter_map(|(variable, v)| match &v.place {
                Place::Matrix { u, w } if v.lo != v.hi => Some(Branch {
                    variable,
                    u,
                    w,
                    radius: magnitude(&hull(v).sub(&middle(variable))),
                }),
                _ => None,
            })
            .collect();
        let entry = |row: &Branch<'_>, column: &Branch<'_>| {
            let t = magnitude(&through(&inverse, row.w, column.u));
            t.mul(&column.radius).hi()
        };
        let error: Vec<Vec<f64>> = branches
            .iter()
            .map(|row| branches.iter().map(|column| entry(row, column)).collect())
            .collect();
        let bound = |v: &Variable| -> Option<Vec<(usize, Interval)>> {
            let start = branches
                .iter()
                .map(|b| magnitude(&through(&inverse, b.w, v.place.rows())).hi());
            let (z, _) = above(&error, &start.collect::<Vec<_>>())?;
            let moved = branches.iter().zip(z);
            Some(
                moved
                    .map(|(b, z)| (b.variable, b.radius.mul(&Interval::point(z))))
                    .collect(),
            )
        };
        let moved = network.variables.iter().map(bound).collect::<Option<_>>()?;
        Some(Everywhere {
            network,
            inverse,
            moved,
        })
    }
}

impl Known for Everywhere<'_> {
    type N = Interval;
    fn at(&self, variable: usize) -> Interval {
        hull(&self.network.variables[variable])
    }
    fn transfer(&self, of: &Sum, variable: usize) -> Interval {
        let rows = |i: usize| self.network.variables[i].place.rows();
        let middle = through(&self.inverse, of, rows(variable));
        let error = self.moved[variable]
            .iter()
            .fold(Interval::point(0.0), |all, (i, z)| {
                all.add(&magnitude(&through(&self.inverse, of, rows(*i))).mul(z))
            });
        middle.add(&Interval::new(-error.hi(), error.hi()))
    }
    fn sum(&self, of: &Sum) -> Interval {
        let variables = self.network.variables.iter().enumerate();
        let right = variables.filter(|(_, v)| matches!(v.place, Place::Right { .. }));
        right.fold(Interval::point(0.0), |all, (i, _)| {
            all.add(&self.transfer(of, i).mul(&self.at(i)))
        })
    }
}

fn hull(of: &Variable) -> Interval {
    Interval::new(of.lo.enclosure().lo(), of.hi.enclosure().hi())
}

/// The largest size of a number in `of`, as a point.
fn magnitude(of: &Interval) -> Interval {
    Interval::point(of.lo().abs().max(of.hi().abs()))
}

/// A positive `y` with `start + error * y <= y`, and `error * y`. If there is one, the spectral radius of `error` is
/// below 1, and `|z| <= y` for every `z` with `|z| <= start + error * |z|`. No entry is negative.
fn above(error: &[Vec<f64>], start: &[f64]) -> Option<(Vec<f64>, Vec<f64>)> {
    let largest = start.iter().fold(0.0_f64, |a, b| a.max(*b));
    let floor = if largest > 0.0 { largest * 1e-12 } else { 1e-30 };
    let mut y: Vec<f64> = start.iter().map(|b| b * 1.001 + floor).collect();
    for _ in 0..STEPS {
        let row = |errors: &Vec<f64>| {
            let parts = errors.iter().zip(&y).filter(|(e, _)| **e != 0.0);
            let sum = parts.fold(Interval::point(0.0), |all, (e, y)| {
                all.add(&Interval::point(*e).mul(&Interval::point(*y)))
            });
            sum.hi()
        };
        let moved: Vec<f64> = error.iter().map(row).collect();
        let sum = |(b, m): (&f64, &f64)| Interval::point(*b).add(&Interval::point(*m)).hi();
        let next: Vec<f64> = start.iter().zip(&moved).map(sum).collect();
        if next.iter().any(|n| !n.is_finite()) {
            return None;
        }
        if next.iter().zip(&y).all(|(n, y)| n < y) {
            return Some((y, moved));
        }
        y = next.iter().map(|n| n * 1.001 + floor).collect();
    }
    None
}

/// Bounds of the inverse. With an approximate inverse `B` and `|1 - B A| <= E`, its column for the column `b` of `B`
/// differs from `b` by at most `E y`, where `|b| + E y <= y`.
fn inverse_of(network: &Network, at: &impl Fn(usize) -> Interval) -> Option<Vec<Vec<Interval>>> {
    let size = network.size;
    let near = network.inverse(&|i| at(i).mid().unwrap_or(0.0)).ok()?;
    let matrix = network.matrix(at);
    let mut error = vec![vec![0.0_f64; size]; size];
    for (row, errors) in error.iter_mut().enumerate() {
        let mut product = vec![Interval::point(0.0); size];
        for (inner, factor) in near[row].iter().enumerate().filter(|(_, f)| **f != 0.0) {
            for (column, value) in &matrix[inner] {
                product[*column] = product[*column].add(&Interval::point(*factor).mul(value));
            }
        }
        product[row] = product[row].sub(&Interval::point(1.0));
        for (e, p) in errors.iter_mut().zip(&product) {
            *e = magnitude(p).hi();
        }
    }
    let mut inverse = vec![vec![Interval::point(0.0); size]; size];
    for column in 0..size {
        let start: Vec<f64> = near.iter().map(|row| row[column].abs()).collect();
        let (_, moved) = above(&error, &start)?;
        for (row, error) in moved.into_iter().enumerate() {
            inverse[row][column] = Interval::point(near[row][column]).add(&Interval::new(-error, error));
        }
    }
    Some(inverse)
}
