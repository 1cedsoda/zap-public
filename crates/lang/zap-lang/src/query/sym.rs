//! Quantities and conditions over fields: building them (constants fold), and their value for given fields.

use std::sync::Arc;

use zap_base::num::{Bound, Limits};

use super::quantity::Quantity;
use super::value::{CellRef, Cond, Extreme, Function, MeaningRef, Op, Phase, Query, Refs, Sym, Test, Value};

/// The fields as they are at some moment.
pub trait Cells {
    fn get(&self, cell: CellRef) -> Quantity;

    /// What `.min`, `.max` and `.nominal` read, `None` while the rest has not settled.
    fn frozen(&self, cell: CellRef) -> Option<Quantity>;

    fn len(&self, _query: &Query) -> Option<usize> {
        None
    }

    fn is(&self, _subject: &Value, _meanings: &[MeaningRef]) -> Option<bool> {
        None
    }
}

/// Phase 1: only the known values of parameters.
pub(super) struct Known;

impl Cells for Known {
    fn get(&self, _: CellRef) -> Quantity {
        Quantity::ENTIRE
    }
    fn frozen(&self, _: CellRef) -> Option<Quantity> {
        None
    }
}

/// A view in which every field is read as a constant.
pub(super) struct Frozen<'a>(pub &'a dyn Cells);

impl Cells for Frozen<'_> {
    fn get(&self, cell: CellRef) -> Quantity {
        self.0.frozen(cell).unwrap_or(Quantity::ENTIRE)
    }
    fn frozen(&self, cell: CellRef) -> Option<Quantity> {
        self.0.frozen(cell)
    }
    fn len(&self, query: &Query) -> Option<usize> {
        self.0.len(query)
    }
    fn is(&self, subject: &Value, meanings: &[MeaningRef]) -> Option<bool> {
        self.0.is(subject, meanings)
    }
}

pub fn apply(function: Function, q: &Quantity) -> Quantity {
    let whole = |round: fn(f64) -> f64, q: &Quantity| {
        q.map(|l| {
            let end = |b: Option<Bound>| b.map(|b| Bound::Exact(whole_part(&b, round)));
            Limits::between(end(l.lower()), end(l.upper()))
        })
    };
    match function {
        Function::Abs => q.map(Limits::abs),
        Function::Sqrt => q.map(Limits::sqrt),
        Function::Exp => q.map(Limits::exp),
        Function::Log10 => q.map(Limits::log10),
        Function::Sin => q.map(|l| wave(l, 0.0)),
        Function::Cos => q.map(|l| wave(l, 90.0)),
        Function::Floor => whole(f64::floor, q),
        Function::Ceil => whole(f64::ceil, q),
        Function::Round => whole(f64::round, q),
    }
}

/// Rounds a bound to a whole number, exactly where the bound is exact.
fn whole_part(b: &Bound, round: fn(f64) -> f64) -> zap_base::num::Rational {
    use zap_base::num::Rational;
    let Some(r) = b.exact() else {
        return Rational::from_f64(round(b.to_f64())).unwrap_or(Rational::ZERO);
    };
    let (n, d) = (r.numerator(), r.denominator());
    let floor = n.div_euclid(d);
    let rest = n.rem_euclid(d);
    // The three functions differ in how they treat a half and a tenth.
    let up = round(0.1) > 0.5 || (round(0.5) > 0.5 && rest.checked_mul(2).is_some_and(|twice| twice >= d));
    let whole = if rest > 0 && up { floor + 1 } else { floor };
    Rational::new(whole, 1).unwrap_or(Rational::ZERO)
}

