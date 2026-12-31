//! The functions a statement holds, to find one again by its number.

use zap_syntax::ast::{
    Arg, Attach, Body, Change, Expr, ExprKind, MeaningMember, MeaningRef, ModuleBody, Param, Record, Stmt,
    StmtKind, VariantData,
};

/// The lambdas and query conditions of a statement, in a fixed order.
pub(super) fn functions(stmt: &Stmt) -> Vec<&Expr> {
    let mut walk = Walk::default();
    walk.stmt(stmt);
    walk.found
}

/// The patches of a module in source order, those in its blocks included.
pub(super) fn patches(stmt: &Stmt) -> Vec<&Stmt> {
    fn block<'a>(stmts: &'a [Stmt], out: &mut Vec<&'a Stmt>) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Default { .. }
                | StmtKind::Override { .. }
                | StmtKind::Disconnect(_)
                | StmtKind::Transform { .. } => out.push(stmt),
                StmtKind::When { body, .. }
                | StmtKind::With { body: Some(body), .. }
                | StmtKind::Gen(body)
                | StmtKind::For { body, .. } => block(body, out),
                StmtKind::If { then, otherwise, .. } => {
                    block(then, out);
                    block(otherwise, out);
                }
                StmtKind::Expr(e) => {
                    if let ExprKind::Match { arms, .. } = &e.kind {
                        for arm in arms {
                            if let Body::Block(stmts) = &arm.body {
                                block(stmts, out);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    if let StmtKind::Module(m) = &stmt.kind {
        block(m.body.stmts(), &mut out);
    }
    out
}

/// Every expression in `e`, itself first.
pub(in super::super) fn within(e: &Expr) -> Vec<&Expr> {
    let mut walk = Walk::default();
    walk.expr(e);
    walk.every
}
/// Every expression in a statement.
pub(super) fn expressions(stmt: &Stmt) -> Vec<&Expr> {
    let mut walk = Walk::default();
    walk.stmt(stmt);
    walk.every
}

/// The expressions of a statement that are names.
pub(super) fn names(stmt: &Stmt) -> Vec<&Expr> {
    let mut walk = Walk::default();
    walk.stmt(stmt);
    walk.names
}

/// The names in an expression.
pub(super) fn names_in(e: &Expr) -> Vec<&Expr> {
    let mut walk = Walk::default();
    walk.expr(e);
    walk.names
}

#[derive(Default)]
struct Walk<'a> {
    found: Vec<&'a Expr>,
    every: Vec<&'a Expr>,
    names: Vec<&'a Expr>,
}

impl<'a> Walk<'a> {
    fn block(&mut self, stmts: &'a [Stmt]) {
        stmts.iter().for_each(|s| self.stmt(s));
    }

    fn body(&mut self, body: &'a Body) {
        match body {
            Body::Expr(e) => self.expr(e),
            Body::Block(stmts) => self.block(stmts),
        }
    }

    fn expr(&mut self, e: &'a Expr) {
        self.every.push(e);
        match &e.kind {
            ExprKind::Name(_) => self.names.push(e),
            ExprKind::Lambda { body, .. } => {
                self.found.push(e);
                self.body(body);
            }
            ExprKind::Match { value, arms } => {
                self.expr(value);
                arms.iter().for_each(|a| self.body(&a.body));
            }
            kind => {
                if let ExprKind::Where { condition, .. } = kind {
                    self.found.push(condition);
                }
                let mut parts = Vec::new();
                e.for_each_child(&mut |part| parts.push(part));
                parts.into_iter().for_each(|part| self.expr(part));
            }
        }
    }

    fn exprs(&mut self, items: impl IntoIterator<Item = &'a Expr>) {
        items.into_iter().for_each(|e| self.expr(e));
    }

    fn args(&mut self, args: &'a [Arg]) {
        self.exprs(args.iter().map(|a| &a.value));
    }

    fn record(&mut self, record: &'a Record) {
        use zap_syntax::ast::EntryKind as E;
        for entry in &record.entries {
            match &entry.kind {
                E::Rest => {}
                E::Spread(e) | E::Value(e) | E::Named { value: e, .. } => self.expr(e),
                E::Keyed { key: a, value: b } | E::Replace { target: a, value: b } => self.exprs([a, b]),
            }
        }
    }

    fn params(&mut self, params: &'a [Param]) {
        self.exprs(params.iter().filter_map(|p| p.default.as_ref()));
    }

    fn meanings(&mut self, meanings: &'a [MeaningRef]) {
        meanings
            .iter()
            .filter_map(|m| m.args.as_ref())
            .for_each(|a| self.args(a));
    }

    fn attach(&mut self, attach: &'a Attach) {
        self.meanings(&attach.is);
        self.meanings(attach.can.as_deref().unwrap_or(&[]));
        self.exprs(&attach.title);
    }

    fn members(&mut self, members: &'a [MeaningMember]) {
        for member in members {
            self.meanings(&member.parents);
            self.members(&member.members);
            self.block(&member.body);
        }
    }

    fn stmt(&mut self, stmt: &'a Stmt) {
        use StmtKind as S;
        match &stmt.kind {
            S::Use(_) | S::Alias(_) | S::Pairs(_) | S::Error => {}
            S::Module(m) => {
                self.params(m.params.as_deref().unwrap_or(&[]));
                self.exprs(m.extends.iter().chain(&m.subject).chain(&m.title).chain(&m.from));
                self.meanings(&m.is);
                match &m.body {
                    ModuleBody::Derived(e) => self.expr(e),
                    body => self.block(body.stmts()),
                }
            }
            S::Kind(k) => self.exprs(k.properties.iter().map(|(_, e)| e)),
            S::Struct(s) => self.params(&s.fields),
            S::Enum(e) => {
                for variant in &e.variants {
                    if let VariantData::Call(data) | VariantData::Record(data) = &variant.data {
                        self.params(data);
                    }
                }
            }
            S::Interface(i) => {
                self.params(&i.params);
                for net in &i.nets {
                    self.attach(&net.attach);
                    net.record.iter().for_each(|r| self.record(r));
                }
                for member in &i.members {
                    self.attach(&member.attach);
                    self.exprs(&member.default);
                }
                self.exprs(i.relations.iter().flat_map(|r| [&r.left, &r.right]));
            }
            S::Connection(c) => {
                self.exprs(c.fields.iter().flat_map(|f| f.title.iter().chain(&f.default)));
            }
            S::Meaning(m) => {
                self.params(&m.params);
                self.meanings(&m.parents);
                self.exprs(m.title.iter().chain(&m.derived));
                self.members(&m.members);
                self.block(&m.body);
            }
            S::Exclusive(meanings) => self.meanings(meanings),
            S::Dim { value, .. } => self.exprs(value),
            S::Unit(u) => self.exprs(std::iter::once(&u.value).chain(&u.offset)),
            S::Fn(f) => {
                self.params(&f.params);
                self.block(f.body.as_deref().unwrap_or(&[]));
                self.exprs(&f.from);
            }
            S::Port(p) => {
                self.attach(&p.attach);
                p.record.iter().for_each(|r| self.record(r));
            }
            S::Net(n) => {
                self.attach(&n.attach);
                n.record.iter().for_each(|r| self.record(r));
            }
            S::Let(l) => self.expr(&l.value),
            S::Connect(points) | S::Chain(points) => self.exprs(points),
            S::Out(o) => self.exprs(o.title.iter().chain(&o.value)),
            S::When { condition, body } => {
                self.expr(condition);
                self.block(body);
            }
            S::With { value, body, .. } => {
                self.expr(value);
                self.block(body.as_deref().unwrap_or(&[]));
            }
            S::Default { call, filter } => self.exprs(std::iter::once(call).chain(filter)),
            S::Override { target, change } => {
                self.expr(target);
                match change {
                    Change::Set(record) => self.record(record),
                    Change::Replace(e) => self.expr(e),
                }
            }
            S::Disconnect(args) => self.args(args),
            S::Transform {
                target: a,
                function: b,
            }
            | S::Moved { old: a, new: b } => self.exprs([a, b]),
            S::Relation(r) => self.exprs([&r.left, &r.right]),
            S::Prefixes { value: e, .. }
            | S::Entry { value: e, .. }
            | S::Text { value: e, .. }
            | S::PortAll(e)
            | S::Assert(e)
            | S::Expr(e) => self.expr(e),
            S::Gen(body) => self.block(body),
            S::If {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition);
                self.block(then);
                self.block(otherwise);
            }
            S::For { bindings, body } => {
                self.exprs(
                    bindings
                        .iter()
                        .flat_map(|b| std::iter::once(&b.over).chain(&b.filter)),
                );
                self.block(body);
            }
        }
    }
}
