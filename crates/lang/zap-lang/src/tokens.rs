//! The classes of the tokens of a checked file, for colouring in the editor and as semantic tokens of the language
//! server: the classes of the tree ([`zap_syntax::highlight`]) with every used name classed by what it refers to.

use std::collections::BTreeMap;

use zap_base::diag::{FileId, Span};
use zap_syntax::ast::{
    Arg, Attach, Body, Change, EntryKind, Expr, ExprId, ExprKind, FactRef, Ident, MapKey, MeaningMember,
    MeaningRef, Module, ModuleBody, Param, Pattern, PatternKind, Record, Relation, SignatureValue, Site,
    Stmt, StmtKind, StringPart, TypeExpr, TypeKind, Use, UseNames, VariantData,
};
use zap_syntax::highlight::{Class, Token, classes};
use zap_syntax::parse;

use super::{
    Checked, DefId, DefKind, Facet, FileIx, FileTypes, Found, Import, ModuleSig, Program, Ref, Space, Ty,
};

use super::program::bound_names;

#[cfg(test)]
mod tests;

/// The tokens of `file` in source order; empty if the program does not have the file. In a statement with a syntax
/// error a name the checker finds nothing for keeps the class the tree gives it.
pub fn semantic_tokens(checked: &Checked, file: FileId) -> Vec<Token> {
    let program = &checked.program;
    let Some(ix) = program.file_ixs().find(|ix| program.file(*ix).id == file) else {
        return Vec::new();
    };
    let source = program.file(ix);
    let tree = classes(&parse(source.id, &source.text));
    let names = Names::read(checked, ix, by_start(&tree));
    let mut tokens: BTreeMap<u32, Token> = tree.into_iter().map(|t| (t.start, t)).collect();
    for (span, class) in names.found {
        let (start, end) = (span.start, span.end);
        tokens.insert(start, Token { start, end, class });
    }
    tokens.into_values().collect()
}

/// The declaration a name of a file stands for; that of a declaration is itself.
#[derive(Clone, Debug)]
pub(super) struct Link {
    /// The name in the declaration.
    pub to: Span,
    /// The type of the value the name has here, where the checker noted one.
    pub ty: Option<Ty>,
}

/// What a file says about its names and expressions.
pub(super) struct Reading<'a> {
    /// The names that have a declaration, by their place.
    pub links: BTreeMap<Span, Link>,
    pub exprs: Vec<(Span, ExprId)>,
    /// The arms and lambdas, each before those inside of it.
    pub scopes: Vec<Scope<'a>>,
}

/// An arm of a `match` or a lambda: a part of an expression with names of its own.
pub(super) struct Scope<'a> {
    /// Outside of it the names are not known.
    pub within: Span,
    pub names: Vec<Bound<'a>>,
    pub body: &'a Body,
}

/// A name that an arm or a lambda binds.
pub(super) struct Bound<'a> {
    pub name: Ident,
    /// The type a parameter is written with.
    pub ty: Option<&'a TypeExpr>,
}

pub(super) fn read(checked: &Checked, file: FileIx) -> Reading<'_> {
    let source = checked.program.file(file);
    let tree = classes(&parse(source.id, &source.text));
    let names = Names::read(checked, file, by_start(&tree));
    Reading {
        links: names.links,
        exprs: names.exprs,
        scopes: names.scopes,
    }
}
fn by_start(tokens: &[Token]) -> BTreeMap<u32, Class> {
    tokens.iter().map(|t| (t.start, t.class)).collect()
}

/// The class of the names of a declaration.
fn class_of(checked: &Checked, def: DefId) -> Class {
    let program = &checked.program;
    match program.def(def).kind {
        DefKind::Module => match &program.stmt(def).kind {
            StmtKind::Module(m) if m.kind.name == "component" => Class::Component,
            _ => Class::Module,
        },
        DefKind::Struct if is_fact(program, def) => Class::Fact,
        DefKind::Struct | DefKind::Enum | DefKind::Alias | DefKind::Connection | DefKind::Dim => Class::Type,
        DefKind::Interface => Class::Interface,
        DefKind::Fn => {
            let states =
                |sig: &super::FnSig| matches!(plain(&sig.result), Ty::Struct(s, _) if is_fact(program, *s));
            if checked
                .signatures
                .functions
                .get(&def)
                .is_some_and(|sig| states(sig))
            {
                Class::Fact
            } else {
                Class::Function
            }
        }
        DefKind::Let => Class::Constant,
        DefKind::Kind => Class::Kind,
        DefKind::Meaning => Class::Meaning,
        DefKind::Unit | DefKind::Prefixes => Class::Unit,
    }
}

