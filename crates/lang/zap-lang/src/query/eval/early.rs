//! Queries that decide structure (spec section 9.7): over instances, their ports and their parameters. They are answered
//! while the module elaborates, by the instances its other statements make.
//!
//! An answer has to stand at the end: if the finished module gives another one, what the answer decided is part of what
//! was asked for, and the query is on a circle.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast;

use super::super::super::codes::ELAB_CYCLE;
use super::super::super::program::DefId;
use super::super::fragment::{Finding, Fragment, PointRole};
use super::super::path::{Key, Path};
use super::super::quantity::Quantity;
use super::super::sym::Cells;
use super::super::value::{Callable, CellRef, Domain, Loc, PointRef, Query, Value};
use super::super::walk::names_in;
use super::Eval;
use super::body::State;

/// A query that decided structure, with what it selected.
pub(super) struct Asked {
    pub(super) query: Query,
    at: Loc,
    found: Vec<Path>,
}

/// An instance or a port of one.
#[derive(Clone)]
struct Picked {
    body: Arc<Fragment>,
    /// The position among the children; nothing for an instance further inside.
    child: Option<u32>,
    port: Option<u32>,
    fitted: bool,
}

/// In path order.
type Selected = BTreeMap<Path, Picked>;

/// How many elements each query has.
struct Counts(Vec<(Query, usize)>);

impl Cells for Counts {
    fn get(&self, _: CellRef) -> Quantity {
        Quantity::ENTIRE
    }
    fn frozen(&self, _: CellRef) -> Option<Quantity> {
        None
    }
    fn len(&self, query: &Query) -> Option<usize> {
        self.0.iter().find(|(q, _)| q == query).map(|(_, n)| *n)
    }
}

fn value_of(path: &Path, picked: &Picked) -> Value {
    match (picked.child, picked.port) {
        (Some(child), None) => Value::Instance(child),
        (Some(child), Some(port)) => Value::Point(PointRef::Child(child, port)),
        // From outside, the inside of a child is named by its path.
        (None, _) => Value::Object(path.clone()),
    }
}

fn below(path: &Path, body: &Fragment, out: &mut Selected) {
    for child in body.children.iter().filter(|c| !c.broken) {
        let path = path.join(&child.path);
        below(&path, &child.body, out);
        let picked = Picked {
            body: Arc::clone(&child.body),
            child: None,
            port: None,
            fitted: child.fitted,
        };
        out.insert(path, picked);
    }
}

/// The ports of an instance.
fn ports(path: &Path, of: &Picked, out: &mut Selected) {
    let points = of.body.points.iter().enumerate();
    for (i, point) in points.filter(|(_, p)| p.role == PointRole::Port) {
        let port = u32::try_from(i).ok();
        out.insert(path.join(&point.path), Picked { port, ..of.clone() });
    }
}

