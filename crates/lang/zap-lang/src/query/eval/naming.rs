//! What a `let` that only names something stands for, seen from outside its module. A context knows its root by paths
//! (spec section 10.1), and a name that a `let` binds to a part, a net or a member of a bundle is no path: its value is
//! read here from the statement, before the design is built.

use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{Expr, ExprKind, Let, ModuleBody, PatternKind, Stmt, StmtKind};

use super::super::super::Ref;
use super::super::super::program::{DefId, DefKind, FileIx, bound_names};
use super::super::super::ty::Ty;
use super::super::codes;
use super::super::fragment::Finding;
use super::super::path::Path;
use super::super::quantity::Quantity;
use super::super::value::{CellRef, PointRef, Refs, Struct, Sym, Value};
use super::super::world::World;
use super::Eval;
use super::code::instance_call;

/// The names on the way, against circles, and whether one of them has no value yet.
#[derive(Default)]
pub(super) struct Naming {
    open: Vec<Span>,
    hidden: bool,
}

impl<'a> Eval<'a, '_> {
    /// The object that the name of a module declared at `span` stands for, as a path from that module.
    pub(super) fn name_outside(&mut self, name: &str, span: Span, at: Span) -> Value {
        let value = self.named_by_let(name, span);
        if self.naming.open.is_empty() && std::mem::take(&mut self.naming.hidden) {
            let message = format!(
                "what `{name}` stands for is worked out while the design is built, and a context is known before"
            );
            let loc = self.w.loc(self.file, at);
            self.out
                .findings
                .push(Finding::error(codes::PHASE_TOO_LATE, loc, message).with_hint(
                    "name the part or the net itself, by the name of the `let` or `net` that makes it",
                ));
            return Value::Error;
        }
        value
    }

    /// The member `name` of the instance at `base`, whose module may only have it as another name.
    pub(super) fn member_outside(&mut self, base: &Value, of: &Expr, name: &str, at: Span) -> Option<Value> {
        let (Value::Object(around), Some(Ty::Instance(def))) = (base.plain(), self.ty(of).map(Ty::plain))
        else {
            return None;
        };
        let span = inner_name(self.w, *def, name)?;
        let value = self.name_outside(name, span, at);
        Some(value.map_refs(&mut Below(around)))
    }

    fn named_by_let(&mut self, name: &str, span: Span) -> Value {
        if let Some(known) = self.locals.get(&span) {
            return known.clone();
        }
        let object = Value::Object(Path::name(name));
        let Some((file, l)) = binding(self.w, span) else {
            return object;
        };
        if self.w.is_wrong(l.value.span) {
            return object;
        }
        if self.naming.open.contains(&span) {
            return Value::Error;
        }
        self.naming.open.push(span);
        let value = match &l.pattern.kind {
            PatternKind::Name(_) if self.only_names(file, &l.value) => {
                self.in_file(file, |s| s.eval(&l.value))
            }
            PatternKind::Name(_) => {
                self.naming.hidden |= self.is_worked_out(file, &l.value);
                object
            }
            PatternKind::Indexed { .. } => object,
            _ if self.only_names(file, &l.value) => {
                self.in_file(file, |s| {
                    let value = s.eval(&l.value);
                    s.bind(&l.pattern, &value);
                });
                self.locals.get(&span).cloned().unwrap_or(Value::Error)
            }
            _ => {
                self.naming.hidden = true;
                Value::Error
            }
        };
        self.naming.open.pop();
        value
    }

    /// Whether an expression makes nothing and only names objects of its module.
    fn only_names(&self, file: FileIx, e: &Expr) -> bool {
        let all = |items: &[Expr]| items.iter().all(|e| self.only_names(file, e));
        match &e.kind {
            ExprKind::Name(_) => match self.w.reference(file, e.id) {
                Some(Ref::Local(_) | Ref::OwnPin(_)) => !self.is_plain(file, e),
                Some(Ref::Builtin(name)) => matches!(*name, "nets" | "ports" | "pins" | "instances" | "all"),
                _ => false,
            },
            ExprKind::Member { base, .. } => !self.is_plain(file, e) && self.only_names(file, base),
            ExprKind::Index { base, keys } => {
                self.only_names(file, base) && keys.iter().all(|k| self.is_fixed(file, k))
            }
            ExprKind::Tuple(items) | ExprKind::List(items) => all(items),
            ExprKind::Of { of, .. } => self.only_names(file, of),
            ExprKind::Where { query, .. } => self.only_names(file, query),
            ExprKind::Binary { left, right, .. } => {
                !self.is_plain(file, e) && self.only_names(file, left) && self.only_names(file, right)
            }
            ExprKind::Because { value, .. } => self.only_names(file, value),
            _ => false,
        }
    }

    /// A number, a condition or a text: no object of the design.
    fn is_plain(&self, file: FileIx, e: &Expr) -> bool {
        let ty = self.w.ty(file, e.id).map(Ty::plain);
        matches!(
            ty,
            Some(Ty::Quantity(_) | Ty::Bool | Ty::Int | Ty::String | Ty::Date)
        )
    }

    /// A key that does not depend on the arguments of the module.
    fn is_fixed(&self, file: FileIx, key: &Expr) -> bool {
        match &key.kind {
            ExprKind::Number(_) | ExprKind::String(_) | ExprKind::All => true,
            ExprKind::Name(_) => matches!(self.w.reference(file, key.id), Some(Ref::Variant(..))),
            ExprKind::Tuple(items) => items.iter().all(|k| self.is_fixed(file, k)),
            _ => false,
        }
    }

    /// Whether the value of a `let` is one or more objects that something else has made and that only elaboration
    /// finds: a choice, a call of a function.
    fn is_worked_out(&self, file: FileIx, e: &Expr) -> bool {
        let names_objects = self.w.ty(file, e.id).is_some_and(names_objects);
        let e = match &e.kind {
            ExprKind::Because { value, .. } | ExprKind::Prefer { value, .. } => value,
            _ => e,
        };
        let by_function = || {
            let Some(ExprKind::Call { callee, .. }) = instance_call(e).map(|c| &c.kind) else {
                return false;
            };
            match (&callee.kind, self.w.reference(file, callee.id)) {
                (_, Some(Ref::Def(def))) => {
                    self.w.program.def(*def).kind == DefKind::Fn && !self.w.is_kernel(*def, "assign")
                }
                (ExprKind::Member { .. }, _) => true,
                _ => false,
            }
        };
        let is_choice = matches!(
            e.kind,
            ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::Index { .. } | ExprKind::Member { .. }
        );
        names_objects && (is_choice || by_function())
    }
}

