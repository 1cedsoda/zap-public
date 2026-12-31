//! The solve: compile constraints to rows, split into independent subsystems, Levenberg-Marquardt per
//! subsystem from the start values, then diagnosis (conflicts, redundancy, degrees of freedom) and the
//! write-back to integer geometry.

use std::collections::{BTreeMap, BTreeSet};

use crate::sketch::{ConstraintKind, EntityKind, Ref, Sketch};
use zap_base::diag::{Diagnostic, Diagnostics};
use zap_base::num::Decimal;
use zap_base::num::round::round_f64_to_i64;

use crate::solve::ad::P;
use crate::solve::linalg::{Mat, lstsq, null_space, rank};
use crate::solve::model::{Model, angle_of, nm_of, rebuild, resolution};
use crate::solve::rows::{Choices, Env, Out, Row, Unit, eval};
use crate::solve::sym::{Ctx, Fail};
use crate::solve::{
    DrivenValue, EntityDof, Measured, ParamValue, Solution, SolveOptions, SolveResult, Status, Subsystem,
    codes,
};

/// Weight of the pull toward the start values in the first iteration. It decays every iteration, so it
/// shapes the path (unconstrained directions stay put) without biasing the converged answer.
const REG: f64 = 1e-10;
/// Relative tolerance of rank decisions.
const RANK_TOL: f64 = 1e-9;
/// Above this many equations the redundancy analysis is skipped (it is cubic).
const MAX_REDUNDANCY_ROWS: usize = 200;
/// An accepted step that lowers the squared residual (the pull toward the start left out) by less than
/// this fraction of it counts as no progress: the iteration has stalled.
const STALL_REL: f64 = 1e-15;
/// Weight of a constraint row against a soft row of weight 1 while soft objectives are minimized: a
/// micrometer of violation costs as much as a millimeter of soft residual. The constraints are restored
/// exactly afterwards ([`Solver::soften`]).
const SOFT_HARD: f64 = 1e6;
/// Relative decrease of the soft cost below which minimizing it stops.
const SOFT_STALL_REL: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Constraint(usize),
    /// The through-point of a line may slide along it. The item keeps the line's unknowns in one subsystem
    /// and removes the slide from the degrees of freedom; it is not an equation of the solve, so it never
    /// turns a line to stop its through-point from sliding (the pull toward the start keeps it put).
    Gauge(usize),
    /// A soft objective (`SolveOptions::soft`): no equation of the solve, minimized only once the
    /// constraints hold.
    Soft(usize),
}

#[derive(Debug)]
struct Item {
    source: Source,
    choices: Choices,
    vars: Vec<u32>,
    /// The constraint is a driven dimension with a value to report.
    driven: bool,
}

#[derive(Debug)]
struct Comp {
    items: Vec<usize>,
    vars: Vec<u32>,
    /// Local column of each global unknown in this subsystem.
    local: BTreeMap<u32, usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// Every row is met.
    Converged,
    /// No step lowers the residual any more: a least-squares minimum that is not a solution, the mark of
    /// contradictory constraints.
    Stalled,
    /// The iteration budget ran out while the residual was still falling.
    Budget,
    /// A residual became NaN or infinite.
    NonFinite,
}

#[derive(Clone, Copy, Debug)]
struct Outcome {
    ending: Ending,
    iterations: u32,
}

impl Outcome {
    fn converged(&self) -> bool {
        self.ending == Ending::Converged
    }
}

struct Solver<'a> {
    sketch: &'a Sketch,
    model: Model,
    params: &'a BTreeMap<String, ParamValue>,
    options: &'a SolveOptions,
    x0: Vec<f64>,
    items: Vec<Item>,
}

fn vars_of(out: &Out) -> Vec<u32> {
    let mut vars: Vec<u32> = out
        .rows
        .iter()
        .flat_map(|r| r.ad.d.iter().map(|&(v, _)| v))
        .collect();
    vars.sort_unstable();
    vars.dedup();
    vars
}

fn max_abs(v: &[f64]) -> f64 {
    v.iter().fold(0.0, |m, x| m.max(x.abs()))
}

fn miss(row: &Row) -> String {
    let r = row.residual().abs();
    if row.unit == Unit::Len {
        format!("{r:.6} mm")
    } else {
        format!("{r:.9}")
    }
}

fn sum_sq(rows: &[(usize, Row)]) -> f64 {
    rows.iter().map(|(_, r)| r.residual() * r.residual()).sum()
}

/// The weighted squared residual of soft rows.
fn soft_sum(rows: &[(f64, Row)]) -> f64 {
    rows.iter()
        .map(|(w, r)| {
            let v = w * r.residual();
            v * v
        })
        .sum()
}

fn identity(n: usize) -> Vec<Vec<f64>> {
    (0..n)
        .map(|j| (0..n).map(|i| if i == j { 1.0 } else { 0.0 }).collect())
        .collect()
}

/// The gradient of a row over the subsystem's columns.
fn dense(row: &Row, comp: &Comp) -> Vec<f64> {
    let mut d = vec![0.0; comp.vars.len()];
    for &(v, g) in &row.ad.d {
        if let Some(slot) = comp.local.get(&v).and_then(|&j| d.get_mut(j)) {
            *slot = g;
        }
    }
    d
}

