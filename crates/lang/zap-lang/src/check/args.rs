//! Arguments: of functions, modules, interfaces, variants and meanings (spec sections 4.7, 6.3 and 7.6).

use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::diag::Span;
use zap_syntax::ast::{Arg, EntryKind, Expr, ExprKind, Record};

use super::super::codes;
use super::super::program::DefId;
use super::super::sig::ParamSig;
use super::super::ty::{Key, Ty};
use super::Checker;
use super::expr::each_of;
use super::fits::{Bindings, infer_params, substitute};

/// What is called, which decides how arguments are matched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Call {
    /// A function; one that returns facts takes collections element by element.
    Function {
        facts: bool,
    },
    Module,
    /// `default M(..)`: no argument is missing.
    Default,
    Interface,
    /// `lifts`: it stands where a fact takes one value, so a collection gives one value per key.
    Variant {
        lifts: bool,
    },
    Meaning {
        lifts: bool,
    },
}

impl Call {
    /// Whether a collection fits where the parameter takes one of its elements (spec 7.6).
    fn spreads(self) -> bool {
        matches!(
            self,
            Call::Function { facts: true } | Call::Variant { lifts: true } | Call::Meaning { lifts: true }
        )
    }
}

/// What the arguments of a call decided.
#[derive(Default)]
pub(super) struct Matched {
    pub bindings: Bindings,
    /// The type of the first collection the call ranges over.
    pub over: Option<Ty>,
}

impl<'p> Checker<'p> {
    pub(super) fn args(&mut self, call: Span, params: &[ParamSig], args: &'p [Arg], how: Call) -> Matched {
        self.args_after(call, params, args, how, None)
    }

