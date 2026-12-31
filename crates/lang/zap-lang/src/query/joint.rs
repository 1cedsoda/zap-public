//! Conditions that several parts decide together (spec 10.5, "Parts chosen together"): the asserts of a design that read
//! fields of more than one part still to be chosen. Selection asks each what it comes to with certain parts, without the
//! design being settled again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::Limits;

use super::design::Design;
use super::fragment::Narrows;
use super::path::Path;
use super::quantity::Quantity;
use super::sym::Cells;
use super::value::{CellRef, Cond, Extreme, Op, PointRef, Refs, Struct, Sym, Test, Value};
use super::world::World;

#[cfg(test)]
mod tests;

/// More parts than this in one condition are nobody's divider: a sum over all the capacitors of a rail, say. It is checked
/// with the parts that are chosen, and chooses none.
pub const MOST: usize = 4;

/// What a condition comes to with certain values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judged {
    /// As the check of the design has it: true only if it holds for every value of the parts.
    pub holds: Option<bool>,
    /// By how much it misses, relative to the bound; 0 where it holds. For ranges of parts, the least any of them can miss.
    pub miss: f64,
    /// How far the middle is from the middle of the narrowest range it asks for, where the edge of that range is 1. For
    /// ranges of parts, the least of any of them.
    pub off: f64,
}

/// One condition over fields of parts, with everything between it and them filled in: a cell `Own(i)` is the field `i` of
/// [`Joint::reads`].
#[derive(Debug)]
pub struct Joint {
    condition: Cond,
    /// The condition where a field stands for the values of many parts.
    wide: Cond,
    reads: Vec<(String, String)>,
    /// What each test asks for, in the order of the condition.
    wants: Vec<Want>,
    narrowest: Option<usize>,
    pub span: Span,
    pub because: Option<Arc<str>>,
}

#[derive(Debug)]
struct Want {
    /// What a miss is relative to.
    scale: f64,
    /// The middle and half the width of a range that no part has a say in.
    range: Option<(f64, f64)>,
}

/// The joint conditions of `design` over `parts`: by the path of an instance the fields that its part decides.
pub fn of_design(w: &World<'_>, design: &Design, parts: &BTreeMap<String, &[&str]>) -> Vec<Joint> {
    let mut fields: BTreeMap<usize, (String, String)> = BTreeMap::new();
    for (at, instance) in design.instances.iter().enumerate() {
        let path = instance.path.to_string();
        let Some(decides) = parts.get(&path) else { continue };
        for (i, cell) in (0u32..).zip(&instance.fragment.cells) {
            let name = cell.path.to_string();
            if decides.contains(&name.as_str())
                && let Some(var) = design.var(at, CellRef::Own(i))
            {
                fields.entry(var).or_insert_with(|| (path.clone(), name));
            }
        }
    }
    if fields.is_empty() {
        return Vec::new();
    }
    let sources = sources(design);
    let mut out = Vec::new();
    let left_out = design.left_out(w);
    let instances = design.instances.iter().enumerate();
    for (at, instance) in instances.filter(|(at, _)| !left_out.contains(at)) {
        for a in &instance.fragment.assertions {
            let asks =
                a.condition.later().is_some() || a.condition.has_query() || a.condition.reads_meaning();
            if asks || !design.settled.applies(at, a.guard) {
                continue;
            }
            let mut found = Found {
                design,
                fields: &fields,
                sources: &sources,
                given: Vec::new(),
                uses: 0,
                under: BTreeSet::new(),
                is_circle: false,
                is_open: false,
            };
            let condition = a.condition.map_refs(&mut At {
                found: &mut found,
                at,
            });
            let reads: Vec<(String, String)> = found.given.iter().map(|var| fields[var].clone()).collect();
            let owners: BTreeSet<&str> = reads.iter().map(|(part, _)| part.as_str()).collect();
            if found.is_open || owners.len() < 2 || owners.len() > MOST {
                continue;
            }
            let settled: Vec<Limits> = found.given.iter().map(|var| design.value(*var).hull()).collect();
            let (loc, _) = design.assert_place(w, at, a);
            let mut joint = Joint {
                wide: wide(&condition),
                condition,
                reads,
                wants: Vec::new(),
                narrowest: None,
                span: loc.span(w.program),
                because: a.because.clone(),
            };
            joint.ask(&settled);
            // Whatever is chosen, it holds.
            if joint.judge(&settled, false).holds != Some(true) {
                out.push(joint);
            }
        }
    }
    out
}

/// The relations that say what a field is, by field: the instance and the other side.
type Sources<'d> = BTreeMap<usize, Vec<(usize, &'d Sym)>>;