fn find(parent: &mut [usize], i: usize) -> usize {
    let mut r = i;
    while let Some(&p) = parent.get(r) {
        if p == r {
            break;
        }
        r = p;
    }
    // Path compression keeps later finds short; it does not change which root is found.
    let mut j = i;
    while let Some(&p) = parent.get(j) {
        if p == r {
            break;
        }
        if let Some(slot) = parent.get_mut(j) {
            *slot = r;
        }
        j = p;
    }
    r
}

/// The subsystem root of every unknown: unknowns that share an item end up under one root, the smallest.
fn roots<'a>(nvars: usize, lists: impl IntoIterator<Item = &'a [u32]>) -> Vec<usize> {
    let mut parent: Vec<usize> = (0..nvars).collect();
    for vars in lists {
        let Some((&first, rest)) = vars.split_first() else {
            continue;
        };
        for &v in rest {
            // Both roots are found again for every merge: a root found before an earlier merge of this
            // item may have become a child, and linking it again would detach its old tree.
            let (a, b) = (find(&mut parent, first as usize), find(&mut parent, v as usize));
            if a != b {
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                if let Some(p) = parent.get_mut(hi) {
                    *p = lo;
                }
            }
        }
    }
    (0..nvars).map(|i| find(&mut parent, i)).collect()
}

