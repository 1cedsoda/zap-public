//! Sparse linear equations over any field, by Gauss-Jordan elimination.
//!
//! Exact solutions come from [`zap_base::num::LinearSystem`]. This elimination serves what that one has no numbers for:
//! [`Bound`] once 128 bits do not suffice, and where the sign of the determinant counts; [`Residue`] for questions of
//! structure (is an entry zero whatever the values are); and floats for a starting point whose error is bounded
//! afterwards.

use std::collections::BTreeMap;

use zap_base::num::{Bound, Interval};

pub trait Number: Clone {
    fn whole(n: i8) -> Self;
    fn add(&self, other: &Self) -> Self;
    fn sub(&self, other: &Self) -> Self;
    fn mul(&self, other: &Self) -> Self;
    fn div(&self, other: &Self) -> Self;
    /// Certainly zero.
    fn is_zero(&self) -> bool;
    /// How good a divisor this is; `None` if it may be zero.
    fn pivot(&self) -> Option<f64>;
    /// Certainly below zero. Residues have no order and say no.
    fn is_negative(&self) -> bool;
}

impl Number for Bound {
    fn whole(n: i8) -> Bound {
        Bound::Exact(zap_base::num::Rational::int(i64::from(n)))
    }
    fn add(&self, other: &Bound) -> Bound {
        Bound::add(self, other)
    }
    fn sub(&self, other: &Bound) -> Bound {
        Bound::sub(self, other)
    }
    fn mul(&self, other: &Bound) -> Bound {
        Bound::mul(self, other)
    }
    fn div(&self, other: &Bound) -> Bound {
        Bound::div(self, other)
    }
    fn is_zero(&self) -> bool {
        Bound::is_zero(self)
    }
    fn pivot(&self) -> Option<f64> {
        match self {
            Bound::Exact(r) => (!r.is_zero()).then_some(1.0),
            Bound::Approx(iv) => (!iv.contains(0.0)).then(|| iv.lo().abs().min(iv.hi().abs())),
        }
    }
    fn is_negative(&self) -> bool {
        match self {
            Bound::Exact(r) => r.signum() < 0,
            Bound::Approx(iv) => iv.hi() < 0.0,
        }
    }
}

impl Number for f64 {
    fn whole(n: i8) -> f64 {
        f64::from(n)
    }
    fn add(&self, other: &f64) -> f64 {
        self + other
    }
    fn sub(&self, other: &f64) -> f64 {
        self - other
    }
    fn mul(&self, other: &f64) -> f64 {
        self * other
    }
    fn div(&self, other: &f64) -> f64 {
        self / other
    }
    fn is_zero(&self) -> bool {
        *self == 0.0
    }
    fn pivot(&self) -> Option<f64> {
        (*self != 0.0 && self.is_finite()).then(|| self.abs())
    }
    fn is_negative(&self) -> bool {
        *self < 0.0
    }
}

impl Number for Interval {
    fn whole(n: i8) -> Interval {
        Interval::point(f64::from(n))
    }
    fn add(&self, other: &Interval) -> Interval {
        Interval::add(self, other)
    }
    fn sub(&self, other: &Interval) -> Interval {
        Interval::sub(self, other)
    }
    fn mul(&self, other: &Interval) -> Interval {
        Interval::mul(self, other)
    }
    fn div(&self, other: &Interval) -> Interval {
        Interval::div(self, other)
    }
    fn is_zero(&self) -> bool {
        self.lo() == 0.0 && self.hi() == 0.0
    }
    fn pivot(&self) -> Option<f64> {
        (!self.contains(0.0)).then(|| self.lo().abs().min(self.hi().abs()))
    }
    fn is_negative(&self) -> bool {
        self.hi() < 0.0
    }
}

/// A number modulo the prime 2^61 - 1. A rational function of the values that is not zero everywhere is zero at values
/// drawn from it with a chance of about its degree in 2^61, and nothing here overflows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Residue(u64);

const PRIME: u64 = (1 << 61) - 1;

