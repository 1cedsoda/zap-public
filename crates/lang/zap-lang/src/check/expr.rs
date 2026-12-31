//! Expressions.

use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{
    self, Arg, BinaryOp, EntryKind, Expr, ExprKind, FactRef, Ident, MeaningRef, Record, Site, StringPart,
    UnaryOp,
};

use super::super::program::{DefId, DefKind, Facet, Found, Space};
use super::super::sig::ParamSig;
use super::super::ty::{Dim, Key, Ty};
use super::super::units::whole;
use super::super::{Ref, codes};
use super::args::{Call, bound};
use super::chain::root as first_name;
use super::fits::{Bindings, substitute};
use super::{Checker, Frame, Local};

/// The built-in functions (spec sections 4.7 and 5.5).
const FUNCTIONS: [&str; 14] = [
    "min", "max", "abs", "sqrt", "exp", "log10", "sin", "cos", "floor", "ceil", "round", "rem", "same",
    "keys",
];
/// The queries over a scope and below (spec section 9.7).
const QUERIES: [&str; 6] = ["nets", "ports", "instances", "pins", "tracks", "all"];
/// The wishes and shapes of spec section 5.6.
const WISHES: [&str; 7] = ["lower", "higher", "any", "toward", "away_from", "band", "steps"];
const SHAPES: [&str; 4] = ["linear", "exp", "asymptotic", "step"];