/// Sine of an angle in degrees, moved by `shift`.
fn wave(l: &Limits, shift: f64) -> Limits {
    let quarter = Limits::point(Bound::from(90));
    let at = |b: Bound| {
        let turns = Limits::point(b)
            .add(&Limits::point(Bound::from(shift as i64)))
            .div(&quarter);
        turns.point_value()
    };
    let one = Limits::new(Bound::from(-1), Bound::ONE);
    let (Some(lo), Some(hi)) = (l.lower().and_then(at), l.upper().and_then(at)) else {
        return one;
    };
    let value = |quarters: &Bound| -> Limits {
        if let Some(r) = quarters.exact().filter(|r| r.is_whole()) {
            let value = match r.numerator().rem_euclid(4) {
                1 => 1,
                3 => -1,
                _ => 0,
            };
            return Limits::point(Bound::from(value));
        }
        let x = zap_base::num::math::sin(quarters.to_f64() * core::f64::consts::FRAC_PI_2);
        let margin = 1e-15;
        Limits::from(zap_base::num::Interval::new(x - margin, x + margin)).intersect(&one)
    };
    // Between the ends lie the extremes at odd quarters.
    let (first, last) = (lo.to_f64().ceil(), hi.to_f64().floor());
    if last - first > 8.0 {
        return one;
    }
    let mut out = value(&lo).hull(&value(&hi));
    let mut quarter = first;
    while quarter <= last {
        out = out.hull(&value(&Bound::Exact(
            zap_base::num::Rational::from_f64(quarter).unwrap_or(zap_base::num::Rational::ZERO),
        )));
        quarter += 1.0;
    }
    out
}

pub fn combine(op: Op, a: &Quantity, b: &Quantity) -> Quantity {
    match op {
        Op::Add => a.add(b),
        Op::Sub => a.sub(b),
        Op::Mul => a.mul(b),
        Op::Div => a.div(b),
        Op::Min => a.min(b),
        Op::Max => a.max(b),
        // An end that is open yet leaves the range open.
        Op::Range => match (a.single(), b.single()) {
            (Some(lo), Some(hi)) => Limits::new(lo, hi).into(),
            _ => Quantity::ENTIRE,
        },
        Op::Union => a.union(b),
    }
}

pub fn extreme(which: Extreme, q: &Quantity) -> Option<Quantity> {
    match which {
        Extreme::Min => q.hull().lower().map(Quantity::point),
        Extreme::Max => q.hull().upper().map(Quantity::point),
        Extreme::Nominal => q.nominal.map(Quantity::point),
        Extreme::Tolerance => q.tol(),
    }
}

fn fold(sym: Sym) -> Sym {
    match sym.known() {
        Some(q) if sym.is_const() => Sym::Const(q),
        _ => sym,
    }
}

impl Sym {
    pub fn op(op: Op, a: Sym, b: Sym) -> Sym {
        fold(Sym::Op(op, Arc::new(a), Arc::new(b)))
    }

    pub fn negate(a: Sym) -> Sym {
        fold(Sym::Neg(Arc::new(a)))
    }

    pub fn pow(a: Sym, n: i32) -> Sym {
        fold(Sym::Pow(Arc::new(a), n))
    }

    pub fn function(f: Function, a: Sym) -> Sym {
        fold(Sym::Function(f, Arc::new(a)))
    }

    pub fn is_const(&self) -> bool {
        match self {
            Sym::Const(_) => true,
            Sym::Cell(..) | Sym::Len(_) | Sym::Kernel(_) | Sym::Later(_) | Sym::If(..) => false,
            Sym::Op(_, a, b) => a.is_const() && b.is_const(),
            Sym::Neg(a)
            | Sym::Pow(a, _)
            | Sym::Function(_, a)
            | Sym::AtLeast(a)
            | Sym::AtMost(a)
            | Sym::Extreme(_, a) => a.is_const(),
            Sym::Tolerance { nominal, plus, minus } => {
                nominal.is_const() && plus.0.is_const() && minus.0.is_const()
            }
        }
    }

    /// The phase-1 value: every field it reads is a parameter with a known value.
    pub fn known(&self) -> Option<Quantity> {
        self.known_with(&Known)
    }

    /// The phase-1 value, with the numbers of elements that `cells` knows.
    pub fn known_with(&self, cells: &dyn Cells) -> Option<Quantity> {
        let mut counted = true;
        self.queries(&mut |q| counted &= cells.len(q).is_some());
        let mut known = true;
        self.cells(&mut |_, k, _| known &= k);
        (known && self.later().is_none() && counted).then(|| self.eval_known(cells))
    }