fn is_fact(program: &Program, def: DefId) -> bool {
    matches!(&program.stmt(def).kind, StmtKind::Struct(s) if s.fact.is_some())
}

/// The type of the elements, for a collection or an option.
pub(super) fn plain(ty: &Ty) -> &Ty {
    match ty {
        Ty::Option(t) | Ty::Choice(t) | Ty::List(t) | Ty::Set(t) | Ty::Map(_, t) => plain(t),
        t => t,
    }
}

/// The class of a name that holds a value of type `ty`; `None` for plain values.
fn class_of_value(ty: &Ty) -> Option<Class> {
    match plain(ty) {
        Ty::Instance(_) | Ty::AnyInstance => Some(Class::Instance),
        Ty::Net(_) | Ty::Interface(_) | Ty::Conn | Ty::Pin => Some(Class::Net),
        _ => None,
    }
}

struct Names<'a> {
    checked: &'a Checked,
    ix: FileIx,
    types: &'a FileTypes,
    /// The files whose names are visible without a `use`.
    implied: Vec<FileIx>,
    /// The classes of the tree by start, of this file and of others that names of this one are declared in.
    declared: BTreeMap<FileId, BTreeMap<u32, Class>>,
    found: BTreeMap<Span, Class>,
    links: BTreeMap<Span, Link>,
    exprs: Vec<(Span, ExprId)>,
    scopes: Vec<Scope<'a>>,
}

