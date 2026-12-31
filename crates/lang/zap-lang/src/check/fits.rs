//! Whether a value fits a place (spec sections 4.3 and 4.4), and type parameters.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::diag::Code;
use zap_syntax::ast::{Expr, ExprKind, UnaryOp};

use super::super::codes;
use super::super::program::DefId;
use super::super::ty::{Key, Ty};
use super::Checker;

pub(in super::super) type Bindings = BTreeMap<String, Ty>;

/// `ty` with its type parameters replaced; one without a binding stays open.
pub(in super::super) fn substitute(ty: &Ty, to: &Bindings) -> Ty {
    let of = |t: &Arc<Ty>| Arc::new(substitute(t, to));
    let all = |ts: &Arc<[Ty]>| ts.iter().map(|t| substitute(t, to)).collect();
    match ty {
        Ty::Param(name) => to.get(&**name).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Choice(t) => Ty::Choice(of(t)),
        Ty::Option(t) => Ty::Option(of(t)),
        Ty::List(t) => Ty::List(of(t)),
        Ty::Set(t) => Ty::Set(of(t)),
        Ty::Prefer(t) => Ty::Prefer(of(t)),
        Ty::TypeName(t) => Ty::TypeName(of(t)),
        Ty::Map(Key::Of(k), t) => Ty::Map(Key::Of(of(k)), of(t)),
        Ty::Map(key, t) => Ty::Map(key.clone(), of(t)),
        Ty::Tuple(ts) => Ty::Tuple(all(ts)),
        Ty::Fn(ts, r) => Ty::Fn(all(ts), of(r)),
        Ty::Struct(def, ts) => Ty::Struct(*def, all(ts)),
        Ty::Enum(def, ts) => Ty::Enum(*def, all(ts)),
        other => other.clone(),
    }
}

/// Binds the type parameters of `want` from the type of a value; the first binding counts.
pub(super) fn infer_params(want: &Ty, got: &Ty, to: &mut Bindings) {
    match (want, got) {
        (Ty::Param(name), got) => {
            if !matches!(got, Ty::Error | Ty::Param(_)) {
                to.entry(name.to_string()).or_insert_with(|| got.clone());
            }
        }
        (Ty::Option(a), Ty::Option(b))
        | (Ty::Choice(a), Ty::Choice(b))
        | (Ty::List(a) | Ty::Set(a), Ty::List(b) | Ty::Set(b) | Ty::Map(_, b))
        | (Ty::Prefer(a), Ty::Prefer(b))
        | (Ty::TypeName(a), Ty::TypeName(b)) => infer_params(a, b, to),
        (Ty::Set(a), Ty::Module(def)) => infer_params(a, &Ty::Instance(*def), to),
        (Ty::Map(k, a), Ty::Map(l, b)) => {
            if let (Key::Of(k), Key::Of(l)) = (k, l) {
                infer_params(k, l, to);
            }
            infer_params(a, b, to);
        }
        (Ty::Tuple(a), Ty::Tuple(b)) => a.iter().zip(b.iter()).for_each(|(a, b)| infer_params(a, b, to)),
        (Ty::Fn(a, r), Ty::Fn(b, s)) => {
            a.iter().zip(b.iter()).for_each(|(a, b)| infer_params(a, b, to));
            infer_params(r, s, to);
        }
        (Ty::Struct(a, x), Ty::Struct(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) if a == b => {
            x.iter().zip(y.iter()).for_each(|(a, b)| infer_params(a, b, to));
        }
        (Ty::Option(a) | Ty::Choice(a) | Ty::Set(a) | Ty::Prefer(a), b) => infer_params(a, b, to),
        _ => {}
    }
}

/// A whole number as written, also negative or a range of two.
fn is_int_literal(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Number(_) => true,
        ExprKind::Unary {
            op: UnaryOp::Neg | UnaryOp::AtLeast | UnaryOp::AtMost,
            operand,
        } => is_int_literal(operand),
        ExprKind::Binary { left, right, .. } => is_int_literal(left) && is_int_literal(right),
        ExprKind::If { then, otherwise, .. } => is_int_literal(then) && is_int_literal(otherwise),
        ExprKind::Because { value, .. } | ExprKind::Prefer { value, .. } => is_int_literal(value),
        _ => false,
    }
}

impl<'p> Checker<'p> {
    /// The type of `e`, checked against `want`.
    pub(super) fn check(&mut self, e: &'p Expr, want: &Ty) -> Ty {
        let got = self.infer(e, Some(want));
        self.fit(e, &got, want)
    }

    /// `got`, or an error with a finding where it does not fit.
    pub(super) fn fit(&mut self, e: &'p Expr, got: &Ty, want: &Ty) -> Ty {
        if let (Ty::Module(def), Ty::AnyModule(sig)) = (got, want) {
            return match self.lacks(*def, sig) {
                Some(what) => {
                    let name = self.p.def(*def).name.clone();
                    self.error(codes::KIND_SIGNATURE, e.span, format!("`{name}` {what}"));
                    Ty::Error
                }
                None => got.clone(),
            };
        }
        if self.fits(got, want, Some(e)) {
            let text = matches!(want.plain(), Ty::Struct(def, _) if Some(*def) == self.std.text);
            if text && matches!(e.kind, ExprKind::String(_)) {
                self.speaks(e);
            }
            return got.clone();
        }
        let message = format!("expected {}, found {}", self.show(want), self.show(got));
        self.error(mismatch_code(got, want), e.span, message);
        Ty::Error
    }

