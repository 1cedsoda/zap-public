//! Declarations at file level.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_syntax::ast::{
    self, Expr, ExprKind, Ident, MeaningMember, Module, ModuleBody, Param, Stmt, StmtKind, VariantData,
};

use super::super::Ref;
use super::super::codes;
use super::super::kinds::{self, KindBody, KindInfo};
use super::super::program::{DefId, DefKind, FACETS, FileIx, Space, bound_names};
use super::super::text;
use super::super::ty::Ty;
use super::stmt::Rules;
use super::{Checker, Frame, Local};

/// The parameters of `from wasm("..", sha256: "..")`.
const WASM: [&str; 2] = ["path", "sha256"];

impl<'p> Checker<'p> {
    pub(super) fn file(&mut self, ix: FileIx) {
        let p = self.p;
        let file = p.file(ix);
        self.at = self.file_place(ix);
        if let Some((facet, owner)) = file.facet {
            match self.facet_module(owner) {
                Some(module) => {
                    self.sigs.facet_modules.insert(ix, module);
                }
                None => {
                    let first = file
                        .ast
                        .stmts
                        .iter()
                        .find(|s| !matches!(s.kind, StmtKind::Use(_)));
                    if let Some(first) = first {
                        let message = format!(
                            "the {} file belongs to one module: the one named like the file, `Main`, or the only one",
                            facet.name()
                        );
                        self.error(codes::FACET_NO_MODULE, first.span, message);
                    }
                }
            }
            return;
        }
        for (at, stmt) in file.ast.stmts.iter().enumerate() {
            if stmt.broken {
                continue;
            }
            self.current = p.defs_of(ix).find(|d| p.def(*d).stmt == at);
            self.declaration(ix, at, stmt);
            self.current = None;
        }
    }

    fn declaration(&mut self, ix: FileIx, at: usize, stmt: &'p Stmt) {
        let def = self.current;
        match &stmt.kind {
            StmtKind::Use(_) | StmtKind::Dim { .. } | StmtKind::Prefixes { .. } => {}
            StmtKind::Unit(unit) => self.unit(unit),
            StmtKind::Module(m) => {
                if let Some(def) = def {
                    self.module_decl(def, m);
                }
            }
            StmtKind::Kind(k) => self.kind_decl(k),
            StmtKind::Struct(s) => {
                if let Some(facet) = &s.fact
                    && facet.name != "any"
                    && !FACETS.contains(&facet.name.as_str())
                {
                    let message = format!("there is no facet `{}`", facet.name);
                    self.error(codes::KIND_FACET, facet.span, message);
                }
                self.generic(def, &s.generics, |c| c.param_decls(&s.fields, None, false));
            }
            StmtKind::Enum(e) => self.generic(def, &e.generics, |c| {
                let mut names: BTreeMap<&str, Span> = BTreeMap::new();
                for variant in &e.variants {
                    if let Some(first) = names.insert(&variant.name.name, variant.name.span) {
                        c.duplicate(&variant.name, first);
                    }
                    if let VariantData::Call(data) | VariantData::Record(data) = &variant.data {
                        c.param_decls(data, None, false);
                    }
                }
            }),
            StmtKind::Alias(a) => self.generic(def, &a.generics, |c| {
                c.ty(&a.ty);
            }),
            StmtKind::Interface(i) => self.interface_decl(def, i),
            StmtKind::Connection(connection) => {
                for field in &connection.fields {
                    let ty = self.ty(&field.ty);
                    self.title(field.title.as_ref());
                    if let Some(default) = &field.default {
                        self.expect(default, &ty);
                    }
                }
            }
            StmtKind::Meaning(m) => self.meaning_decl(m),
            StmtKind::Exclusive(meanings) => meanings.iter().for_each(|m| {
                self.meaning_ref(m);
            }),
            StmtKind::Fn(f) => self.fn_decl(def, f),
            StmtKind::Let(l) => {
                let value = self.let_value(l);
                if matches!(value, Ty::Instance(_) | Ty::AnyInstance) {
                    self.error(
                        codes::ELAB_ANONYMOUS_INSTANCE,
                        l.value.span,
                        "an instance belongs to the body of a module",
                    );
                }
                let types: BTreeMap<String, Ty> = self
                    .pattern(&l.pattern, &value)
                    .into_iter()
                    .map(|(n, t)| (n.name, t))
                    .collect();
                // Keep the types that were found without the help of an open circle.
                for def in self.p.defs_of(ix) {
                    let d = self.p.def(def);
                    if d.stmt == at
                        && let Some(ty) = types.get(&d.name)
                    {
                        self.sigs.values.insert(def, ty.clone());
                    }
                }
            }
            _ => self.error(
                codes::KIND_BODY,
                stmt.span,
                "this statement belongs to the body of a module",
            ),
        }
    }