impl Residue {
    /// The `n`th of a fixed sequence without a pattern (splitmix64); never zero.
    pub fn drawn(n: usize) -> Residue {
        let mut z = (n as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        Residue((z ^ (z >> 31)) % (PRIME - 1) + 1)
    }

    fn reduced(n: u128) -> Residue {
        // The remainder is below 2^61.
        Residue(u64::try_from(n % u128::from(PRIME)).unwrap_or(0))
    }

    fn inverse(self) -> Residue {
        let (mut out, mut base, mut n) = (Residue(1), self, PRIME - 2);
        while n > 0 {
            if n & 1 == 1 {
                out = Number::mul(&out, &base);
            }
            base = Number::mul(&base, &base);
            n >>= 1;
        }
        out
    }
}

impl Number for Residue {
    fn whole(n: i8) -> Residue {
        let size = Residue(u64::from(n.unsigned_abs()));
        if n < 0 { Residue(0).sub(&size) } else { size }
    }
    fn add(&self, other: &Residue) -> Residue {
        Residue::reduced(u128::from(self.0) + u128::from(other.0))
    }
    fn sub(&self, other: &Residue) -> Residue {
        Residue::reduced(u128::from(self.0) + u128::from(PRIME - other.0))
    }
    fn mul(&self, other: &Residue) -> Residue {
        Residue::reduced(u128::from(self.0) * u128::from(other.0))
    }
    fn div(&self, other: &Residue) -> Residue {
        self.mul(&other.inverse())
    }
    fn is_zero(&self) -> bool {
        self.0 == 0
    }
    fn pivot(&self) -> Option<f64> {
        (self.0 != 0).then_some(1.0)
    }
    fn is_negative(&self) -> bool {
        false
    }
}

/// The entries of a matrix that are not zero, by row and column.
pub type Rows<N> = Vec<BTreeMap<usize, N>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsolved {
    /// There is no solution, or more than one.
    Singular,
    /// The numbers are not known well enough to say.
    Unclear,
}

#[derive(Clone, Debug)]
pub struct Solution<N> {
    /// By unknown, then by right-hand side.
    pub values: Vec<Vec<N>>,
    /// Whether the determinant is negative.
    pub negative: bool,
}

/// The share of the largest entry of a row that the entry on the diagonal needs to be divided by.
const DIAGONAL: f64 = 0.01;

/// Solves `rows * x = right` for every column of `right`, which is given by row.
pub fn solve<N: Number>(mut rows: Rows<N>, mut right: Vec<Vec<N>>) -> Result<Solution<N>, Unsolved> {
    let size = rows.len();
    let mut row_of = vec![usize::MAX; size];
    let mut open: Vec<usize> = (0..size).collect();
    let mut negative = false;
    while !open.is_empty() {
        // The shortest row first, which keeps the others short.
        let mut best: Option<(usize, usize, usize)> = None;
        for (i, row) in open.iter().enumerate() {
            let entries = &rows[*row];
            if entries.is_empty() {
                return Err(Unsolved::Singular);
            }
            if best.is_none_or(|(_, _, len)| entries.len() < len)
                && let Some(column) = pivot(*row, entries)
            {
                best = Some((i, column, entries.len()));
            }
        }
        let (i, column, _) = best.ok_or(Unsolved::Unclear)?;
        let row = open.swap_remove(i);
        row_of[column] = row;
        let entries = std::mem::take(&mut rows[row]);
        let Some(divisor) = entries.get(&column).cloned() else {
            return Err(Unsolved::Unclear);
        };
        negative ^= divisor.is_negative();
        let entries: BTreeMap<usize, N> = entries
            .into_iter()
            .filter(|(c, _)| *c != column)
            .map(|(c, v)| (c, v.div(&divisor)))
            .collect();
        let ahead: Vec<N> = right[row].iter().map(|v| v.div(&divisor)).collect();
        for other in 0..size {
            let Some(factor) = rows[other].remove(&column) else {
                continue;
            };
            for (c, v) in &entries {
                let change = factor.mul(v);
                let new = match rows[other].get(c) {
                    Some(old) => old.sub(&change),
                    None => N::whole(0).sub(&change),
                };
                if new.is_zero() {
                    rows[other].remove(c);
                } else {
                    rows[other].insert(*c, new);
                }
            }
            for (v, a) in right[other].iter_mut().zip(&ahead) {
                if !a.is_zero() {
                    *v = v.sub(&factor.mul(a));
                }
            }
        }
        rows[row] = entries;
        right[row] = ahead;
    }
    negative ^= is_odd(&row_of);
    let values = row_of
        .iter()
        .map(|row| std::mem::take(&mut right[*row]))
        .collect();
    Ok(Solution { values, negative })
}

fn pivot<N: Number>(row: usize, entries: &BTreeMap<usize, N>) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (column, size) in entries.iter().filter_map(|(c, v)| Some((*c, v.pivot()?))) {
        if best.is_none_or(|(_, b)| size > b) {
            best = Some((column, size));
        }
    }
    let (column, largest) = best?;
    let diagonal = entries.get(&row).and_then(Number::pivot);
    Some(if diagonal.is_some_and(|d| d >= largest * DIAGONAL) {
        row
    } else {
        column
    })
}

fn is_odd(permutation: &[usize]) -> bool {
    let mut seen = vec![false; permutation.len()];
    let mut odd = false;
    for start in 0..permutation.len() {
        let mut at = start;
        let mut length = 0;
        while !std::mem::replace(&mut seen[at], true) {
            at = permutation[at];
            length += 1;
        }
        odd ^= length > 0 && length % 2 == 0;
    }
    odd
}
