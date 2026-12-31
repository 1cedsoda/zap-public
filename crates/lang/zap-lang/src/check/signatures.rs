//! Types as written, and the signatures of declarations (spec sections 4.3, 6 and 7).

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_syntax::ast::{
    self, EntryKind, ExprKind, MapKey, Module, ModuleBody, Param, SignatureValue, Stmt, StmtKind, TypeExpr,
    TypeKind, VariantData,
};

use super::super::codes;
use super::super::program::{DefId, DefKind, Facet, FileIx, Found, Program, Space, bound_names};
use super::super::sig::{FnSig, InterfaceSig, LetSig, Member, ModuleSig, ParamSig, StructSig, VariantSig};
use super::super::ty::{Key, Signature, Ty};
use super::{Busy, Checker, Frame, Local, Place};

/// The statements of a module: of its body and of the facet files that belong to it.
pub(super) struct Part<'p> {
    pub file: FileIx,
    pub facet: Option<Facet>,
    pub stmts: &'p [Stmt],
}

impl<'p> Checker<'p> {
    // ---- types as written -------------------------------------------------------------------------------------

    pub(super) fn ty(&mut self, ty: &'p TypeExpr) -> Ty {
        match &ty.kind {
            TypeKind::Path { path, types, args } => self.path_type(ty, path, types, args.as_deref()),
            TypeKind::List { element, len } => {
                if let Some(len) = len {
                    self.expect(len, &Ty::Int);
                }
                Ty::list(self.ty(element))
            }
            TypeKind::Map { key, value } => {
                let key = match &**key {
                    MapKey::Type(t) => Key::Of(Arc::new(self.ty(t))),
                    MapKey::Keys(e) => self.keys(e),
                };
                Ty::Map(key, Arc::new(self.ty(value)))
            }
            TypeKind::Tuple(items) => Ty::Tuple(items.iter().map(|t| self.ty(t)).collect()),
            TypeKind::Fn { params, result } => {
                let params = params.iter().map(|t| self.ty(t)).collect();
                Ty::Fn(params, Arc::new(self.ty(result)))
            }
            TypeKind::Module(parts) => {
                let mut sig = Signature::default();
                for part in parts {
                    let items = match &part.value {
                        SignatureValue::Kind(kind) => {
                            if self.p.kind(self.at.file, &kind.name).is_none() {
                                self.error(
                                    codes::KIND_UNKNOWN,
                                    kind.span,
                                    format!("there is no kind `{}`", kind.name),
                                );
                            }
                            sig.kind = Some(kind.name.clone());
                            continue;
                        }
                        SignatureValue::Items(items) => items
                            .iter()
                            .map(|(name, t)| (name.name.clone(), t.as_ref().map(|t| self.ty(t))))
                            .collect(),
                    };
                    match part.name.name.as_str() {
                        "ports" => sig.ports = items,
                        "params" => sig.params = items,
                        _ => sig.outs = items,
                    }
                }
                Ty::AnyModule(Arc::new(sig))
            }
            TypeKind::Error => Ty::Error,
        }
    }

    /// The keys of `{keys: T}`: a list of strings, or `keys(x)`.
    fn keys(&mut self, e: &'p ast::Expr) -> Key {
        self.instance = false;
        if let ExprKind::List(items) = &e.kind {
            let mut names = Vec::new();
            for item in items {
                self.expect(item, &Ty::String);
                if let ExprKind::String(parts) = &item.kind
                    && let [ast::StringPart::Text(text)] = parts.as_slice()
                {
                    names.push(text.clone());
                }
            }
            self.record(e.id, &Ty::list(Ty::String));
            return Key::Names(names.into());
        }
        match self.infer(e, None) {
            Ty::List(key) | Ty::Set(key) => Key::Of(key),
            Ty::Error => Key::Of(Arc::new(Ty::Error)),
            Ty::Any => Key::Of(Arc::new(Ty::Any)),
            other => {
                let message = format!("{} is no list of keys", self.show(&other));
                self.error(codes::TYPE_MISMATCH, e.span, message);
                Key::Of(Arc::new(Ty::Error))
            }
        }
    }