    /// `first` is the receiver of `x.f(..)`, the first argument.
    pub(super) fn args_after(
        &mut self,
        call: Span,
        params: &[ParamSig],
        args: &'p [Arg],
        how: Call,
        first: Option<(&'p Expr, Ty)>,
    ) -> Matched {
        let mut out = Matched::default();
        let received = usize::from(first.is_some());
        let mut given: BTreeSet<&str> = BTreeSet::new();
        // The types of the arguments by parameter, for `Fields<at>`.
        let mut types: Vec<(String, Ty)> = Vec::new();
        let mut positional = params.iter().filter(|p| !p.rest || matches!(p.ty, Ty::List(_)));
        if let Some((e, got)) = first
            && let Some(param) = positional.next()
        {
            let want = param.ty.clone();
            infer_params(&want, &got, &mut out.bindings);
            let ty = self.place_arg(e, &got, &substitute(&want, &out.bindings), how, &mut out.over);
            if let Some(name) = &param.name {
                given.insert(name);
                types.push((name.clone(), ty));
            }
        }
        // Fields depend on the subject, so named arguments of a rest parameter come last.
        let mut later: Vec<(&'p Arg, &ParamSig)> = Vec::new();
        let mut rest = None;
        for arg in args {
            let param = match &arg.name {
                Some(name) => match params.iter().find(|p| p.is(&name.name) && !p.rest) {
                    Some(param) => param,
                    None => {
                        let collects = |p: &&ParamSig| p.rest && !matches!(p.ty, Ty::List(_));
                        if let Some(param) = params.iter().find(collects) {
                            later.push((arg, param));
                        } else {
                            self.unknown_arg(params, arg);
                        }
                        continue;
                    }
                },
                None if matches!(how, Call::Module | Call::Default | Call::Interface) => {
                    self.error(
                        codes::ELAB_POSITIONAL_ARG,
                        arg.span,
                        "the arguments of a module are named: `name: value`",
                    );
                    self.quietly(|c| c.infer(&arg.value, None));
                    // Which parameter was meant is unknown, so none is missing.
                    return out;
                }
                None => match rest.or_else(|| positional.next()) {
                    Some(param) if param.rest => {
                        rest = Some(param);
                        let element = param.ty.element().cloned().unwrap_or(Ty::Any);
                        self.one_arg(&arg.value, &element, how, &mut out);
                        given.extend(param.name.as_deref());
                        continue;
                    }
                    Some(param) => param,
                    None => {
                        self.error(codes::ELAB_UNKNOWN_ARG, arg.span, "one argument too many");
                        self.quietly(|c| c.infer(&arg.value, None));
                        continue;
                    }
                },
            };
            if let Some(name) = &param.name
                && !given.insert(name)
            {
                self.error(
                    codes::ELAB_UNKNOWN_ARG,
                    arg.span,
                    format!("`{name}` is given twice"),
                );
                continue;
            }
            let ty = self.one_arg(&arg.value, &param.ty, how, &mut out);
            types.extend(param.name.clone().map(|name| (name, ty)));
        }
        for (arg, param) in later {
            self.rest_arg(arg, param, &types, how, &mut out);
        }
        if how != Call::Default {
            let filled = args.iter().filter(|a| a.name.is_none()).count() + received;
            self.missing_args(call, params, &given, filled, how);
        }
        out
    }

    fn one_arg(&mut self, e: &'p Expr, want: &Ty, how: Call, out: &mut Matched) -> Ty {
        let want = substitute(want, &out.bindings);
        let ty = self.arg(e, &want, how, &mut out.over);
        infer_params(&want, &ty, &mut out.bindings);
        ty
    }

    /// An argument for a place that expects `want`; where the call broadcasts, a collection of it fits too.
    fn arg(&mut self, e: &'p Expr, want: &Ty, how: Call, over: &mut Option<Ty>) -> Ty {
        let spreads = how.spreads();
        self.instance = false;
        self.deeply(want.is_subject(), |c| {
            let takes_one = !matches!(
                want.plain(),
                Ty::List(_) | Ty::Set(_) | Ty::Map(..) | Ty::Any | Ty::Subject | Ty::Error
            );
            if spreads
                && takes_one
                && let ExprKind::List(items) = &e.kind
            {
                // Each element is checked where it is written.
                for item in items {
                    c.check(item, want);
                }
                let ty = Ty::list(want.clone());
                over.get_or_insert_with(|| ty.clone());
                c.spread(e, &ty);
                return ty;
            }
            // A map has the keys of the collection it stands beside.
            if spreads
                && takes_one
                && matches!(e.kind, ExprKind::Record(_))
                && let Some(Ty::Map(key, _)) = over
            {
                let ty = Ty::Map(key.clone(), Arc::new(want.clone()));
                let got = c.infer(e, Some(&ty));
                c.spread(e, &got);
                return got;
            }
            c.lifts = spreads && takes_one;
            let got = c.infer(e, Some(want));
            c.place_arg(e, &got, want, how, over)
        })
    }

    fn place_arg(&mut self, e: &'p Expr, got: &Ty, want: &Ty, how: Call, over: &mut Option<Ty>) -> Ty {
        match how {
            how if how.spreads() && !self.fits(got, want, Some(e)) => {
                if let Some(element) = self.element_of(got).filter(|_| !matches!(got, Ty::Module(_)))
                    && self.fits(&element, want, None)
                {
                    over.get_or_insert_with(|| got.clone());
                    self.spread(e, got);
                    return got.clone();
                }
            }
            // A parameter may stay a choice that selection makes.
            Call::Module | Call::Default => {
                if let Ty::Choice(t) = got
                    && self.fits(t, want, None)
                {
                    return got.clone();
                }
            }
            _ => {}
        }
        self.fit(e, got, want)
    }

    fn spread(&mut self, e: &Expr, ty: &Ty) {
        self.record(e.id, ty);
        if self.quiet == 0 {
            self.types[self.at.file.0 as usize].broadcasts.insert(e.id);
        }
    }

    /// A named argument for `..bounds: Fields<at>` or `..args: {K: T}`.
    fn rest_arg(
        &mut self,
        arg: &'p Arg,
        param: &ParamSig,
        types: &[(String, Ty)],
        how: Call,
        out: &mut Matched,
    ) {
        let Some(name) = &arg.name else { return };
        match &param.ty {
            Ty::FieldsOf(of) => {
                let subject = types
                    .iter()
                    .find(|(n, _)| **n == **of)
                    .map_or(Ty::Any, |(_, t)| t.clone());
                match self.field_of(&subject, &name.name) {
                    Some(ty) => {
                        self.arg(&arg.value, &ty, how, &mut out.over);
                    }
                    None => {
                        let message = format!("{} has no field `{}`", self.show(&subject), name.name);
                        self.error(codes::ELAB_UNKNOWN_ARG, arg.span, message);
                    }
                }
            }
            Ty::Map(key, value) => {
                if let Key::Of(key) = key
                    && let Ty::Enum(def, _) = &**key
                    && !self.variants(*def).1.iter().any(|v| v.name == name.name)
                {
                    let message = format!("{} has no variant `{}`", self.show(key), name.name);
                    self.error(codes::ELAB_UNKNOWN_ARG, arg.span, message);
                }
                self.one_arg(&arg.value, value, how, out);
            }
            _ => {
                self.expect(&arg.value, &Ty::Any);
            }
        }
    }

    /// A field of the net or the nets a fact is about.
    fn field_of(&mut self, subject: &Ty, name: &str) -> Option<Ty> {
        match subject {
            Ty::Net(def) => {
                let sig = self.interface(*def);
                sig.fields.iter().find(|m| m.name == name).map(|m| m.ty.clone())
            }
            Ty::Conn | Ty::Pin | Ty::Subject => self.any_field(name),
            t if t.is_open() => Some(Ty::Any),
            t => self.field_of(&t.element()?.clone(), name),
        }
    }

    fn unknown_arg(&mut self, params: &[ParamSig], arg: &'p Arg) {
        let name = arg.name.as_ref().map_or("", |n| &n.name);
        let known: Vec<&str> = params.iter().filter_map(|p| p.name.as_deref()).collect();
        let message = if known.is_empty() {
            format!("there is no parameter `{name}`; this takes no arguments")
        } else {
            format!("there is no parameter `{name}`; there are {}", known.join(", "))
        };
        self.error(codes::ELAB_UNKNOWN_ARG, arg.span, message);
        self.quietly(|c| c.infer(&arg.value, None));
    }

    /// `filled` counts the arguments without a name; they are all that says which data of `datasheet(String)` is there.
    fn missing_args(
        &mut self,
        call: Span,
        params: &[ParamSig],
        given: &BTreeSet<&str>,
        filled: usize,
        how: Call,
    ) {
        let unnamed = params.iter().skip(filled);
        let unnamed = unnamed.filter(|p| p.name.is_none() && p.default.is_none() && !p.rest);
        let unnamed: Vec<String> = unnamed.map(|p| self.show(&p.ty)).collect();
        let named = params
            .iter()
            .filter(|p| p.default.is_none() && !p.rest)
            // An open quantity is narrowed by the design; an ambient parameter takes the binding of its surroundings.
            .filter(|p| !(how == Call::Module && (p.ambient || matches!(p.ty.plain(), Ty::Quantity(_)))))
            .filter_map(|p| p.name.as_deref())
            .filter(|n| !given.contains(n))
            .map(str::to_owned);
        let missing: Vec<String> = unnamed.into_iter().chain(named).collect();
        if !missing.is_empty() {
            self.error(
                codes::ELAB_MISSING_ARG,
                call,
                format!("missing argument: {}", missing.join(", ")),
            );
        }
    }

    /// The arguments of `M(..)`.
    pub(super) fn module_args(&mut self, call: Span, def: DefId, args: &'p [Arg], how: Call) {
        let sig = self.module(def);
        let mut free: Vec<ParamSig> = sig.params.clone();
        for name in &sig.presets {
            for arg in args
                .iter()
                .filter(|a| a.name.as_ref().is_some_and(|n| n.name == *name))
            {
                self.error(
                    codes::PARAM_PRESET,
                    arg.span,
                    format!("`{name}` is fixed by `{}`", self.p.def(def).name),
                );
            }
            for p in free.iter_mut().filter(|p| p.is(name)) {
                p.ambient = true;
            }
        }
        self.args(call, &free, args, how);
    }

    /// The entries of `S { .. }`, of a record variant or of a pack's fields, against the fields. `loose` takes what is
    /// written for a copy with other fields.
    pub(super) fn fields(
        &mut self,
        at: Span,
        what: &str,
        fields: &[ParamSig],
        record: &'p Record,
        loose: bool,
        bindings: &mut Bindings,
    ) {
        let mut given: BTreeSet<&str> = BTreeSet::new();
        let mut spread = false;
        for entry in &record.entries {
            let (name, value) = match &entry.kind {
                EntryKind::Named { name, value } => (name, value),
                EntryKind::Value(value) => match value.as_name() {
                    Some(name) => (name, value),
                    None => {
                        self.error(
                            codes::TYPE_UNKNOWN_FIELD,
                            entry.span,
                            format!("an entry of `{what}` is `field: value`"),
                        );
                        continue;
                    }
                },
                EntryKind::Spread(e) => {
                    self.expect(e, &Ty::Any);
                    spread = true;
                    continue;
                }
                EntryKind::Rest | EntryKind::Keyed { .. } | EntryKind::Replace { .. } => {
                    self.error(
                        codes::TYPE_UNKNOWN_FIELD,
                        entry.span,
                        format!("an entry of `{what}` is `field: value`"),
                    );
                    continue;
                }
            };
            match fields.iter().find(|f| f.is(&name.name)) {
                Some(field) => {
                    given.extend(field.name.as_deref());
                    let want = substitute(&field.ty, bindings);
                    let deep = want.is_subject();
                    let got = self.deeply(deep, |c| c.expect(value, &want));
                    infer_params(&field.ty, &got, bindings);
                }
                None => {
                    let message = format!("`{what}` has no field `{}`", name.name);
                    self.error(codes::TYPE_UNKNOWN_FIELD, name.span, message);
                    self.quietly(|c| c.infer(value, None));
                }
            }
        }
        let missing: Vec<&str> = fields
            .iter()
            .filter(|f| f.default.is_none())
            .filter_map(|f| f.name.as_deref())
            .filter(|n| !given.contains(n))
            .collect();
        if !(loose || spread || missing.is_empty()) {
            let message = format!("`{what}` needs {}", missing.join(", "));
            self.error(codes::TYPE_MISSING_FIELD, at, message);
        }
    }

    /// The variant `index` of an enum, with the data of a call or without any.
    pub(super) fn variant(
        &mut self,
        at: Span,
        want: (DefId, &Arc<[Ty]>),
        index: usize,
        args: Option<&'p [Arg]>,
        lifts: bool,
    ) -> Ty {
        let (def, given) = want;
        let (generics, variants) = self.variants(def);
        let mut bindings: Bindings = generics.iter().cloned().zip(given.iter().cloned()).collect();
        let mut over = None;
        if let Some(variant) = variants.get(index) {
            let data: Vec<ParamSig> = variant
                .data
                .iter()
                .map(|p| ParamSig {
                    ty: substitute(&p.ty, &bindings),
                    ..p.clone()
                })
                .collect();
            // `Usb`, or `thermal()` and `Mains {}` without what has a default.
            let matched = self.args(at, &data, args.unwrap_or(&[]), Call::Variant { lifts });
            bindings.extend(matched.bindings);
            over = matched.over;
        }
        let one = Ty::Enum(def, bound(&generics, &bindings));
        match over {
            Some(over) => each_of(&over, one),
            None => one,
        }
    }
}

/// The type arguments in the order of the parameters; one that nothing decided stays open.
pub(super) fn bound(generics: &[String], bindings: &Bindings) -> Arc<[Ty]> {
    generics
        .iter()
        .map(|g| bindings.get(g).cloned().unwrap_or(Ty::Any))
        .collect()
}
