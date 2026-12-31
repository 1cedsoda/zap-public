//! The cycle solver (spec section 8.4): the bounds that a circle of relations narrows towards.
//!
//! Every bound is a number that only falls: the upper bound of a field, and the negated lower one. A narrowing step then
//! reads `x <= a·y + b·z + .. + c` with factors that are never negative; such a step is a [`Line`]. If one line is
//! chosen for each bound and the lines feed back with a gain below one, their common solution is above every solution of
//! the relations, whichever lines were chosen. So each choice gives sound bounds, and choosing the least line at the
//! bounds reached (policy iteration) ends at the greatest fixpoint after finitely many choices. A choice whose feedback
//! has a gain of one or more, and that still narrows, drives its bounds past every number: the circle has no solution.
//!
//! A linear relation is its lines. Another one is enclosed by lines that hold for the values its fields have now
//! (McCormick's envelopes of a product, chord and tangent of a reciprocal); the caller asks again with the bounds found.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Bound, Limits, LinearErrorKind, LinearSystem, Rational};

use super::super::graph;
use super::quantity::Quantity;
use super::sym::{Cells, Frozen};
use super::value::{CellRef, Op, Sym};

/// Choices of lines before the bounds of the last one are taken.
const CHOICES: usize = 64;

/// A bound: `2·field` for the upper one, `2·field + 1` for the negated lower one.
type Side = usize;

/// `Σ factor·side + constant`, no factor negative.
#[derive(Clone, Debug)]
struct Line {
    terms: BTreeMap<Side, Rational>,
    constant: Rational,
}

impl Line {
    fn constant(constant: Rational) -> Line {
        Line {
            terms: BTreeMap::new(),
            constant,
        }
    }

    fn add(&self, other: &Line) -> Option<Line> {
        let mut out = self.clone();
        for (side, factor) in &other.terms {
            let slot = out.terms.entry(*side).or_insert(Rational::ZERO);
            *slot = slot.checked_add(*factor)?;
        }
        out.constant = out.constant.checked_add(other.constant)?;
        Some(out)
    }

    /// Times a factor that is not negative.
    fn scale(&self, by: Rational) -> Option<Line> {
        if by.is_zero() {
            return Some(Line::constant(Rational::ZERO));
        }
        let terms = self.terms.iter();
        Some(Line {
            terms: terms
                .map(|(side, f)| Some((*side, f.checked_mul(by)?)))
                .collect::<Option<_>>()?,
            constant: self.constant.checked_mul(by)?,
        })
    }

    fn at(&self, sides: &BTreeMap<Side, Rational>) -> Option<Rational> {
        self.terms.iter().try_fold(self.constant, |sum, (side, f)| {
            sum.checked_add(f.checked_mul(*sides.get(side)?)?)
        })
    }
}

/// An expression: what bounds it above, what bounds its negation above, and its values now. A missing line is no bound.
#[derive(Clone, Debug)]
struct Form {
    upper: Option<Line>,
    lower: Option<Line>,
    now: Limits,
}

/// The number at the outer end of a bound.
fn outer(bound: Option<Bound>, up: bool) -> Option<Rational> {
    match bound? {
        Bound::Exact(r) => Some(r),
        Bound::Approx(iv) => Rational::from_f64(if up { iv.hi() } else { iv.lo() }),
    }
}

fn high(l: &Limits) -> Option<Rational> {
    outer(l.upper(), true)
}

fn low(l: &Limits) -> Option<Rational> {
    outer(l.lower(), false)
}

fn sum(a: &Option<Line>, b: &Option<Line>) -> Option<Line> {
    a.as_ref()?.add(b.as_ref()?)
}

impl Form {
    fn constant(now: Limits) -> Form {
        Form {
            upper: high(&now).map(Line::constant),
            lower: low(&now).map(|r| Line::constant(-r)),
            now,
        }
    }

    fn is_constant(&self) -> bool {
        [&self.upper, &self.lower]
            .into_iter()
            .flatten()
            .all(|l| l.terms.is_empty())
    }

    fn cell(var: usize, now: Limits) -> Form {
        let line = |side| Line {
            terms: BTreeMap::from([(side, Rational::ONE)]),
            constant: Rational::ZERO,
        };
        Form {
            upper: high(&now).map(|_| line(2 * var)),
            lower: low(&now).map(|_| line(2 * var + 1)),
            now,
        }
    }

    fn neg(&self) -> Form {
        Form {
            upper: self.lower.clone(),
            lower: self.upper.clone(),
            now: self.now.neg(),
        }
    }

    fn add(&self, other: &Form) -> Form {
        Form {
            upper: sum(&self.upper, &other.upper),
            lower: sum(&self.lower, &other.lower),
            now: self.now.add(&other.now),
        }
    }