fn known(names: &[&'static str], name: &str) -> Option<&'static str> {
    names.iter().copied().find(|n| *n == name)
}

/// The nominal, minimum and maximum of a range in its plain form.
const RANGE: [&str; 3] = ["min", "max", "nominal"];

impl<'p> Checker<'p> {
    /// The type of `e`. `want` is what its place expects: it finds variants and literals, but a value that does not fit is
    /// the matter of [`Checker::check`].
    pub(super) fn infer(&mut self, e: &'p Expr, want: Option<&Ty>) -> Ty {
        let instance = std::mem::take(&mut self.instance);
        self.lifting = std::mem::take(&mut self.lifts);
        let ty = self.expr(e, want, instance);
        self.record(e.id, &ty);
        ty
    }

    fn expr(&mut self, e: &'p Expr, want: Option<&Ty>, instance: bool) -> Ty {
        match &e.kind {
            ExprKind::Number(n) => {
                if n.contains(['.', 'e', 'E']) {
                    Ty::ratio()
                } else {
                    Ty::Int
                }
            }
            ExprKind::Quantity { suffix, .. } => self.quantity(e, suffix),
            ExprKind::Date(_) => Ty::Date,
            ExprKind::Bool(_) => Ty::Bool,
            ExprKind::Nc => {
                self.error(
                    codes::TYPE_MISMATCH,
                    e.span,
                    "`nc` stands only in a port block or after a port's `=`",
                );
                Ty::Error
            }
            ExprKind::String(parts) => {
                // The placeholders of a template are filled by its reader.
                if want.map(Ty::plain) != Some(&Ty::Template) {
                    for part in parts {
                        if let StringPart::Expr(e) = part {
                            self.infer(e, None);
                        }
                    }
                }
                Ty::String
            }
            ExprKind::Name(path) => self.name(e, path, want),
            ExprKind::Tuple(items) => self.tuple(items, want),
            ExprKind::List(items) => self.list(items, want),
            ExprKind::Record(record) => self.map(e.span, record, want),
            ExprKind::With { base, record, update } => self.with(e, base, record, *update, want, instance),
            ExprKind::Call { callee, args } => self.call(e, callee, args, want, instance),
            ExprKind::Index { base, keys } => self.index(base, keys, want),
            ExprKind::Member { base, member } => {
                let of = self.infer(base, self.own_pins(want));
                match self.member(&of, &member.name) {
                    Some(ty) => ty,
                    None => {
                        self.unknown_member(&of, member);
                        Ty::Error
                    }
                }
            }
            ExprKind::Fact(fact) => {
                self.fact(fact);
                Ty::Any
            }
            ExprKind::Of { query, of } => {
                let name = query.as_name().map(|n| n.name.as_str());
                let got = self.infer(of, None);
                // `pins of n`: a net has pins too.
                let net = matches!(got, Ty::Conn | Ty::Net(_) | Ty::Pin) && name == Some("pins");
                if !net {
                    self.fit(of, &got, &Ty::AnyInstance);
                }
                match name {
                    Some(name @ ("pins" | "ports" | "nets")) => {
                        Ty::set(if name == "pins" { Ty::Pin } else { Ty::Conn })
                    }
                    Some("instances") => Ty::set(Ty::AnyInstance),
                    _ => {
                        self.error(
                            codes::TYPE_MISMATCH,
                            query.span,
                            "only `pins`, `ports`, `nets` and `instances` have an `of`",
                        );
                        Ty::Error
                    }
                }
            }
            ExprKind::Unary { op, operand } => match op {
                UnaryOp::Not => {
                    self.check(operand, &Ty::Bool);
                    Ty::Bool
                }
                UnaryOp::Neg | UnaryOp::AtLeast | UnaryOp::AtMost => {
                    let ty = self.infer(operand, want);
                    self.number(operand, ty)
                }
            },
            ExprKind::Binary {
                op,
                op_span,
                left,
                right,
            } => self.binary(*op, *op_span, left, right, want),
            ExprKind::Tolerance { nominal, plus, minus } => {
                let of = self.infer(nominal, want);
                let of = self.number(nominal, of);
                self.tolerance(&of, plus);
                self.tolerance(&of, minus);
                ratio_of_int(of)
            }
            ExprKind::Prefer { value, wish } => {
                self.instance = instance;
                let ty = self.infer(value, want);
                let of = match want.map(Ty::plain) {
                    Some(want) if !want.is_open() => want.clone(),
                    _ => ty.clone(),
                };
                self.check(wish, &Ty::Prefer(Arc::new(of)));
                ty
            }
            ExprKind::Because { value, reason } => {
                self.instance = instance;
                let ty = self.infer(value, want);
                self.expect(reason, &Ty::String);
                ty
            }
            ExprKind::Where { query, condition } => {
                let ty = self.infer(query, want);
                let Some(element) = self.query_element(query, &ty) else {
                    return Ty::Error;
                };
                self.with_element(element.clone(), |c| c.check(condition, &Ty::Bool));
                Ty::set(element)
            }
            ExprKind::Is { value, meanings } => {
                if let Some(value) = value {
                    self.expect(value, &Ty::Subject);
                }
                meanings.iter().for_each(|m| {
                    self.meaning_ref(m);
                });
                Ty::Bool
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.check(condition, &Ty::Bool);
                let arm = |c: &mut Self, e, want: Option<&Ty>| {
                    c.instance = instance;
                    match want {
                        Some(want) => c.check(e, want),
                        None => c.infer(e, None),
                    }
                };
                let first = arm(self, then, want);
                let second = arm(self, otherwise, want.or(Some(&first)));
                if first == Ty::Error { second } else { first }
            }
            ExprKind::Match { value, arms } => self.match_(e, value, arms, want),
            ExprKind::Lambda { params, body } => self.lambda(params, body, want),
            ExprKind::Sketch(stmts) => self.sketch(stmts),
            ExprKind::All => {
                self.error(
                    codes::TYPE_MISMATCH,
                    e.span,
                    "`*` stands only in the index of a selector",
                );
                Ty::Error
            }
            ExprKind::Error => Ty::Error,
        }
    }

    // ---- literals ----------------------------------------------------------------------------------------------

    fn quantity(&mut self, e: &Expr, suffix: &Ident) -> Ty {
        let readings = self
            .units
            .readings(self.p, self.at.file, &self.at.implied, &suffix.name);
        match readings.as_slice() {
            [one] => {
                let dim = self.units.unit(one.unit).map(|u| u.dim.clone());
                self.refer(e.id, Ref::Unit(one.clone()));
                dim.map_or(Ty::Error, Ty::Quantity)
            }
            [] => {
                let message = format!("there is no unit `{}`", suffix.name);
                self.error(codes::UNITS_UNKNOWN, e.span, message);
                Ty::Error
            }
            many => {
                let read = many.iter().map(|s| match &s.prefix {
                    Some(prefix) => format!("{prefix} + {}", self.p.def(s.unit).name),
                    None => self.p.def(s.unit).name.clone(),
                });
                let read = read.collect::<Vec<_>>().join(", ");
                let message = format!("`{}` can be read as {read}", suffix.name);
                self.error(codes::UNITS_AMBIGUOUS, e.span, message);
                Ty::Error
            }
        }
    }

    fn tuple(&mut self, items: &'p [Expr], want: Option<&Ty>) -> Ty {
        let wants = match want.map(Ty::plain) {
            Some(Ty::Tuple(wants)) if wants.len() == items.len() => wants.to_vec(),
            _ => Vec::new(),
        };
        let types = items.iter().enumerate().map(|(i, item)| match wants.get(i) {
            Some(want) => match self.check(item, want) {
                Ty::Error => Ty::Error,
                _ => want.clone(),
            },
            None => self.infer(item, None),
        });
        Ty::Tuple(types.collect())
    }

    fn list(&mut self, items: &'p [Expr], want: Option<&Ty>) -> Ty {
        let element = match want.map(Ty::plain) {
            Some(Ty::List(t) | Ty::Set(t)) => Some((**t).clone()),
            Some(Ty::Prefer(t)) => match &**t {
                Ty::List(t) => Some((**t).clone()),
                _ => None,
            },
            _ => None,
        };
        if let Some(element) = element.filter(|t| !t.is_open()) {
            // A list for a set names its objects as the set does.
            let set = want.map(Ty::plain).filter(|w| matches!(w, Ty::Set(_)));
            let set = set.filter(|_| self.objects(&element).is_some());
            self.deeply(element.is_subject(), |c| {
                for item in items {
                    let got = c.infer(item, Some(set.unwrap_or(&element)));
                    if !set.is_some_and(|set| c.fits(&got, set, Some(item))) {
                        c.fit(item, &got, &element);
                    }
                }
            });
            return Ty::list(element);
        }
        let mut first: Option<Ty> = None;
        for item in items {
            match &first {
                // Lists of the design mix instances, nets and facts.
                Some(want) if !self.is_effect(want) && !Ty::Subject.eq(want) => {
                    let want = want.clone();
                    let got = self.infer(item, Some(&want));
                    let objects =
                        self.fits(&got, &Ty::Subject, Some(item)) && self.fits(&want, &Ty::Subject, None);
                    if self.fits(&got, &want, Some(item)) {
                        continue;
                    } else if objects {
                        first = Some(self.mixed(&want, &got));
                    } else {
                        self.fit(item, &got, &want);
                    }
                }
                Some(_) => {
                    self.infer(item, None);
                }
                None => {
                    let ty = self.infer(item, None);
                    first = (ty != Ty::Error).then_some(ty);
                }
            }
        }
        Ty::list(first.unwrap_or(Ty::Any))
    }

    /// The element of a list whose items name objects of different types; a set where an item is a collection, so that
    /// an index gives no single object.
    fn mixed(&mut self, a: &Ty, b: &Ty) -> Ty {
        let (Some(x), Some(y)) = (self.objects(a), self.objects(b)) else {
            return Ty::Subject;
        };
        match self.together(&x, &y) {
            Ty::Subject => Ty::Subject,
            all if self.is_object(a) && self.is_object(b) => all,
            all => Ty::set(all),
        }
    }

    fn map(&mut self, at: Span, record: &'p Record, want: Option<&Ty>) -> Ty {
        let (key, value) = match want.map(Ty::plain) {
            Some(Ty::Map(key, value)) => (Some(key.clone()), Some((**value).clone())),
            Some(t) if !t.is_open() => {
                // `{ a: 1 }` alone is a map; a struct value needs its name.
                self.entries(record);
                let message = format!("expected {}, found a map", self.show(t));
                self.error(codes::TYPE_MISMATCH, at, message);
                return Ty::Error;
            }
            _ => (None, None),
        };
        let mut key = key;
        let mut value = value;
        for entry in &record.entries {
            let (k, v) = match &entry.kind {
                EntryKind::Named { name, value } => (Err(name), value),
                EntryKind::Keyed { key, value } => (Ok(key), value),
                _ => {
                    self.error(
                        codes::TYPE_MISMATCH,
                        entry.span,
                        "an entry of a map is `key: value`",
                    );
                    continue;
                }
            };
            let got = match k {
                Ok(k) => {
                    let want = match &key {
                        Some(Key::Of(t)) => (**t).clone(),
                        Some(Key::Names(_)) => Ty::String,
                        None => Ty::Any,
                    };
                    self.deeply(want.is_subject(), |c| c.check(k, &want))
                }
                Err(name) => self.map_key(name, key.as_ref()),
            };
            key.get_or_insert(Key::Of(Arc::new(got)));
            match &value {
                Some(want) => {
                    let want = want.clone();
                    self.check(v, &want);
                }
                None => value = Some(self.infer(v, None)),
            }
        }
        let key = key.unwrap_or(Key::Of(Arc::new(Ty::Any)));
        Ty::Map(key, Arc::new(value.unwrap_or(Ty::Any)))
    }

    /// `low: 1V` in a map: a variant, a pin of the own component, or a string.
    pub(super) fn map_key(&mut self, name: &Ident, key: Option<&Key>) -> Ty {
        match key {
            Some(Key::Of(t)) => match &**t {
                Ty::Enum(def, args) => {
                    if !self.variants(*def).1.iter().any(|v| v.name == name.name) {
                        let message = format!("{} has no variant `{}`", self.show(t), name.name);
                        self.error(codes::NAME_UNRESOLVED, name.span, message);
                    }
                    Ty::Enum(*def, args.clone())
                }
                Ty::Pin => {
                    if self.own_pin(&name.name).is_none() {
                        self.unresolved(name);
                    }
                    Ty::Pin
                }
                Ty::String | Ty::Any | Ty::Error => Ty::String,
                t => {
                    let message = format!("expected a key of type {}, found a name", self.show(t));
                    self.error(codes::TYPE_MISMATCH, name.span, message);
                    Ty::Error
                }
            },
            _ => Ty::String,
        }
    }

    /// Looks at the values of a record whose meaning is lost.
    pub(super) fn entries(&mut self, record: &'p Record) {
        self.quietly(|c| {
            for entry in &record.entries {
                if let EntryKind::Named { value, .. } | EntryKind::Value(value) | EntryKind::Spread(value) =
                    &entry.kind
                {
                    c.infer(value, None);
                }
            }
        });
    }

    // ---- names ---------------------------------------------------------------------------------------------------

    /// A port of the component whose header is being checked.
    fn own_pin(&mut self, name: &str) -> Option<(Ty, Span)> {
        let module = self.at.header.or(self.at.module)?;
        let sig = self.module(module);
        sig.port(name).map(|m| (m.ty.clone(), m.span))
    }

    /// Where a header expects a pin, `usb.p` and `pin[Dp1]` start at a port of the component (spec 4.4): the type to
    /// expect of the part before the `.` or `[`.
    fn own_pins<'t>(&self, want: Option<&'t Ty>) -> Option<&'t Ty> {
        want.filter(|t| self.at.header.is_some() && *t.plain() == Ty::Pin)
    }
    /// A name of the frames, the innermost first.
    pub(super) fn local(&mut self, name: &str) -> Option<(Ty, Ref)> {
        for i in (0..self.at.frames.len()).rev() {
            let frame = &self.at.frames[i];
            if let Some(local) = frame.names.get(name).cloned() {
                return Some(match local {
                    Local::Known(ty, span) => (ty, Ref::Local(span)),
                    Local::Let(module, index, span) => {
                        let sig = self.module(module);
                        // After `moved old -> new` the old name finds the new `let`.
                        let name = sig.moved.get(name).map_or(name, String::as_str);
                        let types = self.let_types(module, index);
                        (types.get(name).cloned().unwrap_or(Ty::Error), Ref::Local(span))
                    }
                });
            }
            if let Some(element) = frame.element.clone() {
                if name == "self" {
                    return Some((element, Ref::Element));
                }
                // Only what is known of the element: any other name belongs to the scope around.
                let known = match &element {
                    Ty::Instance(_) | Ty::Net(_) | Ty::Conn | Ty::Pin | Ty::Struct(..) | Ty::Interface(_) => {
                        self.member(&element, name)
                    }
                    Ty::AnyInstance if name == "fitted" => Some(Ty::Bool),
                    _ => None,
                };
                if let Some(ty) = known {
                    return Some((ty, Ref::Element));
                }
            }
        }
        None
    }

    fn name(&mut self, e: &'p Expr, path: &'p [Ident], want: Option<&Ty>) -> Ty {
        match self.name_ref(path, want) {
            Some((ty, to)) => {
                if let Ref::Def(def) = to {
                    self.mention(def);
                }
                if let Ref::Variant(def, index) = to
                    && let Ty::Enum(_, args) = &ty
                {
                    let args = Arc::clone(args);
                    self.refer(e.id, to);
                    return self.variant(e.span, (def, &args), index, None, false);
                }
                self.refer(e.id, to);
                ty
            }
            None => Ty::Error,
        }
    }

    /// What a path means, with a finding where it means nothing.
    fn name_ref(&mut self, path: &'p [Ident], want: Option<&Ty>) -> Option<(Ty, Ref)> {
        let last = path.last()?;
        if path.len() > 1 {
            return self.path_ref(path);
        }
        let name = last.name.as_str();
        if let Some(found) = self.expected_name(name, want) {
            return Some(found);
        }
        if let Some(found) = self.local(name) {
            return Some(found);
        }
        if let Some(module) = self.at.header
            && self.module_frame(module, true).names.contains_key(name)
        {
            let message =
                format!("a default reads earlier parameters and constants of the file, not `{name}`");
            self.error(codes::PURITY_OUTER_READ, last.span, message);
            return None;
        }
        match self.find(Space::Value, name) {
            Found::Def(def) => return Some((self.def_type(def), Ref::Def(def))),
            Found::Ambiguous(defs) => {
                self.ambiguous(last, &defs);
                return None;
            }
            Found::Space(_) => {
                self.error(
                    codes::TYPE_MISMATCH,
                    last.span,
                    format!("`{name}` is a name space, not a value"),
                );
                return None;
            }
            Found::None => {}
        }
        if let Some(query) = known(&QUERIES, name) {
            let element = match query {
                "nets" | "ports" => Ty::Conn,
                "pins" => Ty::Pin,
                "instances" => Ty::AnyInstance,
                "tracks" => self.std.track.map_or(Ty::Any, |t| Ty::Struct(t, Arc::from([]))),
                _ => match want.map(Ty::plain) {
                    Some(Ty::Set(t)) => (**t).clone(),
                    _ => Ty::Any,
                },
            };
            return Some((Ty::set(element), Ref::Builtin(query)));
        }
        if name == "None" {
            return Some((Ty::option(Ty::Any), Ref::Builtin("None")));
        }
        if let Some(function) = known(&FUNCTIONS, name) {
            return Some((Ty::Any, Ref::Builtin(function)));
        }
        if let Some(found) = self.lone_variant(name) {
            return Some(found);
        }
        if want.is_some_and(|w| matches!(w.plain(), Ty::Placeable | Ty::Subject))
            && let Found::Def(def) = self.find(Space::Meaning, name)
        {
            return Some((Ty::Meaning, Ref::Meaning(def, Vec::new())));
        }
        self.unresolved(last);
        None
    }

    /// What the expected type finds before the names in scope (spec 4.4).
    fn expected_name(&mut self, name: &str, want: Option<&Ty>) -> Option<(Ty, Ref)> {
        let want = want?;
        if matches!(want, Ty::Option(_)) {
            // `Some` alone in the record of an interface type: the member is there.
            if let Some(name) = known(&["Some", "None"], name) {
                return Some((want.clone(), Ref::Builtin(name)));
            }
        }
        match want.plain() {
            Ty::Enum(def, args) => {
                let index = self.variants(*def).1.iter().position(|v| v.name == name)?;
                Some((Ty::Enum(*def, Arc::clone(args)), Ref::Variant(*def, index)))
            }
            Ty::Prefer(of) => {
                let name = known(&["lower", "higher", "any"], name);
                name.map(|n| (Ty::Prefer(Arc::clone(of)), Ref::Builtin(n)))
            }
            Ty::Shape => known(&["linear", "step"], name).map(|n| (Ty::Shape, Ref::Builtin(n))),
            Ty::Pin if self.at.header.is_some() => {
                let (ty, span) = self.own_pin(name)?;
                Some((ty, Ref::OwnPin(span)))
            }
            Ty::Meaning => match self.find(Space::Meaning, name) {
                Found::Def(def) => {
                    self.mention(def);
                    Some((Ty::Meaning, Ref::Meaning(def, Vec::new())))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Without an expected type a name nothing else has is the variant of the one visible enum that has it.
    fn lone_variant(&mut self, name: &str) -> Option<(Ty, Ref)> {
        let p = self.p;
        let mut found = None;
        for def in p.visible(self.at.file, &self.at.implied, Space::Value) {
            if p.def(def).kind != DefKind::Enum {
                continue;
            }
            let (generics, variants) = self.variants(def);
            if let Some(index) = variants.iter().position(|v| v.name == name) {
                if found.is_some() {
                    return None;
                }
                let args = generics.iter().map(|_| Ty::Any).collect();
                found = Some((Ty::Enum(def, args), Ref::Variant(def, index)));
            }
        }
        found
    }

    /// `passive::Resistor`, `LedColor::Red`.
    fn path_ref(&mut self, path: &'p [Ident]) -> Option<(Ty, Ref)> {
        let (last, before) = path.split_last()?;
        if let [name] = before
            && let Found::Def(def) = self.find(Space::Value, &name.name)
        {
            if self.p.def(def).kind == DefKind::Enum {
                let (generics, variants) = self.variants(def);
                if let Some(index) = variants.iter().position(|v| v.name == last.name) {
                    let args = generics.iter().map(|_| Ty::Any).collect();
                    return Some((Ty::Enum(def, args), Ref::Variant(def, index)));
                }
            }
            self.unresolved(last);
            return None;
        }
        let def = self.need_path(Space::Value, path)?;
        Some((self.def_type(def), Ref::Def(def)))
    }

    fn def_type(&mut self, def: DefId) -> Ty {
        match self.p.def(def).kind {
            DefKind::Let => self.constant(def),
            DefKind::Fn => {
                let sig = self.function(def);
                let params = sig.params.iter().map(|p| p.ty.clone()).collect();
                Ty::Fn(params, Arc::new(sig.result.clone()))
            }
            DefKind::Module if self.is_context(def) => Ty::Context,
            DefKind::Module => Ty::Module(def),
            DefKind::Interface => Ty::TypeName(Arc::new(Ty::Interface(def))),
            DefKind::Connection => Ty::TypeName(Arc::new(Ty::Net(def))),
            DefKind::Struct => Ty::TypeName(Arc::new(Ty::Struct(def, Arc::from([])))),
            DefKind::Enum => Ty::TypeName(Arc::new(Ty::Enum(def, Arc::from([])))),
            _ => Ty::Error,
        }
    }

    // ---- operators ---------------------------------------------------------------------------------------------------

    /// `ty` if it is a number, else an error with a finding.
    fn number(&mut self, e: &Expr, ty: Ty) -> Ty {
        match ty {
            Ty::Quantity(_) | Ty::Int => ty,
            t if t.is_open() => t,
            t => {
                let message = format!("expected a number or quantity, found {}", self.show(&t));
                self.error(codes::TYPE_MISMATCH, e.span, message);
                Ty::Error
            }
        }
    }

    /// A side of a tolerance: a `Ratio` or the dimension of the nominal.
    fn tolerance(&mut self, of: &Ty, side: &'p Expr) {
        let got = self.infer(side, None);
        let got = self.number(side, got);
        if let (Ty::Quantity(a), Ty::Quantity(b)) = (&got, of)
            && !a.is_ratio()
            && a != b
        {
            let message = format!(
                "a tolerance of {} is a Ratio or {0}, not {}",
                self.show(of),
                self.show(&got)
            );
            self.error(codes::UNITS_MISMATCH, side.span, message);
        }
    }

    fn binary(&mut self, op: BinaryOp, at: Span, left: &'p Expr, right: &'p Expr, want: Option<&Ty>) -> Ty {
        use BinaryOp as B;
        match op {
            B::Or | B::And => {
                self.check(left, &Ty::Bool);
                self.check(right, &Ty::Bool);
                Ty::Bool
            }
            B::Eq | B::Ne | B::Lt | B::Le | B::Gt | B::Ge => {
                let a = self.infer(left, None);
                let b = self.infer(right, Some(&a));
                let order = !matches!(op, B::Eq | B::Ne);
                self.comparable(at, (left, &a), (right, &b), order);
                Ty::Bool
            }
            B::In => {
                let a = self.infer(left, None);
                let b = self.infer(right, Some(&a));
                match b.element().cloned() {
                    Some(element) if !matches!(a, Ty::Quantity(_)) => {
                        self.comparable(at, (left, &a), (right, &element), false);
                    }
                    _ => self.comparable(at, (left, &a), (right, &b), true),
                }
                Ty::Bool
            }
            B::PlusMinus => {
                let of = self.infer(left, want);
                let of = self.number(left, of);
                self.tolerance(&of, right);
                ratio_of_int(of)
            }
            B::Range | B::Union => {
                let a = self.infer(left, want);
                let b = self.infer(right, want.or(Some(&a)));
                match (&a, &b) {
                    (Ty::Int, Ty::Int) if op == B::Union => Ty::Choice(Arc::new(Ty::Int)),
                    (Ty::Int, Ty::Int) if want.is_some_and(|w| matches!(w.plain(), Ty::Quantity(_))) => {
                        Ty::ratio()
                    }
                    // The whole numbers from the first to the one before the second.
                    (Ty::Int, Ty::Int) => Ty::list(Ty::Int),
                    (Ty::Quantity(_) | Ty::Int, Ty::Quantity(_) | Ty::Int) => self.sum(at, a, b),
                    _ if a.is_open() || b.is_open() => {
                        if a.is_open() && a != Ty::Any {
                            a
                        } else {
                            b
                        }
                    }
                    _ if op == B::Union && self.is_discrete(&a) && self.fits(&b, &a, Some(right)) => {
                        match a {
                            Ty::Choice(_) => a,
                            a => Ty::Choice(Arc::new(a)),
                        }
                    }
                    _ => self.no_operator(at, op, &a, &b),
                }
            }
            B::Add | B::Sub | B::Intersect => {
                let a = self.infer(left, want);
                // Beside a set of some parts, a list may name others.
                let beside = self.objects(&a).map(|t| match t {
                    Ty::Instance(_) => Ty::set(Ty::AnyInstance),
                    Ty::Net(_) | Ty::Pin => Ty::set(Ty::Conn),
                    t => Ty::set(t),
                });
                let b = self.infer(right, Some(beside.as_ref().unwrap_or(&a)));
                self.add(at, op, a, b)
            }
            B::Mul | B::Div => {
                let a = self.infer(left, None);
                let b = self.infer(right, None);
                match (a, b) {
                    (Ty::Error, _) | (_, Ty::Error) => Ty::Error,
                    (Ty::Int, Ty::Int) if op == B::Mul => Ty::Int,
                    (a, b) if a.is_open() || b.is_open() => Ty::Any,
                    (a, b) => match (dim_of(&a), dim_of(&b)) {
                        (Some(x), Some(y)) => Ty::Quantity(x.times(&y, if op == B::Mul { 1 } else { -1 })),
                        _ => self.no_operator(at, op, &a, &b),
                    },
                }
            }
            B::Pow => {
                let a = self.infer(left, None);
                self.check(right, &Ty::Int);
                match (&a, whole(right)) {
                    (Ty::Int, Some(n)) if n >= 0 => Ty::Int,
                    (Ty::Int, _) => Ty::ratio(),
                    (Ty::Quantity(dim), Some(n)) => Ty::Quantity(dim.pow(n)),
                    (Ty::Quantity(dim), None) if dim.is_ratio() => a,
                    (Ty::Quantity(_), None) => {
                        let message = "the exponent of a quantity is a whole number as written";
                        self.error(codes::UNITS_MISMATCH, right.span, message);
                        Ty::Error
                    }
                    _ => self.number(left, a),
                }
            }
        }
    }

    fn is_discrete(&self, ty: &Ty) -> bool {
        matches!(
            ty.plain(),
            Ty::Enum(..) | Ty::Int | Ty::String | Ty::Bool | Ty::Date
        )
    }

    fn no_operator(&mut self, at: Span, op: BinaryOp, a: &Ty, b: &Ty) -> Ty {
        if !a.is_open() && !b.is_open() {
            let sign = match op {
                BinaryOp::Range => "..",
                BinaryOp::Union => "|",
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Intersect => "&",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                _ => "this operator",
            };
            let message = format!("`{sign}` does not work on {} and {}", self.show(a), self.show(b));
            self.error(codes::TYPE_MISMATCH, at, message);
        }
        Ty::Error
    }

    /// Two numbers of one dimension.
    fn sum(&mut self, at: Span, a: Ty, b: Ty) -> Ty {
        match (dim_of(&a), dim_of(&b)) {
            (Some(x), Some(y)) if x == y => Ty::Quantity(x),
            _ => {
                let message = format!(
                    "{} and {} have different dimensions",
                    self.show(&a),
                    self.show(&b)
                );
                self.error(codes::UNITS_MISMATCH, at, message);
                Ty::Error
            }
        }
    }

    fn add(&mut self, at: Span, op: BinaryOp, a: Ty, b: Ty) -> Ty {
        // A module name is the set of its instances.
        let query = |t: Ty| match t {
            Ty::Module(def) => Ty::set(Ty::Instance(def)),
            t => t,
        };
        match (query(a), query(b)) {
            (Ty::Error, _) | (_, Ty::Error) => Ty::Error,
            (a, b) if a == Ty::Any || b == Ty::Any => Ty::Any,
            (Ty::Int, Ty::Int) => Ty::Int,
            (a @ (Ty::Quantity(_) | Ty::Int), b @ (Ty::Quantity(_) | Ty::Int)) => self.sum(at, a, b),
            (Ty::Region, Ty::Region) => Ty::Region,
            (Ty::Fragment, b) if op == BinaryOp::Add && self.fits(&b, &Ty::Fragment, None) => Ty::Fragment,
            (Ty::Solid, Ty::Solid) if op == BinaryOp::Add => Ty::Solid,
            (Ty::List(a), Ty::List(b)) if op == BinaryOp::Add && self.fits(&b, &a, None) => Ty::List(a),
            (a, b) => match (self.objects(&a), self.objects(&b)) {
                (Some(x), Some(y)) => match self.together(&x, &y) {
                    Ty::Subject if op != BinaryOp::Add && x != Ty::Subject && y != Ty::Subject => {
                        self.no_operator(at, op, &a, &b)
                    }
                    all if op == BinaryOp::Add => Ty::set(all),
                    _ => Ty::set(x),
                },
                _ => match (&a, &b) {
                    // Facts.
                    (Ty::Set(x), Ty::Set(y) | Ty::List(y) | Ty::Map(_, y)) if self.fits(y, x, None) => a,
                    (Ty::Set(x), Ty::Set(y) | Ty::List(y) | Ty::Map(_, y)) if self.fits(x, y, None) => {
                        Ty::Set(y.clone())
                    }
                    _ => self.no_operator(at, op, &a, &b),
                },
            },
        }
    }

    fn comparable(&mut self, at: Span, a: (&Expr, &Ty), b: (&Expr, &Ty), order: bool) {
        let ((left, a), (right, b)) = (a, b);
        if a.is_open() || b.is_open() {
            return;
        }
        if let (Some(x), Some(y)) = (dim_of(a), dim_of(b)) {
            let ints = matches!((a, b), (Ty::Int, _) | (_, Ty::Int));
            if x != y && ints {
                let message = format!("{} and {} cannot be compared", self.show(a), self.show(b));
                self.error(codes::TYPE_MISMATCH, at, message);
            } else if x != y {
                self.sum(at, a.clone(), b.clone());
            }
            return;
        }
        let ordered = matches!((a, b), (Ty::Date, Ty::Date));
        let equal = self.fits(b, a, Some(right)) || self.fits(a, b, Some(left));
        if equal && (!order || ordered) {
            return;
        }
        let message = format!("{} and {} cannot be compared", self.show(a), self.show(b));
        // `r.value >= x` over a collection `r`.
        let (many, one, first) = match (a.element(), b.element()) {
            (Some(_), None) => (left, right, true),
            (None, Some(_)) => (right, left, false),
            (Some(_), Some(_)) => {
                let message = format!(
                    "{message} as a whole; `.all(..)` or `.any(..)` of one of them compares its elements"
                );
                self.error(codes::TYPE_MISMATCH, at, message);
                return;
            }
            (None, None) => {
                self.error(codes::TYPE_MISMATCH, at, message);
                return;
            }
        };
        let (of, element) = match &many.kind {
            ExprKind::Member { base, member } => (self.text(base.span), format!("e.{}", member.name)),
            _ => (self.text(many.span), "e".to_owned()),
        };
        let (operator, one) = (self.text(at), self.text(one.span));
        let test = if first {
            format!("{element} {operator} {one}")
        } else {
            format!("{one} {operator} {element}")
        };
        self.hinted(
            codes::TYPE_MISMATCH,
            at,
            format!("{message}; `.all(..)` or `.any(..)` compares the elements of a collection"),
            format!("write `{of}.all((e) => {test})`, or `.any(..)` if one of them is enough"),
        );
    }

    // ---- queries, indices, facts ---------------------------------------------------------------------------------------

    /// The element of what stands before `where`.
    pub(super) fn query_element(&mut self, query: &Expr, ty: &Ty) -> Option<Ty> {
        match ty {
            Ty::Error => None,
            Ty::Any => Some(Ty::Any),
            Ty::Set(t) => Some((**t).clone()),
            Ty::Module(def) => Some(Ty::Instance(*def)),
            t => {
                let message = format!("`where` selects from a set, not from {}", self.show(t));
                self.error(codes::TYPE_MISMATCH, query.span, message);
                None
            }
        }
    }

    fn index(&mut self, base: &'p Expr, keys: &'p [Expr], want: Option<&Ty>) -> Ty {
        let of = self.infer(base, self.own_pins(want));
        if let [key] = keys
            && key.kind == ExprKind::All
        {
            return match self.element_of(&of) {
                Some(_) => of,
                None => self.not_indexed(base, &of),
            };
        }
        if let Ty::Tuple(items) = &of {
            let index = match keys {
                [key] => {
                    self.check(key, &Ty::Int);
                    whole(key).and_then(|i| usize::try_from(i).ok())
                }
                _ => None,
            };
            // Which element a computed index gives, elaboration knows.
            return index.map_or(Ty::Any, |i| items.get(i).cloned().unwrap_or(Ty::Any));
        }
        let Some(element) = self
            .element_of(&of)
            .filter(|_| !matches!(of, Ty::Module(_) | Ty::Set(_)))
        else {
            keys.iter().for_each(|k| {
                self.infer(k, None);
            });
            return self.not_indexed(base, &of);
        };
        let want = self.key_of(&of);
        match keys {
            [key] => {
                let got = self.infer(key, Some(&want));
                // `x[i..j]` counts from 0 again.
                if matches!(
                    &key.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Range,
                        ..
                    }
                ) {
                    return if of.is_open() { of } else { Ty::list(element) };
                }
                self.fit(key, &got, &want);
            }
            keys => {
                let wants = match &want {
                    Ty::Tuple(wants) if wants.len() == keys.len() => wants.to_vec(),
                    _ => vec![Ty::Any; keys.len()],
                };
                for (key, want) in keys.iter().zip(&wants) {
                    if key.kind != ExprKind::All {
                        self.check(key, want);
                    }
                }
            }
        }
        element
    }

    fn not_indexed(&mut self, base: &Expr, ty: &Ty) -> Ty {
        if !ty.is_open() {
            let message = format!("{} is no collection", self.show(ty));
            self.error(codes::TYPE_MISMATCH, base.span, message);
        }
        Ty::Error
    }

    /// `c#layout::place@t(b: u)`: the instance and the site are paths below it; whether there is such a fact, the patches
    /// find out.
    fn fact(&mut self, fact: &'p FactRef) {
        self.deeply(true, |c| {
            if let Some(instance) = &fact.instance {
                c.expect(instance, &Ty::Subject);
            }
        });
        if let Some(facet) = &fact.facet
            && Facet::ALL.iter().all(|f| f.name() != facet.name)
            && facet.name != "circuit"
        {
            self.error(
                codes::KIND_FACET,
                facet.span,
                format!("there is no facet `{}`", facet.name),
            );
        }
        // The site and the keys are names inside the instance.
        self.quietly(|c| match &fact.site {
            Some(Site::Path(e)) => {
                c.infer(e, None);
            }
            Some(Site::List(items)) => items.iter().for_each(|e| {
                c.infer(e, None);
            }),
            Some(Site::Text(_)) | None => {}
        });
    }

    // ---- calls ------------------------------------------------------------------------------------------------------------

    fn call(
        &mut self,
        e: &'p Expr,
        callee: &'p Expr,
        args: &'p [Arg],
        want: Option<&Ty>,
        instance: bool,
    ) -> Ty {
        if let ExprKind::Member { base, member } = &callee.kind {
            return self.method(e, callee, (base, member), args, instance);
        }
        let lifts = self.lifting;
        let ExprKind::Name(path) = &callee.kind else {
            let ty = self.infer(callee, None);
            return self.call_value(e, &ty, args, instance);
        };
        if let [name] = path.as_slice()
            && let Some(ty) = self.expected_call(e, callee, name, args, want)
        {
            return ty;
        }
        // A name without a declaration may be a built-in function.
        if let [name] = path.as_slice()
            && self.local(&name.name).is_none()
            && self.find(Space::Value, &name.name) == Found::None
        {
            if name.name == "Some" {
                let of = args
                    .first()
                    .map_or(Ty::Error, |a| self.infer(&a.value, want.map(Ty::plain)));
                return Ty::option(of);
            }
            if let Some(function) = known(&FUNCTIONS, &name.name) {
                self.refer(callee.id, Ref::Builtin(function));
                return self.builtin(e, function, args, want);
            }
            if let Some(wish) = known(&WISHES, &name.name) {
                self.refer(callee.id, Ref::Builtin(wish));
                return self.wish(args, &Ty::Any);
            }
        }
        let Some((ty, to)) = self.name_ref(path, None) else {
            self.arguments_of_nothing(args);
            return Ty::Error;
        };
        self.refer(callee.id, to.clone());
        match to {
            Ref::Def(def) => {
                self.mention(def);
                match self.p.def(def).kind {
                    DefKind::Fn => return self.call_fn(e, def, args, None),
                    DefKind::Interface => {
                        let sig = self.interface(def);
                        self.args(e.span, &sig.params, args, Call::Interface);
                        return Ty::Interface(def);
                    }
                    DefKind::Module if !self.is_context(def) => {
                        // A module that is expected as a value binds some arguments (spec 6.5).
                        if want.is_some_and(|w| matches!(w.plain(), Ty::AnyModule(_) | Ty::Any)) {
                            self.module_args(e.span, def, args, Call::Default);
                            return Ty::Module(def);
                        }
                        self.anonymous(e, instance);
                        self.module_call(e, def, args);
                        return Ty::Instance(def);
                    }
                    _ => {}
                }
            }
            Ref::Variant(def, index) => {
                if let Ty::Enum(_, of) = &ty {
                    let of = Arc::clone(of);
                    return self.variant(e.span, (def, &of), index, Some(args), lifts);
                }
            }
            _ => {}
        }
        self.record(callee.id, &ty);
        self.call_value(e, &ty, args, instance)
    }

    fn arguments_of_nothing(&mut self, args: &'p [Arg]) {
        self.quietly(|c| {
            args.iter().for_each(|a| {
                c.infer(&a.value, None);
            });
        });
    }

    fn module_call(&mut self, e: &'p Expr, def: DefId, args: &'p [Arg]) {
        // The type of a `let` needs no look at its arguments.
        if self.quiet == 0 {
            self.module_args(e.span, def, args, Call::Module);
        }
    }

    fn anonymous(&mut self, e: &Expr, instance: bool) {
        if !instance {
            self.error(
                codes::ELAB_ANONYMOUS_INSTANCE,
                e.span,
                "an instance exists only through a `let`",
            );
        }
    }

    /// Calls the expected type finds before the names in scope: variants, wishes, shapes and meanings.
    fn expected_call(
        &mut self,
        e: &'p Expr,
        callee: &'p Expr,
        name: &'p Ident,
        args: &'p [Arg],
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let lifts = self.lifting;
        match want?.plain() {
            Ty::Enum(def, of) => {
                let index = self.variants(*def).1.iter().position(|v| v.name == name.name)?;
                self.refer(callee.id, Ref::Variant(*def, index));
                Some(self.variant(e.span, (*def, of), index, Some(args), lifts))
            }
            Ty::Prefer(of) => {
                let wish = known(&WISHES, &name.name)?;
                self.refer(callee.id, Ref::Builtin(wish));
                Some(self.wish(args, of))
            }
            Ty::Shape => {
                let shape = known(&SHAPES, &name.name)?;
                self.refer(callee.id, Ref::Builtin(shape));
                args.iter().for_each(|a| {
                    let ty = self.infer(&a.value, None);
                    self.number(&a.value, ty);
                });
                Some(Ty::Shape)
            }
            Ty::Meaning => {
                let Found::Def(def) = self.find(Space::Meaning, &name.name) else {
                    self.unknown_meaning(name);
                    self.arguments_of_nothing(args);
                    return Some(Ty::Error);
                };
                self.refer(callee.id, Ref::Meaning(def, Vec::new()));
                let over = self.meaning_args(e.span, def, args, lifts);
                Some(over.map_or(Ty::Meaning, |over| each_of(&over, Ty::Meaning)))
            }
            _ => None,
        }
    }

    /// `lower(shape, weight: 3)`, `toward(v)`, `band(r)`, `steps([(v, s), ..])`.
    fn wish(&mut self, args: &'p [Arg], of: &Ty) -> Ty {
        for arg in args {
            match (&arg.name, &arg.value.kind) {
                (Some(name), _) if name.name == "weight" => {
                    self.check(&arg.value, &Ty::ratio());
                }
                (Some(name), _) => {
                    let message = format!("a wish has no argument `{}`", name.name);
                    self.error(codes::ELAB_UNKNOWN_ARG, arg.span, message);
                }
                (None, ExprKind::List(_)) => {
                    let step = Ty::Tuple(Arc::from([of.clone(), Ty::ratio()]));
                    self.check(&arg.value, &Ty::list(step));
                }
                (None, kind) => {
                    let name = match kind {
                        ExprKind::Name(path) => path.last(),
                        ExprKind::Call { callee, .. } => callee.as_name(),
                        _ => None,
                    };
                    if name.is_some_and(|n| known(&SHAPES, &n.name).is_some()) {
                        self.check(&arg.value, &Ty::Shape);
                    } else {
                        self.check(&arg.value, of);
                    }
                }
            }
        }
        Ty::Prefer(Arc::new(of.clone()))
    }

    pub(super) fn call_fn(
        &mut self,
        e: &'p Expr,
        def: DefId,
        args: &'p [Arg],
        first: Option<(&'p Expr, Ty)>,
    ) -> Ty {
        let sig = self.function(def);
        if self.quiet > 0 && sig.generics.is_empty() {
            return sig.result.clone();
        }
        let facts = sig.result == Ty::Fragment || self.is_fact(&sig.result);
        let matched = self.args_after(e.span, &sig.params, args, Call::Function { facts }, first);
        if self.std.speak.contains(&Some(def)) {
            self.speaks(e);
        }
        let result = substitute(&sig.result, &matched.bindings);
        // `Interface<I>` gives the interface itself.
        match &matched.over {
            Some(over) => each_of(over, result),
            None => result,
        }
    }

    /// A call of a value: a function, or a parameter that takes a module.
    fn call_value(&mut self, e: &'p Expr, ty: &Ty, args: &'p [Arg], instance: bool) -> Ty {
        match ty {
            Ty::Fn(params, result) => {
                let params: Vec<ParamSig> = params
                    .iter()
                    .map(|ty| ParamSig {
                        name: None,
                        ty: ty.clone(),
                        default: None,
                        ambient: false,
                        resolved: false,
                        key: false,
                        rest: false,
                        span: e.span,
                    })
                    .collect();
                let matched = self.args(e.span, &params, args, Call::Variant { lifts: false });
                if args.len() < params.len() {
                    let message = format!("the function takes {} arguments", params.len());
                    self.error(codes::ELAB_MISSING_ARG, e.span, message);
                }
                substitute(result, &matched.bindings)
            }
            Ty::Module(def) => {
                self.anonymous(e, instance);
                self.module_call(e, *def, args);
                Ty::Instance(*def)
            }
            Ty::AnyModule(sig) => {
                self.anonymous(e, instance);
                for arg in args {
                    let name = arg.name.as_ref().map_or("", |n| &n.name);
                    let param = sig.params.iter().find(|(n, _)| n == name);
                    let want = param.and_then(|(_, t)| t.clone()).unwrap_or(Ty::Any);
                    self.expect(&arg.value, &want);
                }
                Ty::AnyInstance
            }
            t => {
                self.arguments_of_nothing(args);
                if !t.is_open() {
                    let message = format!("{} cannot be called", self.show(t));
                    self.error(codes::TYPE_MISMATCH, e.span, message);
                    return Ty::Error;
                }
                t.clone()
            }
        }
    }

    /// `base.name(args)`: a member that is a function, a built-in method, or the function `name(base, args)`.
    fn method(
        &mut self,
        e: &'p Expr,
        callee: &'p Expr,
        (base, member): (&'p Expr, &'p Ident),
        args: &'p [Arg],
        instance: bool,
    ) -> Ty {
        let of = self.infer(base, None);
        if of == Ty::Error {
            self.arguments_of_nothing(args);
            return Ty::Error;
        }
        if let Some((params, result)) = self.method_params(&of, &member.name) {
            let mut mapped = None;
            for (arg, want) in args.iter().zip(&params) {
                let got = self.check(&arg.value, want);
                if let Ty::Fn(_, result) = got {
                    mapped = Some((*result).clone());
                }
            }
            if args.len() != params.len() {
                let message = format!("`{}` takes {} arguments", member.name, params.len());
                let few = args.len() < params.len();
                let code = if few {
                    codes::ELAB_MISSING_ARG
                } else {
                    codes::ELAB_UNKNOWN_ARG
                };
                self.error(code, e.span, message);
            }
            return match mapped {
                Some(mapped) if member.name == "map" => {
                    if of == Ty::Pattern {
                        Ty::list(mapped)
                    } else {
                        of.with_element(mapped)
                    }
                }
                _ => result,
            };
        }
        // A member comes first, unless the members of the value are not known.
        let own = if of.is_open() || matches!(of, Ty::AnyInstance | Ty::Subject) {
            None
        } else {
            self.member(&of, &member.name)
                .filter(|t| matches!(t, Ty::Fn(..) | Ty::AnyModule(_) | Ty::Module(_)))
        };
        if let Some(ty) = own {
            self.record(callee.id, &ty);
            return self.call_value(e, &ty, args, instance);
        }
        match self.find(Space::Value, &member.name) {
            Found::Def(def) if self.p.def(def).kind == DefKind::Fn => {
                self.refer(callee.id, Ref::Def(def));
                self.mention(def);
                return self.call_fn(e, def, args, Some((base, of)));
            }
            Found::Ambiguous(defs) => {
                self.ambiguous(member, &defs);
                return Ty::Error;
            }
            _ => {}
        }
        self.arguments_of_nothing(args);
        if of.is_open() || of == Ty::AnyInstance {
            return Ty::Any;
        }
        self.unknown_member(&of, member);
        Ty::Error
    }

    fn builtin(&mut self, e: &'p Expr, name: &'static str, args: &'p [Arg], want: Option<&Ty>) -> Ty {
        let count = |c: &mut Self, n: usize| {
            if args.len() == n {
                return true;
            }
            let code = if args.len() < n {
                codes::ELAB_MISSING_ARG
            } else {
                codes::ELAB_UNKNOWN_ARG
            };
            c.error(code, e.span, format!("`{name}` takes {n} arguments"));
            c.arguments_of_nothing(args);
            false
        };
        match name {
            "min" | "max" => {
                let Some((first, rest)) = args.split_first() else {
                    count(self, 1);
                    return Ty::Error;
                };
                let mut ty = self.infer(&first.value, want);
                if rest.is_empty()
                    && let Some(element) = ty.element()
                {
                    return element.clone();
                }
                ty = self.number(&first.value, ty);
                for arg in rest {
                    let next = self.infer(&arg.value, want);
                    let next = self.number(&arg.value, next);
                    ty = match (ty, next) {
                        (Ty::Int, Ty::Int) => Ty::Int,
                        (a, b) if a.is_open() || b.is_open() => Ty::Error,
                        (a, b) => self.sum(arg.span, a, b),
                    };
                }
                ty
            }
            "rem" => {
                if count(self, 2) {
                    args.iter().for_each(|a| {
                        self.expect(&a.value, &Ty::Int);
                    });
                }
                Ty::Int
            }
            "same" => {
                if count(self, 2) {
                    let a = self.infer(&args[0].value, None);
                    let b = self.infer(&args[1].value, Some(&a));
                    self.comparable(e.span, (&args[0].value, &a), (&args[1].value, &b), false);
                }
                Ty::Bool
            }
            "keys" => {
                if !count(self, 1) {
                    return Ty::Error;
                }
                let of = self.infer(&args[0].value, None);
                match self.element_of(&of) {
                    Some(_) => Ty::list(self.key_of(&of)),
                    None => self.not_indexed(&args[0].value, &of),
                }
            }
            _ => {
                if !count(self, 1) {
                    return Ty::Error;
                }
                let arg = &args[0].value;
                let of = self.infer(arg, None);
                let of = self.number(arg, of);
                if of.is_open() {
                    return if matches!(name, "floor" | "ceil" | "round") {
                        Ty::Int
                    } else {
                        of
                    };
                }
                match (name, dim_of(&of)) {
                    ("abs", _) => of,
                    ("sqrt", Some(dim)) if dim.exponents().iter().all(|(_, n)| n % 2 == 0) => {
                        Ty::Quantity(root(&dim))
                    }
                    ("floor" | "ceil" | "round", Some(dim)) if dim.is_ratio() => Ty::Int,
                    ("exp" | "log10", Some(dim)) if dim.is_ratio() => Ty::ratio(),
                    ("sin" | "cos", Some(dim)) if self.is_angle(&dim) => Ty::ratio(),
                    _ => {
                        let message = format!("`{name}` does not take {}", self.show(&of));
                        self.error(codes::UNITS_MISMATCH, arg.span, message);
                        Ty::Error
                    }
                }
            }
        }
    }

    fn is_angle(&self, dim: &Dim) -> bool {
        self.std.angle.is_some_and(|def| self.units.dim(def) == *dim)
    }

    // ---- values with braces ------------------------------------------------------------------------------------------------

    fn with(
        &mut self,
        e: &'p Expr,
        base: &'p Expr,
        record: &'p Record,
        update: bool,
        want: Option<&Ty>,
        instance: bool,
    ) -> Ty {
        if update {
            return self.update(e, base, record);
        }
        if let ExprKind::Name(path) = &base.kind {
            if let Some(ty) = self.named_record(e, base, path, record, want) {
                return ty;
            }
        } else {
            self.instance = instance;
            let of = self.infer(base, want);
            match &of {
                Ty::Instance(def) => {
                    if self.quiet == 0 {
                        self.port_block(*def, record);
                    }
                }
                Ty::Interface(def) => self.pack(*def, record),
                Ty::AnyInstance => {
                    for entry in &record.entries {
                        if let EntryKind::Named { value, .. } | EntryKind::Keyed { value, .. } = &entry.kind
                            && value.kind != ExprKind::Nc
                        {
                            self.expect(value, &Ty::Any);
                        }
                    }
                }
                t if t.is_open() => self.entries(record),
                t => {
                    let message = format!("{} takes no `{{ .. }}`", self.show(t));
                    self.error(codes::TYPE_MISMATCH, base.span, message);
                    self.entries(record);
                    return Ty::Error;
                }
            }
            return of;
        }
        Ty::Error
    }

    /// `S { .. }`, `I2C { .. }`, `Mains { .. }`, `Range { .. }`.
    fn named_record(
        &mut self,
        e: &'p Expr,
        base: &'p Expr,
        path: &'p [Ident],
        record: &'p Record,
        want: Option<&Ty>,
    ) -> Option<Ty> {
        let last = path.last()?;
        let wanted = want.map(Ty::plain);
        if let (1, Some(Ty::Enum(def, args))) = (path.len(), wanted)
            && let Some(index) = self.variants(*def).1.iter().position(|v| v.name == last.name)
        {
            let args = Arc::clone(args);
            return Some(self.record_variant(e, base, (*def, &args), index, record));
        }
        if last.name == "Range" && self.find(Space::Value, "Range") == Found::None {
            return Some(self.range(record, wanted));
        }
        let (_, to) = match self.name_ref(path, None) {
            Some(found) => found,
            None => {
                self.entries(record);
                return Some(Ty::Error);
            }
        };
        self.refer(base.id, to.clone());
        match to {
            Ref::Def(def) => {
                self.mention(def);
                match self.p.def(def).kind {
                    DefKind::Struct => {
                        let sig = self.structure(def);
                        let mut bindings = Bindings::new();
                        if let Some(Ty::Struct(of, args)) = wanted
                            && *of == def
                        {
                            let open = |(_, t): &(String, Ty)| !t.is_open();
                            bindings = sig
                                .generics
                                .iter()
                                .cloned()
                                .zip(args.iter().cloned())
                                .filter(open)
                                .collect();
                        }
                        let name = &self.p.def(def).name;
                        self.fields(e.span, name, &sig.fields, record, false, &mut bindings);
                        return Some(Ty::Struct(def, bound(&sig.generics, &bindings)));
                    }
                    DefKind::Interface => {
                        self.pack(def, record);
                        return Some(Ty::Interface(def));
                    }
                    _ => {}
                }
            }
            Ref::Variant(def, index) => {
                let generics = self.variants(def).0;
                let args: Arc<[Ty]> = generics.iter().map(|_| Ty::Any).collect();
                return Some(self.record_variant(e, base, (def, &args), index, record));
            }
            _ => {}
        }
        self.error(
            codes::TYPE_MISMATCH,
            base.span,
            format!("`{}` is no struct, interface or variant with fields", last.name),
        );
        self.entries(record);
        Some(Ty::Error)
    }

    fn record_variant(
        &mut self,
        e: &'p Expr,
        base: &'p Expr,
        (def, given): (DefId, &Arc<[Ty]>),
        index: usize,
        record: &'p Record,
    ) -> Ty {
        self.refer(base.id, Ref::Variant(def, index));
        let (generics, variants) = self.variants(def);
        let mut bindings: Bindings = generics
            .iter()
            .cloned()
            .zip(given.iter().cloned())
            .filter(|(_, t)| !t.is_open())
            .collect();
        if let Some(variant) = variants.get(index) {
            self.fields(e.span, &variant.name, &variant.data, record, false, &mut bindings);
        }
        Ty::Enum(def, bound(&generics, &bindings))
    }

    fn range(&mut self, record: &'p Record, want: Option<&Ty>) -> Ty {
        let mut ty = match want {
            Some(t @ Ty::Quantity(_)) => t.clone(),
            _ => Ty::Any,
        };
        for entry in &record.entries {
            let (name, value) = match &entry.kind {
                EntryKind::Named { name, value } => (name, value),
                EntryKind::Value(value) if value.as_name().is_some() => {
                    let Some(name) = value.as_name() else { continue };
                    (name, value)
                }
                _ => {
                    let message = "a range has the fields `min`, `max` and `nominal`";
                    self.error(codes::TYPE_UNKNOWN_FIELD, entry.span, message);
                    continue;
                }
            };
            if !RANGE.contains(&name.name.as_str()) {
                let message = format!("a range has no field `{}`", name.name);
                self.error(codes::TYPE_UNKNOWN_FIELD, name.span, message);
                continue;
            }
            let got = if ty == Ty::Any {
                let got = self.infer(value, None);
                ratio_of_int(self.number(value, got))
            } else {
                self.check(value, &ty)
            };
            if ty == Ty::Any {
                ty = got;
            }
        }
        ty
    }

    /// `x with { .. }`: a copy of a struct with other fields, of an instance with other parameters.
    fn update(&mut self, e: &'p Expr, base: &'p Expr, record: &'p Record) -> Ty {
        let of = self.infer(base, Some(&Ty::Any));
        match &of {
            Ty::Struct(def, args) => {
                let sig = self.structure(*def);
                let mut bindings = sig.generics.iter().cloned().zip(args.iter().cloned()).collect();
                let name = &self.p.def(*def).name;
                self.fields(e.span, name, &sig.fields, record, true, &mut bindings);
            }
            Ty::Instance(def) | Ty::Module(def) => self.settings(*def, record),
            t if t.is_open() || *t == Ty::AnyInstance => {
                for entry in &record.entries {
                    if let EntryKind::Named { value, .. } = &entry.kind {
                        self.infer(value, None);
                    }
                }
            }
            t => {
                let message = format!("{} has no copy with other fields", self.show(t));
                self.error(codes::TYPE_MISMATCH, base.span, message);
                self.entries(record);
                return Ty::Error;
            }
        }
        of
    }

    /// Values for the parameters of an instance: in an `override`, a derived module, a copy.
    pub(super) fn settings(&mut self, def: DefId, record: &'p Record) {
        let sig = self.module(def);
        for entry in &record.entries {
            let (name, value) = match &entry.kind {
                EntryKind::Named { name, value } => (name, value),
                EntryKind::Value(value) if value.as_name().is_some() => {
                    let Some(name) = value.as_name() else { continue };
                    (name, value)
                }
                // `r_fb.value: 22kΩ`, `led = Diode(..)`: patches of the inside.
                EntryKind::Keyed { key, value } => {
                    let want = self.inside(def, key);
                    self.expect(value, &want);
                    continue;
                }
                EntryKind::Replace { target, value } => {
                    self.inside(def, target);
                    self.instance = true;
                    self.infer(value, None);
                    continue;
                }
                _ => {
                    let message = "an entry here is `parameter: value`";
                    self.error(codes::ELAB_UNKNOWN_ARG, entry.span, message);
                    continue;
                }
            };
            let ty = match sig.param(&name.name) {
                Some(param) => param.ty.clone(),
                None if name.name == "fitted" => Ty::Bool,
                // That an `out` cannot be set, the patches report.
                None if sig.out(&name.name).is_some() => Ty::Any,
                None => {
                    let message = format!("`{}` has no parameter `{}`", self.p.def(def).name, name.name);
                    self.error(codes::ELAB_UNKNOWN_ARG, entry.span, message);
                    self.quietly(|c| c.infer(value, None));
                    continue;
                }
            };
            let got = self.deeply(ty.is_subject(), |c| c.infer(value, Some(&ty)));
            match &got {
                Ty::Choice(t) if self.fits(t, &ty, None) => {}
                _ => {
                    self.fit(value, &got, &ty);
                }
            }
        }
    }

    /// The type of a path inside a module, `Any` if there is none: the patches report that.
    fn inside(&mut self, def: DefId, path: &'p Expr) -> Ty {
        let frame = self.module_frame(def, true);
        let ty = self.deeply(true, |c| {
            c.with_frame(frame, |c| c.quietly(|c| c.infer(path, None)))
        });
        if ty == Ty::Error { Ty::Any } else { ty }
    }

    // ---- connection points ------------------------------------------------------------------------------------------------------

    /// The kind of connection point of a type; `Err` for a value that is none, `Ok(None)` for one nobody knows.
    pub(super) fn point_kind(&mut self, ty: &Ty) -> Result<Option<DefId>, ()> {
        match ty {
            Ty::Net(def) | Ty::Interface(def) => Ok(Some(*def)),
            Ty::Conn | Ty::Pin | Ty::Subject => Ok(None),
            Ty::Option(t) | Ty::List(t) | Ty::Set(t) | Ty::Map(_, t) => self.point_kind(t),
            t if t.is_open() => Ok(None),
            _ => Err(()),
        }
    }

    /// Checks that all operands are points of one kind.
    pub(super) fn connect(&mut self, at: Span, points: &[Ty]) {
        let mut first: Option<&Ty> = None;
        for ty in points {
            let same = match (self.point_kind(ty), first) {
                (Err(()), _) => {
                    let message = format!("{} is no connection point", self.show(ty));
                    self.error(codes::CONNECT_KIND_MISMATCH, at, message);
                    return;
                }
                (Ok(None), _) => continue,
                (Ok(kind), Some(first)) => self.point_kind(first) == Ok(kind),
                (Ok(_), None) => true,
            };
            if !same && let Some(first) = first {
                let message = format!("{} and {} do not connect", self.show(first), self.show(ty));
                self.error(codes::CONNECT_KIND_MISMATCH, at, message);
                return;
            }
            first = first.or(Some(ty));
        }
    }

    /// A value connected to a point of type `to`.
    pub(super) fn join(&mut self, at: Span, value: &'p Expr, to: &Ty) {
        self.instance = false;
        match &value.kind {
            ExprKind::Nc => self.record(value.id, to),
            ExprKind::Record(record) => {
                let over = self.over.take();
                let interface = match self.point_kind(to) {
                    Ok(Some(def)) if self.p.def(def).kind == DefKind::Interface => Some(def),
                    _ => None,
                };
                let members = interface.map(|def| (def, self.interface(def)));
                match (&members, &over) {
                    // The members of an interface port.
                    (Some((def, sig)), _)
                        if !matches!(over, Some(Ty::Map(..))) || Self::is_block(record, &sig.members) =>
                    {
                        self.points(*def, &sig.members, false, record);
                    }
                    (_, Some(Ty::Map(key, _))) => self.per_key(record, to, key),
                    (_, Some(_)) => self.error(
                        codes::CONNECT_KIND_MISMATCH,
                        at,
                        "the parts are a list, and a map has names for keys: write `[x, y, ..]`",
                    ),
                    _ => {
                        let message = format!("{} has no members", self.show(to));
                        self.error(codes::CONNECT_KIND_MISMATCH, at, message);
                    }
                }
                self.over = over;
            }
            _ => {
                let got = self.infer(value, None);
                self.connect(at, &[to.clone(), got]);
            }
        }
    }

    fn port_block(&mut self, def: DefId, record: &'p Record) {
        let sig = self.module(def);
        self.points(def, &sig.ports, sig.open, record);
    }

    /// The entries `port: point` of a port block, or `member: point` of an interface port.
    fn points(&mut self, def: DefId, ports: &[super::super::sig::Member], open: bool, record: &'p Record) {
        let find = |name: &str| ports.iter().find(|m| m.name == name).map(|m| m.ty.clone());
        for entry in &record.entries {
            let unknown = |c: &mut Self, name: &Ident| {
                if open {
                    return;
                }
                let message = format!("`{}` has no port `{}`", c.p.def(def).name, name.name);
                c.error(codes::TYPE_UNKNOWN_MEMBER, name.span, message);
            };
            let (to, value) = match &entry.kind {
                EntryKind::Rest => continue,
                EntryKind::Named { name, value } => match find(&name.name) {
                    Some(ty) => (ty, value),
                    None => {
                        unknown(self, name);
                        self.quietly(|c| c.infer(value, None));
                        continue;
                    }
                },
                EntryKind::Value(value) => match value.as_name() {
                    Some(name) => match find(&name.name) {
                        Some(ty) => (ty, value),
                        None => {
                            unknown(self, name);
                            continue;
                        }
                    },
                    None => {
                        self.error(
                            codes::CONNECT_KIND_MISMATCH,
                            entry.span,
                            "an entry is `port: point`",
                        );
                        continue;
                    }
                },
                EntryKind::Keyed { key, value } => match first_name(key) {
                    Some(name) if find(&name.name).is_some() => {
                        let names = ports
                            .iter()
                            .map(|m| (m.name.clone(), Local::Known(m.ty.clone(), m.span)))
                            .collect();
                        let frame = Frame { names, element: None };
                        (self.with_frame(frame, |c| c.infer(key, None)), value)
                    }
                    Some(name) => {
                        unknown(self, name);
                        self.quietly(|c| c.infer(value, None));
                        continue;
                    }
                    None => {
                        self.error(codes::CONNECT_KIND_MISMATCH, key.span, "a key here is a port");
                        continue;
                    }
                },
                EntryKind::Spread(_) | EntryKind::Replace { .. } => {
                    self.error(
                        codes::CONNECT_KIND_MISMATCH,
                        entry.span,
                        "an entry is `port: point`",
                    );
                    continue;
                }
            };
            self.join(entry.span, value, &to);
        }
    }

    /// `I2C { sda: a, speed: 100kHz }`: members connect, fields narrow.
    fn pack(&mut self, def: DefId, record: &'p Record) {
        if self.quiet == 0 {
            self.interface_record(def, record, true);
        }
    }

    /// The record after an interface: of a pack with members, of a port's type only fields and optional members.
    pub(super) fn interface_record(&mut self, def: DefId, record: &'p Record, pack: bool) {
        let sig = self.interface(def);
        for entry in &record.entries {
            let (name, value) = match &entry.kind {
                EntryKind::Named { name, value } => (name, value),
                EntryKind::Value(value) if value.as_name().is_some() => {
                    let Some(name) = value.as_name() else { continue };
                    (name, value)
                }
                EntryKind::Rest => continue,
                EntryKind::Keyed { value, .. } => {
                    self.infer(value, None);
                    continue;
                }
                _ => {
                    self.error(
                        codes::TYPE_UNKNOWN_MEMBER,
                        entry.span,
                        "an entry is `member: value`",
                    );
                    continue;
                }
            };
            if let Some(field) = sig.fields.iter().find(|m| m.name == name.name) {
                self.expect(value, &field.ty.clone());
            } else if let Some(member) = sig.members.iter().find(|m| m.name == name.name) {
                if pack {
                    self.join(entry.span, value, &member.ty.clone());
                } else {
                    self.expect(value, &member.ty.clone());
                }
            } else {
                self.unknown_member(&Ty::Interface(def), name);
                self.quietly(|c| c.infer(value, None));
            }
        }
    }

    /// The record after a net or port: fields of its connection kind, and points that join the net.
    pub(super) fn net_record(&mut self, ty: &Ty, record: &'p Record, members: bool) {
        let of = match ty {
            Ty::List(t) | Ty::Map(_, t) | Ty::Option(t) => (**t).clone(),
            t => t.clone(),
        };
        let def = match &of {
            Ty::Net(def) => *def,
            Ty::Interface(def) => return self.interface_record(*def, record, false),
            _ => return self.entries(record),
        };
        let sig = self.interface(def);
        for entry in &record.entries {
            match &entry.kind {
                EntryKind::Named { name, value } => match sig.fields.iter().find(|m| m.name == name.name) {
                    Some(field) => {
                        self.expect(value, &field.ty.clone());
                    }
                    None => {
                        self.unknown_member(&of, name);
                        self.quietly(|c| c.infer(value, None));
                    }
                },
                EntryKind::Value(point) if members => self.join(entry.span, point, &of),
                _ => {
                    let message = "an entry here is `field: value`";
                    self.error(codes::TYPE_UNKNOWN_MEMBER, entry.span, message);
                }
            }
        }
    }

    // ---- blocks as values ---------------------------------------------------------------------------------------------------------

    fn match_(&mut self, e: &'p Expr, value: &'p Expr, arms: &'p [ast::Arm], want: Option<&Ty>) -> Ty {
        let of = self.infer(value, None);
        let mut result = want.cloned();
        let mut out = Ty::Error;
        for arm in arms {
            let mut frame = Frame::default();
            for (name, ty) in self.pattern(&arm.pattern, &of) {
                frame.names.insert(name.name, Local::Known(ty, name.span));
            }
            let got = self.with_frame(frame, |c| c.arm_body(&arm.body, result.as_ref()));
            if out == Ty::Error {
                out = got.clone();
            }
            if result.is_none() && got != Ty::Error {
                result = Some(got);
            }
        }
        if self.quiet == 0 {
            self.coverage(e, &of, arms);
        }
        out
    }

    fn lambda(
        &mut self,
        params: &'p [(Ident, Option<ast::TypeExpr>)],
        body: &'p ast::Body,
        want: Option<&Ty>,
    ) -> Ty {
        let (wants, result) = match want.map(Ty::plain) {
            Some(Ty::Fn(params, result)) => (params.to_vec(), Some((**result).clone())),
            // A wish may be a function from the value to its score.
            Some(Ty::Prefer(of)) => (vec![(**of).clone()], Some(Ty::ratio())),
            _ => (Vec::new(), None),
        };
        let mut frame = Frame::default();
        let mut types = Vec::new();
        for (i, (name, ty)) in params.iter().enumerate() {
            let ty = match (ty, wants.get(i)) {
                (Some(ty), _) => self.ty(ty),
                (None, Some(want)) if !matches!(want, Ty::Param(_)) => want.clone(),
                _ => Ty::Any,
            };
            types.push(ty.clone());
            frame.names.insert(name.name.clone(), Local::Known(ty, name.span));
        }
        let result = result.filter(|t| !t.is_open());
        let got = self.with_frame(frame, |c| match body {
            // The function of a `transform` may give a module call.
            ast::Body::Expr(e) => {
                c.instance = true;
                match &result {
                    Some(want) => c.check(e, want),
                    None => c.infer(e, None),
                }
            }
            ast::Body::Block(stmts) => c.code_result(stmts, result.as_ref()),
        });
        Ty::Fn(types.into(), Arc::new(got))
    }

    // ---- meanings --------------------------------------------------------------------------------------------------------------------

    pub(super) fn unknown_meaning(&mut self, name: &Ident) {
        let message = format!("there is no meaning `{}`", name.name);
        self.error(codes::MEANING_UNKNOWN, name.span, message);
    }

    /// The arguments of a meaning: of its parameters, or the number of an instance (`I2C(1)`).
    /// The arguments of `M(..)`; with `lifts` the type of the collection they range over.
    fn meaning_args(&mut self, at: Span, def: DefId, args: &'p [Arg], lifts: bool) -> Option<Ty> {
        let p = self.p;
        let ast::StmtKind::Meaning(meaning) = &p.stmt(def).kind else {
            return None;
        };
        if meaning.params.is_empty() {
            match args {
                [] => {}
                [one] if whole(&one.value).is_some_and(|n| n >= 0) => self.record(one.value.id, &Ty::Int),
                [one, ..] => {
                    let message = "a meaning without parameters takes the number of an instance";
                    self.error(codes::TYPE_MISMATCH, one.span, message);
                }
            }
            return None;
        }
        let place = self.file_place(p.def(def).file);
        let params = self.at_place(place, |c| c.quietly(|c| c.params(&meaning.params)));
        self.args(at, &params, args, Call::Meaning { lifts }).over
    }

    /// `I2C(1).sda` after `is` and `can`.
    pub(super) fn meaning_ref(&mut self, meaning: &'p MeaningRef) -> Option<DefId> {
        let last = meaning.path.last()?;
        let found = match meaning.path.as_slice() {
            [name] => match self.find(Space::Meaning, &name.name) {
                Found::Def(def) => Some(def),
                Found::Ambiguous(defs) => {
                    self.ambiguous(name, &defs);
                    return None;
                }
                _ => None,
            },
            path => self.quietly(|c| c.need_path(Space::Meaning, path)),
        };
        let Some(def) = found else {
            self.unknown_meaning(last);
            return None;
        };
        if let Some(args) = &meaning.args {
            self.meaning_args(meaning.span, def, args, false);
        }
        let p = self.p;
        if let ast::StmtKind::Meaning(decl) = &p.stmt(def).kind {
            let mut members = &decl.members;
            for name in &meaning.members {
                match members.iter().find(|m| m.name.name == name.name) {
                    Some(member) => members = &member.members,
                    None => {
                        let message = format!("the meaning `{}` has no member `{}`", last.name, name.name);
                        self.error(codes::MEANING_UNKNOWN, name.span, message);
                        return None;
                    }
                }
            }
        }
        Some(def)
    }

    /// The value of a `let`, with its declared type if it has one.
    pub(super) fn let_value(&mut self, l: &'p ast::Let) -> Ty {
        let Some(ty) = &l.ty else {
            let hint = self.pattern_hint(&l.pattern);
            self.instance = true;
            return self.infer(&l.value, hint.as_ref());
        };
        let want = self.ty(ty);
        let element = match &want {
            Ty::List(t) | Ty::Map(_, t) => (**t).clone(),
            _ => {
                self.instance = true;
                self.check(&l.value, &want);
                return want;
            }
        };
        let index = Frame {
            names: [("index".to_owned(), Local::Known(self.key_of(&want), ty.span))].into(),
            element: None,
        };
        let instances = matches!(element, Ty::Instance(_) | Ty::AnyInstance | Ty::AnyModule(_));
        let around = std::mem::replace(&mut self.over, instances.then(|| want.clone()));
        // A list or map as a whole, or one value per key.
        let whole = !instances
            && self.quietly(|c| {
                let got = c.infer(&l.value, Some(&want));
                got != Ty::Error && c.fits(&got, &want, Some(&l.value))
            });
        self.with_frame(index, |c| {
            c.instance = true;
            if whole {
                c.check(&l.value, &want);
            } else if let Ty::AnyModule(_) = element {
                c.infer(&l.value, None);
            } else {
                c.check(&l.value, &element);
            }
        });
        self.over = around;
        match element {
            Ty::AnyModule(_) => want.with_element(Ty::AnyInstance),
            _ => want,
        }
    }
}

/// One `element` for each key of the collection `over`.
pub(super) fn each_of(over: &Ty, element: Ty) -> Ty {
    match over {
        Ty::Map(..) => over.with_element(element),
        _ => Ty::list(element),
    }
}

/// The dimension of a number; a whole number is a `Ratio`.
fn dim_of(ty: &Ty) -> Option<Dim> {
    match ty {
        Ty::Quantity(dim) => Some(dim.clone()),
        Ty::Int => Some(Dim::ratio()),
        _ => None,
    }
}

fn ratio_of_int(ty: Ty) -> Ty {
    match ty {
        Ty::Int => Ty::ratio(),
        ty => ty,
    }
}

/// The dimension whose square is `dim`.
fn root(dim: &Dim) -> Dim {
    let half = dim.exponents().iter().map(|(def, n)| Dim::base(*def).pow(n / 2));
    half.fold(Dim::ratio(), |a, b| a.times(&b, 1))
}
