//! Every expression of a statement, those in its blocks included.

use zap_syntax::ast::{
    Attach, Body, Change, EntryKind, Expr, ExprKind, ModuleBody, Param, Record, Stmt, StmtKind, TypeExpr,
    TypeKind, UseNames, VariantData,
};

/// What a visitor is shown.
#[derive(Clone, Copy)]
pub(super) enum Item<'a> {
    Expr(&'a Expr),
    /// The name of a type.
    Type(&'a [zap_syntax::ast::Ident]),
    /// A name a `use` brings.
    Import(&'a zap_syntax::ast::Ident),
    Stmt(&'a Stmt),
}

type See<'a, 's> = &'s mut dyn FnMut(Item<'a>);

pub(super) fn exprs<'a>(stmt: &'a Stmt, see: &mut dyn FnMut(&'a Expr)) {
    statement(stmt, &mut |item| {
        if let Item::Expr(e) = item {
            see(e);
        }
    });
}

pub(super) fn statements<'a>(stmts: &'a [Stmt], see: See<'a, '_>) {
    stmts.iter().for_each(|s| statement(s, see));
}

pub(super) fn expr<'a>(e: &'a Expr, see: See<'a, '_>) {
    see(Item::Expr(e));
    e.for_each_child(&mut |child| expr(child, see));
    // The blocks an expression carries.
    match &e.kind {
        ExprKind::Sketch(stmts) => statements(stmts, see),
        ExprKind::Match { arms, .. } => {
            for arm in arms {
                if let Body::Block(stmts) = &arm.body {
                    statements(stmts, see);
                }
            }
        }
        ExprKind::Lambda { body, params } => {
            params
                .iter()
                .filter_map(|(_, ty)| ty.as_ref())
                .for_each(|t| ty_expr(t, see));
            if let Body::Block(stmts) = &**body {
                statements(stmts, see);
            }
        }
        _ => {}
    }
}

fn ty_expr<'a>(ty: &'a TypeExpr, see: See<'a, '_>) {
    match &ty.kind {
        TypeKind::Path { path, types, args } => {
            see(Item::Type(path));
            types.iter().for_each(|t| ty_expr(t, see));
            args.iter().flatten().for_each(|a| expr(&a.value, see));
        }
        TypeKind::List { element, len } => {
            ty_expr(element, see);
            len.iter().for_each(|e| expr(e, see));
        }
        TypeKind::Map { key, value } => {
            match &**key {
                zap_syntax::ast::MapKey::Type(t) => ty_expr(t, see),
                zap_syntax::ast::MapKey::Keys(e) => expr(e, see),
            }
            ty_expr(value, see);
        }
        TypeKind::Tuple(items) => items.iter().for_each(|t| ty_expr(t, see)),
        TypeKind::Fn { params, result } => {
            params.iter().for_each(|t| ty_expr(t, see));
            ty_expr(result, see);
        }
        TypeKind::Module(_) | TypeKind::Error => {}
    }
}

fn param<'a>(p: &'a Param, see: See<'a, '_>) {
    ty_expr(&p.ty, see);
    p.default.iter().for_each(|e| expr(e, see));
}

fn attach<'a>(a: &'a Attach, see: See<'a, '_>) {
    let meanings = a.is.iter().chain(a.can.iter().flatten());
    meanings
        .flat_map(|m| m.args.iter().flatten())
        .for_each(|a| expr(&a.value, see));
    a.title.iter().for_each(|e| expr(e, see));
}

fn record<'a>(r: &'a Record, see: See<'a, '_>) {
    for entry in &r.entries {
        match &entry.kind {
            EntryKind::Rest => {}
            EntryKind::Spread(e) | EntryKind::Value(e) | EntryKind::Named { value: e, .. } => expr(e, see),
            EntryKind::Keyed { key: a, value: b } | EntryKind::Replace { target: a, value: b } => {
                expr(a, see);
                expr(b, see);
            }
        }
    }
}