fn sources(design: &Design) -> Sources<'_> {
    let mut out = Sources::new();
    for (at, instance) in design.instances.iter().enumerate() {
        for r in &instance.fragment.relations {
            if !design.settled.applies(at, r.guard) {
                continue;
            }
            let sides = match r.narrows {
                Narrows::Both => vec![(&r.left, &r.right), (&r.right, &r.left)],
                Narrows::Left => vec![(&r.left, &r.right)],
            };
            for (field, by) in sides {
                if let Sym::Cell(cell, _) = field
                    && let Some(var) = design.var(at, *cell)
                {
                    out.entry(var).or_default().push((at, by));
                }
            }
        }
    }
    out
}

/// Fills in what a condition reads, through the relations between it and the parts.
struct Found<'f, 'd> {
    design: &'d Design,
    fields: &'f BTreeMap<usize, (String, String)>,
    sources: &'f Sources<'d>,
    /// The fields of parts it reads, and how often it came to one.
    given: Vec<usize>,
    uses: usize,
    /// The fields that are being filled in.
    under: BTreeSet<usize>,
    is_circle: bool,
    /// It reads a field that nothing says anything about: no part decides it.
    is_open: bool,
}

impl Found<'_, '_> {
    fn cell(&mut self, at: usize, cell: CellRef) -> Sym {
        let Some(var) = self.design.var(at, cell) else {
            self.is_open = true;
            return Sym::Const(Quantity::ENTIRE);
        };
        if self.fields.contains_key(&var) {
            self.uses += 1;
            let known = self.given.iter().position(|v| *v == var);
            let i = known.unwrap_or_else(|| {
                self.given.push(var);
                self.given.len() - 1
            });
            return Sym::Cell(CellRef::Own(u32::try_from(i).unwrap_or(u32::MAX)), None);
        }
        if !self.under.insert(var) {
            self.is_circle = true;
            return Sym::Const(Quantity::ENTIRE);
        }
        let sources = self.sources;
        let found = sources.get(&var).into_iter().flatten().find_map(|(at, by)| {
            if by.later().is_some() {
                return None;
            }
            let (given, uses) = (self.given.len(), self.uses);
            let (circle, open) = (std::mem::take(&mut self.is_circle), self.is_open);
            let filled = by.map_refs(&mut At { found: self, at: *at });
            let depends = self.uses > uses && !self.is_circle;
            self.is_circle = circle;
            if !depends {
                self.given.truncate(given);
                self.is_open = open;
            }
            depends.then_some(filled)
        });
        self.under.remove(&var);
        found.unwrap_or_else(|| {
            let settled = self.design.value(var);
            self.is_open |= settled.is_entire();
            Sym::Const(settled)
        })
    }
}

/// The references of the instance `at`.
struct At<'e, 'f, 'd> {
    found: &'e mut Found<'f, 'd>,
    at: usize,
}

impl Refs for At<'_, '_, '_> {
    fn cell(&mut self, cell: CellRef, _: Option<&Arc<Quantity>>) -> Sym {
        self.found.cell(self.at, cell)
    }
    // Only conditions that ask for objects have these, and they are left out.
    fn instance(&mut self, _: u32) -> Value {
        Value::Error
    }
    fn point(&mut self, _: PointRef) -> Value {
        Value::Error
    }
    fn object(&mut self, _: &Path) -> Value {
        Value::Error
    }
    fn fact(&mut self, _: &Path, _: &Arc<Struct>) -> Value {
        Value::Error
    }
}

/// `s` for fields that stand for the values of many parts: a bound of one part (`x.max`) is anywhere in them, and either
/// branch of an `if` may be meant.
fn wide_sym(s: &Sym) -> Sym {
    let of = |s: &Arc<Sym>| Arc::new(wide_sym(s));
    match s {
        Sym::Extreme(Extreme::Tolerance, _) => Sym::Const(Quantity::ENTIRE),
        Sym::Extreme(_, a) => wide_sym(a),
        Sym::If(_, a, b) => Sym::Op(Op::Union, of(a), of(b)),
        Sym::Op(op, a, b) => Sym::Op(*op, of(a), of(b)),
        Sym::Neg(a) => Sym::Neg(of(a)),
        Sym::Pow(a, n) => Sym::Pow(of(a), *n),
        Sym::Function(f, a) => Sym::Function(*f, of(a)),
        Sym::AtLeast(a) => Sym::AtLeast(of(a)),
        Sym::AtMost(a) => Sym::AtMost(of(a)),
        Sym::Tolerance { nominal, plus, minus } => Sym::Tolerance {
            nominal: of(nominal),
            plus: (of(&plus.0), plus.1),
            minus: (of(&minus.0), minus.1),
        },
        Sym::Const(_) | Sym::Cell(..) | Sym::Len(_) | Sym::Kernel(_) | Sym::Later(_) => s.clone(),
    }
}