    fn generic(&mut self, def: Option<DefId>, generics: &[Ident], f: impl FnOnce(&mut Self)) {
        if let Some(def) = def {
            let place = self.generic_place(def, generics);
            self.at_place(place, f);
        }
    }

    // ---- parameters ----------------------------------------------------------------------------------------------

    /// Types and defaults of parameters or fields. A default reads the parameters before it; `header` is the module they
    /// belong to. With `sweep` a list of values fits too (the parameters of a test).
    fn param_decls(&mut self, params: &'p [Param], header: Option<DefId>, sweep: bool) {
        self.at.frames.push(Frame::default());
        let before = std::mem::replace(&mut self.at.header, header);
        let mut names: BTreeMap<&str, Span> = BTreeMap::new();
        for param in params {
            let ty = self.ty(&param.ty);
            if let Some(default) = &param.default {
                self.instance = false;
                let list = self.quietly(|c| c.infer(default, Some(&ty)));
                if sweep
                    && let Some(element) = list.element().cloned()
                    && !self.fits(&list, &ty, None)
                {
                    let want = Ty::list(ty.clone());
                    self.check(default, &want);
                    let _ = element;
                } else {
                    let got = self.infer(default, Some(&ty));
                    match &got {
                        // A part may leave a parameter open to selection.
                        Ty::Choice(t) if self.fits(t, &ty, None) => {}
                        _ => {
                            self.fit(default, &got, &ty);
                        }
                    }
                }
            }
            if let Some(name) = &param.name {
                if let Some(first) = names.insert(&name.name, name.span) {
                    self.duplicate(name, first);
                }
                self.bind(name, ty);
            }
        }
        self.at.header = before;
        self.at.frames.pop();
    }

    fn fn_decl(&mut self, def: Option<DefId>, f: &'p ast::Fn) {
        self.generic(def, &f.generics, |c| {
            c.param_decls(&f.params, None, false);
            if let (Some(ty), Some(def)) = (&f.result, def) {
                let sig = c.function(def);
                let frame = c.param_frame(&sig.params);
                c.with_frame(frame, |c| c.ty(ty));
            }
        });
        if f.external {
            self.from(f.from.as_ref(), f.name.span);
        }
        let (Some(def), Some(body)) = (def, &f.body) else {
            if !f.external {
                let message = format!("the function `{}` has no body", f.name.name);
                self.error(codes::TYPE_MISMATCH, f.name.span, message);
            }
            return;
        };
        let sig = self.function(def);
        let mut place = self.generic_place(def, &f.generics);
        place.frames.push(self.param_frame(&sig.params));
        self.at_place(place, |c| {
            let got = c.code_result(body, Some(&sig.result));
            if sig.result == Ty::Fragment
                && !c.fits(&got, &Ty::Fragment, None)
                && let Some(last) = body.last()
            {
                let message = format!("this value of type {} states nothing", c.show(&got));
                c.error(codes::STMT_NO_EFFECT, last.span, message);
            }
        });
    }

