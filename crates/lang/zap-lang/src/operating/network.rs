//! A linear direct-current network whose values are ranges, and the exact ranges of what follows from them.
//!
//! The unknowns are the potentials against the reference and the currents of sources. Each value enters the equations
//! `A x = b` once, as `t * u * w'` in `A` or `t * s` in `b`. By Cramer's rule a potential or a current is then a
//! quotient of two functions that are linear in each single value, so it rises or falls with each value over the whole
//! range as long as `det A` has no zero there. Its least and greatest number are at ends of the ranges. Which end it is
//! follows from the sign of the derivative, which is bounded over all values at once; only values with an open sign are
//! tried at both ends.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use zap_base::num::{Bound, Limits, LinearErrorKind, LinearSystem, Rational};

use super::bounds::{Everywhere, Known, Structure};
use super::linear::{Number, Rows, Unsolved, solve};

/// How many values with an open sign are tried at both ends, in every combination.
const TRIED: usize = 8;

/// A sum of unknowns, each once with a sign.
pub type Sum = Vec<(usize, i8)>;

#[derive(Clone, Debug)]
pub enum Place {
    /// `A += t * u * w'`
    Matrix { u: Sum, w: Sum },
    /// `b += t * s`
    Right { s: Sum },
}

impl Place {
    /// The rows of the equations in which the variable stands.
    pub fn rows(&self) -> &Sum {
        match self {
            Place::Matrix { u, .. } => u,
            Place::Right { s } => s,
        }
    }
}

/// A value of the network, as the equations use it: a resistance may stand for its conductance.
#[derive(Clone, Debug)]
pub struct Variable {
    pub place: Place,
    pub lo: Bound,
    pub hi: Bound,
    nominal: Bound,
    /// Its largest number belongs to the smallest number of what it stands for.
    inverted: bool,
}

/// Something to be known: `t * (c' x) + sum of values`.
#[derive(Clone, Debug, Default)]
pub struct Output {
    pub of: Sum,
    /// A conductance that multiplies `of`, which is the voltage across it.
    pub times: Option<usize>,
    pub plus: Sum,
}

/// At which end of its range a value stands. A value that has no influence stands nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum End {
    Low,
    High,
    /// Between them: a resistor takes the most power where it equals the resistance of what feeds it.
    Between,
}

/// A number and the ends of the values that lead to it, by variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extreme {
    pub value: Bound,
    pub ends: BTreeMap<usize, End>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub nominal: Bound,
    pub limits: Limits,
    /// Where the two ends are reached. `None` if `limits` only holds every number that is possible.
    pub reached: Option<[Extreme; 2]>,
}

#[derive(Clone, Debug, Default)]
pub struct Network {
    pub size: usize,
    constants: Vec<(usize, usize, i8)>,
    pub variables: Vec<Variable>,
}

/// What a resistor is in the network.
#[derive(Clone, Debug)]
pub struct Resistor {
    pub variable: usize,
    pub current: Output,
    resistance: Limits,
}

fn sum(a: Option<usize>, b: Option<usize>) -> Sum {
    [(a, 1), (b, -1)]
        .into_iter()
        .filter_map(|(n, sign)| Some((n?, sign)))
        .collect()
}

fn negated(of: &Sum) -> Sum {
    of.iter().map(|(n, sign)| (*n, -sign)).collect()
}

impl Network {
    pub fn unknown(&mut self) -> usize {
        self.size += 1;
        self.size - 1
    }

    fn variable(&mut self, place: Place, range: &Limits, nominal: Bound, inverted: bool) -> Option<usize> {
        let (lo, hi) = (range.lower()?, range.upper()?);
        self.variables.push(Variable {
            place,
            lo,
            hi,
            nominal,
            inverted,
        });
        Some(self.variables.len() - 1)
    }

    /// The potential of a node, or the difference of two; the reference is `None`.
    pub fn voltage(a: Option<usize>, b: Option<usize>) -> Output {
        Output {
            of: sum(a, b),
            ..Output::default()
        }
    }