    fn path_type(
        &mut self,
        ty: &'p TypeExpr,
        path: &'p [ast::Ident],
        types: &'p [TypeExpr],
        args: Option<&'p [ast::Arg]>,
    ) -> Ty {
        let Some(last) = path.last() else { return Ty::Error };
        let single = path.len() == 1;
        if single
            && let Some(Local::Known(t @ Ty::Param(_), _)) =
                self.at.frames.first().and_then(|f| f.names.get(&last.name))
        {
            return t.clone();
        }
        if single && last.name == "Fields" {
            // `Fields<at>` names a parameter, not a type.
            return match types.first().map(|t| &t.kind) {
                Some(TypeKind::Path { path, .. }) => Ty::FieldsOf(path.last().map_or("", |i| &i.name).into()),
                _ => Ty::Any,
            };
        }
        let mut found = None;
        if single {
            found = match self.find(Space::Value, &last.name) {
                Found::Def(def)
                    if self.p.def(def).kind != DefKind::Let && self.p.def(def).kind != DefKind::Fn =>
                {
                    Some(def)
                }
                Found::Ambiguous(defs) => {
                    self.ambiguous(last, &defs);
                    return Ty::Error;
                }
                _ => None,
            };
            if found.is_none() {
                if let Found::Def(dim) = self.find(Space::Dim, &last.name) {
                    return Ty::Quantity(self.units.dim(dim));
                }
                let of = |c: &mut Self| types.first().map_or(Ty::Any, |t| c.ty(t));
                match last.name.as_str() {
                    // `Range<T>` names the plain form of the quantity `T`.
                    "Range" => return of(self),
                    "Choice" => return Ty::Choice(Arc::new(of(self))),
                    "Option" => return Ty::option(of(self)),
                    "Set" => return Ty::set(of(self)),
                    "Prefer" => return Ty::Prefer(Arc::new(of(self))),
                    "Interface" => return Ty::TypeName(Arc::new(of(self))),
                    "Ratio" => return Ty::ratio(),
                    "module" => return Ty::AnyModule(Arc::default()),
                    "context" => return Ty::Context,
                    name => {
                        if let Some(t) = Program::builtin_type(name) {
                            return t;
                        }
                    }
                }
            }
        }
        let Some(def) = found.or_else(|| self.need_path(Space::Value, path)) else {
            return Ty::Error;
        };
        let params: Vec<Ty> = types.iter().map(|t| self.ty(t)).collect();
        match self.p.def(def).kind {
            DefKind::Struct => Ty::Struct(def, params.into()),
            DefKind::Enum => Ty::Enum(def, params.into()),
            DefKind::Alias => self.alias(def, &params),
            DefKind::Connection => Ty::Net(def),
            DefKind::Interface => {
                if self
                    .current
                    .is_some_and(|c| self.p.def(c).kind == DefKind::Interface)
                {
                    self.mention(def);
                }
                let sig = self.interface(def);
                self.args(
                    ty.span,
                    &sig.params,
                    args.unwrap_or(&[]),
                    super::args::Call::Interface,
                );
                Ty::Interface(def)
            }
            DefKind::Module if self.is_context(def) => Ty::Context,
            DefKind::Module => Ty::Instance(def),
            _ => {
                let message = format!("`{}` is no type", last.name);
                self.error(codes::TYPE_MISMATCH, last.span, message);
                Ty::Error
            }
        }
    }

    pub(super) fn is_context(&self, def: DefId) -> bool {
        self.p.is_context(def)
    }

    fn alias(&mut self, def: DefId, args: &[Ty]) -> Ty {
        let p = self.p;
        let StmtKind::Alias(alias) = &p.stmt(def).kind else {
            return Ty::Error;
        };
        if !self.busy.insert(Busy::Def(def)) {
            return Ty::Error;
        }
        self.mention(def);
        let place = self.generic_place(def, &alias.generics);
        let ty = self.at_place(place, |c| c.quietly(|c| c.ty(&alias.ty)));
        self.busy.remove(&Busy::Def(def));
        let names = alias.generics.iter().map(|g| g.name.clone());
        super::fits::substitute(&ty, &names.zip(args.iter().cloned()).collect())
    }