fn names_objects(ty: &Ty) -> bool {
    match ty {
        Ty::Net(_) | Ty::Interface(_) | Ty::Instance(_) => true,
        Ty::AnyInstance | Ty::Conn | Ty::Pin | Ty::Subject | Ty::Placeable => true,
        Ty::Option(of) | Ty::List(of) | Ty::Set(of) | Ty::Map(_, of) => names_objects(of),
        Ty::Tuple(items) => items.iter().any(names_objects),
        _ => false,
    }
}

/// The `let` that declares a name, and its file. Not one of a `for`: that has a name per turn.
fn binding<'a>(w: &World<'a>, span: Span) -> Option<(FileIx, &'a Let)> {
    fn search(stmts: &[Stmt], span: Span) -> Option<&Let> {
        let within = |of: Span| of.start <= span.start && span.end <= of.end;
        let stmt = stmts.iter().find(|s| within(s.span))?;
        match &stmt.kind {
            StmtKind::Let(l) => within(l.pattern.span).then_some(l),
            StmtKind::Module(m) => search(m.body.stmts(), span),
            StmtKind::When { body, .. } | StmtKind::Gen(body) | StmtKind::With { body: Some(body), .. } => {
                search(body, span)
            }
            StmtKind::If { then, otherwise, .. } => search(then, span).or_else(|| search(otherwise, span)),
            _ => None,
        }
    }
    let program = w.program;
    let file = program.file_ixs().find(|ix| program.file(*ix).id == span.file)?;
    Some((file, search(&program.file(file).ast.stmts, span)?))
}

/// Where a `let` of the body of a module declares a name.
fn inner_name(w: &World<'_>, mut def: DefId, name: &str) -> Option<Span> {
    while let (Some(ModuleBody::Derived(_)), Some(base)) = (
        w.module(def).map(|m| &m.body),
        w.signatures.modules.get(&def).and_then(|s| s.base),
    ) {
        def = base;
    }
    w.module(def)?.body.stmts().iter().find_map(|stmt| {
        let StmtKind::Let(l) = &stmt.kind else { return None };
        let mut names = Vec::new();
        bound_names(&l.pattern, &mut names);
        names.into_iter().find(|n| n.name == name).map(|n| n.span)
    })
}

/// The paths of an instance as the module around it has them.
struct Below<'p>(&'p Path);

impl Refs for Below<'_> {
    fn instance(&mut self, _: u32) -> Value {
        Value::Error
    }
    fn point(&mut self, _: PointRef) -> Value {
        Value::Error
    }
    fn cell(&mut self, _: CellRef, _: Option<&Arc<Quantity>>) -> Sym {
        Sym::Const(Quantity::ENTIRE)
    }
    fn object(&mut self, path: &Path) -> Value {
        Value::Object(self.0.join(path))
    }
    fn fact(&mut self, path: &Path, _: &Arc<Struct>) -> Value {
        Value::Object(self.0.join(path))
    }
}