    /// `resistance` is bounded and not negative.
    pub fn resistor(
        &mut self,
        a: Option<usize>,
        b: Option<usize>,
        resistance: &Limits,
        nominal: Bound,
    ) -> Option<Resistor> {
        let across = sum(a, b);
        let conducts = resistance.lower().is_some_and(|lo| lo.pivot().is_some()) && nominal.pivot().is_some();
        if conducts {
            // Exact numbers one over the other, so that no digit is lost.
            let one = Limits::point(Bound::ONE);
            let conductance = one.div(resistance);
            let place = Place::Matrix {
                u: across.clone(),
                w: across.clone(),
            };
            let variable = self.variable(place, &conductance, Bound::ONE.div(&nominal), true)?;
            let current = Output {
                of: across,
                times: Some(variable),
                plus: Vec::new(),
            };
            return Some(Resistor {
                variable,
                current,
                resistance: *resistance,
            });
        }
        // It may be 0 Ω: its current is an unknown, and `v(a) - v(b) - r * i = 0`.
        let i = self.unknown();
        for (node, sign) in &across {
            self.constants.push((*node, i, *sign));
            self.constants.push((i, *node, *sign));
        }
        let place = Place::Matrix {
            u: vec![(i, -1)],
            w: vec![(i, 1)],
        };
        let variable = self.variable(place, resistance, nominal, false)?;
        let current = Output {
            of: vec![(i, 1)],
            ..Output::default()
        };
        Some(Resistor {
            variable,
            current,
            resistance: *resistance,
        })
    }

    /// The value and the current out of `pos`.
    pub fn source(
        &mut self,
        pos: Option<usize>,
        neg: Option<usize>,
        voltage: &Limits,
        nominal: Bound,
    ) -> Option<(usize, Output)> {
        let i = self.unknown();
        for (node, sign) in sum(pos, neg) {
            self.constants.push((node, i, -sign));
            self.constants.push((i, node, sign));
        }
        let variable = self.variable(Place::Right { s: vec![(i, 1)] }, voltage, nominal, false)?;
        let current = Output {
            of: vec![(i, 1)],
            ..Output::default()
        };
        Some((variable, current))
    }

    pub fn load(
        &mut self,
        from: Option<usize>,
        to: Option<usize>,
        current: &Limits,
        nominal: Bound,
    ) -> Option<(usize, Output)> {
        let s = negated(&sum(from, to));
        let variable = self.variable(Place::Right { s }, current, nominal, false)?;
        let current = Output {
            plus: vec![(variable, 1)],
            ..Output::default()
        };
        Some((variable, current))
    }

    /// Lets the current of a source leave the node `input` instead of `ground`.
    pub fn mirrored(&mut self, current: &Output, input: Option<usize>, ground: Option<usize>) {
        for (i, sign) in &current.of {
            for (node, along) in sum(input, ground) {
                self.constants.push((node, *i, sign * along));
            }
        }
    }

    // ---- equations

    // ---- equations ------------------------------------------------------------------------------------------------------

    pub fn matrix<N: Number>(&self, at: &impl Fn(usize) -> N) -> Rows<N> {
        let mut rows: Rows<N> = vec![BTreeMap::new(); self.size];
        let mut add = |row: usize, column: usize, value: N| {
            let entry = rows[row].entry(column).or_insert_with(|| N::whole(0));
            *entry = entry.add(&value);
        };
        for (row, column, sign) in &self.constants {
            add(*row, *column, N::whole(*sign));
        }
        for (i, v) in self.variables.iter().enumerate() {
            let Place::Matrix { u, w } = &v.place else {
                continue;
            };
            for (row, a) in u {
                for (column, b) in w {
                    add(*row, *column, N::whole(a * b).mul(&at(i)));
                }
            }
        }
        for row in &mut rows {
            row.retain(|_, v| !v.is_zero());
        }
        rows
    }

    pub fn right<N: Number>(&self, at: &impl Fn(usize) -> N) -> Vec<N> {
        let mut out = vec![N::whole(0); self.size];
        for (i, v) in self.variables.iter().enumerate() {
            if let Place::Right { s } = &v.place {
                for (row, sign) in s {
                    out[*row] = out[*row].add(&N::whole(*sign).mul(&at(i)));
                }
            }
        }
        out
    }

    fn solved<N: Number>(&self, at: &impl Fn(usize) -> N) -> Result<(Vec<N>, bool), Unsolved> {
        let right = self.right(at).into_iter().map(|v| vec![v]).collect();
        let solution = solve(self.matrix(at), right)?;
        let x = solution.values.into_iter().flatten().collect();
        Ok((x, solution.negative))
    }