    /// The place of a declaration, with its type parameters in the first frame.
    pub(super) fn generic_place(&self, def: DefId, generics: &[ast::Ident]) -> Place {
        let mut place = self.file_place(self.p.def(def).file);
        let names = generics
            .iter()
            .map(|g| {
                let ty = Ty::Param(g.name.as_str().into());
                (g.name.clone(), Local::Known(ty, g.span))
            })
            .collect();
        place.frames.push(Frame { names, element: None });
        place
    }

    // ---- signatures ----------------------------------------------------------------------------------------------

    pub(super) fn params(&mut self, params: &'p [Param]) -> Vec<ParamSig> {
        params
            .iter()
            .map(|p| ParamSig {
                name: p.name.as_ref().map(|n| n.name.clone()),
                ty: self.ty(&p.ty),
                default: p.default.as_ref().map(|d| d.id),
                ambient: p.ambient,
                resolved: p.resolved,
                key: p.key,
                rest: p.rest,
                span: p.name.as_ref().map_or(p.span, |n| n.span),
            })
            .collect()
    }

    /// As [`Self::params`], where a type may name the parameters before it: `{keys(p): T}`.
    fn params_in_order(&mut self, params: &'p [Param]) -> Vec<ParamSig> {
        let mut out = Vec::new();
        for param in params {
            let sigs = self.params(std::slice::from_ref(param));
            for (name, sig) in param.name.iter().zip(&sigs) {
                self.bind(name, sig.ty.clone());
            }
            out.extend(sigs);
        }
        out
    }
    pub(super) fn function(&mut self, def: DefId) -> Arc<FnSig> {
        if let Some(sig) = self.sigs.functions.get(&def) {
            return Arc::clone(sig);
        }
        let p = self.p;
        let StmtKind::Fn(f) = &p.stmt(def).kind else {
            return Arc::new(FnSig {
                generics: Vec::new(),
                params: Vec::new(),
                result: Ty::Error,
            });
        };
        let place = self.generic_place(def, &f.generics);
        let sig = self.at_place(place, |c| {
            c.quietly(|c| {
                Arc::new(FnSig {
                    generics: f.generics.iter().map(|g| g.name.clone()).collect(),
                    params: c.params_in_order(&f.params),
                    // A function without a result type may only state facts.
                    result: f.result.as_ref().map_or(Ty::Fragment, |t| c.ty(t)),
                })
            })
        });
        self.sigs.functions.insert(def, Arc::clone(&sig));
        sig
    }

    pub(super) fn structure(&mut self, def: DefId) -> Arc<StructSig> {
        if let Some(sig) = self.sigs.structs.get(&def) {
            return Arc::clone(sig);
        }
        let p = self.p;
        let StmtKind::Struct(s) = &p.stmt(def).kind else {
            return Arc::new(StructSig {
                fact: None,
                generics: Vec::new(),
                fields: Vec::new(),
            });
        };
        let place = self.generic_place(def, &s.generics);
        let sig = Arc::new(StructSig {
            fact: s.fact.as_ref().map(|f| f.name.clone()),
            generics: s.generics.iter().map(|g| g.name.clone()).collect(),
            fields: self.at_place(place, |c| c.quietly(|c| c.params(&s.fields))),
        });
        self.sigs.structs.insert(def, Arc::clone(&sig));
        sig
    }

    pub(super) fn variants(&mut self, def: DefId) -> (Vec<String>, Arc<[VariantSig]>) {
        if let Some(sig) = self.sigs.enums.get(&def) {
            return sig.clone();
        }
        let p = self.p;
        let StmtKind::Enum(e) = &p.stmt(def).kind else {
            return (Vec::new(), Arc::from([]));
        };
        let place = self.generic_place(def, &e.generics);
        let variants = self.at_place(place, |c| {
            c.quietly(|c| {
                e.variants
                    .iter()
                    .map(|v| {
                        let (data, record) = match &v.data {
                            VariantData::None => (Vec::new(), false),
                            VariantData::Call(data) => (c.params(data), false),
                            VariantData::Record(data) => (c.params(data), true),
                        };
                        VariantSig {
                            name: v.name.name.clone(),
                            data,
                            record,
                        }
                    })
                    .collect()
            })
        });
        let sig = (e.generics.iter().map(|g| g.name.clone()).collect(), variants);
        self.sigs.enums.insert(def, sig.clone());
        sig
    }