    fn sub(&self, other: &Form) -> Form {
        self.add(&other.neg())
    }

    /// Whether no value is negative, or none positive; `None` where both signs occur.
    fn sign(&self) -> Option<bool> {
        let zero = Limits::point(Bound::ZERO);
        if zero.all_le(&self.now) {
            Some(true)
        } else if self.now.all_le(&zero) {
            Some(false)
        } else {
            None
        }
    }

    /// `other` tells which of two equally good envelopes to take.
    fn mul(&self, by: &Form, other: bool) -> Form {
        let now = self.now.mul(&by.now);
        for (form, factor) in [(self, by), (by, self)] {
            if factor.is_constant()
                && let Some(r) = factor.now.point_value().and_then(|b| b.exact())
            {
                let scaled = |line: &Option<Line>| line.as_ref()?.scale(r.abs());
                let out = Form {
                    upper: scaled(&form.upper),
                    lower: scaled(&form.lower),
                    now: form.now.mul(&Limits::point(r.abs())),
                };
                return if r.signum() < 0 { out.neg() } else { out };
            }
        }
        let (Some(a), Some(b)) = (self.sign(), by.sign()) else {
            return Form::constant(now);
        };
        match (a, b) {
            (false, _) => return self.neg().mul(by, other).neg(),
            (_, false) => return self.mul(&by.neg(), other).neg(),
            _ => {}
        }
        for (form, factor) in [(self, by), (by, self)] {
            if factor.is_constant() {
                let scaled = |line: &Option<Line>, r: Option<Rational>| line.as_ref()?.scale(r?);
                return Form {
                    upper: scaled(&form.upper, high(&factor.now)),
                    lower: scaled(&form.lower, low(&factor.now)),
                    now,
                };
            }
        }
        let (a, b) = if other { (by, self) } else { (self, by) };
        // For `a`, `b` in a box without negative numbers: `ab <= A·b + b0·a - A·b0` and `ab >= a0·b + b0·a - a0·b0`, or
        // the latter with the upper corner.
        let envelope = |of_a: Option<Rational>, of_b: Option<Rational>, up: bool| {
            let (of_a, of_b) = (of_a?, of_b?);
            let line = |form: &Form| {
                if up {
                    form.upper.clone()
                } else {
                    form.lower.clone()
                }
            };
            let corner = of_a.checked_mul(of_b)?;
            let corner = Line::constant(if up { -corner } else { corner });
            line(b)?.scale(of_a)?.add(&line(a)?.scale(of_b)?)?.add(&corner)
        };
        let corner = |upper: bool| {
            let end = if upper { high } else { low };
            envelope(end(&a.now), end(&b.now), false)
        };
        Form {
            upper: envelope(high(&a.now), low(&b.now), true),
            lower: if other {
                corner(true).or_else(|| corner(false))
            } else {
                corner(false)
            },
            now,
        }
    }

    /// `1 / self`; `None` where it may be zero.
    fn recip(&self) -> Option<Form> {
        let one = Limits::point(Bound::ONE);
        if self.now.contains(Bound::ZERO) {
            return None;
        }
        if !self.sign()? {
            return Some(self.neg().recip()?.neg());
        }
        let now = one.div(&self.now);
        if self.is_constant() {
            return Some(Form::constant(now));
        }
        let mut out = Form::constant(now);
        if let (Some(lo), Some(hi)) = (low(&self.now), high(&self.now)) {
            // The chord above, the tangent at the upper end below.
            let above = || {
                let slope = lo.checked_mul(hi)?.checked_recip()?;
                let at = Line::constant(lo.checked_add(hi)?.checked_mul(slope)?);
                self.lower.as_ref()?.scale(slope)?.add(&at)
            };
            let below = || {
                let slope = hi.checked_mul(hi)?.checked_recip()?;
                let at = Line::constant(-hi.checked_recip()?.checked_mul(Rational::int(2))?);
                self.upper.as_ref()?.scale(slope)?.add(&at)
            };
            out.upper = above().or(out.upper);
            out.lower = below().or(out.lower);
        }
        Some(out)
    }

    fn div(&self, by: &Form, other: bool) -> Form {
        by.recip()
            .map_or_else(|| Form::constant(Limits::ENTIRE), |r| self.mul(&r, other))
    }
}

/// The fields as one relation sees them.
pub struct Sight<'r> {
    pub cells: &'r dyn Cells,
    /// The number of a field.
    pub var: &'r dyn Fn(CellRef) -> Option<usize>,
    /// Which of two equally good envelopes to take.
    other: bool,
}