    /// The unknowns for one choice of values: exact, or enclosed where a number does not fit 128 bits.
    fn point(&self, at: &impl Fn(usize) -> Bound) -> Result<Vec<Bound>, Unsolved> {
        let mut system = LinearSystem::new(self.size, 1);
        let rows = self.matrix(at).into_iter().zip(self.right(at));
        for (terms, side) in rows {
            let terms = terms.into_iter().map(|(i, v)| Some((i, v.exact()?)));
            let exact = terms.collect::<Option<Vec<_>>>().zip(side.exact());
            let added = exact.map(|(terms, side)| system.equation(terms, [side]));
            if !matches!(added, Some(Ok(()))) {
                return Ok(self.solved(at)?.0);
            }
        }
        match system.solve() {
            Ok(sides) => Ok(sides.into_iter().flatten().map(Bound::Exact).collect()),
            Err(e) if matches!(e.kind(), LinearErrorKind::Overflow) => Ok(self.solved(at)?.0),
            Err(_) => Err(Unsolved::Singular),
        }
    }
    pub fn inverse<N: Number>(&self, at: &impl Fn(usize) -> N) -> Result<Vec<Vec<N>>, Unsolved> {
        let unit = |row: usize| {
            (0..self.size)
                .map(move |c| N::whole(i8::from(c == row)))
                .collect()
        };
        let solution = solve(self.matrix(at), (0..self.size).map(unit).collect())?;
        Ok(solution.values)
    }
}

fn dot<N: Number>(sum: &Sum, x: &[N]) -> N {
    sum.iter().fold(N::whole(0), |all, (i, sign)| {
        all.add(&N::whole(*sign).mul(&x[*i]))
    })
}

type Corner = BTreeSet<usize>;

/// A network that has one solution for every choice of its values.
pub struct Solver<'n> {
    network: &'n Network,
    /// For numbers without a pattern: what is zero here is zero for every choice.
    structure: Structure<'n>,
    /// Bounds over all values at once. `None` where the ranges are too wide for them.
    everywhere: Option<Everywhere<'n>>,
    nominal: Vec<Bound>,
    /// By the variables at their high end.
    corners: RefCell<BTreeMap<Corner, Rc<Vec<Bound>>>>,
}

/// Why a network has no operating point that could be stated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The equations have no solution or many, whatever the values are.
    Singular,
    /// They are singular for some of the values, or the ranges are too wide to exclude it.
    Range,
}