    /// Of an interface or a connection kind.
    pub(super) fn interface(&mut self, def: DefId) -> Arc<InterfaceSig> {
        if let Some(sig) = self.sigs.interfaces.get(&def) {
            return Arc::clone(sig);
        }
        if !self.busy.insert(Busy::Def(def)) {
            // It contains itself, which has a finding; the names inside need no more than the declaration.
            return Arc::new(InterfaceSig {
                params: Vec::new(),
                members: Vec::new(),
                fields: Vec::new(),
            });
        }
        let p = self.p;
        let place = self.file_place(p.def(def).file);
        let sig = self.at_place(place, |c| {
            c.quietly(|c| {
                let member = |name: &ast::Ident, ty| Member {
                    name: name.name.clone(),
                    ty,
                    span: name.span,
                };
                match &p.stmt(def).kind {
                    StmtKind::Connection(connection) => InterfaceSig {
                        params: Vec::new(),
                        members: Vec::new(),
                        fields: connection
                            .fields
                            .iter()
                            .map(|f| member(&f.name, c.ty(&f.ty)))
                            .collect(),
                    },
                    StmtKind::Interface(i) => {
                        let params = c.params(&i.params);
                        let frame = c.param_frame(&params);
                        c.with_frame(frame, |c| {
                            let mut members = Vec::new();
                            let mut fields = Vec::new();
                            let net = c.default_net("module");
                            for n in &i.nets {
                                let ty = n.ty.as_ref().map_or(net.clone(), |t| c.ty(t));
                                members.push(member(&n.name, ty));
                            }
                            for m in &i.members {
                                let to = if m.is_field { &mut fields } else { &mut members };
                                to.push(member(&m.name, c.ty(&m.ty)));
                            }
                            InterfaceSig {
                                params,
                                members,
                                fields,
                            }
                        })
                    }
                    _ => InterfaceSig {
                        params: Vec::new(),
                        members: Vec::new(),
                        fields: Vec::new(),
                    },
                }
            })
        });
        self.busy.remove(&Busy::Def(def));
        let sig = Arc::new(sig);
        self.sigs.interfaces.insert(def, Arc::clone(&sig));
        sig
    }

    fn default_net(&self, kind: &str) -> Ty {
        let kind = self.p.kind(self.at.file, kind);
        kind.and_then(|k| k.net).map_or(Ty::Error, Ty::Net)
    }

    pub(super) fn param_frame(&self, params: &[ParamSig]) -> Frame {
        let names = params
            .iter()
            .filter_map(|p| Some((p.name.clone()?, Local::Known(p.ty.clone(), p.span))))
            .collect();
        Frame { names, element: None }
    }

    // ---- modules ---------------------------------------------------------------------------------------------------