fn wide(c: &Cond) -> Cond {
    let of = |c: &Arc<Cond>| Arc::new(wide(c));
    match c {
        Cond::Test(t, a, b) => Cond::Test(*t, Arc::new(wide_sym(a)), Arc::new(wide_sym(b))),
        Cond::Not(c) => Cond::Not(of(c)),
        Cond::And(a, b) => Cond::And(of(a), of(b)),
        Cond::Or(a, b) => Cond::Or(of(a), of(b)),
        Cond::Const(_) | Cond::Is(..) | Cond::Same(..) | Cond::Later(_) => c.clone(),
    }
}

/// The values of the fields a condition reads.
struct Sets<'s>(&'s [Limits]);

impl Cells for Sets<'_> {
    fn get(&self, cell: CellRef) -> Quantity {
        let set = match cell {
            CellRef::Own(i) => self.0.get(i as usize),
            _ => None,
        };
        set.map_or(Quantity::ENTIRE, |set| (*set).into())
    }

    fn frozen(&self, cell: CellRef) -> Option<Quantity> {
        Some(self.get(cell))
    }
}

/// The ends of a set, open ones as infinities.
fn ends(q: &Quantity) -> (f64, f64) {
    let hull = q.hull();
    (
        hull.lower().map_or(f64::NEG_INFINITY, |b| b.to_f64()),
        hull.upper().map_or(f64::INFINITY, |b| b.to_f64()),
    )
}

/// The tests of a condition in its order, each with whether a `not` stands before it.
fn tests<'c>(c: &'c Cond, denied: bool, f: &mut dyn FnMut(Test, bool, &'c Sym, &'c Sym)) {
    match c {
        Cond::Test(t, a, b) => f(*t, denied, a, b),
        Cond::Not(c) => tests(c, !denied, f),
        Cond::And(a, b) | Cond::Or(a, b) => {
            tests(a, denied, f);
            tests(b, denied, f);
        }
        Cond::Const(_) | Cond::Is(..) | Cond::Same(..) | Cond::Later(_) => {}
    }
}

impl Joint {
    /// The instance and the field of every value it takes, in the order [`Joint::judge`] has them.
    pub fn reads(&self) -> &[(String, String)] {
        &self.reads
    }

    fn ask(&mut self, settled: &[Limits]) {
        let reading = Sets(settled);
        let mut wants = Vec::new();
        tests(&self.wide, false, &mut |test, denied, a, b| {
            let size = |s: &Sym| {
                let (lo, hi) = ends(&s.eval(&reading));
                let size = lo.abs().max(hi.abs());
                (size.is_finite() && size > 0.0).then_some(size)
            };
            let mut of_part = false;
            b.cells(&mut |_, _, _| of_part = true);
            let (lo, hi) = ends(&b.eval(&reading));
            let is_range = test == Test::In && !denied && !of_part && (hi - lo).is_finite() && hi > lo;
            wants.push(Want {
                scale: size(b).or_else(|| size(a)).unwrap_or(1.0),
                range: is_range.then_some(((lo + hi) / 2.0, (hi - lo) / 2.0)),
            });
        });
        let ranges = wants
            .iter()
            .enumerate()
            .filter_map(|(i, w)| Some((i, w.range?.1 / w.scale)));
        self.narrowest = ranges.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
        self.wants = wants;
    }

    /// Half the width of the narrowest range it asks for, relative to its values.
    pub fn width(&self) -> Option<f64> {
        let want = self.wants.get(self.narrowest?)?;
        Some(want.range?.1 / want.scale)
    }
    /// What it comes to with `sets` in the fields it reads. With `is_wide` each set holds the values of many parts: `holds`
    /// is false only if it is false for all of them.
    pub fn judge(&self, sets: &[Limits], is_wide: bool) -> Judged {
        let condition = if is_wide { &self.wide } else { &self.condition };
        let reading = Sets(sets);
        let holds = condition.eval(&reading);
        let mut place = 0;
        let miss = match holds {
            Some(true) => 0.0,
            _ => self.miss(condition, (false, is_wide), &reading, &mut place),
        };
        let mut off = 0.0;
        let mut i = 0;
        tests(condition, false, &mut |_, _, a, _| {
            let range = self.wants.get(i).and_then(|w| w.range);
            if self.narrowest == Some(i)
                && let Some((middle, half)) = range
            {
                let (lo, hi) = ends(&a.eval(&reading));
                off = match is_wide {
                    true => (lo - middle).max(middle - hi).max(0.0),
                    false => ((lo + hi) / 2.0 - middle).abs(),
                } / half;
            }
            i += 1;
        });
        // Two open ends have no middle.
        let off = if off.is_nan() { f64::INFINITY } else { off };
        Judged { holds, miss, off }
    }