    fn eval_known(&self, cells: &dyn Cells) -> Quantity {
        let of = |s: &Sym| s.eval_known(cells);
        match self {
            Sym::Cell(_, Some(q)) => (**q).clone(),
            Sym::Op(op, a, b) => combine(*op, &of(a), &of(b)),
            Sym::Neg(a) => of(a).neg(),
            Sym::Pow(a, n) => of(a).powi(*n),
            Sym::Function(f, a) => apply(*f, &of(a)),
            Sym::AtLeast(a) => of(a).at_least(),
            Sym::AtMost(a) => of(a).at_most(),
            Sym::Tolerance { nominal, plus, minus } => of(nominal)
                .tolerance((&of(&plus.0), plus.1), (&of(&minus.0), minus.1))
                .unwrap_or(Quantity::ENTIRE),
            Sym::Extreme(which, a) => extreme(*which, &of(a)).unwrap_or(Quantity::ENTIRE),
            Sym::If(c, a, b) => match c.known_with(cells) {
                Some(true) => of(a),
                Some(false) => of(b),
                None => of(a).union(&of(b)),
            },
            _ => self.eval(cells),
        }
    }

    /// Calls `f` for every field read: whether it has a phase-1 value, and whether it is read as a constant.
    pub fn cells(&self, f: &mut dyn FnMut(CellRef, bool, bool)) {
        self.visit(false, f);
    }

    fn visit(&self, frozen: bool, f: &mut dyn FnMut(CellRef, bool, bool)) {
        match self {
            Sym::Const(_) | Sym::Len(_) | Sym::Later(_) => {}
            Sym::Kernel(call) => call.cells(f),
            Sym::Cell(cell, known) => f(*cell, known.is_some(), frozen),
            Sym::Op(_, a, b) => {
                a.visit(frozen, f);
                b.visit(frozen, f);
            }
            Sym::Neg(a) | Sym::Pow(a, _) | Sym::Function(_, a) | Sym::AtLeast(a) | Sym::AtMost(a) => {
                a.visit(frozen, f);
            }
            Sym::Extreme(_, a) => a.visit(true, f),
            Sym::Tolerance { nominal, plus, minus } => {
                [nominal, &plus.0, &minus.0]
                    .into_iter()
                    .for_each(|s| s.visit(frozen, f));
            }
            Sym::If(c, a, b) => {
                c.visit(true, f);
                a.visit(frozen, f);
                b.visit(frozen, f);
            }
        }
    }

    /// The first part that is known only in a later phase.
    pub fn later(&self) -> Option<Phase> {
        self.waits(true)
    }

    /// The first part of a later phase that nothing says how to compute. A call of the kernel does, and stays in
    /// the expression.
    pub fn lost(&self) -> Option<Phase> {
        self.waits(false)
    }

    fn waits(&self, kernel: bool) -> Option<Phase> {
        match self {
            Sym::Kernel(_) => kernel.then_some(Phase::Geometry),
            Sym::Later(phase) => Some(*phase),
            Sym::Const(_) | Sym::Cell(..) | Sym::Len(_) => None,
            Sym::Op(_, a, b) => a.waits(kernel).or_else(|| b.waits(kernel)),
            Sym::Neg(a)
            | Sym::Pow(a, _)
            | Sym::Function(_, a)
            | Sym::AtLeast(a)
            | Sym::AtMost(a)
            | Sym::Extreme(_, a) => a.waits(kernel),
            Sym::Tolerance { nominal, plus, minus } => nominal
                .waits(kernel)
                .or_else(|| plus.0.waits(kernel))
                .or_else(|| minus.0.waits(kernel)),
            Sym::If(c, a, b) => c
                .waits(kernel)
                .or_else(|| a.waits(kernel))
                .or_else(|| b.waits(kernel)),
        }
    }

    /// Whether it counts the elements of a query, which only a selection can.
    pub fn has_query(&self) -> bool {
        let mut found = false;
        self.queries(&mut |_| found = true);
        found
    }

    /// Calls `f` for every query whose elements it counts.
    pub fn queries(&self, f: &mut dyn FnMut(&Query)) {
        match self {
            Sym::Len(q) => f(q),
            Sym::Const(_) | Sym::Cell(..) | Sym::Kernel(_) | Sym::Later(_) => {}
            Sym::Op(_, a, b) => {
                a.queries(f);
                b.queries(f);
            }
            Sym::Neg(a)
            | Sym::Pow(a, _)
            | Sym::Function(_, a)
            | Sym::AtLeast(a)
            | Sym::AtMost(a)
            | Sym::Extreme(_, a) => a.queries(f),
            Sym::Tolerance { nominal, plus, minus } => {
                [nominal, &plus.0, &minus.0]
                    .into_iter()
                    .for_each(|s| s.queries(f));
            }
            Sym::If(c, a, b) => {
                c.queries(f);
                a.queries(f);
                b.queries(f);
            }
        }
    }

