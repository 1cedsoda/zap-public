//! Calls: functions of the program, built-in ones, variants, meanings, wishes, methods of collections; broadcasting
//! (spec section 7.6) and the names of the facts a call makes (8.8).

use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{Arg, Body, Expr, ExprKind, Fn as FnDecl, Ident, StmtKind};

use super::super::super::Ref;
use super::super::super::program::{DefId, DefKind};
use super::super::super::sig::FnSig;
use super::super::super::ty::Ty;
use super::super::facts::{Site, Subject};
use super::super::path::{Key, Path};
use super::super::quantity::Quantity;
use super::super::value::{
    Callable, Cond, FactCall, Function, MeaningRef, ModuleValue, Op, Phase, Query, Struct, Sym, Value, Wish,
};
use super::super::{codes, geometry, sym};
use super::finished::Answer;
use super::{Eval, coerce, count};

/// An argument with its value, the receiver of `x.f(..)` first.
struct Given<'a> {
    name: Option<&'a str>,
    value: Value,
    expr: &'a Expr,
}

const SHAPES: [&str; 4] = ["linear", "exp", "asymptotic", "step"];
const WISHES: [&str; 7] = ["lower", "higher", "any", "toward", "away_from", "band", "steps"];

impl<'a> Eval<'a, '_> {
    pub(super) fn call(&mut self, e: &'a Expr, callee: &'a Expr, args: &'a [Arg]) -> Value {
        if !self.step(e.span) {
            return Value::Error;
        }
        if let ExprKind::Member { base, member } = &callee.kind {
            return self.method(e, callee, base, member, args);
        }
        let to = self.w.reference(self.file, callee.id);
        match to {
            Some(Ref::Builtin(name)) if WISHES.contains(name) => return self.wish_call(name, args),
            Some(Ref::Builtin(name)) => {
                let values: Vec<Value> = args.iter().map(|a| self.eval(&a.value)).collect();
                return self.builtin(name, &values, e.span);
            }
            Some(Ref::Meaning(def, members)) => {
                let meaning = MeaningRef {
                    def: *def,
                    number: None,
                    members: members.iter().map(|m| m.as_str().into()).collect(),
                };
                return self.meaning_call(e.span, meaning, args);
            }
            Some(Ref::Variant(def, index)) => {
                let given = self.given(None, args);
                return self.per_key(e.span, &given, |s, values, _| {
                    let names = given.iter().map(|g| g.name.map(Arc::from));
                    s.variant(*def, *index, names.zip(values.iter().cloned()).collect())
                });
            }
            Some(Ref::Def(def)) => match self.w.program.def(*def).kind {
                DefKind::Fn => {
                    let given = self.given(None, args);
                    return self.call_fn(e, *def, given);
                }
                DefKind::Interface => return Value::Type(*def),
                _ => {}
            },
            None if callee.as_name().is_some_and(|n| n.name == "Some") => {
                return args.first().map_or(Value::Error, |a| self.eval(&a.value));
            }
            _ => {}
        }
        let f = self.eval(callee);
        let given = self.given(None, args);
        self.apply_value(&f, given, e.span)
    }

    fn given(&mut self, first: Option<(&'a Expr, Value)>, args: &'a [Arg]) -> Vec<Given<'a>> {
        let mut out: Vec<Given<'a>> = Vec::with_capacity(args.len() + 1);
        out.extend(first.map(|(expr, value)| Given {
            name: None,
            value,
            expr,
        }));
        for arg in args {
            out.push(Given {
                name: arg.name.as_ref().map(|n| n.name.as_str()),
                value: self.eval(&arg.value),
                expr: &arg.value,
            });
        }
        out
    }

    fn apply_value(&mut self, f: &Value, given: Vec<Given<'a>>, at: Span) -> Value {
        match f.plain() {
            Value::Function(f) => {
                let values: Vec<Value> = given.into_iter().map(|g| g.value).collect();
                self.apply(f, &values, at)
            }
            // A module with some of its arguments, where a module is expected.
            Value::Module(m) => {
                let mut args = m.args.clone();
                for g in given {
                    let Some(name) = g.name else { return Value::Error };
                    if g.value.is_error() {
                        return Value::Error;
                    }
                    args.retain(|(n, _)| **n != *name);
                    args.push((name.into(), g.value));
                }
                Value::Module(Arc::new(ModuleValue { def: m.def, args }))
            }
            Value::Later(phase) => Value::Later(*phase),
            Value::Kernel(_) => Value::Later(Phase::Geometry),
            _ => Value::Error,
        }
    }

    /// Calls a function value with positional arguments.
    pub(in super::super) fn apply(&mut self, f: &Callable, values: &[Value], at: Span) -> Value {
        if !self.step(at) {
            return Value::Error;
        }
        match f {
            Callable::Builtin(name) => self.builtin(name, values, at),
            Callable::Fn(def) => {
                let Some((decl, sig)) = self.function(*def) else {
                    return Value::Error;
                };
                let bound = values.iter().map(|v| Some(v.clone()));
                let places = geometry::Places {
                    call: at,
                    arguments: Vec::new(),
                };
                self.run_fn(*def, decl, &sig, bound.collect(), &places)
            }
            Callable::Lambda { code, env } => {
                let Some(e) = self.w.lambda(*code) else {
                    return Value::Error;
                };
                // A function that is called again may find names of its own among those around the lambda, with what they
                // were in an earlier call.
                let names = env.iter().map(|(loc, value)| (loc.span(self.w.program), value));
                let names: Vec<(Span, &Value)> = names.collect();
                let outer: Vec<(Span, Option<Value>)> = names
                    .into_iter()
                    .map(|(span, value)| (span, self.locals.insert(span, value.clone())))
                    .collect();
                let value = self.in_file(code.file, |s| match &e.kind {
                    ExprKind::Lambda { params, body } => {
                        for ((name, _), value) in params.iter().zip(values) {
                            s.locals.insert(name.span, value.clone());
                        }
                        match &**body {
                            Body::Expr(e) => s.eval(e),
                            Body::Block(stmts) => s.run(stmts),
                        }
                    }
                    // The condition of a query: its element is there by name.
                    _ => {
                        s.elements.extend(values.first().cloned());
                        s.eval(e)
                    }
                });
                for (span, value) in outer {
                    match value {
                        Some(value) => self.locals.insert(span, value),
                        None => self.locals.remove(&span),
                    };
                }
                value
            }
        }
    }

    /// A lambda, or the condition of a query, with the names around it.
    pub(super) fn closure(&mut self, e: &'a Expr) -> Callable {
        let code = self.w.register(self.file, e);
        let env = self.locals.iter().filter_map(|(span, value)| {
            let file = self.w.file_of(span.file)?;
            Some((self.w.loc(file, *span), value.clone()))
        });
        Callable::Lambda {
            code,
            env: env.collect(),
        }
    }

    // ---- functions of the program ----------------------------------------------------------------------------------------

    pub(super) fn function(&self, def: DefId) -> Option<(&'a FnDecl, Arc<FnSig>)> {
        let StmtKind::Fn(decl) = &self.w.program.stmt(def).kind else {
            return None;
        };
        Some((decl, Arc::clone(self.w.signatures.functions.get(&def)?)))
    }

    fn call_fn(&mut self, e: &'a Expr, def: DefId, given: Vec<Given<'a>>) -> Value {
        let Some((decl, sig)) = self.function(def) else {
            return Value::Error;
        };
        if given.iter().any(|g| g.value.is_error()) {
            self.name_broken(&given.iter().map(|g| g.value.clone()).collect::<Vec<_>>());
            return Value::Error;
        }
        // Which argument each parameter takes; a rest parameter takes several.
        let mut places: Vec<Vec<usize>> = vec![Vec::new(); sig.params.len()];
        let mut next = 0;
        for (i, g) in given.iter().enumerate() {
            let at = match g.name {
                Some(name) => sig.params.iter().position(|p| p.is(name) && !p.rest).or_else(|| {
                    sig.params
                        .iter()
                        .position(|p| p.rest && !matches!(p.ty, Ty::List(_)))
                }),
                None => {
                    let takes = |p: &super::super::super::ParamSig| !p.rest || matches!(p.ty, Ty::List(_));
                    let at = sig.params.iter().skip(next).position(takes).map(|p| p + next);
                    if let Some(at) = at {
                        next = if sig.params[at].rest { at } else { at + 1 };
                    }
                    at
                }
            };
            let Some(at) = at else { return Value::Error };
            places[at].push(i);
        }
        let named = given.first().is_some_and(|g| self.ranges(g));
        self.per_key(e.span, &given, |s, values, key| {
            // The path of the first argument tells the elements apart.
            let element = key.filter(|_| !named);
            s.call_once(e, (def, decl, &sig), (&given, &places, values), element)
        })
    }

    /// Whether the call goes over the elements of this argument.
    fn ranges(&self, g: &Given<'a>) -> bool {
        let types = &self.w.types[self.file.0 as usize];
        types.broadcasts.contains(&g.expr.id) && g.value.is_collection()
    }

    /// Calls `one` with the values of the arguments, or once per key where some of them are collections that the call
    /// goes over (spec 7.6): then the result is a collection with these keys.
    fn per_key(
        &mut self,
        at: Span,
        given: &[Given<'a>],
        mut one: impl FnMut(&mut Self, &[Value], Option<&Key>) -> Value,
    ) -> Value {
        type Elements = Vec<(Key, Value)>;
        let elements: Vec<Option<Elements>> = given
            .iter()
            .map(|g| self.ranges(g).then(|| g.value.elements().unwrap_or_default()))
            .collect();
        let of: Vec<(&Elements, bool)> = given
            .iter()
            .zip(&elements)
            .filter_map(|(g, items)| Some((items.as_ref()?, matches!(g.value.plain(), Value::Map(_)))))
            .collect();
        let Some((first, keyed)) = of.first().copied() else {
            let values: Vec<Value> = given.iter().map(|g| g.value.clone()).collect();
            return one(self, &values, None);
        };
        let keys = |items: &Elements| items.iter().map(|(k, _)| k.clone()).collect::<Vec<Key>>();
        let order = keys(first);
        if of.iter().any(|(items, k)| *k != keyed || keys(items) != order) {
            let message = "the collections of this statement have different keys";
            self.report(codes::BROADCAST_KEYS, at, message);
            return Value::Error;
        }
        let mut out = Vec::with_capacity(order.len());
        for (i, key) in order.into_iter().enumerate() {
            if !self.step(at) {
                return Value::Error;
            }
            let values: Vec<Value> = given
                .iter()
                .zip(&elements)
                .map(|(g, items)| match items {
                    Some(items) => items.get(i).map_or(Value::Error, |(_, v)| v.clone()),
                    None => g.value.clone(),
                })
                .collect();
            let value = one(self, &values, Some(&key));
            out.push((key, value));
        }
        Value::collection(out, keyed)
    }

    fn call_once(
        &mut self,
        e: &'a Expr,
        (def, decl, sig): (DefId, &'a FnDecl, &FnSig),
        (given, places, values): (&[Given<'a>], &[Vec<usize>], &[Value]),
        element: Option<&Key>,
    ) -> Value {
        let bound: Vec<Option<Value>> = sig
            .params
            .iter()
            .zip(places)
            .map(|(param, of)| {
                if param.rest {
                    return Some(match param.ty {
                        Ty::List(_) => Value::List(of.iter().map(|i| values[*i].clone()).collect()),
                        _ => {
                            let mut entries: Vec<(Key, Value)> = of
                                .iter()
                                .filter_map(|i| Some((Key::Name(given[*i].name?.into()), values[*i].clone())))
                                .collect();
                            entries.sort_by(|a, b| a.0.cmp(&b.0));
                            Value::Map(entries.into())
                        }
                    });
                }
                of.first().map(|i| coerce(values[*i].clone(), &param.ty))
            })
            .collect();
        let site = || {
            let mut keys = Vec::new();
            for (param, of) in sig.params.iter().zip(places).filter(|(p, _)| p.key) {
                for i in of {
                    match (param.rest, given[*i].name, &param.name) {
                        (true, Some(name), _) => keys.push((name.into(), None)),
                        (_, _, Some(name)) => {
                            keys.push((name.as_str().into(), self.written(&values[*i], given[*i].expr)));
                        }
                        _ => {}
                    }
                }
            }
            let first = places.first().and_then(|of| of.first());
            Site {
                function: self.w.name(def).into(),
                subject: first.and_then(|i| self.subject(&values[*i], given[*i].expr)),
                keys,
                element: element.cloned(),
            }
        };
        let site = matches!(facts_of(&sig.result), Some(def) if self.w.facet(def).is_some())
            .then(|| Arc::new(site()));
        let written = |of: &Vec<usize>| of.first().and_then(|i| given.get(*i)).map(|g| g.expr.span);
        let at = geometry::Places {
            call: e.span,
            arguments: places.iter().map(written).collect(),
        };
        let value = self.run_fn(def, decl, sig, bound, &at);
        match site {
            Some(site) => {
                // No function calls itself, so the parameters still hold what this call gave them.
                let args = sig.params.iter().map(|p| {
                    let name = p.name.as_deref().unwrap_or("").into();
                    (name, self.locals.get(&p.span).cloned().unwrap_or(Value::Error))
                });
                let call = Arc::new(FactCall {
                    def,
                    args: args.collect(),
                });
                named_by(value, &site, &call)
            }
            None => value,
        }
    }

    pub(super) fn run_fn(
        &mut self,
        def: DefId,
        decl: &'a FnDecl,
        sig: &FnSig,
        bound: Vec<Option<Value>>,
        at: &geometry::Places,
    ) -> Value {
        if self.w.is_unusable(def) {
            return Value::Error;
        }
        let file = self.w.program.def(def).file;
        let mut bound = bound.into_iter();
        let mut args = Vec::new();
        for param in &sig.params {
            let value = match (bound.next().flatten(), param.default) {
                (Some(value), _) => value,
                (None, Some(default)) => self.default_value(file, def, default, &param.ty),
                (None, None) => return Value::Error,
            };
            self.learn(&value, &param.ty);
            self.locals.insert(param.span, value.clone());
            args.push((param.name.as_deref().unwrap_or("").into(), value));
        }
        let Some(body) = &decl.body else {
            if self.finished.is_some() {
                if self.w.is_std(def, "i18n", "tr") {
                    args.iter_mut().skip(1).for_each(|(_, v)| *v = self.text_args(v));
                } else if let Some(answer) = self.ask_design(def, &args, at.call) {
                    return answer;
                }
            }
            if self.w.is_std(def, "i18n", "tr")
                && let Some(text) = super::tr(self, &args)
            {
                return text;
            }
            if let (true, [(_, of)]) = (self.w.is_std(def, "conductor", "system_net"), args.as_slice()) {
                return if of.is_error() {
                    Value::Error
                } else {
                    Value::Query(Arc::new(Query::System(of.clone())))
                };
            }
            if self.w.is_external(def) {
                return self.external_call(def, args, at);
            }
            return geometry::call(self, def, args, at);
        };
        let answer = self.finished.as_ref().and_then(|_| Answer::of(def, &args));
        if let (Some(finished), Some(answer)) = (&self.finished, &answer)
            && let Some(value) = finished.answers.get(answer)
        {
            return value.clone();
        }
        let name = Arc::from(self.w.name(def));
        let outer = self
            .body
            .making
            .as_mut()
            .map(|m| std::mem::replace(&mut m.function, name));
        let value = self.in_file(file, |s| s.run(body));
        if let (Some(making), Some(outer)) = (&mut self.body.making, outer) {
            making.function = outer;
        }
        let value = coerce(value, &sig.result);
        let is_whole = self.steps < self.budget();
        if let (Some(finished), Some(answer), true) = (&mut self.finished, answer, is_whole) {
            finished.answers.insert(answer, value.clone());
        }
        value
    }

    /// How an argument names a fact: the path it is written as, else nothing.
    fn subject(&self, value: &Value, e: &Expr) -> Option<Subject> {
        match value.plain() {
            Value::Str(text) => Some(Subject::Text(Arc::clone(text))),
            Value::List(items) if !items.is_empty() => {
                let paths: Option<Vec<Path>> = items.iter().map(|v| self.value_path(v)).collect();
                paths.map(|p| Subject::List(p.into()))
            }
            v @ Value::Meaning(..) => {
                let name = self.written(v, e)?;
                Some(Subject::Path(Path::name(&*name)))
            }
            v => self
                .value_path(v)
                .or_else(|| self.expr_path(e))
                .map(Subject::Path),
        }
    }

    /// A key argument as text.
    fn written(&self, value: &Value, e: &Expr) -> Option<Arc<str>> {
        let path = self.value_path(value).or_else(|| self.expr_path(e));
        let text = match (path, value.plain()) {
            (Some(path), _) if path.is_root() => "self".to_owned(),
            (Some(path), _) => path.to_string(),
            (None, Value::Meaning(meaning, args)) => {
                let args: Vec<String> = args
                    .iter()
                    .filter_map(|(_, v)| self.value_path(v).map(|p| p.to_string()))
                    .collect();
                let mut text = self.w.name(meaning.def).to_owned();
                for member in &meaning.members {
                    text.push('.');
                    text.push_str(member);
                }
                if !args.is_empty() {
                    text.push_str(&format!("({})", args.join(", ")));
                }
                text
            }
            (None, v) => {
                let file = self.w.program.file(self.file);
                let written = file.text.get(e.span.start as usize..e.span.end as usize);
                self.show(v).or_else(|| written.map(str::to_owned))?
            }
        };
        Some(text.into())
    }

    /// The path of an object of the design.
    pub(super) fn value_path(&self, value: &Value) -> Option<Path> {
        match value.plain() {
            Value::Instance(child) => self.child_path(*child),
            Value::Point(point) => self.point_path(*point),
            Value::Object(path) | Value::Fact(path, _) => Some(path.clone()),
            _ => None,
        }
    }

    fn expr_path(&self, e: &Expr) -> Option<Path> {
        match &e.kind {
            ExprKind::Name(path) => {
                let of = self.w.reference(self.file, e.id)?;
                matches!(of, Ref::Local(_) | Ref::Def(_))
                    .then(|| path.last().map(|n| Path::name(n.name.as_str())))?
            }
            ExprKind::Member { base, member } => Some(self.expr_path(base)?.child(member.name.as_str())),
            _ => None,
        }
    }

    // ---- wishes and meanings --------------------------------------------------------------------------------------------------

    fn wish_call(&mut self, kind: &'static str, args: &'a [Arg]) -> Value {
        let mut wish = Wish {
            kind,
            args: Vec::new(),
            shape: None,
            weight: None,
        };
        for arg in args {
            if arg.name.is_some() {
                let value = self.eval(&arg.value);
                wish.weight = self.sym(&value).and_then(|s| s.known());
                continue;
            }
            let (name, parts) = match &arg.value.kind {
                ExprKind::Call { callee, args } => (callee.as_name(), args.as_slice()),
                _ => (arg.value.as_name(), &[][..]),
            };
            let shape = name.and_then(|n| SHAPES.into_iter().find(|s| *s == n.name));
            match shape {
                Some(shape) => {
                    let parts = parts.iter().map(|a| self.eval(&a.value)).collect();
                    wish.shape = Some((shape, parts));
                }
                None => {
                    let value = self.eval(&arg.value);
                    if value.is_error() {
                        return Value::Error;
                    }
                    wish.args.push(value);
                }
            }
        }
        Value::Wish(Arc::new(wish))
    }

    fn meaning_call(&mut self, at: Span, mut meaning: MeaningRef, args: &'a [Arg]) -> Value {
        let StmtKind::Meaning(decl) = &self.w.program.stmt(meaning.def).kind else {
            return Value::Error;
        };
        let given = self.given(None, args);
        if decl.params.is_empty() {
            meaning.number = given.first().and_then(|g| match g.value.plain() {
                Value::Int(i) => Some(*i),
                _ => None,
            });
            return Value::Meaning(Arc::new(meaning), Arc::from([]));
        }
        let mut places = decl.params.iter().filter_map(|p| p.name.as_ref());
        let names: Vec<Option<Arc<str>>> = given
            .iter()
            .map(|g| {
                let name = g.name.or_else(|| places.next().map(|n| n.name.as_str()));
                name.map(Arc::from)
            })
            .collect();
        let meaning = Arc::new(meaning);
        self.per_key(at, &given, |_, values, _| {
            let args = names.iter().cloned().zip(values);
            let args = args.filter_map(|(name, value)| Some((name?, value.clone())));
            Value::Meaning(Arc::clone(&meaning), args.collect())
        })
    }

    // ---- built-in functions ---------------------------------------------------------------------------------------------------------

    fn builtin(&mut self, name: &str, values: &[Value], at: Span) -> Value {
        if values.iter().any(Value::is_error) {
            return Value::Error;
        }
        let function = match name {
            "min" | "max" => return self.extremum(name, values),
            "rem" => {
                return match (values.first().map(Value::plain), values.get(1).map(Value::plain)) {
                    (Some(Value::Int(a)), Some(Value::Int(b))) if *b != 0 => Value::Int(a.rem_euclid(*b)),
                    (Some(Value::Later(phase)), _) | (_, Some(Value::Later(phase))) => Value::Later(*phase),
                    _ => Value::Error,
                };
            }
            "same" => {
                let [a, b] = values else { return Value::Error };
                return match (self.sym(a), self.sym(b)) {
                    (Some(a), Some(b)) => Cond::test(super::Test::Same, a, b).into(),
                    _ => self.equal(a, b).map_or(Value::Error, Value::from),
                };
            }
            "keys" => {
                return match values.first().map(Value::plain) {
                    Some(Value::Later(phase)) => Value::Later(*phase),
                    Some(v) => self.member(v, "keys", at),
                    None => Value::Error,
                };
            }
            "abs" => Function::Abs,
            "sqrt" => Function::Sqrt,
            "exp" => Function::Exp,
            "log10" => Function::Log10,
            "sin" => Function::Sin,
            "cos" => Function::Cos,
            "floor" => Function::Floor,
            "ceil" => Function::Ceil,
            "round" => Function::Round,
            _ => return Value::Error,
        };
        let Some(value) = values.first() else {
            return Value::Error;
        };
        if let (Value::Int(i), Function::Abs) = (value.plain(), function) {
            return i.checked_abs().map_or(Value::Error, Value::Int);
        }
        let Some(s) = self.sym(value) else {
            return Value::Error;
        };
        if let Some(phase) = s.lost() {
            return Value::Later(phase);
        }
        let whole = matches!(function, Function::Floor | Function::Ceil | Function::Round);
        let result = Sym::function(function, s);
        if whole
            && let Some(q) = result.known()
            && let Some(r) = q.single().and_then(|b| b.exact())
            && r.is_whole()
            && let Ok(i) = i64::try_from(r.numerator())
        {
            return Value::Int(i);
        }
        result.into()
    }

    fn extremum(&mut self, name: &str, values: &[Value]) -> Value {
        let list = match values {
            [one] => one
                .elements()
                .map(|items| items.into_iter().map(|(_, v)| v).collect::<Vec<_>>()),
            _ => None,
        };
        let values = list.as_deref().unwrap_or(values);
        let ints: Option<Vec<i64>> = values
            .iter()
            .map(|v| match v.plain() {
                Value::Int(i) => Some(*i),
                _ => None,
            })
            .collect();
        if let Some(ints) = ints {
            let found = if name == "min" {
                ints.into_iter().min()
            } else {
                ints.into_iter().max()
            };
            return found.map_or(Value::Error, Value::Int);
        }
        let op = if name == "min" { Op::Min } else { Op::Max };
        self.fold(values, op)
    }

    fn fold(&mut self, values: &[Value], op: Op) -> Value {
        let mut out: Option<Sym> = None;
        for value in values {
            let Some(s) = self.sym(value) else {
                return Value::Error;
            };
            if let Some(phase) = s.lost() {
                return Value::Later(phase);
            }
            out = Some(match out {
                Some(sum) => Sym::op(op, sum, s),
                None => s,
            });
        }
        out.map_or_else(
            || {
                if op == Op::Add {
                    Quantity::point(0).into()
                } else {
                    Value::Error
                }
            },
            Value::from,
        )
    }

    // ---- methods --------------------------------------------------------------------------------------------------------------------------

    fn method(
        &mut self,
        e: &'a Expr,
        callee: &'a Expr,
        base: &'a Expr,
        member: &'a Ident,
        args: &'a [Arg],
    ) -> Value {
        let of = self.eval(base);
        if of.is_error() {
            return Value::Error;
        }
        // `x.f(..)` with a function of the program: `x` is its first argument.
        if let Some(Ref::Def(def)) = self.w.reference(self.file, callee.id) {
            let given = self.given(Some((base, of)), args);
            return self.call_fn(e, *def, given);
        }
        if member.name == "or" {
            return match of.plain() {
                Value::None => args.first().map_or(Value::Error, |a| self.eval(&a.value)),
                Value::Some(inner) => (**inner).clone(),
                _ => of,
            };
        }
        if let Value::Content(steps) = of.plain() {
            let args: Vec<Value> = args.iter().map(|a| self.eval(&a.value)).collect();
            return self.content_method(steps, &member.name, &args);
        }
        if matches!(of.plain(), Value::Query(_) | Value::Module(_))
            && let Some(items) = self.listed(&of)
        {
            let of = Value::List(items.into());
            let given = self.given(None, args);
            let first = given.first().map(|g| g.value.clone());
            let items = of.elements().unwrap_or_default();
            return self.collection_method(&of, items, &member.name, first, e.span);
        }
        if let Value::Later(phase) = of.plain() {
            return Value::Later(*phase);
        }
        if let Some(items) = of.elements() {
            let given = self.given(None, args);
            let first = given.first().map(|g| g.value.clone());
            return self.collection_method(&of, items, &member.name, first, e.span);
        }
        if let Value::Query(_) = of.plain() {
            return Value::Later(Phase::Fields);
        }
        let f = self.member(&of, &member.name, member.span);
        let given = self.given(None, args);
        self.apply_value(&f, given, e.span)
    }

    fn collection_method(
        &mut self,
        of: &Value,
        items: Vec<(Key, Value)>,
        name: &str,
        first: Option<Value>,
        at: Span,
    ) -> Value {
        let keyed = matches!(of.plain(), Value::Map(_));
        let each = |s: &mut Self, v: &Value| match first.as_ref().map(Value::plain) {
            Some(Value::Function(f)) => s.apply(f, std::slice::from_ref(v), at),
            _ => Value::Error,
        };
        match name {
            "map" => {
                let mut out = Vec::with_capacity(items.len());
                for (key, value) in items {
                    let value = each(self, &value);
                    if value.is_error() {
                        return Value::Error;
                    }
                    out.push((key, value));
                }
                Value::collection(out, keyed)
            }
            "filter" => {
                let mut out = Vec::new();
                for (key, value) in items {
                    let keep = each(self, &value);
                    let kept = self.cond(&keep).and_then(|c| match self.finished {
                        Some(_) => self.decided_now(&c),
                        None => c.known(),
                    });
                    match kept {
                        Some(true) => out.push((key, value)),
                        Some(false) => {}
                        None if keep.is_error() => return Value::Error,
                        // How many elements there are is structure.
                        None => {
                            self.too_late(&keep, at);
                            return Value::Error;
                        }
                    }
                }
                Value::collection(out, keyed)
            }
            "all" | "any" => {
                let mut out = Cond::Const(name == "all");
                for (_, value) in items {
                    let one = each(self, &value);
                    let Some(one) = self.cond(&one) else {
                        return Value::Error;
                    };
                    out = if name == "all" {
                        Cond::and(out, one)
                    } else {
                        Cond::or(out, one)
                    };
                }
                out.into()
            }
            "contains" => {
                let Some(wanted) = first else { return Value::Error };
                let mut out = Some(false);
                for (_, value) in items {
                    let Some(same) = self.equal(&value, &wanted) else {
                        return Value::Error;
                    };
                    out = sym::kleene_or(out, same.known());
                }
                out.map_or(Value::Later(Phase::Fields), Value::Bool)
            }
            "sum" | "min" | "max" => {
                let values: Vec<Value> = items.into_iter().map(|(_, v)| v).collect();
                if name != "sum" {
                    return self.extremum(name, &values);
                }
                let ints = values.iter().map(|v| match v.plain() {
                    Value::Int(i) => Some(*i),
                    _ => None,
                });
                match ints.collect::<Option<Vec<i64>>>() {
                    Some(ints) if !ints.is_empty() => ints
                        .into_iter()
                        .try_fold(0i64, i64::checked_add)
                        .map_or(Value::Error, Value::Int),
                    _ => self.fold(&values, Op::Add),
                }
            }
            "len" => count(items.len()),
            _ => Value::Error,
        }
    }
}

/// The struct a result type holds.
fn facts_of(ty: &Ty) -> Option<DefId> {
    match ty {
        Ty::Struct(def, _) => Some(*def),
        Ty::List(t) | Ty::Set(t) | Ty::Map(_, t) | Ty::Option(t) => facts_of(t),
        _ => None,
    }
}

/// Gives the facts of a value the site of the call that returned them; one that a call inside made keeps its own.
fn named_by(value: Value, site: &Arc<Site>, call: &Arc<FactCall>) -> Value {
    match value {
        Value::Struct(s) if s.site.is_none() => Value::Struct(Arc::new(Struct {
            site: Some(Arc::clone(site)),
            call: Some(Arc::clone(call)),
            ..(*s).clone()
        })),
        Value::List(items) => Value::List(items.iter().map(|v| named_by(v.clone(), site, call)).collect()),
        Value::Map(entries) => {
            let named = entries
                .iter()
                .map(|(k, v)| (k.clone(), named_by(v.clone(), site, call)));
            Value::Map(named.collect())
        }
        v => v,
    }
}
