//! Code mode (spec section 8.7): statements that run in order.

use zap_syntax::ast::{Arm, Body, Expr, ExprKind, ForBinding, Let, Stmt, StmtKind};

use super::super::codes;
use super::super::value::{Phase, Value};
use super::Eval;

impl<'a> Eval<'a, '_> {
    /// Runs a block; its last expression is its value.
    pub(super) fn run(&mut self, stmts: &'a [Stmt]) -> Value {
        for (i, stmt) in stmts.iter().enumerate() {
            if stmt.broken {
                return Value::Error;
            }
            match &stmt.kind {
                StmtKind::Expr(e) if i + 1 == stmts.len() => return self.eval(e),
                _ => {
                    if !self.code_stmt(stmt) {
                        return Value::Error;
                    }
                }
            }
        }
        Value::List([].into())
    }

    /// A block whose expressions state facts, the last one too.
    pub(super) fn run_effects(&mut self, stmts: &'a [Stmt]) -> bool {
        stmts.iter().all(|stmt| stmt.broken || self.code_stmt(stmt))
    }

    /// `false` once the budget is used up.
    fn code_stmt(&mut self, stmt: &'a Stmt) -> bool {
        match &stmt.kind {
            StmtKind::Let(l) => {
                self.code_let(stmt, l);
            }
            StmtKind::Gen(body) => return self.run_effects(body),
            StmtKind::If {
                condition,
                then,
                otherwise,
            } => {
                let value = self.eval(condition);
                match self.decided(&value, condition.span) {
                    Some(true) => return self.run_effects(then),
                    Some(false) => return self.run_effects(otherwise),
                    None if value.is_error() => {}
                    None => self.too_late(&value, condition.span),
                }
            }
            StmtKind::For { bindings, body } => return self.each(stmt, bindings, body),
            _ => self.effect(stmt),
        }
        self.steps < self.budget()
    }

    fn code_let(&mut self, stmt: &'a Stmt, l: &'a Let) {
        let value = self.let_value(stmt, l);
        self.bind(&l.pattern, &value);
    }

    fn each(&mut self, stmt: &'a Stmt, bindings: &'a [ForBinding], body: &'a [Stmt]) -> bool {
        let Some((first, rest)) = bindings.split_first() else {
            return self.run_effects(body);
        };
        let over = self.eval(&first.over);
        let Some(items) = self.turns(&over, first.over.span) else {
            if !over.is_error() {
                self.too_late(&over, first.over.span);
            }
            return true;
        };
        for (_, item) in items {
            if !self.step(stmt.span) {
                return false;
            }
            self.bind(&first.pattern, &item);
            if let Some(filter) = &first.filter {
                self.elements.push(item);
                let keep = self.eval(filter);
                self.elements.pop();
                match self.decided(&keep, filter.span) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => {
                        if !keep.is_error() {
                            self.too_late(&keep, filter.span);
                        }
                        return true;
                    }
                }
            }
            if !self.each(stmt, rest, body) {
                return false;
            }
        }
        true
    }

    /// The value of the first arm whose pattern matches.
    pub(super) fn match_arms(&mut self, value: &Value, arms: &'a [Arm]) -> Value {
        if value.is_error() {
            return Value::Error;
        }
        for arm in arms {
            match self.bind(&arm.pattern, value) {
                Some(true) => {
                    return match &arm.body {
                        Body::Expr(e) => self.eval(e),
                        Body::Block(stmts) => self.run(stmts),
                    };
                }
                Some(false) => {}
                None => return self.later(value, Phase::Fields),
            }
        }
        Value::Error
    }

    /// A file-level `let`, or one without an instance: its value, per key where the type is a collection.
    pub(in super::super) fn plain_let(&mut self, l: &'a Let) -> Value {
        match &l.ty {
            Some(ty) => self.typed_let(l, ty),
            None => self.eval(&l.value),
        }
    }

    /// Reports two objects with one path (spec 8.7).
    pub(super) fn claim(&mut self, path: &super::Path, at: zap_base::diag::Span) -> bool {
        let loc = self.w.loc(self.file, at);
        match self.body.claim(path, loc) {
            // Two declarations of one name are a finding of the front end.
            Some(_) if !self.body.code => false,
            None => true,
            Some(first) => {
                let message = format!("there is already an object `{path}`");
                let finding = super::Finding::error(codes::GEN_DUPLICATE_PATH, loc, message);
                self.out.findings.push(finding.with_label(first, "the first one"));
                false
            }
        }
    }
}

/// The call that makes the instances of a `let`, and its port block; `None` for any other value.
pub(super) fn instance_call(e: &Expr) -> Option<&Expr> {
    match &e.kind {
        ExprKind::Call { .. } => Some(e),
        ExprKind::With {
            base, update: false, ..
        } => instance_call(base),
        ExprKind::Because { value, .. } | ExprKind::Prefer { value, .. } => instance_call(value),
        _ => None,
    }
}