    pub fn eval(&self, cells: &dyn Cells) -> Quantity {
        match self {
            Sym::Const(q) => q.clone(),
            Sym::Cell(cell, _) => cells.get(*cell),
            Sym::Op(op, a, b) => combine(*op, &a.eval(cells), &b.eval(cells)),
            Sym::Neg(a) => a.eval(cells).neg(),
            Sym::Pow(a, n) => a.eval(cells).powi(*n),
            Sym::Function(f, a) => apply(*f, &a.eval(cells)),
            Sym::AtLeast(a) => a.eval(cells).at_least(),
            Sym::AtMost(a) => a.eval(cells).at_most(),
            Sym::Tolerance { nominal, plus, minus } => nominal
                .eval(cells)
                .tolerance((&plus.0.eval(cells), plus.1), (&minus.0.eval(cells), minus.1))
                .unwrap_or(Quantity::ENTIRE),
            Sym::Extreme(which, a) => extreme(*which, &a.eval(&Frozen(cells))).unwrap_or(Quantity::ENTIRE),
            Sym::If(c, a, b) => match c.eval(&Frozen(cells)) {
                Some(true) => a.eval(cells),
                Some(false) => b.eval(cells),
                None => a.eval(cells).union(&b.eval(cells)),
            },
            Sym::Len(q) => cells.len(q).map_or(Quantity::ENTIRE, |n| {
                Quantity::point(Bound::from(i64::try_from(n).unwrap_or(i64::MAX)))
            }),
            Sym::Kernel(_) | Sym::Later(_) => Quantity::ENTIRE,
        }
    }

    /// Narrows the fields it reads to those values for which it can still be in `want` (spec 8.3). `now` is its value.
    pub fn narrow(&self, want: &Quantity, cells: &dyn Cells, out: &mut dyn FnMut(CellRef, Quantity)) {
        // A value that is only typical bounds nothing, but its nominal reaches the field.
        let is_typical = matches!(self, Sym::Cell(..)) && !want.is_unstated();
        if want.is_empty() || (want.is_entire() && !is_typical) {
            return;
        }
        match self {
            Sym::Cell(cell, _) => out(*cell, want.clone()),
            Sym::Neg(a) => a.narrow(&want.neg(), cells, out),
            Sym::Op(op, a, b) => {
                let (x, y) = (a.eval(cells), b.eval(cells));
                let (for_a, for_b) = match op {
                    Op::Add => (want.sub(&y), want.sub(&x)),
                    Op::Sub => (want.add(&y), x.sub(want)),
                    Op::Mul => (inverse(want, &y), inverse(want, &x)),
                    // `a = want * b`; `b = a / want`.
                    Op::Div => (want.mul(&y), inverse(&x, want)),
                    Op::Min => (above(want, &y), above(want, &x)),
                    Op::Max => (below(want, &y), below(want, &x)),
                    Op::Range | Op::Union => return,
                };
                if !a.is_const() {
                    a.narrow(&for_a.with_nominal(None), cells, out);
                }
                if !b.is_const() {
                    b.narrow(&for_b.with_nominal(None), cells, out);
                }
            }
            Sym::Pow(a, n) => {
                if *n == 1 {
                    a.narrow(want, cells, out);
                } else if *n == -1 {
                    a.narrow(
                        &Quantity::point(Bound::ONE).div(want).with_nominal(None),
                        cells,
                        out,
                    );
                } else if *n == 2 {
                    let root = want.hull().intersect(&Limits::at_least(Bound::ZERO)).sqrt();
                    a.narrow(&root.neg().hull(&root).into(), cells, out);
                }
            }
            Sym::Function(Function::Abs, a) => {
                let want = want.hull().intersect(&Limits::at_least(Bound::ZERO));
                a.narrow(&want.neg().hull(&want).into(), cells, out);
            }
            Sym::If(c, a, b) => match c.eval(&Frozen(cells)) {
                Some(true) => a.narrow(want, cells, out),
                Some(false) => b.narrow(want, cells, out),
                None => {}
            },
            _ => {}
        }
    }