    /// `from kernel`, only in std, or `from wasm(path, sha256: ..)`.
    fn from(&mut self, from: Option<&'p Expr>, at: Span) {
        let Some(from) = from else {
            self.error(
                codes::ELAB_MISSING_ARG,
                at,
                "an `extern` declaration says where it comes from",
            );
            return;
        };
        match &from.kind {
            ExprKind::Name(path) if path.len() == 1 && path[0].name == "kernel" => {
                if !self.p.is_std(self.at.file) {
                    self.error(
                        codes::EXTERN_KERNEL,
                        from.span,
                        "`from kernel` is reserved for std",
                    );
                }
            }
            ExprKind::Call { callee, args }
                if callee
                    .as_name()
                    .is_some_and(|n| n.name == "wasm" && !self.is_declared("wasm")) =>
            {
                let mut given = BTreeSet::new();
                for (i, arg) in args.iter().enumerate() {
                    let name = arg
                        .name
                        .as_ref()
                        .map_or(WASM.get(i).copied().unwrap_or(""), |n| &n.name);
                    if !WASM.contains(&name) {
                        let message = "`wasm` takes a path and `sha256`";
                        self.error(codes::ELAB_UNKNOWN_ARG, arg.span, message);
                    }
                    given.insert(name);
                    self.expect(&arg.value, &Ty::String);
                }
                if let Some(missing) = WASM.iter().find(|n| !given.contains(**n)) {
                    let message = format!("missing argument: {missing}");
                    self.error(codes::ELAB_MISSING_ARG, from.span, message);
                }
            }
            _ => self.error(codes::TYPE_MISMATCH, from.span, "expected `wasm(..)`"),
        }
    }

    fn unit(&mut self, unit: &'p ast::Unit) {
        // Names here are units, not values; only the numbers are looked at.
        match &unit.value.kind {
            ExprKind::Name(_) => {}
            ExprKind::Call { args, .. } => args.iter().for_each(|a| {
                self.expect(&a.value, &Ty::Any);
            }),
            _ => {
                self.expect(&unit.value, &Ty::ratio());
            }
        }
        if let Some(offset) = &unit.offset {
            self.expect(offset, &Ty::ratio());
        }
    }

    // ---- kinds, interfaces, meanings ---------------------------------------------------------------------------------

    fn kind_decl(&mut self, kind: &'p ast::KindDecl) {
        let kernel = matches!(kind.name.name.as_str(), "module" | "component" | "context");
        for (name, value) in &kind.properties {
            let known = kinds::PROPERTIES.contains(&name.name.as_str());
            if !known || kernel && name.name != "net" {
                let message = if known {
                    format!("only `net` can be added to the kind `{}`", kind.name.name)
                } else {
                    format!("a kind has no property `{}`", name.name)
                };
                self.error(codes::KIND_PROPERTY, name.span, message);
                continue;
            }
            match name.name.as_str() {
                "facets" => {
                    let ExprKind::List(items) = &value.kind else {
                        self.error(codes::KIND_PROPERTY, value.span, "expected a list of facets");
                        continue;
                    };
                    for item in items {
                        let name = item.as_name().map_or("", |n| &n.name);
                        if !FACETS.contains(&name) {
                            self.error(
                                codes::KIND_FACET,
                                item.span,
                                format!("there is no facet `{name}`"),
                            );
                        }
                    }
                }
                "net" => {
                    let ty = self.infer(value, None);
                    if !ty.is_open() && !matches!(&ty, Ty::TypeName(t) if matches!(**t, Ty::Net(_))) {
                        let message = format!("expected a connection kind, found {}", self.show(&ty));
                        self.error(codes::KIND_PROPERTY, value.span, message);
                    }
                }
                "children" => self.one_of(value, &["any", "none"]),
                "designator_scope" => self.one_of(value, &["print", "assembly"]),
                "subject" => {
                    let known = ["medium", "facet", "module", "stage", "package"];
                    match &value.kind {
                        ExprKind::List(items) => items.iter().for_each(|i| self.one_of(i, &known)),
                        _ => self.one_of(value, &known),
                    }
                }
                _ => match &value.kind {
                    ExprKind::Call { callee, args }
                        if callee.as_name().is_some_and(|n| n.name == "record") =>
                    {
                        for arg in args {
                            let ty = self.infer(&arg.value, None);
                            if !ty.is_open()
                                && !matches!(&ty, Ty::TypeName(t) if matches!(**t, Ty::Struct(..)))
                            {
                                let message = format!("expected a struct, found {}", self.show(&ty));
                                self.error(codes::KIND_PROPERTY, arg.span, message);
                            }
                        }
                    }
                    _ => self.one_of(value, &["design", "code", "table"]),
                },
            }
        }
    }

    fn one_of(&mut self, value: &Expr, known: &[&str]) {
        if !value.as_name().is_some_and(|n| known.contains(&n.name.as_str())) {
            let message = format!("expected one of {}", known.join(", "));
            self.error(codes::KIND_PROPERTY, value.span, message);
        }
    }