impl<'a> Eval<'a, '_> {
    /// Whether a condition holds, as far as phase 1 knows.
    pub(super) fn decided(&mut self, value: &Value, at: Span) -> Option<bool> {
        let cond = self.cond(value)?;
        if self.finished.is_some() {
            return self.decided_now(&cond);
        }
        // In a transform the children are finished, so their pins have an answer; all instances have none yet.
        if self.body.making.is_some() {
            return self.decide(&cond);
        }
        cond.known().or_else(|| {
            let counts = self.counts(|f| cond.queries(f), |s, q| s.ask(q, at))?;
            cond.known_with(&counts)
        })
    }

    /// A whole number that counts queries, as the number.
    pub(super) fn early(&mut self, value: Value, at: Span) -> Value {
        let Value::Sym(s) = value.plain() else {
            return value;
        };
        let found = self.counts(|f| s.queries(f), |s, q| s.ask(q, at));
        let number = found.and_then(|counts| s.known_with(&counts)?.single()?.exact());
        let whole = number.filter(|n| n.is_whole());
        match whole.and_then(|n| i64::try_from(n.numerator()).ok()) {
            Some(n) => Value::Int(n),
            None => value,
        }
    }

    /// What a loop goes over.
    pub(super) fn turns(&mut self, over: &Value, at: Span) -> Option<Vec<(Key, Value)>> {
        if let Some(items) = self.listed(over) {
            let keyed = items.into_iter().enumerate();
            return Some(keyed.map(|(i, v)| (Key::index(i), v)).collect());
        }
        if self.body.making.is_some() {
            return over.elements().or_else(|| self.elements_now(over));
        }
        let query = match over.plain() {
            Value::Query(q) => (**q).clone(),
            Value::Module(m) => Query::Module(m.def),
            _ => return over.elements(),
        };
        let found = self.ask(&query, at)?;
        let items = found.iter().enumerate();
        Some(items.map(|(i, (p, e))| (Key::index(i), value_of(p, e))).collect())
    }

    /// Counts the elements of some queries as `ask` finds them; `None` without any, or if one has no answer.
    fn counts(
        &mut self,
        queries: impl Fn(&mut dyn FnMut(&Query)),
        ask: impl Fn(&mut Self, &Query) -> Option<Selected>,
    ) -> Option<Counts> {
        let mut all: Vec<Query> = Vec::new();
        queries(&mut |q| {
            if !all.contains(q) {
                all.push(q.clone());
            }
        });
        if all.is_empty() {
            return None;
        }
        let counted = all.into_iter().map(|q| {
            let n = ask(self, &q)?.len();
            Some((q, n))
        });
        counted.collect::<Option<_>>().map(Counts)
    }

    /// The elements of a query that the statement at `at` needs now; `None` if phase 1 does not know them.
    fn ask(&mut self, query: &Query, at: Span) -> Option<Selected> {
        // A constant of a file has no scope.
        if self.w.module(self.out.module).is_none() || !self.is_early(query) {
            return None;
        }
        let outer = self.body.asking.replace(false);
        self.make_all(query);
        let found = self.select(query, at);
        let circle = std::mem::replace(&mut self.body.asking, outer) == Some(true);
        let found = found?;
        let loc = self.w.loc(self.file, at);
        if circle {
            self.on_circle(loc);
        } else {
            self.body.asked.push(Asked {
                query: query.clone(),
                at: loc,
                found: found.keys().cloned().collect(),
            });
        }
        Some(found)
    }

    /// Asks everything again once the module is complete.
    pub(super) fn ask_again(&mut self) {
        for asked in std::mem::take(&mut self.body.asked) {
            let found = self.select(&asked.query, Span::DETACHED);
            if !found.is_some_and(|f| f.keys().eq(&asked.found)) {
                self.on_circle(asked.at);
            }
        }
    }

    fn on_circle(&mut self, at: Loc) {
        let message =
            "the finished module selects something else here than what this statement was decided with";
        let finding = Finding::error(ELAB_CYCLE, at, message);
        if !self.out.findings.contains(&finding) {
            self.out.findings.push(finding);
        }
    }

    /// Whether the elements could be known in phase 1, before anything is made for the answer.
    fn is_early(&self, query: &Query) -> bool {
        match query {
            Query::Domain(domain) | Query::Of(domain, _) => {
                matches!(domain, Domain::Instances | Domain::Ports | Domain::Pins)
            }
            Query::Module(_) | Query::Items(_) => true,
            // Conductors join nets once the design stands.
            Query::System(_) => false,
            Query::Where(of, _) => self.is_early(of),
            Query::Union(a, b) | Query::Minus(a, b) | Query::Common(a, b) => {
                self.is_early(a) && self.is_early(b)
            }
        }
    }

    /// The modules whose instances an answer depends on; `None` for any.
    fn modules_in(query: &Query, out: &mut Vec<DefId>) -> Option<()> {
        match query {
            Query::Domain(_) | Query::System(_) => None,
            Query::Module(def) => {
                out.push(*def);
                Some(())
            }
            Query::Of(_, value) => Self::modules_named(std::slice::from_ref(value), out),
            Query::Items(items) => Self::modules_named(items, out),
            Query::Where(of, _) => Self::modules_in(of, out),
            Query::Union(a, b) | Query::Minus(a, b) | Query::Common(a, b) => {
                Self::modules_in(a, out)?;
                Self::modules_in(b, out)
            }
        }
    }

    fn modules_named(values: &[Value], out: &mut Vec<DefId>) -> Option<()> {
        values.iter().try_for_each(|value| match value.plain() {
            // Made when it is looked at.
            Value::Instance(_) | Value::Point(_) => Some(()),
            Value::List(items) => Self::modules_named(items, out),
            Value::Module(m) => {
                out.push(m.def);
                Some(())
            }
            Value::Query(q) => Self::modules_in(q, out),
            _ => None,
        })
    }

    /// Makes the instances an answer depends on. A statement that waits for an answer itself is passed over; if it makes
    /// one that counts, the answer does not stand at the end.
    fn make_all(&mut self, query: &Query) {
        let mut modules = Vec::new();
        let modules = Self::modules_in(query, &mut modules).map(|()| modules);
        let wanted = |s: &Self, file, names: &[&ast::Expr]| {
            let modules = modules.as_ref();
            modules.is_none_or(|m| s.w.may_make(file, names, m))
        };
        let code = std::mem::replace(&mut self.body.code, false);
        let mut item = 0;
        while item < self.body.items.len() {
            if let Some((file, names)) = self.body.names_of(item)
                && wanted(self, file, &names)
            {
                self.declare(item);
            }
            item += 1;
        }
        let mut child = 0;
        while child < self.body.kids.len() {
            let kid = &self.body.kids[child];
            if wanted(self, kid.file, &names_in(kid.call)) {
                self.build(child);
            }
            child += 1;
        }
        self.body.code = code;
    }

    fn child(&self, child: u32) -> Option<(Path, Picked)> {
        let kid = self.body.kids.get(child as usize)?;
        let body = kid.body.as_ref().filter(|_| kid.state == State::Done)?;
        let picked = Picked {
            body: Arc::clone(body),
            child: Some(child),
            port: None,
            fitted: kid.fitted,
        };
        Some((kid.path.clone(), picked))
    }

    fn all_instances(&self) -> Selected {
        let mut out = Selected::new();
        for child in 0..self.body.kids.len() - self.body.guests {
            let child = u32::try_from(child).ok().and_then(|c| self.child(c));
            if let Some((path, picked)) = child {
                below(&path, &picked.body, &mut out);
                out.insert(path, picked);
            }
        }
        out
    }

    fn select(&mut self, query: &Query, at: Span) -> Option<Selected> {
        match query {
            Query::Domain(domain) => {
                let mut all = self.all_instances();
                if *domain == Domain::Instances {
                    return Some(all);
                }
                if *domain == Domain::Pins {
                    all.retain(|_, p| self.w.is_component(p.body.module));
                }
                let mut out = Selected::new();
                all.iter().for_each(|(path, p)| ports(path, p, &mut out));
                Some(out)
            }
            Query::Module(def) => Some(self.of_module(*def)),
            Query::System(_) => None,
            Query::Of(domain, value) => {
                let mut out = Selected::new();
                for (path, picked) in self.named(value, at)? {
                    if picked.port.is_some() {
                        return None;
                    }
                    if *domain == Domain::Ports {
                        ports(&path, &picked, &mut out);
                        continue;
                    }
                    let mut inside = Selected::from([(path.clone(), picked.clone())]);
                    below(&path, &picked.body, &mut inside);
                    if *domain == Domain::Instances {
                        inside.remove(&path);
                        out.append(&mut inside);
                    } else {
                        inside.retain(|_, p| self.w.is_component(p.body.module));
                        inside.iter().for_each(|(path, p)| ports(path, p, &mut out));
                    }
                }
                Some(out)
            }
            Query::Items(items) => {
                let mut out = Selected::new();
                for item in items.iter() {
                    out.append(&mut self.named(item, at)?);
                }
                Some(out)
            }
            Query::Where(of, condition) => {
                let mut out = self.select(of, at)?;
                let mut held = Vec::with_capacity(out.len());
                for (path, picked) in &out {
                    if !self.step(at) {
                        return None;
                    }
                    held.push(self.satisfies(condition, path, picked)?);
                }
                let mut held = held.into_iter();
                out.retain(|_, _| held.next() == Some(true));
                Some(out)
            }
            Query::Union(a, b) => {
                let mut out = self.select(a, at)?;
                out.append(&mut self.select(b, at)?);
                Some(out)
            }
            Query::Minus(a, b) | Query::Common(a, b) => {
                let mut out = self.select(a, at)?;
                let other = self.select(b, at)?;
                let common = matches!(query, Query::Common(..));
                out.retain(|path, _| other.contains_key(path) == common);
                Some(out)
            }
        }
    }

    fn of_module(&self, def: DefId) -> Selected {
        let mut all = self.all_instances();
        all.retain(|_, p| self.w.derives(p.body.module, def));
        all
    }

    /// The instances and ports a value names.
    fn named(&mut self, value: &Value, at: Span) -> Option<Selected> {
        match value.plain() {
            // One that waits for the answer is found at the end.
            Value::Instance(child) => {
                self.build(*child as usize);
                Some(self.child(*child).into_iter().collect())
            }
            Value::Point(PointRef::Child(child, port)) => {
                self.build(*child as usize);
                let (path, picked) = self.child(*child)?;
                let point = picked.body.points.get(*port as usize)?;
                let port = (point.role == PointRole::Port).then_some(*port)?;
                let path = path.join(&point.path);
                Some(Selected::from([(
                    path,
                    Picked {
                        port: Some(port),
                        ..picked
                    },
                )]))
            }
            Value::Object(path) => {
                let mut found = self.all_instances();
                found.retain(|at, _| path.names(at));
                (!found.is_empty()).then_some(found)
            }
            Value::List(items) => self.select(&Query::Items(Arc::clone(items)), at),
            Value::Map(entries) => self.select(
                &Query::Items(entries.iter().map(|(_, v)| v.clone()).collect()),
                at,
            ),
            Value::Module(m) => Some(self.of_module(m.def)),
            Value::Query(q) => self.select(q, at),
            _ => None,
        }
    }

    /// Whether the condition of a `where` holds; `None` if it reads something that phase 1 does not know. An undecided
    /// condition does not select.
    fn satisfies(&mut self, condition: &Callable, path: &Path, picked: &Picked) -> Option<bool> {
        let Callable::Lambda { code, .. } = condition else {
            return None;
        };
        let code = self.w.lambda(*code)?;
        let findings = self.out.findings.len();
        let kids = self.body.kids.len();
        let subject = match (picked.child, picked.port) {
            (None, Some(_)) => return None,
            (None, None) => self.beside(path.clone(), code, &picked.body, picked.fitted),
            _ => value_of(path, picked),
        };
        let guests = self.body.kids.len() - kids;
        self.body.guests += guests;
        let held = self.apply(condition, &[subject], Span::DETACHED);
        let held = self.cond(&held).filter(|c| c.is_early()).and_then(|c| {
            let held = if c.has_query() {
                // The answer around this one is asked again at the end, and this one with it.
                let counts = self.counts(|f| c.queries(f), |s, q| s.select(q, Span::DETACHED))?;
                c.known_with(&counts)
            } else {
                c.known()
            };
            Some(held == Some(true))
        });
        // The element was here only for the question.
        self.body.guests -= guests;
        self.body.kids.truncate(kids);
        self.out.findings.truncate(findings);
        held
    }
}

#[cfg(test)]
mod tests;