    pub(super) fn module_ast(&self, def: DefId) -> Option<&'p Module> {
        match &self.p.stmt(def).kind {
            StmtKind::Module(m) => Some(m),
            _ => None,
        }
    }

    /// The module of `x.zap` its facet files belong to (spec 8.9).
    pub(super) fn facet_module(&self, file: FileIx) -> Option<DefId> {
        self.p.facet_module(file)
    }

    pub(super) fn parts(&mut self, def: DefId) -> Vec<Part<'p>> {
        let p = self.p;
        let Some(module) = self.module_ast(def) else {
            return Vec::new();
        };
        let file = p.def(def).file;
        let mut out = vec![Part {
            file,
            facet: None,
            stmts: module.body.stmts(),
        }];
        let facets: Vec<(Facet, FileIx)> = p.facet_files(file).collect();
        if !facets.is_empty() && self.facet_module(file) == Some(def) {
            out.extend(facets.into_iter().map(|(facet, ix)| Part {
                file: ix,
                facet: Some(facet),
                stmts: &p.file(ix).ast.stmts,
            }));
        }
        out
    }

    pub(super) fn module(&mut self, def: DefId) -> Arc<ModuleSig> {
        if let Some(sig) = self.sigs.modules.get(&def) {
            return Arc::clone(sig);
        }
        if !self.busy.insert(Busy::Def(def)) {
            return Arc::new(empty_module());
        }
        let place = self.file_place(self.p.def(def).file);
        let sig = Arc::new(self.at_place(place, |c| c.quietly(|c| c.new_module(def))));
        self.busy.remove(&Busy::Def(def));
        self.sigs.modules.insert(def, Arc::clone(&sig));
        sig
    }

    fn new_module(&mut self, def: DefId) -> ModuleSig {
        let Some(m) = self.module_ast(def) else {
            return empty_module();
        };
        let kind = self.p.kind(self.at.file, &m.kind.name);
        let mut sig = empty_module();
        if let ModuleBody::Derived(e) = &m.body
            && let ExprKind::With { base, record, .. } = &e.kind
            && let Some(base) = self.module_named(base)
        {
            sig = (*self.module(base)).clone();
            sig.base = Some(base);
            sig.presets
                .extend(record.entries.iter().filter_map(|e| match &e.kind {
                    EntryKind::Named { name, .. } => Some(name.name.clone()),
                    _ => None,
                }));
            // A kind like `module` does not widen what the base is.
            sig.kind = sig.kind.or(kind);
        } else {
            sig.kind = kind;
        }
        sig.stands_for = match (&m.subject, &sig.kind) {
            (Some(subject), Some(kind)) if kind.name == "component" => self.module_named(subject),
            _ => None,
        };
        let of_kind = sig.kind.as_ref().map_or_else(Vec::new, |k| k.facets.clone());
        sig.facets = match &m.facets {
            Some(narrowed) => {
                let named = |f: &String| narrowed.iter().any(|n| n.name == *f);
                of_kind.into_iter().filter(named).collect()
            }
            None => of_kind,
        };
        let params = self.params(m.params.as_deref().unwrap_or(&[]));
        sig.params.extend(params);
        let frame = self.param_frame(&sig.params);
        self.at.frames.push(frame);
        for part in self.parts(def) {
            self.at.file = part.file;
            self.collect(part.file, part.stmts, false, &mut sig);
        }
        self.at.frames.pop();
        if let Some((enter, leave)) = &m.through {
            sig.through = Some((enter.name.clone(), leave.name.clone()));
        } else if sig.through.is_none()
            && !sig.open
            && let [x, y] = sig.ports.as_slice()
            && matches!((x.name.as_str(), y.name.as_str()), ("a", "b") | ("b", "a"))
            // Two rows of a connector are no two ends.
            && matches!((&x.ty, &y.ty), (Ty::Net(_), Ty::Net(_)) | (Ty::Interface(_), Ty::Interface(_)))
        {
            sig.through = Some(("a".to_owned(), "b".to_owned()));
        }
        sig
    }

    fn collect(&mut self, file: FileIx, stmts: &'p [Stmt], nested: bool, sig: &mut ModuleSig) {
        let default = sig.kind.as_ref().and_then(|k| k.net).map_or(Ty::Error, Ty::Net);
        for stmt in stmts {
            let member = |name: &ast::Ident, ty| Member {
                name: name.name.clone(),
                ty,
                span: name.span,
            };
            match &stmt.kind {
                StmtKind::Port(port) if !nested => sig.ports.push(member(&port.name, self.ty(&port.ty))),
                StmtKind::Net(net) => {
                    let ty = net.ty.as_ref().map_or(default.clone(), |t| self.ty(t));
                    if nested {
                        sig.lets.push(LetSig {
                            file,
                            span: stmt.span,
                            names: vec![(net.name.name.clone(), net.name.span)],
                            nested,
                        });
                    } else {
                        sig.nets.push(member(&net.name, ty));
                    }
                }
                StmtKind::Out(out) if !nested => sig.outs.push(member(&out.name, self.ty(&out.ty))),
                StmtKind::PortAll(inner) => {
                    let inner = inner.as_name().and_then(|n| sig.param(&n.name));
                    match inner.map(|p| p.ty.clone()) {
                        Some(Ty::AnyModule(inner)) => {
                            for (name, ty) in &inner.ports {
                                sig.ports.push(Member {
                                    name: name.clone(),
                                    ty: ty.clone().unwrap_or(Ty::Any),
                                    span: stmt.span,
                                });
                            }
                            sig.open |= inner.ports.is_empty();
                        }
                        _ => sig.open = true,
                    }
                }
                StmtKind::Let(l) => {
                    let mut names = Vec::new();
                    bound_names(&l.pattern, &mut names);
                    sig.lets.push(LetSig {
                        file,
                        span: stmt.span,
                        names: names.into_iter().map(|n| (n.name, n.span)).collect(),
                        nested,
                    });
                }
                StmtKind::Moved { old, new } => {
                    if let (Some(old), Some(new)) = (old.as_name(), new.as_name()) {
                        sig.moved.insert(old.name.clone(), new.name.clone());
                    }
                }
                StmtKind::When { body, .. } | StmtKind::Gen(body) | StmtKind::For { body, .. } => {
                    self.collect(file, body, true, sig);
                }
                StmtKind::With { body: Some(body), .. } => self.collect(file, body, nested, sig),
                StmtKind::If { then, otherwise, .. } => {
                    self.collect(file, then, true, sig);
                    self.collect(file, otherwise, true, sig);
                }
                StmtKind::Expr(e) => {
                    if let ExprKind::Match { arms, .. } = &e.kind {
                        for arm in arms {
                            if let ast::Body::Block(body) = &arm.body {
                                self.collect(file, body, true, sig);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// The module an expression names: `M`, `a::M`, `M(..)`.
    pub(super) fn module_named(&mut self, e: &'p ast::Expr) -> Option<DefId> {
        match &e.kind {
            ExprKind::Call { callee, .. } => self.module_named(callee),
            ExprKind::Name(path) => {
                let def = self.quietly(|c| c.need_path(Space::Value, path))?;
                (self.p.def(def).kind == DefKind::Module).then_some(def)
            }
            _ => None,
        }
    }

    /// The names of a module's body. With `nested`, those of guards and `gen` blocks too.
    pub(super) fn module_frame(&mut self, def: DefId, nested: bool) -> Frame {
        let sig = self.module(def);
        let mut frame = Frame::default();
        for inner in [true, false] {
            if inner && !nested {
                continue;
            }
            for (i, l) in sig.lets.iter().enumerate().filter(|(_, l)| l.nested == inner) {
                for (name, span) in &l.names {
                    if inner || !frame_has(&frame, name, &sig, i) {
                        frame.names.insert(name.clone(), Local::Let(def, i, *span));
                    }
                }
            }
        }
        frame.names.extend(self.param_frame(&sig.params).names);
        for m in sig.nets.iter().chain(&sig.outs).chain(&sig.ports) {
            frame
                .names
                .insert(m.name.clone(), Local::Known(m.ty.clone(), m.span));
        }
        for (old, new) in &sig.moved {
            if !frame.names.contains_key(old)
                && let Some(local) = frame.names.get(new).cloned()
            {
                frame.names.insert(old.clone(), local);
            }
        }
        frame
    }

    /// The place of the statements of a module in `file`.
    pub(super) fn module_place(&mut self, def: DefId, file: FileIx, nested: bool) -> Place {
        let sig = self.module(def);
        let facet = self.p.file(file).facet.map(|(f, _)| f);
        let implied = match facet {
            Some(facet) => self.p.implied([facet]),
            None if sig.single_file() => self
                .p
                .implied(Facet::ALL.into_iter().filter(|f| sig.has_facet(f.name()))),
            None => Vec::new(),
        };
        let frame = self.module_frame(def, nested);
        Place {
            file,
            implied,
            frames: vec![frame],
            module: Some(def),
            header: None,
        }
    }

    /// The types of the names a `let` of a module binds.
    pub(super) fn let_types(&mut self, module: DefId, index: usize) -> BTreeMap<String, Ty> {
        if let Some(types) = self.lets.get(&(module, index)) {
            return types.clone();
        }
        // A circle of values: elaboration reports it, here the type stays open.
        if !self.busy.insert(Busy::Let(module, index)) {
            return BTreeMap::new();
        }
        let sig = self.module(module);
        // A derived module has the statements of its base.
        if let Some(base) = sig.base {
            self.busy.remove(&Busy::Let(module, index));
            return self.let_types(base, index);
        }
        let l = &sig.lets[index];
        let is_context = self.is_context(module);
        let place = match is_context {
            true => self.context_place(module, l.file, true),
            false => self.module_place(module, l.file, true),
        };
        let types = match find_stmt(
            self.parts(module).into_iter().filter(|p| p.file == l.file),
            l.span,
        ) {
            Some(StmtKind::Let(stmt)) => self.at_place(place, |c| {
                c.quietly(|c| {
                    let value = c.deeply(is_context, |c| c.let_value(stmt));
                    c.pattern_types(&stmt.pattern, &value)
                })
            }),
            Some(StmtKind::Net(net)) => {
                let ty = match &net.ty {
                    Some(ty) => self.at_place(place, |c| c.quietly(|c| c.ty(ty))),
                    None => sig.kind.as_ref().and_then(|k| k.net).map_or(Ty::Error, Ty::Net),
                };
                BTreeMap::from([(net.name.name.clone(), ty)])
            }
            _ => BTreeMap::new(),
        };
        self.busy.remove(&Busy::Let(module, index));
        self.lets.insert((module, index), types.clone());
        types
    }

    /// The type of a file-level constant.
    pub(super) fn constant(&mut self, def: DefId) -> Ty {
        if let Some(ty) = self.sigs.values.get(&def) {
            return ty.clone();
        }
        let p = self.p;
        let StmtKind::Let(l) = &p.stmt(def).kind else {
            return Ty::Error;
        };
        if p.stmt(def).broken || !self.busy.insert(Busy::Def(def)) {
            return Ty::Error;
        }
        let place = self.file_place(p.def(def).file);
        let types = self.at_place(place, |c| {
            c.quietly(|c| {
                let value = c.let_value(l);
                c.pattern_types(&l.pattern, &value)
            })
        });
        self.busy.remove(&Busy::Def(def));
        let ty = types.get(&p.def(def).name).cloned().unwrap_or(Ty::Error);
        self.sigs.values.insert(def, ty.clone());
        ty
    }
}

/// Whether an earlier `let` of the body itself has the name.
fn frame_has(frame: &Frame, name: &str, sig: &ModuleSig, index: usize) -> bool {
    matches!(frame.names.get(name), Some(Local::Let(_, i, _)) if *i < index && !sig.lets[*i].nested)
}

pub(super) fn find_stmt<'p>(
    parts: impl Iterator<Item = Part<'p>>,
    span: zap_base::diag::Span,
) -> Option<&'p StmtKind> {
    fn search(stmts: &[Stmt], span: zap_base::diag::Span) -> Option<&StmtKind> {
        let stmt = stmts
            .iter()
            .find(|s| s.span.start <= span.start && span.end <= s.span.end)?;
        if stmt.span == span && matches!(stmt.kind, StmtKind::Let(_) | StmtKind::Net(_)) {
            return Some(&stmt.kind);
        }
        match &stmt.kind {
            StmtKind::When { body, .. }
            | StmtKind::Gen(body)
            | StmtKind::For { body, .. }
            | StmtKind::With { body: Some(body), .. } => search(body, span),
            StmtKind::If { then, otherwise, .. } => search(then, span).or_else(|| search(otherwise, span)),
            StmtKind::Expr(e) => match &e.kind {
                ExprKind::Match { arms, .. } => arms.iter().find_map(|arm| match &arm.body {
                    ast::Body::Block(body) => search(body, span),
                    ast::Body::Expr(_) => None,
                }),
                _ => None,
            },
            _ => None,
        }
    }
    parts.into_iter().find_map(|part| search(part.stmts, span))
}

pub(super) fn empty_module() -> ModuleSig {
    ModuleSig {
        kind: None,
        params: Vec::new(),
        ports: Vec::new(),
        nets: Vec::new(),
        outs: Vec::new(),
        lets: Vec::new(),
        moved: BTreeMap::new(),
        base: None,
        stands_for: None,
        presets: Vec::new(),
        open: false,
        facets: Vec::new(),
        through: None,
    }
}
