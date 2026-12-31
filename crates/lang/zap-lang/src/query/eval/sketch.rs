//! `sketch { .. }` (spec section 13.2): the entities as they are written, then the relations about them.

use std::sync::Arc;

use zap_syntax::ast::{Expr, Ident, Pattern, PatternKind, Stmt, StmtKind};

use super::super::fragment::{Finding, Waiting};
use super::super::geometry;
use super::super::value::{Loc, Value};
use super::Eval;

impl<'a> Eval<'a, '_> {
    pub(super) fn sketch(&mut self, e: &'a Expr, stmts: &'a [Stmt]) -> Value {
        // The front end has said what is wrong; a sketch without one of its parts would be another one.
        if self.w.is_wrong(e.span) || stmts.iter().any(|s| s.broken) {
            return Value::Error;
        }
        let mut entities: Vec<(Arc<str>, Value)> = Vec::new();
        let mut names = Vec::new();
        for stmt in stmts {
            let StmtKind::Let(l) = &stmt.kind else { continue };
            let value = self.plain_let(l);
            self.bind(&l.pattern, &value);
            let mut bound = Vec::new();
            bindings(&l.pattern, &mut bound);
            for name in bound {
                let Some(value) = self.locals.get(&name.span).cloned() else {
                    continue;
                };
                if value.is_error() {
                    return Value::Error;
                }
                entities.push((name.name.as_str().into(), value));
                names.push(name);
            }
        }
        for (i, name) in names.iter().enumerate() {
            self.locals.insert(name.span, geometry::entity(i));
        }
        let mut relations = Vec::new();
        let mut places: Vec<Loc> = Vec::new();
        for stmt in stmts {
            let StmtKind::Expr(e) = &stmt.kind else { continue };
            let value = self.eval(e);
            if !flatten(&value, &mut relations) {
                return Value::Error;
            }
            places.resize(relations.len(), self.w.loc(self.file, e.span));
        }
        let (value, faults) = geometry::solve_sketch(self.w, entities, relations);
        let loc = self.w.loc(self.file, e.span);
        let findings = faults.iter().map(|f| finding(f, loc, &places));
        self.out.findings.extend(findings);
        if let Value::Kernel(call) = &value
            && geometry::is_waiting(call)
        {
            self.out.sketches.push(Waiting {
                sketch: Arc::clone(call),
                loc,
                relations: places,
                guard: self.body.guard,
            });
        }
        value
    }
}

/// What is wrong with a sketch at the relation that is at fault, else at the sketch.
pub(in super::super) fn finding(fault: &geometry::SketchFault, sketch: Loc, relations: &[Loc]) -> Finding {
    let at = |i: usize| relations.get(i).copied();
    let loc = fault.relation.and_then(at).unwrap_or(sketch);
    let mut finding = Finding::error(fault.code, loc, fault.message.clone());
    for other in fault.others.iter().filter_map(|i| at(*i)) {
        finding = finding.with_label(other, "this relation takes part");
    }
    match &fault.hint {
        Some(hint) => finding.with_hint(hint.clone()),
        None => finding,
    }
}

/// The relations in a value; `false` where one has an error.
fn flatten(value: &Value, out: &mut Vec<Value>) -> bool {
    match value.plain() {
        Value::Error => false,
        Value::List(items) => items.iter().all(|v| flatten(v, out)),
        Value::Map(entries) => entries.iter().all(|(_, v)| flatten(v, out)),
        v => {
            out.push(v.clone());
            true
        }
    }
}

/// The names a pattern may bind.
fn bindings<'a>(pattern: &'a Pattern, out: &mut Vec<&'a Ident>) {
    match &pattern.kind {
        PatternKind::Name(path) => out.extend(path.last().filter(|_| path.len() == 1)),
        PatternKind::Indexed { name, .. } => out.push(name),
        PatternKind::Tuple(items) | PatternKind::Or(items) => items.iter().for_each(|p| bindings(p, out)),
        PatternKind::Call { fields, .. } | PatternKind::Record { fields, .. } => {
            fields.iter().for_each(|f| bindings(&f.pattern, out));
        }
        PatternKind::Wildcard | PatternKind::Rest | PatternKind::Literal(_) | PatternKind::Error => {}
    }
}