    pub fn map_refs(&self, to: &mut dyn Refs) -> Sym {
        let mut one = |s: &Arc<Sym>| Arc::new(s.map_refs(to));
        match self {
            Sym::Const(_) | Sym::Later(_) => self.clone(),
            Sym::Cell(cell, known) => to.cell(*cell, known.as_ref()),
            Sym::Kernel(call) => Sym::Kernel(Arc::new(call.map_refs(to))),
            Sym::Op(op, a, b) => Sym::Op(*op, one(a), one(b)),
            Sym::Neg(a) => Sym::Neg(one(a)),
            Sym::Pow(a, n) => Sym::Pow(one(a), *n),
            Sym::Function(f, a) => Sym::Function(*f, one(a)),
            Sym::AtLeast(a) => Sym::AtLeast(one(a)),
            Sym::AtMost(a) => Sym::AtMost(one(a)),
            Sym::Extreme(w, a) => Sym::Extreme(*w, one(a)),
            Sym::Tolerance { nominal, plus, minus } => Sym::Tolerance {
                nominal: one(nominal),
                plus: (one(&plus.0), plus.1),
                minus: (one(&minus.0), minus.1),
            },
            Sym::If(c, a, b) => {
                let (a, b) = (one(a), one(b));
                Sym::If(Arc::new(c.map_refs(to)), a, b)
            }
            // Its elements belong to the instance that asks.
            Sym::Len(_) => Sym::Later(Phase::Fields),
        }
    }
}

/// `x` with `x * factor` in `product`; a factor that may be zero says nothing.
fn inverse(product: &Quantity, factor: &Quantity) -> Quantity {
    if factor.hull().contains(Bound::ZERO) {
        return Quantity::ENTIRE;
    }
    product.div(factor)
}

/// `x` with `min(x, other)` in `want`.
fn above(want: &Quantity, other: &Quantity) -> Quantity {
    let want = want.hull();
    // Where the other one cannot be the least, this one is.
    if want.all_lt(&other.hull()) {
        want.into()
    } else {
        want.upward().into()
    }
}

fn below(want: &Quantity, other: &Quantity) -> Quantity {
    let want = want.hull();
    if other.hull().all_lt(&want) {
        want.into()
    } else {
        want.downward().into()
    }
}

/// Whether a phase-1 bound (`x.max`) is that of an open end: `1` above every value, `-1` below, `0` a value.
fn open_end(s: &Sym) -> i8 {
    let Sym::Extreme(which, of) = s else { return 0 };
    let Some(hull) = of.known().filter(|q| !q.is_empty()).map(|q| q.hull()) else {
        return 0;
    };
    match which {
        Extreme::Max if hull.upper().is_none() => 1,
        Extreme::Min if hull.lower().is_none() => -1,
        _ => 0,
    }
}

pub fn test(test: Test, a: &Quantity, b: &Quantity) -> Option<bool> {
    match test {
        Test::Le => a.le(b),
        Test::Lt => a.lt(b),
        Test::Eq => a.equal(b),
        Test::In => a.within(b),
        Test::Same => Some(a == b),
    }
}

impl Cond {
    pub fn test(t: Test, a: Sym, b: Sym) -> Cond {
        if let Some(phase) = a.lost().or_else(|| b.lost()) {
            return Cond::Later(phase);
        }
        match (&a, &b) {
            // An undecided test of constants stays one: `assert` names it.
            (Sym::Const(x), Sym::Const(y)) if test(t, x, y).is_some() => {
                Cond::Const(test(t, x, y) == Some(true))
            }
            _ => Cond::Test(t, Arc::new(a), Arc::new(b)),
        }
    }

    pub fn negate(c: Cond) -> Cond {
        match c {
            Cond::Const(b) => Cond::Const(!b),
            Cond::Later(phase) => Cond::Later(phase),
            c => Cond::Not(Arc::new(c)),
        }
    }