    /// What a module lacks of a signature (spec 6.5).
    fn lacks(&mut self, def: DefId, sig: &super::super::ty::Signature) -> Option<String> {
        let module = self.module(def);
        if let Some(kind) = &sig.kind
            && module.kind.as_ref().is_some_and(|k| k.name != *kind)
        {
            return Some(format!("is no {kind}"));
        }
        for (name, ty) in &sig.ports {
            match module.port(name) {
                Some(port) if ty.as_ref().is_none_or(|ty| self.fits(&port.ty, ty, None)) => {}
                Some(_) => return Some(format!("has a port `{name}` of another type")),
                None if module.open => {}
                None => return Some(format!("has no port `{name}`")),
            }
        }
        let params = module
            .params
            .iter()
            .filter_map(|p| Some((p.name.as_deref()?, &p.ty)));
        let params: BTreeMap<&str, &Ty> = params.collect();
        let outs = module.outs.iter().map(|m| (m.name.as_str(), &m.ty)).collect();
        for (what, wanted, has) in [("parameter", &sig.params, params), ("out", &sig.outs, outs)] {
            for (name, ty) in wanted {
                match has.get(name.as_str()) {
                    Some(t) if ty.as_ref().is_none_or(|ty| self.fits(t, ty, None)) => {}
                    Some(_) => return Some(format!("has a {what} `{name}` of another type")),
                    None => return Some(format!("has no {what} `{name}`")),
                }
            }
        }
        None
    }

    /// Whether a value of type `got` fits where `want` is expected. `e` is the value itself, for the conversions of
    /// literals.
    pub(super) fn fits(&mut self, got: &Ty, want: &Ty, e: Option<&Expr>) -> bool {
        if got.is_open() || want.is_open() || got == want {
            return true;
        }
        match (got, want) {
            (Ty::Option(a), Ty::Option(b)) | (Ty::Choice(a), Ty::Choice(b)) => self.fits(a, b, None),
            (_, Ty::Option(b) | Ty::Choice(b)) => self.fits(got, b, e),
            (_, Ty::Prefer(b)) => matches!(got, Ty::Fn(..)) || self.fits(got, b, e),
            (Ty::Int, Ty::Quantity(dim)) => dim.is_ratio() && e.is_some_and(is_int_literal),
            (Ty::Pattern, Ty::List(b) | Ty::Set(b)) => {
                let point = self.point();
                self.fits(&point, b, None)
            }
            (Ty::List(a), Ty::List(b)) => self.fits(a, b, None),
            // What names objects may be nested: a set has no order and no keys.
            (Ty::List(a) | Ty::Set(a) | Ty::Map(_, a), Ty::Set(b)) => {
                self.fits(a, b, None)
                    || (a.element().is_some() || matches!(**a, Ty::Module(_))) && self.fits(a, want, None)
            }
            (Ty::Module(def), Ty::Set(b)) => self.fits(&Ty::Instance(*def), b, None),
            (_, Ty::Set(b)) => self.fits(got, b, e),
            (Ty::Map(k, a), Ty::Map(l, b)) => {
                let keys = match (k, l) {
                    (Key::Of(k), Key::Of(l)) => self.fits(k, l, None),
                    (Key::Names(_), Key::Of(l)) => **l == Ty::String || l.is_open(),
                    (Key::Names(k), Key::Names(l)) => k == l,
                    (Key::Of(_), Key::Names(_)) => false,
                };
                keys && self.fits(a, b, None)
            }
            (Ty::Tuple(a), Ty::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| self.fits(a, b, None))
            }
            (Ty::Fn(a, r), Ty::Fn(b, s)) => {
                a.len() == b.len()
                    && a.iter().zip(b.iter()).all(|(a, b)| self.fits(b, a, None))
                    && self.fits(r, s, None)
            }
            (Ty::Struct(a, x), Ty::Struct(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) if a == b => {
                x.iter().zip(y.iter()).all(|(x, y)| self.fits(x, y, None))
            }
            (Ty::String, Ty::Template) => true,
            (_, Ty::Struct(def, _)) if Some(*def) == self.std.text => *got == Ty::String,
            (_, Ty::Struct(def, _)) if Some(*def) == self.std.pad => match got {
                Ty::Int | Ty::String => true,
                // `[]`: a pin the pattern has no pad for.
                Ty::List(t) => matches!(**t, Ty::Int | Ty::String | Ty::Any | Ty::Error),
                _ => false,
            },
            (Ty::TypeName(a), Ty::TypeName(b)) => self.fits(a, b, None),
            (Ty::Instance(a), Ty::Instance(b)) => self.derives(*a, *b),
            (Ty::Instance(_) | Ty::AnyInstance, Ty::Instance(_) | Ty::AnyInstance) => true,
            (Ty::Module(_) | Ty::AnyModule(_) | Ty::Context, Ty::AnyModule(_)) => true,
            (Ty::Sketch(_), Ty::Sketch(_)) => true,
            (_, Ty::Fragment) => self.is_effect(got) || self.is_object(got),
            (Ty::Subject, _) if want.is_subject() => true,
            (_, Ty::Conn | Ty::Pin) => matches!(got, Ty::Net(_) | Ty::Conn | Ty::Pin),
            (Ty::Conn | Ty::Pin, Ty::Net(_)) => true,
            (_, Ty::Subject) => {
                self.is_object(got)
                    || self.is_fact(got)
                    || got.is_subject()
                    || matches!(got, Ty::Interface(_) | Ty::Meaning)
                    || matches!(got, Ty::Quantity(_)) && e.is_some_and(is_path)
                    || got.element().is_some_and(|t| self.fits(t, want, None))
            }
            (_, Ty::Anchor) => self.is_point(got) || self.is_object(got),
            (_, Ty::Directed) => *got == Ty::Curve || self.is_track(got),
            (_, Ty::Placeable) => {
                matches!(
                    got,
                    Ty::Region | Ty::Curve | Ty::Anchor | Ty::Directed | Ty::Meaning
                ) || self.is_object(got)
                    || self.is_track(got)
                    || self.is_point(got)
            }
            _ => false,
        }
    }