    fn interface_decl(&mut self, def: Option<DefId>, i: &'p ast::Interface) {
        let Some(def) = def else { return };
        self.param_decls(&i.params, None, false);
        let sig = self.interface(def);
        let mut frame = self.param_frame(&sig.params);
        let mut names: BTreeMap<&str, Span> = BTreeMap::new();
        for name in i
            .nets
            .iter()
            .map(|n| &n.name)
            .chain(i.members.iter().map(|m| &m.name))
        {
            if let Some(first) = names.insert(&name.name, name.span) {
                self.duplicate(name, first);
            }
        }
        for m in sig.members.iter().chain(&sig.fields) {
            frame
                .names
                .insert(m.name.clone(), Local::Known(m.ty.clone(), m.span));
        }
        self.with_frame(frame, |c| {
            for net in &i.nets {
                if let Some(ty) = &net.ty {
                    c.ty(ty);
                }
                c.attach(&net.attach);
            }
            for member in &i.members {
                let ty = c.ty(&member.ty);
                c.attach(&member.attach);
                if let Some(default) = &member.default {
                    c.expect(default, &ty);
                }
            }
            for relation in &i.relations {
                c.relation(relation.left.span, relation);
            }
        });
    }

    fn meaning_decl(&mut self, m: &'p ast::Meaning) {
        self.param_decls(&m.params, None, false);
        m.parents.iter().for_each(|r| {
            self.meaning_ref(r);
        });
        self.title(m.title.as_ref());
        if let Some(derived) = &m.derived {
            self.expect(derived, &Ty::set(Ty::Conn));
        }
        let params = self.quietly(|c| c.params(&m.params));
        let mut frame = self.param_frame(&params);
        // A meaning with parameters is a purpose, and `self` the part; any other one is of a net.
        let subject = if m.params.is_empty() {
            Ty::Conn
        } else {
            Ty::AnyInstance
        };
        frame
            .names
            .insert("self".to_owned(), Local::Known(subject, m.name.span));
        self.with_frame(frame, |c| c.meaning_body(&m.members, &m.body));
    }

    fn meaning_body(&mut self, members: &'p [MeaningMember], body: &'p [Stmt]) {
        for member in members {
            member.parents.iter().for_each(|r| {
                self.meaning_ref(r);
            });
            self.meaning_body(&member.members, &member.body);
        }
        for stmt in body.iter().filter(|s| !s.broken) {
            match &stmt.kind {
                StmtKind::Pairs(pairs) => {
                    for name in pairs.iter().flat_map(|(a, b)| [a, b]) {
                        if !members.iter().any(|m| m.name.name == name.name) {
                            self.unknown_meaning(name);
                        }
                    }
                }
                StmtKind::Relation(relation) => self.relation(stmt.span, relation),
                StmtKind::Expr(e) => {
                    self.instance = false;
                    let ty = self.infer(e, None);
                    if !self.is_effect(&ty) {
                        let message = format!("this value of type {} states nothing", self.show(&ty));
                        self.error(codes::STMT_NO_EFFECT, e.span, message);
                    }
                }
                _ => self.error(
                    codes::KIND_BODY,
                    stmt.span,
                    "a meaning holds members, relations and facts",
                ),
            }
        }
    }

    // ---- modules ----------------------------------------------------------------------------------------------------------