impl<'a> Names<'a> {
    fn read(checked: &'a Checked, ix: FileIx, tree: BTreeMap<u32, Class>) -> Names<'a> {
        let program = &checked.program;
        let source = program.file(ix);
        let mut names = Names {
            checked,
            ix,
            types: &checked.types[ix.0 as usize],
            implied: match source.facet {
                Some((facet, _)) => program.implied([facet]),
                None => program.implied(Facet::ALL),
            },
            declared: BTreeMap::from([(source.id, tree)]),
            found: BTreeMap::new(),
            links: BTreeMap::new(),
            exprs: Vec::new(),
            scopes: Vec::new(),
        };
        for id in program.def_ids().filter(|d| program.def(*d).file == ix) {
            let at = program.def(id).span;
            names.set(at, class_of(checked, id));
            names.link(at, at, None);
        }
        names.stmts(&source.ast.stmts);
        names
    }

    fn link(&mut self, at: Span, to: Span, ty: Option<Ty>) {
        if at.start < at.end {
            self.links.insert(at, Link { to, ty });
        }
    }

    /// A name that declares.
    fn declares(&mut self, name: &Ident) {
        self.link(name.span, name.span, None);
    }

    fn link_def(&mut self, name: &Ident, def: DefId) {
        self.link(name.span, self.program().def(def).span, None);
    }

    fn variant_at(&self, (def, index): (DefId, usize)) -> Option<Span> {
        match &self.program().stmt(def).kind {
            StmtKind::Enum(e) => e.variants.get(index).map(|v| v.name.span),
            _ => None,
        }
    }

    fn place_of(&self, to: &Ref) -> Option<Span> {
        match to {
            Ref::Local(at) | Ref::OwnPin(at) => Some(*at),
            Ref::Def(def) | Ref::Meaning(def, _) => Some(self.program().def(*def).span),
            Ref::Variant(def, index) => self.variant_at((*def, *index)),
            Ref::Element | Ref::Builtin(_) | Ref::Unit(_) => None,
        }
    }

    /// `through a -> b` in a header: ports of the module.
    fn way(&mut self, module: &Ident, ports: [&Ident; 2]) {
        let program = self.program();
        let mut defs = program.def_ids();
        let Some(def) = defs.find(|d| program.def(*d).span == module.span) else {
            return;
        };
        let Some(sig) = self.checked.signatures.modules.get(&def) else {
            return;
        };
        for name in ports {
            if let Some(port) = sig.port(&name.name) {
                self.link(name.span, port.span, None);
            }
        }
    }

    /// Where the member `name` of a value of type `base` is declared.
    fn member_at(&self, base: &Ty, name: &str) -> Option<Span> {
        let signatures = &self.checked.signatures;
        if let Some(sig) = self.module(base) {
            let members = sig.ports.iter().chain(&sig.nets).chain(&sig.outs);
            let lets = sig.lets.iter().flat_map(|l| &l.names);
            return members
                .map(|m| (&m.name, m.span))
                .chain(lets.map(|(n, span)| (n, *span)))
                .find_map(|(n, span)| (n == name).then_some(span))
                .or_else(|| sig.param(name).map(|p| p.span));
        }
        match plain(base) {
            Ty::Interface(def) | Ty::Net(def) => {
                let sig = signatures.interfaces.get(def)?;
                let mut members = sig.members.iter().chain(&sig.fields);
                members.find(|m| m.name == name).map(|m| m.span)
            }
            Ty::Struct(def, _) => {
                let sig = signatures.structs.get(def)?;
                sig.fields.iter().find(|f| f.is(name)).map(|f| f.span)
            }
            _ => None,
        }
    }

    /// The arguments of a call that names what it calls.
    fn named_args(&mut self, callee: &Expr, args: &'a [Arg]) {
        let signatures = &self.checked.signatures;
        let params = match self.types.refs.get(&callee.id) {
            Some(Ref::Def(def)) => {
                // `default Symbol(style: ..)` names the type and has the parameters of `SymbolDefaults`.
                let std = |name| self.program().std_def("symbol", Space::Value, name);
                let defaults = std("SymbolDefaults").filter(|_| std("Symbol") == Some(*def));
                let module = signatures.modules.get(&defaults.unwrap_or(*def));
                let module = module.map(|m| &m.params);
                let function = signatures.functions.get(def).map(|f| &f.params);
                module
                    .or(function)
                    .or(signatures.structs.get(def).map(|s| &s.fields))
            }
            Some(Ref::Variant(def, index)) => {
                let variants = signatures.enums.get(def).map(|(_, variants)| variants);
                variants.and_then(|v| v.get(*index)).map(|v| &v.data)
            }
            _ => None,
        };
        for name in args.iter().filter_map(|a| a.name.as_ref()) {
            if let Some(param) = params.and_then(|p| p.iter().find(|p| p.is(&name.name))) {
                self.link(name.span, param.span, None);
            }
        }
    }
    fn program(&self) -> &'a Program {
        &self.checked.program
    }

    fn set(&mut self, at: Span, class: Class) {
        if at.start < at.end {
            self.found.insert(at, class);
        }
    }

    /// All but the last segment of a path name files or an enum.
    fn path(&mut self, path: &[Ident], before: Class, last: Option<Class>) {
        if let Some((name, spaces)) = path.split_last() {
            spaces.iter().for_each(|s| self.set(s.span, before));
            if let Some(class) = last {
                self.set(name.span, class);
            }
        }
    }

    fn declared(&mut self, at: Span) -> Option<Class> {
        let program = self.program();
        let tree = self.declared.entry(at.file).or_insert_with(|| {
            let file = program.files.iter().find(|f| f.id == at.file);
            file.map(|f| by_start(&classes(&parse(f.id, &f.text))))
                .unwrap_or_default()
        });
        tree.get(&at.start).copied()
    }