    /// An instance, a net, a port or a pin.
    pub(super) fn is_object(&self, ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Instance(_) | Ty::AnyInstance | Ty::Net(_) | Ty::Conn | Ty::Pin
        )
    }

    /// The elements of a type that names objects where a set of them is asked for: a module is its instances, an object is
    /// itself, a collection is what is in it at any depth.
    pub(super) fn objects(&self, ty: &Ty) -> Option<Ty> {
        match ty {
            Ty::Module(def) => Some(Ty::Instance(*def)),
            Ty::Interface(_) => Some(Ty::Conn),
            Ty::Subject => Some(Ty::Subject),
            Ty::List(t) | Ty::Set(t) | Ty::Map(_, t) => self.objects(t),
            t => self.is_object(t).then(|| t.clone()),
        }
    }

    /// The type of the elements of two sets of objects together.
    pub(super) fn together(&mut self, a: &Ty, b: &Ty) -> Ty {
        let is_part = |t: &Ty| matches!(t, Ty::Instance(_) | Ty::AnyInstance);
        match (a, b) {
            (Ty::Subject, _) | (_, Ty::Subject) => Ty::Subject,
            (Ty::AnyInstance, b) | (b, Ty::AnyInstance) if is_part(b) => Ty::AnyInstance,
            (a, b) if is_part(a) != is_part(b) => Ty::Subject,
            (a, b) if self.fits(b, a, None) => a.clone(),
            (a, b) if self.fits(a, b, None) => b.clone(),
            (a, _) if is_part(a) => Ty::AnyInstance,
            _ => Ty::Conn,
        }
    }

    fn is_track(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Struct(def, _) if Some(*def) == self.std.track)
    }

    fn is_point(&self, ty: &Ty) -> bool {
        *ty == Ty::Anchor || *ty == self.point()
    }

    /// Whether `a` is `b` or derived from it.
    fn derives(&mut self, a: DefId, b: DefId) -> bool {
        let mut at = Some(a);
        while let Some(def) = at {
            if def == b {
                return true;
            }
            at = self.module(def).base.filter(|base| *base != def);
        }
        false
    }

    /// The facet of a fact type, also below a collection.
    pub(super) fn fact_facet(&mut self, ty: &Ty) -> Option<String> {
        match ty {
            Ty::Struct(def, _) => self.structure(*def).fact.clone(),
            Ty::Option(t) => self.fact_facet(t),
            t => self.fact_facet(&t.element()?.clone()),
        }
    }

    pub(super) fn is_fact(&mut self, ty: &Ty) -> bool {
        self.fact_facet(ty).is_some()
    }

    /// A statement of this type does something.
    pub(super) fn is_effect(&mut self, ty: &Ty) -> bool {
        match ty {
            Ty::Fragment => true,
            Ty::Tuple(items) => items.iter().all(|t| self.is_effect(t)),
            t if t.is_open() => true,
            t => self.is_fact(t) || t.element().is_some_and(|t| *t == Ty::Fragment || t.is_open()),
        }
    }
}

fn is_path(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Name(_) => true,
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => is_path(base),
        _ => false,
    }
}

/// Two dimensions that differ, or two types.
fn mismatch_code(got: &Ty, want: &Ty) -> Code {
    let below = |t: &Ty| match t.plain() {
        Ty::Prefer(t) => t.plain().clone(),
        t => t.clone(),
    };
    match (below(got), below(want)) {
        (Ty::Quantity(_), Ty::Quantity(_)) => codes::UNITS_MISMATCH,
        _ => codes::TYPE_MISMATCH,
    }
}