    pub fn and(a: Cond, b: Cond) -> Cond {
        match (a, b) {
            (Cond::Const(false), _) | (_, Cond::Const(false)) => Cond::Const(false),
            (Cond::Const(true), c) | (c, Cond::Const(true)) => c,
            (a, b) => Cond::And(Arc::new(a), Arc::new(b)),
        }
    }

    pub fn or(a: Cond, b: Cond) -> Cond {
        Cond::negate(Cond::and(Cond::negate(a), Cond::negate(b)))
    }

    pub fn known(&self) -> Option<bool> {
        self.known_with(&Known)
    }

    /// As [`Cond::known`], with the numbers of elements that `cells` knows.
    pub fn known_with(&self, cells: &dyn Cells) -> Option<bool> {
        match self {
            Cond::Const(b) => Some(*b),
            Cond::Test(Test::Le | Test::Lt, a, b) if open_end(a) != open_end(b) => {
                Some(open_end(a) < open_end(b))
            }
            Cond::Test(t, a, b) => test(*t, &a.known_with(cells)?, &b.known_with(cells)?),
            Cond::Not(c) => c.known_with(cells).map(|b| !b),
            Cond::And(a, b) => kleene_and(a.known_with(cells), b.known_with(cells)),
            Cond::Or(a, b) => kleene_or(a.known_with(cells), b.known_with(cells)),
            Cond::Is(..) | Cond::Same(..) | Cond::Later(_) => None,
        }
    }

    pub fn eval(&self, cells: &dyn Cells) -> Option<bool> {
        match self {
            Cond::Const(b) => Some(*b),
            Cond::Test(t, a, b) => test(*t, &a.eval(cells), &b.eval(cells)),
            Cond::Not(c) => c.eval(cells).map(|b| !b),
            Cond::And(a, b) => kleene_and(a.eval(cells), b.eval(cells)),
            Cond::Or(a, b) => kleene_or(a.eval(cells), b.eval(cells)),
            Cond::Is(subject, meanings) => cells.is(subject, meanings),
            Cond::Same(..) | Cond::Later(_) => None,
        }
    }

    /// The operands of the tests that are not decided.
    pub fn open<'a>(&'a self, cells: &dyn Cells, out: &mut Vec<(Test, &'a Sym, &'a Sym)>) {
        match self {
            Cond::Test(t, a, b) if self.eval(cells).is_none() => out.push((*t, a, b)),
            Cond::Const(_) | Cond::Test(..) | Cond::Is(..) | Cond::Same(..) | Cond::Later(_) => {}
            Cond::Not(c) => c.open(cells, out),
            Cond::And(a, b) | Cond::Or(a, b) => {
                a.open(cells, out);
                b.open(cells, out);
            }
        }
    }

    pub fn cells(&self, f: &mut dyn FnMut(CellRef, bool, bool)) {
        self.visit(true, f);
    }

    fn visit(&self, frozen: bool, f: &mut dyn FnMut(CellRef, bool, bool)) {
        match self {
            Cond::Const(_) | Cond::Is(..) | Cond::Later(_) => {}
            Cond::Same(a, b) => {
                a.cells(f);
                b.cells(f);
            }
            Cond::Test(_, a, b) => {
                a.visit(frozen, f);
                b.visit(frozen, f);
            }
            Cond::Not(c) => c.visit(frozen, f),
            Cond::And(a, b) | Cond::Or(a, b) => {
                a.visit(frozen, f);
                b.visit(frozen, f);
            }
        }
    }

    pub fn later(&self) -> Option<Phase> {
        self.waits(true)
    }

    /// As [`Sym::lost`].
    pub fn lost(&self) -> Option<Phase> {
        self.waits(false)
    }

    fn waits(&self, kernel: bool) -> Option<Phase> {
        match self {
            Cond::Later(phase) => Some(*phase),
            Cond::Same(..) => kernel.then_some(Phase::Geometry),
            Cond::Const(_) | Cond::Is(..) => None,
            Cond::Test(_, a, b) => a.waits(kernel).or_else(|| b.waits(kernel)),
            Cond::Not(c) => c.waits(kernel),
            Cond::And(a, b) | Cond::Or(a, b) => a.waits(kernel).or_else(|| b.waits(kernel)),
        }
    }

    /// Calls `f` for every query whose elements it counts.
    pub fn queries(&self, f: &mut dyn FnMut(&Query)) {
        match self {
            Cond::Const(_) | Cond::Is(..) | Cond::Same(..) | Cond::Later(_) => {}
            Cond::Test(_, a, b) => {
                a.queries(f);
                b.queries(f);
            }
            Cond::Not(c) => c.queries(f),
            Cond::And(a, b) | Cond::Or(a, b) => {
                a.queries(f);
                b.queries(f);
            }
        }
    }

    pub fn map_refs(&self, to: &mut dyn Refs) -> Cond {
        match self {
            Cond::Const(_) | Cond::Later(_) => self.clone(),
            Cond::Is(subject, meanings) => Cond::Is(Arc::new(subject.map_refs(to)), Arc::clone(meanings)),
            Cond::Test(t, a, b) => Cond::Test(*t, Arc::new(a.map_refs(to)), Arc::new(b.map_refs(to))),
            Cond::Same(a, b) => Cond::Same(Arc::new(a.map_refs(to)), Arc::new(b.map_refs(to))),
            Cond::Not(c) => Cond::Not(Arc::new(c.map_refs(to))),
            Cond::And(a, b) => Cond::And(Arc::new(a.map_refs(to)), Arc::new(b.map_refs(to))),
            Cond::Or(a, b) => Cond::Or(Arc::new(a.map_refs(to)), Arc::new(b.map_refs(to))),
        }
    }
}