pub(super) fn statement<'a>(stmt: &'a Stmt, see: See<'a, '_>) {
    see(Item::Stmt(stmt));
    match &stmt.kind {
        StmtKind::Use(u) => {
            if let UseNames::List(names) = &u.names {
                names.iter().for_each(|n| see(Item::Import(n)));
            }
        }
        StmtKind::Module(m) => {
            m.params.iter().flatten().for_each(|p| param(p, see));
            [&m.extends, &m.subject, &m.title, &m.from]
                .into_iter()
                .flatten()
                .for_each(|e| expr(e, see));
            match &m.body {
                ModuleBody::Derived(e) => expr(e, see),
                body => statements(body.stmts(), see),
            }
        }
        StmtKind::Struct(s) => s.fields.iter().for_each(|p| param(p, see)),
        StmtKind::Enum(e) => {
            for variant in &e.variants {
                if let VariantData::Call(data) | VariantData::Record(data) = &variant.data {
                    data.iter().for_each(|p| param(p, see));
                }
            }
        }
        StmtKind::Alias(a) => ty_expr(&a.ty, see),
        StmtKind::Interface(i) => {
            i.params.iter().for_each(|p| param(p, see));
            for net in &i.nets {
                net.ty.iter().for_each(|t| ty_expr(t, see));
                attach(&net.attach, see);
            }
            for m in &i.members {
                ty_expr(&m.ty, see);
                attach(&m.attach, see);
                m.default.iter().for_each(|e| expr(e, see));
            }
            for r in &i.relations {
                expr(&r.left, see);
                expr(&r.right, see);
            }
        }
        StmtKind::Connection(c) => {
            for f in &c.fields {
                ty_expr(&f.ty, see);
                f.default.iter().for_each(|e| expr(e, see));
            }
        }
        StmtKind::Meaning(m) => {
            m.params.iter().for_each(|p| param(p, see));
            m.derived.iter().for_each(|e| expr(e, see));
            statements(&m.body, see);
        }
        StmtKind::Fn(f) => {
            f.params.iter().for_each(|p| param(p, see));
            f.result.iter().for_each(|t| ty_expr(t, see));
            statements(f.body.as_deref().unwrap_or(&[]), see);
        }
        StmtKind::Dim { value, .. } => value.iter().for_each(|e| expr(e, see)),
        StmtKind::Prefixes { value, .. } | StmtKind::Entry { value, .. } | StmtKind::Text { value, .. } => {
            expr(value, see);
        }
        StmtKind::Unit(u) => expr(&u.value, see),
        StmtKind::Port(p) => {
            ty_expr(&p.ty, see);
            attach(&p.attach, see);
            p.record.iter().for_each(|r| record(r, see));
        }
        StmtKind::Net(n) => {
            n.ty.iter().for_each(|t| ty_expr(t, see));
            attach(&n.attach, see);
            n.record.iter().for_each(|r| record(r, see));
        }
        StmtKind::Let(l) => {
            l.ty.iter().for_each(|t| ty_expr(t, see));
            expr(&l.value, see);
        }
        StmtKind::Connect(items) | StmtKind::Chain(items) => items.iter().for_each(|e| expr(e, see)),
        StmtKind::PortAll(e) | StmtKind::Assert(e) | StmtKind::Expr(e) => expr(e, see),
        StmtKind::Out(o) => {
            ty_expr(&o.ty, see);
            o.value.iter().for_each(|e| expr(e, see));
        }
        StmtKind::When { condition, body } => {
            expr(condition, see);
            statements(body, see);
        }
        StmtKind::With { value, body, .. } => {
            expr(value, see);
            statements(body.as_deref().unwrap_or(&[]), see);
        }
        StmtKind::Default { call, filter } => {
            expr(call, see);
            filter.iter().for_each(|e| expr(e, see));
        }
        StmtKind::Override { target, change } => {
            expr(target, see);
            match change {
                Change::Set(r) => record(r, see),
                Change::Replace(e) => expr(e, see),
            }
        }
        StmtKind::Disconnect(args) => args.iter().for_each(|a| expr(&a.value, see)),
        StmtKind::Transform {
            target: a,
            function: b,
        }
        | StmtKind::Moved { old: a, new: b } => {
            expr(a, see);
            expr(b, see);
        }
        StmtKind::Relation(r) => {
            expr(&r.left, see);
            expr(&r.right, see);
        }
        StmtKind::Gen(body) => statements(body, see),
        StmtKind::If {
            condition,
            then,
            otherwise,
        } => {
            expr(condition, see);
            statements(then, see);
            statements(otherwise, see);
        }
        StmtKind::For { bindings, body } => {
            for b in bindings {
                expr(&b.over, see);
                b.filter.iter().for_each(|e| expr(e, see));
            }
            statements(body, see);
        }
        StmtKind::Kind(_) | StmtKind::Exclusive(_) | StmtKind::Pairs(_) | StmtKind::Error => {}
    }
}