    fn miss(&self, c: &Cond, (denied, is_wide): (bool, bool), reading: &Sets<'_>, place: &mut usize) -> f64 {
        match c {
            Cond::Test(test, a, b) => {
                let scale = self.wants.get(*place).map_or(1.0, |w| w.scale);
                *place += 1;
                let (a, b) = (ends(&a.eval(reading)), ends(&b.eval(reading)));
                // How far the first stands above the second at worst, or at best among many.
                let above = |a: (f64, f64), b: (f64, f64)| match is_wide {
                    true => a.0 - b.1,
                    false => a.1 - b.0,
                };
                let inside = match is_wide {
                    true => (a.0 - b.1).max(b.0 - a.1),
                    false => (a.1 - b.1).max(b.0 - a.0),
                };
                let miss = match (test, denied) {
                    (Test::Le | Test::Lt, false) => above(a, b),
                    (Test::Le | Test::Lt, true) => above(b, a),
                    (Test::In, false) => inside,
                    (Test::Eq, false) => above(a, b).max(above(b, a)),
                    (Test::In | Test::Eq | Test::Same, _) => 0.0,
                };
                match miss.is_nan() {
                    true => 0.0,
                    false => (miss / scale).max(0.0),
                }
            }
            Cond::Not(c) => self.miss(c, (!denied, is_wide), reading, place),
            Cond::And(x, y) | Cond::Or(x, y) => {
                let (x, y) = (
                    self.miss(x, (denied, is_wide), reading, place),
                    self.miss(y, (denied, is_wide), reading, place),
                );
                match matches!(c, Cond::And(..)) == denied {
                    true => x.min(y),
                    false => x.max(y),
                }
            }
            Cond::Const(_) | Cond::Is(..) | Cond::Same(..) | Cond::Later(_) => 0.0,
        }
    }

    /// What the condition comes to with `sets`, for a finding: `it comes to 3.21 .. 3.38, not within 3.267 .. 3.333`.
    pub fn told(&self, sets: &[Limits]) -> String {
        let reading = Sets(sets);
        let mut open = Vec::new();
        self.condition.open(&reading, &mut open);
        if open.is_empty() {
            tests(&self.condition, false, &mut |t, _, a, b| {
                if super::sym::test(t, &a.eval(&reading), &b.eval(&reading)) == Some(false) {
                    open.push((t, a, b));
                }
            });
        }
        let each = open.iter().map(|(test, a, b)| {
            let (a, b) = (short(&a.eval(&reading)), short(&b.eval(&reading)));
            match test {
                Test::Le => format!("{a}, not at most {b}"),
                Test::Lt => format!("{a}, not below {b}"),
                Test::In => format!("{a}, not within {b}"),
                Test::Eq | Test::Same => format!("{a}, not {b}"),
            }
        });
        format!("it comes to {}", each.collect::<Vec<_>>().join(", and "))
    }

    /// All that decides which parts fit, as text: another text may mean another choice.
    pub fn key(&self) -> String {
        format!("{:?} {:?}", self.reads, self.condition)
    }
}

/// A set with four digits, which is enough to see what is wrong.
fn short(q: &Quantity) -> String {
    let digits = |x: f64| {
        if x.abs() < f64::MIN_POSITIVE || !x.is_finite() {
            return format!("{x}");
        }
        let places = 3 - x.abs().log10().floor() as i32;
        match usize::try_from(places) {
            Ok(places) => {
                let text = format!("{x:.places$}");
                match text.contains('.') {
                    true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
                    false => text,
                }
            }
            Err(_) => format!("{x:.0}"),
        }
    };
    let (lo, hi) = ends(q);
    match (lo.is_finite(), hi.is_finite()) {
        (true, true) if digits(lo) == digits(hi) => digits(lo),
        (true, true) => format!("{} .. {}", digits(lo), digits(hi)),
        (true, false) => format!(">= {}", digits(lo)),
        (false, true) => format!("<= {}", digits(hi)),
        (false, false) => "any value".to_owned(),
    }
}