/// A value as a quantity.
pub fn sym(value: &Value) -> Option<Sym> {
    match value.plain() {
        Value::Int(i) => Some(Sym::Const(Quantity::point(*i))),
        Value::Quantity(q) => Some(Sym::Const((**q).clone())),
        Value::Sym(s) => Some((**s).clone()),
        Value::Later(phase) => Some(Sym::Later(*phase)),
        Value::Kernel(call) => Some(Sym::Kernel(Arc::clone(call))),
        _ => None,
    }
}

/// Whether two values are equal; `None` where one has an error.
pub fn equal(a: &Value, b: &Value) -> Option<Cond> {
    let (a, b) = (a.plain(), b.plain());
    match (a, b) {
        (Value::Error, _) | (_, Value::Error) => None,
        (Value::Later(phase), _) | (_, Value::Later(phase)) => Some(Cond::Later(*phase)),
        (Value::Kernel(_), _) | (_, Value::Kernel(_)) => {
            Some(Cond::Same(Arc::new(a.clone()), Arc::new(b.clone())))
        }
        // Which of the alternatives it is, selection decides.
        (Value::Choice(_), _) | (_, Value::Choice(_)) => Some(Cond::Later(Phase::Selection)),
        (Value::Tuple(a), Value::Tuple(b)) if a.len() == b.len() => {
            a.iter().zip(b.iter()).try_fold(Cond::Const(true), |all, (a, b)| {
                Some(Cond::and(all, equal(a, b)?))
            })
        }
        _ => match (sym(a), sym(b)) {
            (Some(x), Some(y)) => Some(Cond::test(Test::Eq, x, y)),
            _ => Some(Cond::Const(a == b)),
        },
    }
}

pub fn kleene_and(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

pub fn kleene_or(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    kleene_and(a.map(|a| !a), b.map(|b| !b)).map(|b| !b)
}

impl Cond {
    pub fn has_query(&self) -> bool {
        let mut found = false;
        self.queries(&mut |_| found = true);
        found
    }

    /// Whether phase 1 can decide it, apart from the queries in it: every field it reads is a parameter with a known
    /// value, and it asks for no meaning.
    pub fn is_early(&self) -> bool {
        let mut early = self.later().is_none() && !self.reads_meaning();
        self.cells(&mut |_, known, _| early &= known);
        early
    }

    pub(super) fn reads_meaning(&self) -> bool {
        match self {
            Cond::Is(..) => true,
            Cond::Const(_) | Cond::Test(..) | Cond::Same(..) | Cond::Later(_) => false,
            Cond::Not(c) => c.reads_meaning(),
            Cond::And(a, b) | Cond::Or(a, b) => a.reads_meaning() || b.reads_meaning(),
        }
    }
}
