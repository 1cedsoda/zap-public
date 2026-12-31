use std::collections::{BTreeMap, BTreeSet};

use crate::num::Rational;

#[cfg(test)]
mod tests;

/// Why a system of linear equations has no single exact solution.
#[inception::error]
pub enum LinearError {
    #[code("num.linear_open")]
    #[description("The equations leave an unknown open.")]
    Open {
        /// The least such unknown.
        unknown: usize,
    },
    #[code("num.linear_contradiction")]
    #[description("Two equations contradict each other.")]
    Contradiction {
        /// An equation, by the order of [`LinearSystem::equation`], that the others exclude.
        equation: usize,
    },
    #[code("num.linear_overflow")]
    #[description("A number on the way to the solution does not fit 128 bits.")]
    Overflow,
}

#[derive(Clone, Debug)]
struct Equation {
    /// By unknown, without zeros.
    terms: BTreeMap<usize, Rational>,
    /// One per right-hand side.
    sides: Vec<Rational>,
}

/// Linear equations over exact numbers, `a·x + b·y + .. = c`, solved by elimination without any rounding.
///
/// The system is sparse: an equation holds only its own terms, and elimination starts where the fewest are. It may have
/// several right-hand sides, which share the elimination: the response of one network to several sources, or a system
/// with the test vector that tells whether its inverse is non-negative. More equations than unknowns are fine as long as
/// they agree. Equal systems give equal results on every platform.
///
/// ```
/// use zap_base::num::{LinearSystem, Rational};
///
/// // x + y = 3, x - y = 1
/// let one = Rational::ONE;
/// let mut system = LinearSystem::new(2, 1);
/// system.equation([(0, one), (1, one)], [Rational::int(3)])?;
/// system.equation([(0, one), (1, -one)], [Rational::int(1)])?;
/// assert_eq!(system.solve()?, [[Rational::int(2), Rational::int(1)]]);
/// # Ok::<(), zap_base::num::LinearError>(())
/// ```
#[derive(Clone, Debug)]
pub struct LinearSystem {
    unknowns: usize,
    sides: usize,
    equations: Vec<Equation>,
}

impl LinearSystem {
    /// A system of `unknowns` numbered from 0 with `sides` right-hand sides.
    pub fn new(unknowns: usize, sides: usize) -> LinearSystem {
        LinearSystem {
            unknowns,
            sides,
            equations: Vec::new(),
        }
    }

    /// Adds `Σ factor·unknown = side`, one side per right-hand side; a missing side is zero. Terms of one unknown add up,
    /// and an unknown beyond the number given to [`LinearSystem::new`] extends the system.
    pub fn equation(
        &mut self,
        terms: impl IntoIterator<Item = (usize, Rational)>,
        sides: impl IntoIterator<Item = Rational>,
    ) -> Result<(), LinearError> {
        let mut sum: BTreeMap<usize, Rational> = BTreeMap::new();
        for (unknown, factor) in terms {
            self.unknowns = self.unknowns.max(unknown.saturating_add(1));
            let slot = sum.entry(unknown).or_insert(Rational::ZERO);
            *slot = slot.checked_add(factor).ok_or(LinearError::overflow())?;
        }
        sum.retain(|_, factor| !factor.is_zero());
        let mut sides: Vec<Rational> = sides.into_iter().take(self.sides).collect();
        sides.resize(self.sides, Rational::ZERO);
        self.equations.push(Equation { terms: sum, sides });
        Ok(())
    }

    /// The values of the unknowns, one list per right-hand side.
    pub fn solve(mut self) -> Result<Vec<Vec<Rational>>, LinearError> {
        // Equations by the number of their terms, and by unknown those that hold it.
        let mut open: BTreeSet<(usize, usize)> = BTreeSet::new();
        let mut holders: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); self.unknowns];
        for (i, equation) in self.equations.iter().enumerate() {
            open.insert((equation.terms.len(), i));
            for unknown in equation.terms.keys() {
                holders[*unknown].insert(i);
            }
        }
        // The equation that gives each unknown, in the order of elimination.
        let mut order: Vec<(usize, usize)> = Vec::new();
        while let Some((terms, at)) = open.pop_first() {
            if terms == 0 {
                if self.equations[at].sides.iter().any(|s| !s.is_zero()) {
                    return Err(LinearError::contradiction(at));
                }
                continue;
            }
            // The unknown in the fewest other equations fills in the least.
            let keys = self.equations[at].terms.keys();
            let Some(unknown) = keys.copied().min_by_key(|u| (holders[*u].len(), *u)) else {
                continue;
            };
            for held in self.equations[at].terms.keys() {
                holders[*held].remove(&at);
            }
            order.push((unknown, at));
            let pivot = self.equations[at].clone();
            for other in std::mem::take(&mut holders[unknown]) {
                open.remove(&(self.equations[other].terms.len(), other));
                self.equations[other]
                    .eliminate(unknown, &pivot, |held, stays| {
                        if stays {
                            holders[held].insert(other);
                        } else {
                            holders[held].remove(&other);
                        }
                    })
                    .ok_or(LinearError::overflow())?;
                open.insert((self.equations[other].terms.len(), other));
            }
        }
        let mut given = vec![false; self.unknowns];
        order.iter().for_each(|(unknown, _)| given[*unknown] = true);
        if let Some(unknown) = given.iter().position(|g| !g) {
            return Err(LinearError::open(unknown));
        }
        let mut out = vec![vec![Rational::ZERO; self.unknowns]; self.sides];
        for (unknown, at) in order.into_iter().rev() {
            for (side, values) in out.iter_mut().enumerate() {
                values[unknown] = self.equations[at]
                    .value(unknown, side, values)
                    .ok_or(LinearError::overflow())?;
            }
        }
        Ok(out)
    }
}

impl Equation {
    /// Takes the multiple of `pivot` away that removes `unknown`. `changed` hears of every unknown touched and whether the
    /// equation still holds it.
    fn eliminate(
        &mut self,
        unknown: usize,
        pivot: &Equation,
        mut changed: impl FnMut(usize, bool),
    ) -> Option<()> {
        let factor = self
            .terms
            .get(&unknown)?
            .checked_div(*pivot.terms.get(&unknown)?)?;
        for (held, term) in &pivot.terms {
            let now = self.terms.get(held).copied().unwrap_or(Rational::ZERO);
            let now = if *held == unknown {
                Rational::ZERO
            } else {
                now.checked_sub(term.checked_mul(factor)?)?
            };
            if now.is_zero() {
                self.terms.remove(held);
            } else {
                self.terms.insert(*held, now);
            }
            changed(*held, !now.is_zero());
        }
        for (side, of) in self.sides.iter_mut().zip(&pivot.sides) {
            *side = side.checked_sub(of.checked_mul(factor)?)?;
        }
        Some(())
    }

    /// `unknown` from the values of the others.
    fn value(&self, unknown: usize, side: usize, values: &[Rational]) -> Option<Rational> {
        let mut rest = *self.sides.get(side)?;
        for (held, factor) in self.terms.iter().filter(|(held, _)| **held != unknown) {
            rest = rest.checked_sub(factor.checked_mul(*values.get(*held)?)?)?;
        }
        rest.checked_div(*self.terms.get(&unknown)?)
    }
}