impl<'n> Solver<'n> {
    pub fn new(network: &'n Network) -> Result<Solver<'n>, Refused> {
        let structure = Structure::new(network).ok_or(Refused::Singular)?;
        let nominal = network
            .point(&|i| network.variables[i].nominal)
            .map_err(|_| Refused::Range)?;
        let solver = Solver {
            network,
            structure,
            everywhere: Everywhere::new(network),
            nominal,
            corners: RefCell::default(),
        };
        if solver.everywhere.is_none() {
            solver.regular_at_corners()?;
        }
        Ok(solver)
    }

    /// The determinant is linear in each value, so its extremes are at corners: one sign there is one sign everywhere.
    fn regular_at_corners(&self) -> Result<(), Refused> {
        let variables = self.network.variables.iter().enumerate();
        let all: Vec<usize> = variables
            .filter(|(_, v)| matches!(v.place, Place::Matrix { .. }) && v.lo != v.hi)
            .map(|(i, _)| i)
            .collect();
        if all.len() > TRIED {
            return Err(Refused::Range);
        }
        let mut sign = None;
        for high in subsets(&all) {
            let at = |i: usize| self.end(i, high.contains(&i));
            let (_, negative) = self.network.solved(&at).map_err(|_| Refused::Range)?;
            if *sign.get_or_insert(negative) != negative {
                return Err(Refused::Range);
            }
        }
        Ok(())
    }

    fn end(&self, variable: usize, high: bool) -> Bound {
        let v = &self.network.variables[variable];
        if high { v.hi } else { v.lo }
    }

    /// Whether a current into the node would change `out`.
    pub fn depends_on(&self, out: &Output, node: usize) -> bool {
        !self.structure.moves(&out.of, &vec![(node, 1)]).is_zero()
    }

    /// The variables that have an influence, with the direction where it is the same for all values.
    fn influences(&self, out: &Output) -> Vec<(usize, Option<bool>)> {
        let variables = self.network.variables.iter().enumerate();
        let relevant = variables
            .filter(|(i, v)| v.lo != v.hi && !self.structure.derivative(self.network, out, *i).is_zero());
        let direction = |i: usize| {
            let slope = self.everywhere.as_ref()?.derivative(self.network, out, i);
            if slope.lo() >= 0.0 {
                Some(true)
            } else if slope.hi() <= 0.0 {
                Some(false)
            } else {
                None
            }
        };
        relevant.map(|(i, _)| (i, direction(i))).collect()
    }

    fn at_corner(&self, high: &Corner) -> Option<Rc<Vec<Bound>>> {
        if let Some(x) = self.corners.borrow().get(high) {
            return Some(Rc::clone(x));
        }
        let x = self.network.point(&|i| self.end(i, high.contains(&i))).ok()?;
        let x = Rc::new(x);
        self.corners.borrow_mut().insert(high.clone(), Rc::clone(&x));
        Some(x)
    }

    fn value(out: &Output, x: &[Bound], at: impl Fn(usize) -> Bound) -> Bound {
        let of = dot(&out.of, x);
        let of = out.times.map_or(of, |t| at(t).mul(&of));
        out.plus
            .iter()
            .fold(of, |all, (v, sign)| all.add(&Bound::whole(*sign).mul(&at(*v))))
    }

    fn value_at(&self, out: &Output, high: &Corner) -> Option<Bound> {
        let x = self.at_corner(high)?;
        Some(Self::value(out, &x, |i| self.end(i, high.contains(&i))))
    }

    /// The end of what a variable stands for.
    fn ends(&self, influences: &[(usize, Option<bool>)], high: &Corner) -> BTreeMap<usize, End> {
        let end = |i: usize| match high.contains(&i) != self.network.variables[i].inverted {
            true => End::High,
            false => End::Low,
        };
        influences.iter().map(|(i, _)| (*i, end(*i))).collect()
    }

    /// The corners among which the greatest number is, or the least one. `None` if they are too many.
    fn candidates(influences: &[(usize, Option<bool>)], greatest: bool) -> Option<Vec<Corner>> {
        let open = influences.iter().filter(|(_, d)| d.is_none());
        let open: Vec<usize> = open.map(|(i, _)| *i).collect();
        if open.len() > TRIED {
            return None;
        }
        let fixed = influences.iter().filter(|(_, d)| *d == Some(greatest));
        let fixed: Corner = fixed.map(|(i, _)| *i).collect();
        let with = |tried: Corner| fixed.union(&tried).copied().collect();
        Some(subsets(&open).into_iter().map(with).collect())
    }

    fn extreme(&self, out: &Output, influences: &[(usize, Option<bool>)], greatest: bool) -> Option<Extreme> {
        let mut best: Option<(Bound, Corner)> = None;
        for corner in Self::candidates(influences, greatest)? {
            let value = self.value_at(out, &corner)?;
            let better = best.as_ref().is_none_or(|(b, _)| {
                let (new, old) = (Limits::point(value), Limits::point(*b));
                if greatest {
                    old.all_lt(&new)
                } else {
                    new.all_lt(&old)
                }
            });
            if better {
                best = Some((value, corner));
            }
        }
        let (value, corner) = best?;
        Some(Extreme {
            value,
            ends: self.ends(influences, &corner),
        })
    }

    pub fn nominal(&self, out: &Output) -> Bound {
        Self::value(out, &self.nominal, |i| self.network.variables[i].nominal)
    }

    /// The range of `out` over all values. `None` if there are too many combinations to try and no bound.
    pub fn range(&self, out: &Output) -> Option<Range> {
        let nominal = self.nominal(out);
        let influences = self.influences(out);
        let low = self.extreme(out, &influences, false);
        let high = self.extreme(out, &influences, true);
        if let (Some(low), Some(high)) = (low, high) {
            return Some(Range {
                nominal,
                limits: Limits::between(Some(low.value), Some(high.value)),
                reached: Some([low, high]),
            });
        }
        Some(Range {
            nominal,
            limits: self.everywhere.as_ref()?.output(out).into(),
            reached: None,
        })
    }

    /// The power in a resistor. It is no quotient of the kind above: seen from the resistor the rest is a source `e`
    /// behind a resistance `r0`, and `r * (e / (r0 + r))^2` is greatest at `r = r0`, which may lie within the range.
    pub fn power(&self, resistor: &Resistor) -> Option<Range> {
        let own = resistor.variable;
        let nominal_current = self.nominal(&resistor.current);
        let v = &self.network.variables[own];
        let nominal_r = if v.inverted {
            Bound::ONE.div(&v.nominal)
        } else {
            v.nominal
        };
        let nominal = nominal_current.powi(2).mul(&nominal_r);
        let influences = self.influences(&resistor.current);
        self.exact_power(resistor, &influences)
            .map(|[low, high]| Range {
                nominal,
                limits: Limits::between(Some(low.value), Some(high.value)),
                reached: Some([low, high]),
            })
            .or_else(|| {
                let current = self.range(&resistor.current)?.limits;
                Some(Range {
                    nominal,
                    limits: current.powi(2).mul(&resistor.resistance),
                    reached: None,
                })
            })
    }

    fn exact_power(&self, resistor: &Resistor, influences: &[(usize, Option<bool>)]) -> Option<[Extreme; 2]> {
        let own = resistor.variable;
        let others: Vec<_> = influences.iter().copied().filter(|(i, _)| *i != own).collect();
        let (least, greatest) = (resistor.resistance.lower()?, resistor.resistance.upper()?);
        let inverted = self.network.variables[own].inverted;
        let mut all = influences.to_vec();
        if least != greatest && !influences.iter().any(|(i, _)| *i == own) {
            all.push((own, None));
        }
        let mut points: Vec<Extreme> = Vec::new();
        let mut signs = BTreeSet::new();
        for most in [false, true] {
            for corner in Self::candidates(&others, most)? {
                let mut at = |high: bool| {
                    let mut corner = corner.clone();
                    if high != inverted {
                        corner.insert(own);
                    }
                    let current = self.value_at(&resistor.current, &corner)?;
                    signs.insert(current.exact()?.signum());
                    let r = if high { greatest } else { least };
                    points.push(Extreme {
                        value: current.powi(2).mul(&r),
                        ends: self.ends(&all, &corner),
                    });
                    Some((current.exact()?, r.exact()?))
                };
                let (i0, r0) = at(false)?;
                let (i1, r1) = at(true)?;
                if let Some(value) = matched((i0, r0), (i1, r1))?
                    && let Some(mut ends) = points.last().map(|p| p.ends.clone())
                {
                    ends.insert(own, End::Between);
                    points.push(Extreme { value, ends });
                }
            }
        }
        let order = |a: &&Extreme, b: &&Extreme| match (a.value.exact(), b.value.exact()) {
            (Some(a), Some(b)) => a.cmp(&b),
            _ => std::cmp::Ordering::Equal,
        };
        let high = points.iter().max_by(order)?.clone();
        let low = if signs.contains(&0) || signs.len() > 1 {
            // The current passes through zero somewhere between the corners.
            Extreme {
                value: Bound::ZERO,
                ends: BTreeMap::new(),
            }
        } else {
            points.iter().min_by(order)?.clone()
        };
        points.iter().all(|p| p.value.is_exact()).then_some([low, high])
    }
}

/// From the currents at two resistances: the most power that a resistance between them takes. `None` outside if the
/// numbers do not fit, inside if the most power is at one of the two.
#[expect(
    clippy::option_option,
    reason = "not computable and not there are two answers"
)]
fn matched((i0, r0): (Rational, Rational), (i1, r1): (Rational, Rational)) -> Option<Option<Bound>> {
    let less = i0.checked_sub(i1)?;
    if less.is_zero() {
        return Some(None);
    }
    let inner = i1
        .checked_mul(r1)?
        .checked_sub(i0.checked_mul(r0)?)?
        .checked_div(less)?;
    if inner <= r0 || inner >= r1 {
        return Some(None);
    }
    let e = i0.checked_mul(inner.checked_add(r0)?)?;
    let power = e
        .checked_mul(e)?
        .checked_div(inner.checked_mul(Rational::int(4))?)?;
    Some(Some(Bound::Exact(power)))
}

fn subsets(of: &[usize]) -> Vec<Corner> {
    (0..1_usize << of.len())
        .map(|bits| {
            let chosen = of.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1);
            chosen.map(|(_, v)| *v).collect()
        })
        .collect()
}