impl Solver<'_> {
    fn eval_with(&self, source: Source, choices: &mut Choices, x: &[f64]) -> Result<Out, Fail> {
        let cx = Ctx {
            m: &self.model,
            x,
            by_param: false,
        };
        self.eval_in(cx, source, choices)
    }

    fn eval_in(&self, cx: Ctx<'_>, source: Source, choices: &mut Choices) -> Result<Out, Fail> {
        let mut out = Out::default();
        match source {
            Source::Constraint(ci) => {
                let c = self.sketch.constraints().get(ci).ok_or(Fail::Unresolved)?;
                choices.rewind();
                let mut env = Env {
                    cx,
                    params: self.params,
                    ch: choices,
                };
                eval(&c.kind, &mut env, &mut out)?;
            }
            Source::Gauge(ei) => {
                let e = cx.ent(ei).ok_or(Fail::Unresolved)?;
                let base = self.model.ents.get(ei).map(|m| m.base).ok_or(Fail::Unresolved)?;
                let start = P::c(
                    self.model.p0.get(base).copied().unwrap_or(0.0),
                    self.model.p0.get(base + 1).copied().unwrap_or(0.0),
                );
                out.eq(e.pt(0).sub(&start).dot(&P::polar(&e.a(2))), Unit::Len);
            }
            Source::Soft(si) => {
                let soft = self.options.soft.get(si).ok_or(Fail::Unresolved)?;
                choices.rewind();
                let mut env = Env {
                    cx,
                    params: self.params,
                    ch: choices,
                };
                eval(&soft.kind, &mut env, &mut out)?;
            }
        }
        Ok(out)
    }

    /// The rows of a constraint at the start values, differentiated by parameter (constants included).
    fn eval_by_param(&self, ci: usize, choices: &Choices) -> Out {
        let cx = Ctx {
            m: &self.model,
            x: &self.x0,
            by_param: true,
        };
        let mut choices = choices.clone();
        self.eval_in(cx, Source::Constraint(ci), &mut choices)
            .unwrap_or_default()
    }

    /// How far a row can move when the values behind its gradient are rounded to their stored resolution
    /// (whole nanometers and microdegrees), doubled for what the first order misses. `by_param` says the
    /// gradient is by parameter index (see [`Solver::eval_by_param`]) rather than by unknown.
    fn slack(&self, row: &Row, by_param: bool) -> f64 {
        let mut s = 0.0;
        for &(v, g) in &row.ad.d {
            let p = if by_param {
                Some(v as usize)
            } else {
                self.model.param_of.get(v as usize).copied()
            };
            if let Some(slot) = p.and_then(|p| self.model.slot_of_param(p)) {
                s += g.abs() * resolution(slot);
            }
        }
        2.0 * s
    }

    /// Whether a row is met as far as stored geometry can say: a solution written back to integers and
    /// read again is met, so solving it again moves nothing and fixed copies of it do not conflict.
    fn accepts(&self, row: &Row, by_param: bool) -> bool {
        row.residual().abs() <= row.tol + self.slack(row, by_param)
    }

    /// The rows of an item at `x`, replaying the choices made at the start.
    fn eval_at(&self, item: &Item, x: &[f64]) -> Out {
        let mut choices = item.choices.clone();
        self.eval_with(item.source, &mut choices, x).unwrap_or_default()
    }

    /// The rows of the solve: gauge items contribute none.
    fn rows_at(&self, comp: &Comp, excluded: &BTreeSet<usize>, x: &[f64]) -> Vec<(usize, Row)> {
        let mut rows = Vec::new();
        for &it in &comp.items {
            let Some(item) = self.items.get(it) else { continue };
            match item.source {
                Source::Constraint(ci) if !excluded.contains(&ci) => {}
                _ => continue,
            }
            for r in self.eval_at(item, x).rows {
                rows.push((it, r));
            }
        }
        rows
    }

    fn cost(&self, rows: &[(usize, Row)], w: f64, comp: &Comp, x: &[f64]) -> f64 {
        let mut f = 0.0;
        for (_, r) in rows {
            let v = r.residual();
            f += v * v;
        }
        for &v in &comp.vars {
            let i = v as usize;
            let d = x.get(i).copied().unwrap_or(0.0) - self.x0.get(i).copied().unwrap_or(0.0);
            f += w * d * d;
        }
        f
    }

    /// Damped Gauss-Newton (Levenberg-Marquardt) on one subsystem, moving only its unknowns in `x`.
    ///
    /// At the start values a row counts as met within what a stored solution can leave ([`Solver::accepts`]);
    /// once the unknowns move, they are driven to the solver tolerance.
    fn lm(&self, comp: &Comp, excluded: &BTreeSet<usize>, x: &mut [f64]) -> Outcome {
        let n = comp.vars.len();
        let mut lambda = 1e-3;
        let mut w = REG;
        let mut iterations = 0u32;
        let end = |ending, iterations| Outcome { ending, iterations };
        let mut rows = self.rows_at(comp, excluded, x);
        // Only the subsystem's unknowns change, so a rejected trial step is undone from this copy.
        let mut saved = vec![0.0; n];
        loop {
            if rows.iter().any(|(_, r)| !r.ad.v.is_finite()) {
                return end(Ending::NonFinite, iterations);
            }
            let met = if iterations == 0 {
                rows.iter().all(|(_, r)| self.accepts(r, false))
            } else {
                rows.iter().all(|(_, r)| r.satisfied())
            };
            if met {
                return end(Ending::Converged, iterations);
            }
            if iterations >= self.options.max_iterations {
                return end(Ending::Budget, iterations);
            }
            iterations += 1;
            let m = rows.len();
            let mut a = Mat::zeros(m + 2 * n, n);
            let mut b = vec![0.0; m + 2 * n];
            for (i, (_, r)) in rows.iter().enumerate() {
                if !r.active() {
                    continue;
                }
                for &(v, g) in &r.ad.d {
                    if let Some(&j) = comp.local.get(&v) {
                        a.set(i, j, g);
                    }
                }
                if let Some(bi) = b.get_mut(i) {
                    *bi = -r.residual();
                }
            }
            let sw = zap_base::num::math::sqrt(w);
            for (j, &v) in comp.vars.iter().enumerate() {
                let i = v as usize;
                a.set(m + j, j, sw);
                let d = x.get(i).copied().unwrap_or(0.0) - self.x0.get(i).copied().unwrap_or(0.0);
                if let Some(bi) = b.get_mut(m + j) {
                    *bi = -sw * d;
                }
            }
            let f = self.cost(&rows, w, comp, x);
            for (j, &v) in comp.vars.iter().enumerate() {
                if let (Some(s), Some(xi)) = (saved.get_mut(j), x.get(v as usize)) {
                    *s = *xi;
                }
            }
            let mut accepted = None;
            while lambda <= 1e12 {
                let sl = zap_base::num::math::sqrt(lambda);
                for j in 0..n {
                    a.set(m + n + j, j, sl);
                }
                let dx = lstsq(&a, &b);
                for (j, &v) in comp.vars.iter().enumerate() {
                    if let (Some(t), Some(s), Some(d)) = (x.get_mut(v as usize), saved.get(j), dx.get(j)) {
                        *t = *s + *d;
                    }
                }
                let trial_rows = self.rows_at(comp, excluded, x);
                let f_new = self.cost(&trial_rows, w, comp, x);
                if f_new.is_finite() && f_new < f {
                    lambda = (lambda * 0.1).max(1e-12);
                    accepted = Some(trial_rows);
                    break;
                }
                lambda *= 10.0;
            }
            let Some(next) = accepted else {
                for (j, &v) in comp.vars.iter().enumerate() {
                    if let (Some(t), Some(s)) = (x.get_mut(v as usize), saved.get(j)) {
                        *t = *s;
                    }
                }
                return end(Ending::Stalled, iterations);
            };
            let (before, after) = (sum_sq(&rows), sum_sq(&next));
            rows = next;
            if before - after <= STALL_REL * before && !rows.iter().all(|(_, r)| r.satisfied()) {
                return end(Ending::Stalled, iterations);
            }
            w *= 0.01;
        }
    }

    /// The rows of the subsystem's soft objectives at `x`, each with the square root of its weight.
    fn soft_rows_at(&self, comp: &Comp, x: &[f64]) -> Vec<(f64, Row)> {
        let mut rows = Vec::new();
        for &it in &comp.items {
            let Some(item) = self.items.get(it) else { continue };
            let Source::Soft(si) = item.source else { continue };
            let weight = self.options.soft.get(si).map_or(0, |s| s.weight);
            if weight == 0 {
                continue;
            }
            let sw = zap_base::num::math::sqrt(f64::from(weight));
            for r in self.eval_at(item, x).rows {
                rows.push((sw, r));
            }
        }
        rows
    }

    /// The penalty cost while soft objectives are minimized: constraint rows weighted [`SOFT_HARD`].
    fn penalty(hard: &[(usize, Row)], soft: &[(f64, Row)]) -> f64 {
        let h: f64 = hard.iter().map(|(_, r)| r.residual() * r.residual()).sum();
        SOFT_HARD * h + soft_sum(soft)
    }

    /// Lowers the soft objectives of a subsystem whose constraints `x` meets: damped Gauss-Newton on the
    /// penalty cost, then [`Solver::lm`] from there to meet the constraints exactly again. The result is
    /// kept only if the constraints hold and the soft cost fell; otherwise `x` is left as it was.
    fn soften(&self, comp: &Comp, x: &mut [f64]) {
        let none = BTreeSet::new();
        let mut soft = self.soft_rows_at(comp, x);
        let before = soft_sum(&soft);
        if soft.is_empty() || before <= 0.0 {
            return;
        }
        let n = comp.vars.len();
        let start: Vec<f64> = comp
            .vars
            .iter()
            .map(|&v| x.get(v as usize).copied().unwrap_or(0.0))
            .collect();
        let put = |x: &mut [f64], values: &[f64]| {
            for (j, &v) in comp.vars.iter().enumerate() {
                if let (Some(t), Some(s)) = (x.get_mut(v as usize), values.get(j)) {
                    *t = *s;
                }
            }
        };
        let mut hard = self.rows_at(comp, &none, x);
        let mut lambda = 1e-3;
        let sh = zap_base::num::math::sqrt(SOFT_HARD);
        for _ in 0..self.options.max_iterations {
            let f = Self::penalty(&hard, &soft);
            let weighted: Vec<(f64, &Row)> = hard
                .iter()
                .map(|(_, r)| (sh, r))
                .chain(soft.iter().map(|(w, r)| (*w, r)))
                .collect();
            let m = weighted.len();
            let mut a = Mat::zeros(m + n, n);
            let mut b = vec![0.0; m + n];
            for (i, (w, r)) in weighted.iter().enumerate() {
                if !r.active() {
                    continue;
                }
                for &(v, g) in &r.ad.d {
                    if let Some(&j) = comp.local.get(&v) {
                        a.set(i, j, w * g);
                    }
                }
                if let Some(bi) = b.get_mut(i) {
                    *bi = -w * r.residual();
                }
            }
            let saved: Vec<f64> = comp
                .vars
                .iter()
                .map(|&v| x.get(v as usize).copied().unwrap_or(0.0))
                .collect();
            let mut accepted = None;
            while lambda <= 1e12 {
                let sl = zap_base::num::math::sqrt(lambda);
                for j in 0..n {
                    a.set(m + j, j, sl);
                }
                let dx = lstsq(&a, &b);
                let trial: Vec<f64> = saved
                    .iter()
                    .enumerate()
                    .map(|(j, s)| s + dx.get(j).copied().unwrap_or(0.0))
                    .collect();
                put(x, &trial);
                let (h, s) = (self.rows_at(comp, &none, x), self.soft_rows_at(comp, x));
                let f_new = Self::penalty(&h, &s);
                if f_new.is_finite() && f_new < f {
                    lambda = (lambda * 0.1).max(1e-12);
                    accepted = Some((h, s, f_new));
                    break;
                }
                lambda *= 10.0;
            }
            let Some((h, s, f_new)) = accepted else {
                put(x, &saved);
                break;
            };
            hard = h;
            soft = s;
            if f - f_new <= SOFT_STALL_REL * f {
                break;
            }
        }
        // The penalty leaves the constraints met only approximately: meet them exactly from here.
        if !self.lm(comp, &none, x).converged() || soft_sum(&self.soft_rows_at(comp, x)) >= before {
            put(x, &start);
        }
    }

    fn constraint_name(&self, ci: usize) -> &str {
        self.sketch
            .constraints()
            .get(ci)
            .map(|c| c.name())
            .unwrap_or("constraint")
    }

    fn constraint_span(&self, ci: usize) -> zap_base::diag::Span {
        self.sketch
            .constraints()
            .get(ci)
            .map(|c| c.span)
            .unwrap_or(zap_base::diag::Span::DETACHED)
    }

    /// Every constraint of the subsystem with its worst row at `x` (relative to the row's tolerance).
    fn worst(&self, comp: &Comp, x: &[f64]) -> BTreeMap<usize, Row> {
        let mut worst: BTreeMap<usize, Row> = BTreeMap::new();
        for (it, r) in self.rows_at(comp, &BTreeSet::new(), x) {
            let Some(Source::Constraint(ci)) = self.items.get(it).map(|i| i.source) else {
                continue;
            };
            let replace = worst
                .get(&ci)
                .is_none_or(|w| r.residual().abs() / r.tol > w.residual().abs() / w.tol);
            if replace {
                worst.insert(ci, r);
            }
        }
        worst
    }

    /// Shrinks a conflicting set by a deletion filter: a constraint whose removal leaves the subsystem
    /// stalled is not needed for the conflict. A removal that only runs out of iterations keeps the
    /// constraint. Returns the kept set and whether every candidate was tested within
    /// [`SolveOptions::max_conflict_tests`].
    fn minimize(&self, comp: &Comp, candidates: &[usize]) -> (Vec<usize>, bool) {
        if candidates.len() < 2 {
            return (candidates.to_vec(), true);
        }
        let mut removed = BTreeSet::new();
        let mut complete = true;
        for (tests, &c) in candidates.iter().enumerate() {
            if tests >= self.options.max_conflict_tests as usize {
                complete = false;
                break;
            }
            let mut excluded = removed.clone();
            excluded.insert(c);
            let mut trial = self.x0.clone();
            if self.lm(comp, &excluded, &mut trial).ending == Ending::Stalled {
                removed.insert(c);
            }
        }
        let kept: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|c| !removed.contains(c))
            .collect();
        if kept.is_empty() {
            (candidates.to_vec(), complete)
        } else {
            (kept, complete)
        }
    }

    fn conflict(&self, set: &[(usize, String)]) -> Option<Diagnostic> {
        let ((first, _), rest) = set.split_first()?;
        let first = *first;
        let names: Vec<String> = set
            .iter()
            .map(|(ci, _)| format!("`{}`", self.constraint_name(*ci)))
            .collect();
        let message = if set.len() == 1 {
            format!("`{}` cannot hold", self.constraint_name(first))
        } else {
            format!(
                "these {} constraints cannot all hold: {}",
                set.len(),
                names.join(", ")
            )
        };
        let mut d = Diagnostic::error(codes::CONFLICT, self.constraint_span(first), message);
        if let Some((_, m)) = set.first() {
            d = d.with_hint(format!(
                "at the closest compromise `{}` misses by {m}",
                self.constraint_name(first)
            ));
        }
        for (ci, m) in rest {
            d = d.with_label(
                self.constraint_span(*ci),
                format!("`{}` is involved and misses by {m}", self.constraint_name(*ci)),
            );
        }
        Some(d.with_hint("remove one of them or change a value"))
    }

    /// Redundant equations of a solved subsystem: rows that earlier rows already imply.
    fn redundancy(&self, comp: &Comp, eq_rows: &[(usize, Vec<f64>)], out: &mut Diagnostics) {
        if eq_rows.len() > MAX_REDUNDANCY_ROWS {
            let first = eq_rows
                .iter()
                .find_map(|(it, _)| match self.items.get(*it).map(|i| i.source) {
                    Some(Source::Constraint(ci)) => Some(ci),
                    _ => None,
                });
            if let Some(ci) = first {
                out.push(Diagnostic::info(
                    codes::REDUNDANCY_SKIPPED,
                    self.constraint_span(ci),
                    format!(
                        "redundant constraints are not looked for here: the group of constraints this one \
                         belongs to has {} equations, more than {MAX_REDUNDANCY_ROWS}",
                        eq_rows.len()
                    ),
                ));
            }
            return;
        }
        let n = comp.vars.len();
        let mut indep: Vec<Vec<f64>> = Vec::new();
        let mut owners: Vec<usize> = Vec::new();
        let mut reported = BTreeSet::new();
        for (owner, row) in eq_rows {
            let scale = max_abs(row);
            if scale <= 1e-12 {
                continue;
            }
            if !indep.is_empty() {
                let a = Mat::from_rows(&indep, n).transpose();
                let c = lstsq(&a, row);
                let mut worst: f64 = 0.0;
                for i in 0..n {
                    let mut s = 0.0;
                    for (j, cj) in c.iter().enumerate() {
                        s += a.at(i, j) * cj;
                    }
                    worst = worst.max((s - row.get(i).copied().unwrap_or(0.0)).abs());
                }
                if worst <= RANK_TOL * scale {
                    let cmax = max_abs(&c);
                    let Some(Source::Constraint(ci)) = self.items.get(*owner).map(|i| i.source) else {
                        continue;
                    };
                    let mut others: Vec<usize> = Vec::new();
                    for (j, cj) in c.iter().enumerate() {
                        if cj.abs() <= RANK_TOL * cmax {
                            continue;
                        }
                        if let Some(Source::Constraint(o)) =
                            owners.get(j).and_then(|&it| self.items.get(it)).map(|i| i.source)
                            && o != ci
                            && !others.contains(&o)
                        {
                            others.push(o);
                        }
                    }
                    if others.is_empty() || !reported.insert(ci) {
                        continue;
                    }
                    others.sort_unstable();
                    let names: Vec<String> = others
                        .iter()
                        .map(|o| format!("`{}`", self.constraint_name(*o)))
                        .collect();
                    let mut d = Diagnostic::warning(
                        codes::REDUNDANT,
                        self.constraint_span(ci),
                        format!(
                            "`{}` is already implied by {}",
                            self.constraint_name(ci),
                            names.join(", ")
                        ),
                    )
                    .with_hint(
                        "a redundant constraint becomes a conflict as soon as a value changes; remove it",
                    );
                    for o in &others {
                        d = d.with_label(self.constraint_span(*o), "implies it together with the others");
                    }
                    out.push(d);
                    continue;
                }
            }
            indep.push(row.clone());
            owners.push(*owner);
        }
    }
}