    fn module(&self, ty: &Ty) -> Option<&'a ModuleSig> {
        match plain(ty) {
            Ty::Instance(def) | Ty::Module(def) => self.checked.signatures.modules.get(def).map(|m| &**m),
            _ => None,
        }
    }

    // ---- statements -----------------------------------------------------------------------------------------------

    fn stmts(&mut self, stmts: &'a [Stmt]) {
        stmts.iter().for_each(|s| self.stmt(s));
    }

    fn stmt(&mut self, stmt: &'a Stmt) {
        match &stmt.kind {
            StmtKind::Use(u) => self.import(u),
            StmtKind::Module(m) => self.module_decl(m),
            StmtKind::Kind(k) => k
                .properties
                .iter()
                .for_each(|(_, e)| self.words(e, Class::Constant)),
            StmtKind::Struct(s) => self.params(&s.fields),
            StmtKind::Enum(e) => {
                for variant in &e.variants {
                    self.declares(&variant.name);
                    match &variant.data {
                        VariantData::None => {}
                        VariantData::Call(data) | VariantData::Record(data) => self.params(data),
                    }
                }
            }
            StmtKind::Alias(a) => self.ty(&a.ty),
            StmtKind::Interface(i) => {
                self.params(&i.params);
                i.nets.iter().for_each(|n| self.net(n));
                for member in &i.members {
                    self.declares(&member.name);
                    if member.is_field {
                        self.set(member.name.span, Class::Member);
                    }
                    self.ty(&member.ty);
                    self.attach(&member.attach);
                    self.exprs(&member.default);
                }
                i.relations.iter().for_each(|r| self.relation(r));
            }
            StmtKind::Connection(c) => {
                for field in &c.fields {
                    self.declares(&field.name);
                    self.set(field.name.span, Class::Member);
                    self.ty(&field.ty);
                    self.exprs(&field.title);
                    self.exprs(&field.default);
                }
            }
            StmtKind::Meaning(m) => {
                self.params(&m.params);
                self.meanings(&m.parents);
                self.exprs(&m.title);
                self.exprs(&m.derived);
                self.meaning_body(&m.members, &m.body);
            }
            StmtKind::Exclusive(meanings) => self.meanings(meanings),
            StmtKind::Pairs(_) | StmtKind::Error => {}
            StmtKind::Dim { value, .. } => self.exprs(value),
            StmtKind::Unit(u) => {
                u.ty.iter().for_each(|t| self.ty(t));
                // `unit deg = °` names a unit, `rate` is a word.
                if let Some(name) = u.value.as_name()
                    && let Found::Def(def) =
                        self.program()
                            .lookup(self.ix, &self.implied, Space::Unit, &name.name)
                {
                    self.set(name.span, class_of(self.checked, def));
                }
                self.words(&u.value, Class::Constant);
                self.exprs(&u.offset);
            }
            StmtKind::Prefixes { value, .. } => self.expr(value),
            StmtKind::Fn(f) => {
                self.params(&f.params);
                f.result.iter().for_each(|t| self.ty(t));
                f.body.iter().for_each(|b| self.stmts(b));
                f.from.iter().for_each(|e| self.words(e, Class::Constant));
            }
            StmtKind::Port(p) => {
                self.declares(&p.name);
                self.ty(&p.ty);
                self.attach(&p.attach);
                p.record.iter().for_each(|r| self.record(r, None));
            }
            StmtKind::PortAll(e) | StmtKind::Assert(e) | StmtKind::Expr(e) => self.expr(e),
            StmtKind::Net(n) => self.net(n),
            StmtKind::Let(l) => {
                l.ty.iter().for_each(|t| self.ty(t));
                self.expr(&l.value);
                self.pattern(&l.pattern);
                if let PatternKind::Name(path) = &l.pattern.kind
                    && let [name] = path.as_slice()
                {
                    self.link(name.span, name.span, self.types.ty(l.value.id).cloned());
                }
                if let PatternKind::Name(path) = &l.pattern.kind
                    && let [name] = path.as_slice()
                    && self.found.get(&name.span) != Some(&Class::Constant)
                    && let Some(class) = self.types.ty(l.value.id).and_then(class_of_value)
                {
                    self.set(name.span, class);
                }
            }
            StmtKind::Connect(points) | StmtKind::Chain(points) => points.iter().for_each(|e| self.expr(e)),
            StmtKind::Out(o) => {
                self.declares(&o.name);
                self.ty(&o.ty);
                self.exprs(&o.title);
                self.exprs(&o.value);
            }
            StmtKind::When { condition, body } => {
                self.expr(condition);
                self.stmts(body);
            }
            StmtKind::With { name, value, body } => {
                self.set(name.span, Class::Parameter);
                self.link(name.span, name.span, self.types.ty(value.id).cloned());
                self.expr(value);
                body.iter().for_each(|b| self.stmts(b));
            }
            StmtKind::Default { call, filter } => {
                self.expr(call);
                self.exprs(filter);
            }
            StmtKind::Override { target, change } => {
                self.expr(target);
                match change {
                    Change::Set(record) => self.record(record, self.types.ty(target.id)),
                    Change::Replace(e) => self.expr(e),
                }
            }
            StmtKind::Disconnect(args) => self.args(args),
            StmtKind::Transform { target, function } => {
                self.expr(target);
                self.expr(function);
            }
            StmtKind::Moved { old, new } => {
                self.expr(old);
                self.expr(new);
            }
            StmtKind::Entry { value, .. } => self.expr(value),
            StmtKind::Text { value, .. } => {
                self.expr(value);
                // `{name}` in a text is a placeholder.
                value.for_each_child(&mut |part| self.words(part, Class::Parameter));
            }
            StmtKind::Relation(r) => self.relation(r),
            StmtKind::Gen(body) => self.stmts(body),
            StmtKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition);
                self.stmts(then);
                self.stmts(otherwise);
            }
            StmtKind::For { bindings, body } => {
                for binding in bindings {
                    self.pattern(&binding.pattern);
                    self.expr(&binding.over);
                    self.exprs(&binding.filter);
                }
                self.stmts(body);
            }
        }
    }

    fn import(&mut self, import: &Use) {
        self.path(&import.path, Class::Namespace, Some(Class::Namespace));
        let UseNames::List(names) = &import.names else {
            return;
        };
        for name in names {
            let found = self.program().file(self.ix).imports.iter().find_map(|i| match i {
                Import::Name { name: n, defs } if n.span == name.span => defs.first().copied(),
                _ => None,
            });
            let class = found.map_or(Class::Namespace, |def| class_of(self.checked, def));
            self.set(name.span, class);
            if let Some(def) = found {
                self.link_def(name, def);
            }
        }
    }

    fn module_decl(&mut self, m: &'a Module) {
        m.params.iter().for_each(|p| self.params(p));
        for e in [&m.extends, &m.title] {
            self.exprs(e);
        }
        if let Some((enter, leave)) = &m.through {
            self.way(&m.name, [enter, leave]);
        }
        self.meanings(&m.is);
        // `for std`: the texts of a whole project.
        m.subject.iter().for_each(|e| self.words(e, Class::Namespace));
        m.from.iter().for_each(|e| self.words(e, Class::Constant));
        match &m.body {
            ModuleBody::None => {}
            ModuleBody::Block(stmts) | ModuleBody::Table(stmts) => self.stmts(stmts),
            ModuleBody::Derived(e) => self.expr(e),
        }
    }

    fn params(&mut self, params: &'a [Param]) {
        for param in params {
            param.name.iter().for_each(|n| self.declares(n));
            self.ty(&param.ty);
            self.exprs(&param.default);
        }
    }

    fn net(&mut self, net: &'a zap_syntax::ast::Net) {
        self.declares(&net.name);
        net.ty.iter().for_each(|t| self.ty(t));
        self.attach(&net.attach);
        net.record.iter().for_each(|r| self.record(r, None));
    }

    fn attach(&mut self, attach: &'a Attach) {
        self.meanings(&attach.is);
        attach.can.iter().for_each(|c| self.meanings(c));
        self.exprs(&attach.title);
    }

    fn relation(&mut self, relation: &'a Relation) {
        self.expr(&relation.left);
        self.expr(&relation.right);
    }

    /// The names of meanings are known from the tree.
    fn meanings(&mut self, meanings: &'a [MeaningRef]) {
        for meaning in meanings {
            self.path(&meaning.path, Class::Namespace, Some(Class::Meaning));
            if let Some(name) = meaning.path.last()
                && let Some(def) = self.named(&meaning.path, name, Space::Meaning)
            {
                self.link_def(name, def);
            }
            meaning.args.iter().for_each(|a| self.args(a));
        }
    }

    fn meaning_body(&mut self, members: &'a [MeaningMember], body: &'a [Stmt]) {
        for member in members {
            self.meanings(&member.parents);
            self.meaning_body(&member.members, &member.body);
        }
        self.stmts(body);
    }

    // ---- types and patterns ----------------------------------------------------------------------------------------

    fn ty(&mut self, ty: &'a TypeExpr) {
        match &ty.kind {
            TypeKind::Path { path, types, args } => {
                let def = path
                    .last()
                    .and_then(|name| Some((name, self.named(path, name, Space::Value)?)));
                // A type parameter or a built-in type is a type too.
                let class = def.map_or(Class::Type, |(_, def)| class_of(self.checked, def));
                if let Some((name, def)) = def {
                    self.link_def(name, def);
                }
                self.path(path, Class::Namespace, Some(class));
                types.iter().for_each(|t| self.ty(t));
                args.iter().for_each(|a| self.args(a));
            }
            TypeKind::List { element, len } => {
                self.ty(element);
                len.iter().for_each(|e| self.expr(e));
            }
            TypeKind::Map { key, value } => {
                match &**key {
                    MapKey::Type(t) => self.ty(t),
                    MapKey::Keys(e) => self.expr(e),
                }
                self.ty(value);
            }
            TypeKind::Tuple(items) => items.iter().for_each(|t| self.ty(t)),
            TypeKind::Fn { params, result } => {
                params.iter().for_each(|t| self.ty(t));
                self.ty(result);
            }
            TypeKind::Module(parts) => {
                for part in parts {
                    match &part.value {
                        SignatureValue::Kind(kind) => self.set(kind.span, Class::Kind),
                        SignatureValue::Items(items) => {
                            items
                                .iter()
                                .filter_map(|(_, t)| t.as_ref())
                                .for_each(|t| self.ty(t));
                        }
                    }
                }
            }
            TypeKind::Error => {}
        }
    }

    /// The declaration a path names outside of expressions.
    fn named(&self, path: &[Ident], name: &Ident, space: Space) -> Option<DefId> {
        let program = self.program();
        let found = match path {
            [_] => match program.lookup(self.ix, &[], space, &name.name) {
                Found::None => program.lookup(self.ix, &self.implied, space, &name.name),
                found => found,
            },
            [first, ..] => match program.lookup(self.ix, &self.implied, Space::Value, &first.name) {
                Found::Space(file) => {
                    let defs = program.file(file).declared(space, &name.name);
                    defs.first().map_or(Found::None, |def| Found::Def(*def))
                }
                _ => Found::None,
            },
            [] => Found::None,
        };
        match found {
            Found::Def(def) => Some(def),
            _ => None,
        }
    }

    fn pattern(&mut self, pattern: &'a Pattern) {
        let variant = |names: &Names<'_>, path: &[Ident]| {
            path.last()
                .filter(|n| names.types.variants.contains_key(&n.span))
                .map(|_| Class::Variant)
        };
        match &pattern.kind {
            PatternKind::Wildcard | PatternKind::Rest | PatternKind::Error => {}
            PatternKind::Literal(e) => self.expr(e),
            PatternKind::Tuple(items) | PatternKind::Or(items) => items.iter().for_each(|p| self.pattern(p)),
            PatternKind::Name(path) => {
                // A name that is no variant binds, whatever its first letter.
                let class = variant(self, path).or((path.len() == 1).then_some(Class::Variable));
                if let Some(name) = path.last() {
                    let variant = self.types.variants.get(&name.span).copied();
                    match variant.and_then(|v| self.variant_at(v)) {
                        Some(to) => self.link(name.span, to, None),
                        None if path.len() == 1 => self.declares(name),
                        None => {}
                    }
                }
                let known = path.last().is_some_and(|n| self.found.contains_key(&n.span));
                self.path(path, Class::Type, class.filter(|_| !known));
            }
            PatternKind::Indexed { keys, .. } => keys.iter().for_each(|e| self.expr(e)),
            PatternKind::Call { path, fields } | PatternKind::Record { path, fields, .. } => {
                let class = variant(self, path).or_else(|| match path.as_slice() {
                    [name] => match self
                        .program()
                        .lookup(self.ix, &self.implied, Space::Value, &name.name)
                    {
                        Found::Def(def) => Some(class_of(self.checked, def)),
                        _ => None,
                    },
                    _ => None,
                });
                if let Some(name) = path.last()
                    && let Some(at) = self.types.variants.get(&name.span).copied()
                    && let Some(to) = self.variant_at(at)
                {
                    self.link(name.span, to, None);
                }
                self.path(path, Class::Type, class);
                fields.iter().for_each(|f| self.pattern(&f.pattern));
            }
        }
    }

    // ---- expressions ------------------------------------------------------------------------------------------------

    fn exprs(&mut self, e: &'a Option<Expr>) {
        e.iter().for_each(|e| self.expr(e));
    }

    fn expr(&mut self, e: &'a Expr) {
        self.exprs.push((e.span, e.id));
        match &e.kind {
            ExprKind::Quantity { suffix, .. } => {
                if let Some(Ref::Unit(unit)) = self.types.refs.get(&e.id) {
                    self.link_def(suffix, unit.unit);
                }
            }
            ExprKind::Name(path) => {
                let to = self.types.refs.get(&e.id);
                let before = match to {
                    Some(Ref::Variant(..)) => Class::Type,
                    _ => Class::Namespace,
                };
                let class = to.and_then(|to| self.referred(e, to));
                self.path(path, before, class);
                if let Some(name) = path.last()
                    && let Some(at) = to.and_then(|to| self.place_of(to))
                {
                    self.link(name.span, at, self.types.ty(e.id).cloned());
                }
            }
            ExprKind::Member { base, member } => {
                self.expr(base);
                let class = match self.types.refs.get(&e.id) {
                    Some(to) => self.referred(e, to),
                    None => self
                        .types
                        .ty(base.id)
                        .and_then(|ty| self.member(ty, &member.name, e)),
                };
                if let Some(class) = class {
                    self.set(member.span, class);
                }
                let at = match self.types.refs.get(&e.id) {
                    Some(to) => self.place_of(to),
                    None => self
                        .types
                        .ty(base.id)
                        .and_then(|ty| self.member_at(ty, &member.name)),
                };
                if let Some(at) = at {
                    self.link(member.span, at, self.types.ty(e.id).cloned());
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                self.named_args(callee, args);
                self.args(args);
            }
            ExprKind::Record(record) => self.record(record, self.types.ty(e.id)),
            ExprKind::With { base, record, .. } => {
                self.expr(base);
                self.record(record, self.types.ty(base.id).or(self.types.ty(e.id)));
            }
            ExprKind::String(parts) => {
                for part in parts {
                    if let StringPart::Expr(e) = part {
                        self.expr(e);
                    }
                }
            }
            ExprKind::Fact(fact) => self.fact(fact),
            // `pins of r`: a word of the query, which the checker reads itself and notes no reference for.
            ExprKind::Of { query, of } => {
                self.words(query, Class::Function);
                self.expr(of);
            }
            ExprKind::Is { value, meanings } => {
                value.iter().for_each(|v| self.expr(v));
                self.meanings(meanings);
            }
            ExprKind::Match { value, arms } => {
                self.expr(value);
                for arm in arms {
                    let mut bound = Vec::new();
                    bound_names(&arm.pattern, &mut bound);
                    // A pattern of one word may be a variant.
                    bound.retain(|name| !self.types.variants.contains_key(&name.span));
                    self.scopes.push(Scope {
                        within: arm.span,
                        names: bound.into_iter().map(|name| Bound { name, ty: None }).collect(),
                        body: &arm.body,
                    });
                    self.pattern(&arm.pattern);
                    self.body(&arm.body);
                }
            }
            ExprKind::Lambda { params, body } => {
                let names = params.iter().map(|(name, ty)| Bound {
                    name: name.clone(),
                    ty: ty.as_ref(),
                });
                self.scopes.push(Scope {
                    within: e.span,
                    names: names.collect(),
                    body,
                });
                params
                    .iter()
                    .filter_map(|(_, t)| t.as_ref())
                    .for_each(|t| self.ty(t));
                self.body(body);
            }
            ExprKind::Sketch(stmts) => self.stmts(stmts),
            _ => e.for_each_child(&mut |child| self.expr(child)),
        }
    }

    /// An expression whose plain names may be words the compiler knows, `facets: [layout, body]`: what the checker has
    /// no reference for is of `class`.
    fn words(&mut self, e: &'a Expr, class: Class) {
        self.expr(e);
        let items = match &e.kind {
            ExprKind::List(items) => items.as_slice(),
            _ => std::slice::from_ref(e),
        };
        for name in items.iter().filter_map(Expr::as_name) {
            self.found.entry(name.span).or_insert(class);
        }
    }

    fn body(&mut self, body: &'a Body) {
        match body {
            Body::Expr(e) => self.expr(e),
            Body::Block(stmts) => self.stmts(stmts),
        }
    }

    fn args(&mut self, args: &'a [Arg]) {
        args.iter().for_each(|a| self.expr(&a.value));
    }

    fn fact(&mut self, fact: &'a FactRef) {
        self.exprs(&fact.instance);
        match &fact.site {
            Some(Site::Path(e)) => self.expr(e),
            Some(Site::List(items)) => items.iter().for_each(|e| self.expr(e)),
            Some(Site::Text(_)) | None => {}
        }
        self.args(&fact.keys);
    }

    /// The entries of a record for a value of type `ty`: a port block, the parameters of a copy, the fields of a struct.
    fn record(&mut self, record: &'a Record, ty: Option<&'a Ty>) {
        for entry in &record.entries {
            match &entry.kind {
                EntryKind::Rest => {}
                EntryKind::Spread(e) | EntryKind::Value(e) => self.expr(e),
                EntryKind::Named { name, value } => {
                    if let Some(at) = ty.and_then(|ty| self.member_at(ty, &name.name)) {
                        self.link(name.span, at, None);
                    }
                    if let Some(class) = ty.and_then(|ty| self.member(ty, &name.name, value)) {
                        self.set(name.span, class);
                    }
                    self.expr(value);
                }
                EntryKind::Keyed { key, value } => {
                    self.expr(key);
                    // `io[0]: y`: the root of the key is a member too.
                    let root = root(key);
                    if let (Some(name), Some(ty)) = (root.as_name(), ty)
                        && !self.found.contains_key(&name.span)
                        && let Some(class) = self.member(ty, &name.name, root)
                    {
                        self.set(name.span, class);
                    }
                    if let (Some(name), Some(ty)) = (root.as_name(), ty)
                        && let Some(at) = self.member_at(ty, &name.name)
                    {
                        self.link(name.span, at, None);
                    }
                    self.expr(value);
                }
                EntryKind::Replace { target, value } => {
                    self.expr(target);
                    self.expr(value);
                }
            }
        }
    }

    /// The class of the member `name` of a value of type `base`; `of` is the expression that has its type.
    fn member(&self, base: &Ty, name: &str, of: &Expr) -> Option<Class> {
        if let Some(sig) = self.module(base) {
            if sig.port(name).is_some() {
                return Some(Class::Port);
            }
            if sig.param(name).is_some() {
                return Some(Class::Parameter);
            }
            if sig.nets.iter().any(|n| n.name == name) {
                return Some(Class::Net);
            }
            if sig.lets.iter().any(|l| l.names.iter().any(|(n, _)| n == name)) {
                return self
                    .types
                    .ty(of.id)
                    .and_then(class_of_value)
                    .or(Some(Class::Variable));
            }
            return Some(Class::Member);
        }
        match plain(base) {
            Ty::Interface(def) => {
                let sig = self.checked.signatures.interfaces.get(def)?;
                let net = sig.members.iter().any(|m| m.name == name);
                Some(if net { Class::Net } else { Class::Member })
            }
            _ => None,
        }
    }

    fn referred(&mut self, e: &Expr, to: &Ref) -> Option<Class> {
        Some(match to {
            Ref::Local(at) => {
                let class = self.declared(*at).unwrap_or(Class::Variable);
                if class != Class::Variable {
                    return Some(class);
                }
                let class = self.types.ty(e.id).and_then(class_of_value).unwrap_or(class);
                // The binding itself, where only its uses tell the type.
                if at.file == self.program().file(self.ix).id {
                    self.set(*at, class);
                }
                class
            }
            Ref::Element if e.as_name().is_some_and(|n| n.name == "self") => Class::Keyword,
            Ref::Element => Class::Member,
            Ref::Def(def) => class_of(self.checked, *def),
            Ref::Variant(..) | Ref::Builtin("Some" | "None") => Class::Variant,
            Ref::Meaning(..) => Class::Meaning,
            Ref::Builtin(_) => Class::Function,
            Ref::Unit(_) => return None,
            Ref::OwnPin(_) => Class::Port,
        })
    }
}

/// `io` of `io[0].a`.
fn root(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => root(base),
        _ => e,
    }
}