    fn module_decl(&mut self, def: DefId, m: &'p Module) {
        let Some(kind) = self.p.kind(self.at.file, &m.kind.name) else {
            let message = format!("there is no kind of module `{}`", m.kind.name);
            self.error(codes::KIND_UNKNOWN, m.kind.span, message);
            return;
        };
        let sig = self.module(def);
        let file = self.at.file;
        let place = self.module_place(def, file, false);
        let frames = std::mem::replace(&mut self.at.implied, place.implied.clone());
        let test = kind.subject.iter().any(|s| s == "module");
        self.param_decls(m.params.as_deref().unwrap_or(&[]), Some(def), test);
        let names = std::mem::replace(&mut self.at.frames, place.frames.clone());
        self.title(m.title.as_ref());
        self.at.frames = names;
        m.is.iter().for_each(|r| {
            self.meaning_ref(r);
        });
        self.at.implied = frames;
        for facet in m.facets.iter().flatten() {
            if !kind.has_facet(&facet.name) {
                let message = format!("a {} has no facet `{}`", kind.name, facet.name);
                self.error(codes::KIND_FACET, facet.span, message);
            }
        }
        if let Some((enter, leave)) = &m.through {
            for name in [enter, leave] {
                if !sig.open && sig.port(&name.name).is_none() {
                    let message = format!("`{}` has no port `{}`", m.name.name, name.name);
                    self.error(codes::NAME_UNRESOLVED, name.span, message);
                }
            }
            if enter.name == leave.name {
                let message = "a way through leads from one port to another";
                self.error(codes::TYPE_MISMATCH, leave.span, message);
            }
        }
        self.subject(m, &kind);
        self.language(m, &kind);
        if m.external {
            self.from(m.from.as_ref(), m.name.span);
            self.extern_body(def, m.body.stmts());
            return;
        }
        if let ModuleBody::Derived(e) = &m.body {
            self.derived(def, m, e);
            return;
        }
        match kind.body {
            KindBody::Table => self.table(m),
            KindBody::Context => self.context(def, m),
            KindBody::Record(of, names) => {
                let mut place = place;
                if let Some(names) = names {
                    let fields = self.structure(names).fields.clone();
                    let frame = self.param_frame(&fields);
                    place.frames.insert(0, frame);
                }
                let rules = self.rules(&kind, None, Vec::new());
                self.at_place(place, |c| c.record_body(of, m.body.stmts(), false, &rules));
            }
            KindBody::Design | KindBody::Code => {
                self.duplicates(def, m, kind.body == KindBody::Code);
                for part in self.parts(def) {
                    let mut place = self.module_place(def, part.file, false);
                    if test && let Some(of) = m.subject.as_ref().and_then(|s| self.module_named(s)) {
                        let frame = self.module_frame(of, false);
                        place.frames.insert(0, frame);
                    }
                    if kind.body == KindBody::Code {
                        // In code a name is there from its statement on.
                        if let Some(frame) = place.frames.last_mut() {
                            frame.names = self.param_frame(&sig.params).names;
                        }
                    }
                    let rules = self.rules(&kind, part.facet, sig.facets.clone());
                    self.at_place(place, |c| c.stmts(part.stmts, &rules));
                }
            }
        }
    }

    fn rules(
        &self,
        kind: &KindInfo,
        file: Option<super::super::program::Facet>,
        facets: Vec<String>,
    ) -> Rules {
        let code = kind.body == KindBody::Code;
        Rules {
            code,
            file,
            facets: Some(facets),
            finished: code,
            findings: code && kind.name != "test",
            component: kind.name == "component",
            children: kind.children,
        }
    }

    /// Two declarations of one name in the scope of a module: header, body and facet files.
    fn duplicates(&mut self, def: DefId, m: &'p Module, code: bool) {
        let mut names: BTreeMap<String, Span> = BTreeMap::new();
        for param in m.params.iter().flatten() {
            if let Some(name) = &param.name {
                names.insert(name.name.clone(), name.span);
            }
        }
        if code {
            return;
        }
        let mut found = Vec::new();
        for part in self.parts(def) {
            declared_in(part.stmts, &mut found);
        }
        for name in found {
            if name.name.is_empty() {
                continue;
            }
            match names.get(&name.name) {
                Some(first) => {
                    let first = *first;
                    self.duplicate(&name, first);
                }
                None => {
                    names.insert(name.name, name.span);
                }
            }
        }
    }