/// Solves the sketch's constraints, starting from `previous` (usually the lock file).
///
/// Entities named by `fixed(entity)` keep the sketch's values. All others start from the previous solution
/// where it has an entity of the same name and shape, else from the sketch. Unknowns that no constraint
/// forces to move keep their start values exactly. A subsystem that fails (conflict, no convergence) keeps
/// its start values and is reported. References that do not resolve are left out silently;
/// `Sketch::validate` reports them.
pub fn solve(sketch: &Sketch, previous: &Solution, options: &SolveOptions) -> SolveResult {
    let mut diagnostics = Diagnostics::new();
    let fixed: BTreeSet<String> = sketch
        .constraints()
        .iter()
        .filter_map(|c| match &c.kind {
            ConstraintKind::Fixed(Ref::Entity(name)) => Some(name.clone()),
            _ => None,
        })
        .collect();
    let rigid: BTreeSet<String> = sketch
        .constraints()
        .iter()
        .filter_map(|c| match &c.kind {
            ConstraintKind::Rigid(Ref::Entity(name)) => Some(name.clone()),
            _ => None,
        })
        .collect();
    let model = Model::build_with(
        sketch,
        &previous.entities,
        &|n: &str| fixed.contains(n),
        &|n: &str| rigid.contains(n),
    );
    let x0 = model.x0();
    let mut s = Solver {
        sketch,
        model,
        params: &options.params,
        options,
        x0,
        items: Vec::new(),
    };

    // Compile: evaluate every constraint once at the start values, fixing its choices and its unknowns.
    let mut constant_conflicts = Vec::new();
    for (ci, c) in sketch.constraints().iter().enumerate() {
        if matches!(
            c.kind,
            ConstraintKind::Fixed(Ref::Entity(_)) | ConstraintKind::Rigid(Ref::Entity(_))
        ) {
            continue;
        }
        let mut choices = Choices::default();
        match s.eval_with(Source::Constraint(ci), &mut choices, &s.x0) {
            Ok(out) => {
                let vars = vars_of(&out);
                if vars.is_empty() {
                    // Constant geometry may be a rounded copy of an earlier solution: judge it by what
                    // rounding can leave, not by the solver tolerance.
                    let by_param = s.eval_by_param(ci, &choices);
                    if let Some(r) = by_param.rows.iter().find(|r| !s.accepts(r, true)) {
                        constant_conflicts.push((ci, miss(r)));
                    }
                }
                s.items.push(Item {
                    source: Source::Constraint(ci),
                    choices,
                    vars,
                    driven: out.driven.is_some(),
                });
            }
            Err(Fail::Unresolved) => {}
            Err(Fail::Unsupported(what)) => diagnostics.push(
                Diagnostic::warning(
                    codes::UNSUPPORTED,
                    c.span,
                    format!(
                        "`{}` is left out of the solve: {what} is not supported",
                        c.kind.name()
                    ),
                )
                .with_hint("fix the geometry it refers to, or express it with other constraints"),
            ),
            Err(Fail::MissingParam(name)) => diagnostics.push(Diagnostic::error(
                codes::UNKNOWN_PARAM,
                c.span,
                format!(
                    "`{}` refers to the parameter `{name}`, which has no value of the right kind",
                    c.kind.name()
                ),
            )),
        }
    }
    for (ei, e) in s.model.ents.iter().enumerate() {
        if e.kind == EntityKind::Line && !e.fixed {
            let vars: Vec<u32> = (e.base..e.base + e.len())
                .filter_map(|p| s.model.var_of.get(p).copied().flatten())
                .collect();
            s.items.push(Item {
                source: Source::Gauge(ei),
                choices: Choices::default(),
                vars,
                driven: false,
            });
        }
    }
    for (ci, m) in &constant_conflicts {
        if let Some(d) = s.conflict(&[(*ci, m.clone())]) {
            diagnostics.push(d.with_hint("it only involves geometry that does not move"));
        }
    }
    for si in 0..options.soft.len() {
        let mut choices = Choices::default();
        if let Ok(out) = s.eval_with(Source::Soft(si), &mut choices, &s.x0) {
            let vars = vars_of(&out);
            if !vars.is_empty() {
                s.items.push(Item {
                    source: Source::Soft(si),
                    choices,
                    vars,
                    driven: false,
                });
            }
        }
    }

    // Decompose: unknowns connected through a common item belong to one subsystem. Soft objectives do
    // not join subsystems (a conflict in one must not hold back another): each goes to the subsystem of
    // its first unknown and moves only the unknowns of that one.
    let is_soft = |i: &Item| matches!(i.source, Source::Soft(_));
    let root_of = roots(
        s.model.var_count(),
        s.items.iter().filter(|i| !is_soft(i)).map(|i| i.vars.as_slice()),
    );
    let mut comp_of_root: BTreeMap<usize, usize> = BTreeMap::new();
    let mut comps: Vec<Comp> = Vec::new();
    for (it, item) in s.items.iter().enumerate() {
        let Some(&first) = item.vars.first() else { continue };
        let root_of_var = |v: u32| root_of.get(v as usize).copied().unwrap_or(v as usize);
        let root = root_of_var(first);
        let k = *comp_of_root.entry(root).or_insert_with(|| {
            comps.push(Comp {
                items: Vec::new(),
                vars: Vec::new(),
                local: BTreeMap::new(),
            });
            comps.len() - 1
        });
        if let Some(c) = comps.get_mut(k) {
            c.items.push(it);
            c.vars
                .extend(item.vars.iter().copied().filter(|&v| root_of_var(v) == root));
        }
    }
    for c in &mut comps {
        c.vars.sort_unstable();
        c.vars.dedup();
        c.local = c.vars.iter().enumerate().map(|(j, &v)| (v, j)).collect();
    }

    // Solve and diagnose each subsystem.
    let mut x = s.x0.clone();
    let mut remaining: Vec<Option<u32>> = s
        .model
        .ents
        .iter()
        .map(|e| {
            let free = (e.base..e.base + e.len())
                .filter(|p| s.model.var_of.get(*p).copied().flatten().is_some())
                .count();
            Some(u32::try_from(free).unwrap_or(u32::MAX))
        })
        .collect();
    let mut subsystems = Vec::new();
    let none = BTreeSet::new();
    for comp in &comps {
        let outcome = s.lm(comp, &none, &mut x);
        if outcome.converged() {
            s.soften(comp, &mut x);
        }
        let mut entities: Vec<usize> = comp
            .vars
            .iter()
            .filter_map(|&v| s.model.param_of.get(v as usize))
            .filter_map(|&p| s.model.ent_of_param.get(p).copied())
            .collect();
        entities.sort_unstable();
        entities.dedup();
        let mut constraints: Vec<usize> = comp
            .items
            .iter()
            .filter_map(|&it| match s.items.get(it).map(|i| i.source) {
                Some(Source::Constraint(ci)) => Some(ci),
                _ => None,
            })
            .collect();
        constraints.sort_unstable();
        let mut status = Status::Solved;
        let mut dof = 0u32;
        if outcome.converged() {
            let rows = s.rows_at(comp, &none, &x);
            let n = comp.vars.len();
            let eq_rows: Vec<(usize, Vec<f64>)> = rows
                .iter()
                .filter(|(_, r)| !r.ineq)
                .map(|(it, r)| (*it, dense(r, comp)))
                .collect();
            let eqs: Vec<Vec<f64>> = eq_rows.iter().map(|(_, r)| r.clone()).collect();
            let eq_null = if eqs.is_empty() {
                identity(n)
            } else {
                null_space(&Mat::from_rows(&eqs, n), RANK_TOL)
            };
            let eq_rank = n.saturating_sub(eq_null.len());
            // The slide of a line's through-point along the line is no degree of freedom.
            let gauges: Vec<Vec<f64>> = comp
                .items
                .iter()
                .filter_map(|&it| s.items.get(it))
                .filter(|i| matches!(i.source, Source::Gauge(_)))
                .flat_map(|i| s.eval_at(i, &x).rows)
                .map(|r| dense(&r, comp))
                .collect();
            let basis = if gauges.is_empty() {
                eq_null
            } else {
                let mut all = eqs.clone();
                all.extend(gauges);
                null_space(&Mat::from_rows(&all, n), RANK_TOL)
            };
            dof = u32::try_from(basis.len()).unwrap_or(u32::MAX);
            for &ei in &entities {
                let Some(e) = s.model.ents.get(ei) else { continue };
                let cols: Vec<usize> = (e.base..e.base + e.len())
                    .filter_map(|p| s.model.var_of.get(p).copied().flatten())
                    .filter_map(|v| comp.local.get(&v).copied())
                    .collect();
                let mut restricted = Mat::zeros(cols.len(), basis.len());
                for (i, &c) in cols.iter().enumerate() {
                    for (k, b) in basis.iter().enumerate() {
                        restricted.set(i, k, b.get(c).copied().unwrap_or(0.0));
                    }
                }
                let r = if basis.is_empty() {
                    0
                } else {
                    rank(&restricted, RANK_TOL)
                };
                let r = u32::try_from(r).unwrap_or(u32::MAX);
                let inside = u32::try_from(cols.len()).unwrap_or(u32::MAX);
                if let Some(Some(slot)) = remaining.get_mut(ei) {
                    *slot = slot.saturating_sub(inside).saturating_add(r);
                }
            }
            if eqs.len() > eq_rank {
                s.redundancy(comp, &eq_rows, &mut diagnostics);
            }
        } else {
            let worst = s.worst(comp, &x);
            let unmet: Vec<usize> = worst
                .iter()
                .filter(|(_, r)| r.residual().abs() > 10.0 * r.tol)
                .map(|(ci, _)| *ci)
                .collect();
            for &v in &comp.vars {
                let i = v as usize;
                if let (Some(xi), Some(x0i)) = (x.get_mut(i), s.x0.get(i)) {
                    *xi = *x0i;
                }
            }
            for &ei in &entities {
                if let Some(slot) = remaining.get_mut(ei) {
                    *slot = None;
                }
            }
            if outcome.ending == Ending::Stalled && !unmet.is_empty() {
                status = Status::Conflict;
                // A constraint met exactly at the compromise can still belong to the conflict (the
                // least-squares split may put all the error on the others), so every constraint is a
                // candidate, the unmet ones first.
                let candidates: Vec<usize> = unmet
                    .iter()
                    .copied()
                    .chain(worst.keys().copied().filter(|ci| !unmet.contains(ci)))
                    .collect();
                let (kept, complete) = s.minimize(comp, &candidates);
                let set: Vec<(usize, String)> = candidates
                    .iter()
                    .filter(|ci| kept.contains(ci))
                    .filter_map(|ci| worst.get(ci).map(|r| (*ci, miss(r))))
                    .collect();
                if let Some(mut d) = s.conflict(&set) {
                    if !complete {
                        d = d.with_hint(format!(
                            "the search stopped after {} tests, so the set may not be minimal",
                            s.options.max_conflict_tests
                        ));
                    }
                    diagnostics.push(d);
                }
            } else {
                status = Status::NoConvergence;
                let first = unmet.first().copied().or(constraints.first().copied());
                let span = first
                    .map(|ci| s.constraint_span(ci))
                    .unwrap_or(zap_base::diag::Span::DETACHED);
                let mut d = Diagnostic::error(
                    codes::NO_CONVERGENCE,
                    span,
                    format!(
                        "the constraints were not met within {} iterations",
                        s.options.max_iterations
                    ),
                )
                .with_hint(
                    "the geometry keeps its previous position; check the start values or the dimensions",
                );
                for ci in unmet.iter().take(3) {
                    if let Some(r) = worst.get(ci) {
                        d = d.with_label(
                            s.constraint_span(*ci),
                            format!("`{}` still misses by {}", s.constraint_name(*ci), miss(r)),
                        );
                    }
                }
                diagnostics.push(d);
            }
        }
        subsystems.push(Subsystem {
            entities: entities
                .iter()
                .filter_map(|&ei| s.model.ents.get(ei).map(|e| e.name.clone()))
                .collect(),
            constraints,
            status,
            iterations: outcome.iterations,
            dof,
        });
    }

    // Write back, rounded to integers; unmoved parameters keep their exact values.
    let mut solution = Solution::new();
    let mut dof = Vec::with_capacity(s.model.ents.len());
    for (ei, e) in s.model.ents.iter().enumerate() {
        let mut vals = Vec::with_capacity(e.len());
        let mut moved = Vec::with_capacity(e.len());
        for p in e.base..e.base + e.len() {
            let start = s.model.p0.get(p).copied().unwrap_or(0.0);
            match s.model.var_of.get(p).copied().flatten() {
                Some(v) => {
                    let now = x.get(v as usize).copied().unwrap_or(start);
                    vals.push(now);
                    moved.push(now.to_bits() != start.to_bits());
                }
                None => {
                    vals.push(start);
                    moved.push(false);
                }
            }
        }
        let solved = match rebuild(&e.start, &vals, &moved) {
            Some(solved) => {
                let problems = solved.problems();
                if let Some(problem) = problems.first()
                    && e.start.problems().is_empty()
                {
                    diagnostics.push(
                        Diagnostic::warning(
                            codes::INVALID_RESULT,
                            e.span,
                            format!(
                                "the solved {} `{}` is malformed: {problem}",
                                e.kind.name(),
                                e.name
                            ),
                        )
                        .with_path(e.name.clone()),
                    );
                }
                solved
            }
            None => {
                diagnostics.push(
                    Diagnostic::error(
                        codes::INVALID_RESULT,
                        e.span,
                        format!("the solved `{}` does not fit 64-bit coordinates", e.name),
                    )
                    .with_path(e.name.clone()),
                );
                e.start.clone()
            }
        };
        let total = solved.dof();
        let left = if e.fixed {
            Some(0)
        } else {
            remaining.get(ei).copied().flatten().map(|r| r.min(total))
        };
        if options.report_dof
            && let Some(r) = left
            && r > 0
        {
            diagnostics.push(
                Diagnostic::info(
                    codes::UNDER_CONSTRAINED,
                    e.span,
                    format!("`{}` has {r} of {total} degrees of freedom left", e.name),
                )
                .with_path(e.name.clone()),
            );
        }
        dof.push(EntityDof {
            name: e.name.clone(),
            total,
            remaining: left,
        });
        solution.entities.insert(e.name.clone(), solved);
    }

    // Driven dimensions, measured on the result.
    let mut driven = Vec::new();
    for item in s.items.iter().filter(|i| i.driven) {
        let Source::Constraint(ci) = item.source else {
            continue;
        };
        let Some((v, unit)) = s.eval_at(item, &x).driven else {
            continue;
        };
        let value = match unit {
            Unit::Len => nm_of(v).map(Measured::Length),
            Unit::Ang => angle_of(v).map(Measured::Angle),
            Unit::Ratio => round_f64_to_i64(v * 1e9)
                .and_then(|m| Decimal::try_new(i128::from(m), 9))
                .map(Measured::Ratio),
        };
        if let Some(value) = value {
            driven.push(DrivenValue {
                constraint: ci,
                value,
            });
        }
    }

    SolveResult {
        solution,
        subsystems,
        dof,
        driven,
        diagnostics,
    }
}

#[cfg(test)]
mod tests;