impl<'r> Sight<'r> {
    pub fn new(cells: &'r dyn Cells, var: &'r dyn Fn(CellRef) -> Option<usize>) -> Sight<'r> {
        Sight {
            cells,
            var,
            other: false,
        }
    }

    fn form(&self, of: &Sym) -> Form {
        let now = || of.eval(self.cells).hull();
        match of {
            Sym::Cell(cell, _) => match (self.var)(*cell) {
                Some(var) => Form::cell(var, now()),
                None => Form::constant(now()),
            },
            Sym::Neg(a) => self.form(a).neg(),
            Sym::Op(op, a, b) => {
                let (a, b) = (self.form(a), self.form(b));
                match op {
                    Op::Add => a.add(&b),
                    Op::Sub => a.sub(&b),
                    Op::Mul => a.mul(&b, self.other),
                    Op::Div => a.div(&b, self.other),
                    Op::Min => self.least(&a, &b),
                    Op::Max => self.least(&a.neg(), &b.neg()).neg(),
                    Op::Range | Op::Union => Form::constant(now()),
                }
            }
            Sym::Pow(a, 1) => self.form(a),
            Sym::Pow(a, -1) => self
                .form(a)
                .recip()
                .unwrap_or_else(|| Form::constant(Limits::ENTIRE)),
            Sym::Pow(a, 2) => {
                let a = self.form(a);
                if a.sign().is_some() {
                    a.mul(&a, self.other)
                } else {
                    Form::constant(now())
                }
            }
            Sym::If(c, a, b) => match c.eval(&Frozen(self.cells)) {
                Some(true) => self.form(a),
                Some(false) => self.form(b),
                None => Form::constant(now()),
            },
            _ => Form::constant(now()),
        }
    }

    fn least(&self, a: &Form, b: &Form) -> Form {
        if a.now.all_le(&b.now) {
            return a.clone();
        }
        if b.now.all_le(&a.now) {
            return b.clone();
        }
        let now = a.now.min(&b.now);
        Form {
            upper: if self.other {
                b.upper.clone()
            } else {
                a.upper.clone()
            },
            ..Form::constant(now)
        }
    }

    /// As [`Sym::narrow`], for all values of the fields at once.
    fn narrow(&self, of: &Sym, want: &Form, out: &mut dyn FnMut(usize, Form)) {
        match of {
            Sym::Cell(cell, _) => {
                if let Some(var) = (self.var)(*cell) {
                    out(var, want.clone());
                }
            }
            Sym::Neg(a) => self.narrow(a, &want.neg(), out),
            Sym::Op(op, a, b) => {
                let (x, y) = (self.form(a), self.form(b));
                let (for_a, for_b) = match op {
                    Op::Add => (want.sub(&y), want.sub(&x)),
                    Op::Sub => (want.add(&y), x.sub(want)),
                    Op::Mul => (want.div(&y, self.other), want.div(&x, self.other)),
                    Op::Div => (want.mul(&y, self.other), x.div(want, self.other)),
                    Op::Min | Op::Max | Op::Range | Op::Union => return,
                };
                if !a.is_const() {
                    self.narrow(a, &for_a, out);
                }
                if !b.is_const() {
                    self.narrow(b, &for_b, out);
                }
            }
            Sym::Pow(a, 1) => self.narrow(a, want, out),
            Sym::Pow(a, -1) => {
                if let Some(want) = want.recip() {
                    self.narrow(a, &want, out);
                }
            }
            Sym::If(c, a, b) => match c.eval(&Frozen(self.cells)) {
                Some(true) => self.narrow(a, want, out),
                Some(false) => self.narrow(b, want, out),
                None => {}
            },
            _ => {}
        }
    }
}

/// The lines of a circle.
#[derive(Debug, Default)]
pub struct Circle {
    /// By side, with the relation a line comes from.
    lines: BTreeMap<Side, Vec<(Line, usize)>>,
    sides: BTreeMap<Side, Rational>,
}

/// What the circle narrows a field to, and the relation that does.
#[derive(Debug, PartialEq, Eq)]
pub struct Narrowed {
    pub var: usize,
    pub by: usize,
    pub to: Limits,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Sound bounds, tighter than those before; nothing if there is nothing to gain.
    Bounds(Vec<Narrowed>),
    /// The relation drives a bound of the field past every number.
    Endless { var: usize, by: usize },
}

impl Circle {
    pub fn field(&mut self, var: usize, now: &Quantity) {
        let hull = now.hull();
        self.sides.extend(high(&hull).map(|r| (2 * var, r)));
        self.sides.extend(low(&hull).map(|r| (2 * var + 1, -r)));
    }