    fn subject(&mut self, m: &'p Module, kind: &KindInfo) {
        match &m.subject {
            None if kind.subject.is_empty() => {}
            None => {
                let message = format!(
                    "a {} names its subject: `for {}`",
                    kind.name,
                    kind.subject.join(" | ")
                );
                self.error(codes::KIND_SUBJECT, m.name.span, message);
            }
            Some(subject) if kind.name == "component" => {
                let of = self.module_named(subject);
                let part = of.filter(|of| {
                    let kind = self.module(*of).kind.clone();
                    self.p.def(*of).name != m.name.name && kind.is_some_and(|k| k.name == "component")
                });
                match part {
                    Some(of) => {
                        self.refer(subject.id, Ref::Def(of));
                        self.mention(of);
                    }
                    None => self.error(
                        codes::KIND_SUBJECT,
                        subject.span,
                        "a component is `for` another component, the part it can be bought for",
                    ),
                }
            }
            Some(subject) if kind.subject.is_empty() => {
                let message = format!("a {} has no subject", kind.name);
                self.error(codes::KIND_SUBJECT, subject.span, message);
            }
            Some(subject) => {
                if !self.is_subject_of(&kind.subject, subject) {
                    let message = format!(
                        "the subject of a {} is a {}",
                        kind.name,
                        kind.subject.join(" or a ")
                    );
                    self.error(codes::KIND_SUBJECT, subject.span, message);
                } else if let Some(module) = self.module_named(subject) {
                    self.refer(subject.id, Ref::Def(module));
                    self.mention(module);
                }
            }
        }
    }

    /// `translations Zh: zh`.
    fn language(&mut self, m: &'p Module, kind: &KindInfo) {
        let Some(language) = &m.language else { return };
        let lang = self.p.std_def("i18n", Space::Value, "Lang");
        let known = lang.is_some_and(|d| self.variants(d).1.iter().any(|v| v.name == language.name));
        if kind.body != KindBody::Table || !known {
            self.unresolved(language);
        }
    }

    /// The body of an `extern module` is its signature.
    fn extern_body(&mut self, def: DefId, stmts: &'p [Stmt]) {
        let place = self.module_place(def, self.at.file, false);
        self.at_place(place, |c| {
            for stmt in stmts.iter().filter(|s| !s.broken) {
                match &stmt.kind {
                    StmtKind::Port(port) => {
                        let ty = c.ty(&port.ty);
                        c.attach(&port.attach);
                        if let Some(record) = &port.record {
                            c.net_record(&ty, record, false);
                        }
                    }
                    StmtKind::Out(out) if out.value.is_none() => {
                        c.ty(&out.ty);
                        c.title(out.title.as_ref());
                    }
                    _ => c.error(
                        codes::KIND_BODY,
                        stmt.span,
                        "the body of an extern module holds ports and outs without values",
                    ),
                }
            }
        });
    }

    /// `module B = A with { .. }`.
    fn derived(&mut self, def: DefId, m: &'p Module, e: &'p Expr) {
        let ExprKind::With { base, record, .. } = &e.kind else {
            self.error(
                codes::TYPE_MISMATCH,
                e.span,
                "a derived module is `M with { .. }`",
            );
            return;
        };
        let of = self.infer(base, None);
        let Ty::Module(of) = of else {
            if !of.is_open() {
                let message = format!("expected a module, found {}", self.show(&of));
                self.error(codes::TYPE_MISMATCH, base.span, message);
            }
            return;
        };
        self.record(e.id, &Ty::Module(of));
        let kind = self
            .module(of)
            .kind
            .as_ref()
            .map_or_else(String::new, |k| k.name.clone());
        if m.kind.name != "module" && m.kind.name != kind {
            let message = format!("`{}` is a {kind}, not a {}", self.p.def(of).name, m.kind.name);
            self.error(codes::KIND_SIGNATURE, m.kind.span, message);
        }
        let place = self.module_place(def, self.at.file, false);
        self.at_place(place, |c| c.settings(of, record));
    }

    fn table(&mut self, m: &'p Module) {
        let file = self.at.file;
        let subject = m
            .subject
            .as_ref()
            .and_then(Expr::as_name)
            .map(|n| n.name.as_str());
        let mut table = text::Table {
            name: m.name.name.clone(),
            language: m.language.as_ref().map(|l| l.name.clone()).unwrap_or_default(),
            own: subject == Some(if self.p.is_std(file) { "std" } else { "project" }),
            entries: BTreeMap::new(),
        };
        for stmt in m.body.stmts().iter().filter(|s| !s.broken) {
            // The braces of a text are placeholders, not expressions.
            let StmtKind::Text { key, value } = &stmt.kind else {
                self.error(codes::KIND_BODY, stmt.span, "a table holds `key = \"text\"`");
                continue;
            };
            let ExprKind::String(parts) = &value.kind else {
                self.error(codes::KIND_BODY, stmt.span, "a table holds `key = \"text\"`");
                continue;
            };
            self.record(value.id, &Ty::String);
            if let Some(first) = table.entries.get(&key.text) {
                let message = format!("`{}` has a text above already", key.text);
                let finding = Diagnostic::error(codes::I18N_DUPLICATE_KEY, stmt.span, message);
                self.report(finding.with_label(first.span, "the first one"));
                continue;
            }
            let entry = text::Entry {
                text: text::pattern(parts, &self.p.file(file).text),
                quoted: key.quoted,
                span: stmt.span,
            };
            table.entries.insert(key.text.clone(), entry);
        }
        if self.quiet == 0 {
            self.types[file.0 as usize].tables.push(table);
        }
    }

    // ---- contexts --------------------------------------------------------------------------------------------------------------

    fn context(&mut self, def: DefId, m: &'p Module) {
        if let Some(extends) = &m.extends {
            self.expect(extends, &Ty::Context);
        }
        let stmts = m.body.stmts();
        let root = self.root_of(def, &mut BTreeSet::new());
        if root.is_none() && m.extends.is_none() {
            let message = format!("the context `{}` needs a `root`", m.name.name);
            self.error(codes::TYPE_MISSING_FIELD, m.name.span, message);
        }
        self.duplicates(def, m, false);
        let place = self.context_place(def, self.at.file, false);
        let of = self.std.context;
        let rules = Rules {
            code: false,
            file: None,
            facets: None,
            finished: false,
            findings: false,
            component: false,
            children: true,
        };
        self.at_place(place, |c| c.record_body(of, stmts, true, &rules));
    }

    /// The names of a context, and around them those of its root.
    pub(super) fn context_place(&mut self, def: DefId, file: FileIx, nested: bool) -> super::Place {
        let mut place = self.module_place(def, file, nested);
        let root = self.root_of(def, &mut BTreeSet::new());
        if let Some(root) = root.and_then(|e| self.module_named(e)) {
            let frame = self.module_frame(root, true);
            place.frames.insert(0, frame);
        }
        place
    }
    /// A context of the file whose root has something called `name`, with the root.
    pub(super) fn context_with(&mut self, name: &str) -> Option<(String, String)> {
        let (p, file) = (self.p, self.at.file);
        let contexts = p.def_ids().filter(|d| p.def(*d).file == file && p.is_context(*d));
        contexts.into_iter().find_map(|context| {
            let root = self.root_of(context, &mut BTreeSet::new())?;
            let root = self.quietly(|c| c.module_named(root))?;
            let sig = self.module(root);
            let has = sig.port(name).is_some()
                || sig.nets.iter().any(|n| n.name == name)
                || sig.lets.iter().any(|l| l.names.iter().any(|(n, _)| n == name));
            has.then(|| (p.def(context).name.clone(), p.def(root).name.clone()))
        })
    }
    /// The `root` of a context or of the one it extends.
    fn root_of(&mut self, def: DefId, seen: &mut BTreeSet<DefId>) -> Option<&'p Expr> {
        if !seen.insert(def) {
            return None;
        }
        let m = self.module_ast(def)?;
        let own = m.body.stmts().iter().find_map(|s| match &s.kind {
            StmtKind::Entry { name, value } if name.name == "root" => Some(value),
            _ => None,
        });
        if own.is_some() {
            return own;
        }
        let ExprKind::Name(path) = &m.extends.as_ref()?.kind else {
            return None;
        };
        let parent = self.quietly(|c| c.need_path(Space::Value, path))?;
        if self.p.def(parent).kind != DefKind::Module {
            return None;
        }
        self.root_of(parent, seen)
    }
}

/// The names statements declare in the scope of the module itself.
fn declared_in(stmts: &[Stmt], out: &mut Vec<Ident>) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Port(p) => out.push(p.name.clone()),
            StmtKind::Net(n) => out.push(n.name.clone()),
            StmtKind::Out(o) => out.push(o.name.clone()),
            StmtKind::Let(l) => bound_names(&l.pattern, out),
            StmtKind::With { body: Some(body), .. } => declared_in(body, out),
            _ => {}
        }
    }
}