    /// Adds the relation `left = right`, or `left in right`.
    pub fn relation(&mut self, by: usize, left: &Sym, right: &Sym, both: bool, sight: &mut Sight<'_>) {
        for other in [false, true] {
            sight.other = other;
            let mut found: Vec<(usize, Form)> = Vec::new();
            let mut out = |var, form| found.push((var, form));
            sight.narrow(left, &sight.form(right), &mut out);
            if both {
                sight.narrow(right, &sight.form(left), &mut out);
            }
            for (var, form) in found {
                for (side, line) in [(2 * var, form.upper), (2 * var + 1, form.lower)] {
                    self.lines.entry(side).or_default().extend(line.map(|l| (l, by)));
                }
            }
        }
    }

    pub fn solve(&self) -> Answer {
        let mut sides = self.sides.clone();
        let mut policy: BTreeMap<Side, (&Line, usize)> = BTreeMap::new();
        for _ in 0..CHOICES {
            let mut chosen = Vec::new();
            for (side, lines) in &self.lines {
                let mut least = sides.get(side).copied();
                let mut choice = None;
                for (line, by) in lines {
                    let Some(value) = line.at(&sides) else { continue };
                    if least.is_none_or(|l| value < l) {
                        least = Some(value);
                        choice = Some((line, *by));
                    }
                }
                chosen.extend(choice.map(|c| (*side, c)));
            }
            if chosen.is_empty() {
                break;
            }
            policy.extend(chosen);
            match self.follow(&policy) {
                Ok(found) => sides = found,
                Err(Some(side)) => {
                    let by = policy.get(&side).map_or(0, |(_, by)| *by);
                    return Answer::Endless { var: side / 2, by };
                }
                // The bounds of the choice before are sound.
                Err(None) => break,
            }
        }
        let better = sides
            .iter()
            .filter(|(side, value)| self.sides.get(side) != Some(value))
            .filter_map(|(side, value)| {
                let to = if side % 2 == 0 {
                    Limits::at_most(*value)
                } else {
                    Limits::at_least(-*value)
                };
                let (_, by) = policy.get(side)?;
                Some(Narrowed {
                    var: side / 2,
                    by: *by,
                    to,
                })
            });
        Answer::Bounds(better.collect())
    }

    /// The solution of the chosen lines. Without one: a side they drive past every number, or nothing where a number does
    /// not fit.
    fn follow(
        &self,
        policy: &BTreeMap<Side, (&Line, usize)>,
    ) -> Result<BTreeMap<Side, Rational>, Option<Side>> {
        let mut out = self.sides.clone();
        let order: Vec<Side> = policy.keys().copied().collect();
        let place: BTreeMap<Side, usize> = order.iter().enumerate().map(|(i, s)| (*s, i)).collect();
        let reads = policy.values().map(|(line, _)| {
            let known = line.terms.keys().filter_map(|s| place.get(s).copied());
            known.collect::<Vec<usize>>()
        });
        let reads: Vec<Vec<usize>> = reads.collect();
        for group in graph::components(&reads) {
            let inside: BTreeSet<Side> = group.iter().map(|i| order[*i]).collect();
            if let [one] = group.as_slice()
                && !reads[*one].contains(one)
            {
                let side = order[*one];
                let value = policy
                    .get(&side)
                    .and_then(|(line, _)| line.at(&out))
                    .ok_or(None)?;
                out.insert(side, value);
                continue;
            }
            // `(1 - A)·x = b`, and `(1 - A)·t = 1`: a positive `t` proves that the gain of `A` is below one.
            let mut system = LinearSystem::new(group.len(), 2);
            for (row, side) in inside.iter().enumerate() {
                let Some((line, _)) = policy.get(side) else {
                    continue;
                };
                let mut constant = line.constant;
                let mut terms = vec![(row, Rational::ONE)];
                for (read, factor) in &line.terms {
                    match inside.iter().position(|s| s == read) {
                        Some(column) => terms.push((column, -*factor)),
                        None => {
                            let value = out.get(read).and_then(|v| v.checked_mul(*factor));
                            constant = value.and_then(|v| constant.checked_add(v)).ok_or(None)?;
                        }
                    }
                }
                system
                    .equation(terms, [constant, Rational::ONE])
                    .map_err(|_| None)?;
            }
            let endless = inside.first().copied();
            let solved = match system.solve() {
                Ok(solved) => solved,
                Err(e) if matches!(e.kind(), LinearErrorKind::Overflow) => return Err(None),
                Err(_) => return Err(endless),
            };
            let [values, test] = solved.as_slice() else {
                return Err(None);
            };
            if test.iter().any(|t| t.signum() <= 0) {
                return Err(endless);
            }
            out.extend(inside.iter().copied().zip(values.iter().copied()));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
