//! The checked project as operations read it: modules and their statements, calls and their arguments.

use std::collections::BTreeMap;

use zap_base::diag::{Diagnostic, FileId, Span};
use zap_base::world::{Root, VPath};
use zap_build::Build;
use zap_lang::query::design::Design;
use zap_lang::{Checked, Def, DefId, DefKind, Facet, FileIx, Found, ModuleSig, Program, Ref, Space, Ty};

use zap_model::{Path, Placed};
use zap_protocol::op::ObjectPath;
use zap_syntax::ast::{self, Arg, Expr, ExprKind, Ident, ModuleBody, PatternKind, Stmt, StmtKind};
use zap_syntax::format::inline;

use crate::ops::codes;
use crate::ops::project::Project;

/// A project with its elaborated design.
pub(crate) struct ProjectView<'a> {
    pub project: &'a Project,
    pub checked: &'a Checked,
    pub build: &'a Build,
    /// `None` without a module that can be the root.
    pub design: Option<&'a Design>,
    /// Poses with a position by instance path.
    pub placements: &'a BTreeMap<Path, Placed>,
}

/// A module of the project that statements are read from and written into.
#[derive(Clone, Copy)]
pub(crate) struct Scope<'a> {
    pub def: DefId,
    /// The file of its circuit.
    pub file: FileIx,
    pub module: &'a ast::Module,
    pub sig: &'a ModuleSig,
}

impl<'a> Scope<'a> {
    pub fn name(&self) -> &'a str {
        &self.module.name.name
    }

    /// Whether the module has a parameter, port, net, `out` or `let` of this name.
    pub fn declares(&self, name: &str) -> bool {
        self.declaration(name).is_some()
    }

    /// The name where it is declared.
    pub fn declaration(&self, name: &str) -> Option<Span> {
        let sig = self.sig;
        let members = sig.ports.iter().chain(&sig.nets).chain(&sig.outs);
        members
            .filter(|m| m.name == name)
            .map(|m| m.span)
            .chain(
                sig.lets
                    .iter()
                    .flat_map(|l| &l.names)
                    .filter(|(n, _)| n == name)
                    .map(|(_, s)| *s),
            )
            .next()
            .or_else(|| {
                let params = self
                    .module
                    .params
                    .iter()
                    .flatten()
                    .filter_map(|p| p.name.as_ref());
                params.into_iter().find(|n| n.name == name).map(|n| n.span)
            })
    }
}

/// Where the facts of a facet of a module stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Home {
    /// In the body of the module.
    Body,
    File(FileIx),
    /// In a file that does not exist yet.
    New(VPath),
}

/// A statement that is a call, or a `let` that binds the value of one.
#[derive(Clone, Copy)]
pub(crate) struct Call<'a> {
    pub file: FileIx,
    pub stmt: &'a Stmt,
    pub name: Option<&'a Ident>,
    pub expr: &'a Expr,
    pub callee: &'a Expr,
    pub args: &'a [Arg],
    /// The names of the parameters, where the function is known.
    params: Option<&'a [ast::Param]>,
}

impl<'a> Call<'a> {
    /// The argument of a parameter, given by name or by place.
    pub fn arg(&self, param: &str) -> Option<&'a Arg> {
        self.arg_of(self.args, param)
    }

    /// The same in other arguments of the function.
    pub fn arg_of<'e>(&self, args: &'e [Arg], param: &str) -> Option<&'e Arg> {
        let params = self.params.unwrap_or_default();
        // From the parameter that takes the rest on, every argument without a name is one of it.
        let rest = params.iter().position(|p| p.rest).unwrap_or(params.len());
        args.iter().enumerate().find_map(|(i, a)| {
            let name = match &a.name {
                Some(name) => name,
                None => params.get(i.min(rest))?.name.as_ref()?,
            };
            (name.name == param).then_some(a)
        })
    }

    /// The names of the parameters, where the function is known.
    pub fn parameters(&self) -> impl Iterator<Item = &'a str> {
        let params = self.params.unwrap_or_default().iter();
        params.filter_map(|p| Some(p.name.as_ref()?.name.as_str()))
    }

    /// Whether the function has a parameter of this name; also where it is not known.
    pub fn takes(&self, param: &str) -> bool {
        let named = |p: &ast::Param| p.name.as_ref().is_some_and(|n| n.name == param);
        self.params.is_none_or(|params| params.iter().any(named))
    }
    pub fn first(&self) -> Option<&'a Arg> {
        self.args.first()
    }
}

pub(super) fn error(code: zap_base::diag::Code, message: impl Into<String>) -> Diagnostic {
    Diagnostic::error(code, Span::DETACHED, message)
}

pub(super) fn unknown(path: impl std::fmt::Display, what: &str) -> Diagnostic {
    error(codes::UNKNOWN_PATH, format!("`{path}` names no {what}")).with_path(path.to_string())
}

impl<'a> ProjectView<'a> {
    pub fn program(&self) -> &'a Program {
        &self.checked.program
    }

    pub fn text(&self, file: FileIx) -> &'a str {
        &self.program().file(file).text
    }

    pub fn file_of(&self, id: FileId) -> Option<FileIx> {
        self.program()
            .file_ixs()
            .find(|ix| self.program().file(*ix).id == id)
    }

    /// The source of a span.
    pub fn slice(&self, span: Span) -> &'a str {
        let text = self.file_of(span.file).map_or("", |f| self.text(f));
        text.get(span.start as usize..span.end as usize).unwrap_or("")
    }

    /// The path of a file of the project that operations may write.
    pub fn writable(&self, file: FileIx) -> Result<VPath, Diagnostic> {
        let path = &self.program().file(file).path;
        if path.root != Root::Project || self.program().is_std(file) {
            return Err(error(
                codes::READ_ONLY,
                format!("`{path}` is not part of the project"),
            ));
        }
        Ok(path.path.clone())
    }

    pub fn is_writable(&self, file: FileIx) -> bool {
        self.writable(file).is_ok()
    }

    fn root_module(&self) -> Result<DefId, Diagnostic> {
        if let Some(root) = self.design.and_then(|d| d.instances.first()) {
            return Ok(root.fragment.module);
        }
        let program = self.program();
        let modules = || {
            program.def_ids().filter(|d| {
                let def = program.def(*d);
                def.file == FileIx(0) && def.kind == DefKind::Module
            })
        };
        let main = modules().find(|d| program.def(*d).name == "Main");
        main.or_else(|| modules().next().filter(|_| modules().count() == 1))
            .ok_or_else(|| {
                error(
                    codes::UNKNOWN_PATH,
                    "the main file has no module that is the root of the design",
                )
            })
    }

    pub fn scope(&self, def: DefId) -> Option<Scope<'a>> {
        let program = self.program();
        let StmtKind::Module(module) = &program.stmt(def).kind else {
            return None;
        };
        Some(Scope {
            def,
            file: program.def(def).file,
            module,
            sig: self.checked.signatures.modules.get(&def)?,
        })
    }

    /// The declaration at file level `name`: as the main file sees it, else the only one of that name in the
    /// project.
    pub fn declaration(&self, name: &str) -> Result<DefId, Diagnostic> {
        let program = self.program();
        let main = program.file(FileIx(0));
        if let Some(def) = main.declared(Space::Value, name).first() {
            return Ok(*def);
        }
        let named = |(_, d): &(DefId, &Def)| d.name == name && d.kind.space() == Space::Value;
        let all = program.def_ids().map(|id| (id, program.def(id))).filter(named);
        let found: Vec<DefId> = all
            .filter(|(_, d)| self.is_writable(d.file))
            .map(|(id, _)| id)
            .collect();
        match found.as_slice() {
            [one] => Ok(*one),
            [] => Err(unknown(name, "declaration")),
            _ => {
                let message = format!("`{name}` is declared in several files");
                Err(error(codes::AMBIGUOUS_PATH, message).with_path(name.to_owned()))
            }
        }
    }

    /// The module `name`, or the root of the design.
    pub fn module(&self, name: Option<&str>) -> Result<Scope<'a>, Diagnostic> {
        let def = match name {
            Some(name) => self.declaration(name)?,
            None => self.root_module()?,
        };
        let scope = self
            .scope(def)
            .ok_or_else(|| unknown(name.unwrap_or("Main"), "module"))?;
        self.writable(scope.file)?;
        Ok(scope)
    }

    /// The module a path starts with, and the rest of the path: `Main.a.b` is `a.b` in `Main`, `a.b` stands in the
    /// root module.
    pub fn split(&self, path: &ObjectPath) -> Result<(Scope<'a>, Vec<String>), Diagnostic> {
        if let [first, rest @ ..] = path.segments.as_slice()
            && !rest.is_empty()
            && let Ok(def) = self.declaration(first)
            && self.scope(def).is_some()
        {
            return Ok((self.module(Some(first))?, rest.to_vec()));
        }
        Ok((self.module(None)?, path.segments.clone()))
    }

    /// As [`ProjectView::split`], for a path that must start with a name of the module. The rest is given as text.
    pub fn scoped(&self, path: &ObjectPath) -> Result<(Scope<'a>, String), Diagnostic> {
        let (scope, rest) = self.split(path)?;
        let first = rest.first().map_or("", |s| base_name(s));
        if !scope.declares(first) {
            return Err(unknown(path, "object"));
        }
        Ok((scope, canonical_path(&rest.join("."))?))
    }

    // ---- statements ----------------------------------------------------------------------------------------------------

    /// The statements of the module: those of its body and of its facet files.
    pub fn statements(&self, scope: &Scope<'a>) -> Vec<(FileIx, &'a Stmt)> {
        let program = self.program();
        let mut out: Vec<(FileIx, &'a Stmt)> = scope
            .module
            .body
            .stmts()
            .iter()
            .map(|s| (scope.file, s))
            .collect();
        for (_, file) in program.facet_files(scope.file) {
            if self.checked.signatures.facet_modules.get(&file) == Some(&scope.def) {
                out.extend(program.file(file).ast.stmts.iter().map(|s| (file, s)));
            }
        }
        out
    }

    /// Where the module states the facts of a facet.
    pub fn home(&self, scope: &Scope<'a>, facet: Facet) -> Result<Home, Diagnostic> {
        if !matches!(scope.module.body, ModuleBody::Block(_)) {
            let message = format!("module `{}` has no body of its own", scope.name());
            return Err(error(codes::NO_BODY, message).with_path(scope.name().to_owned()));
        }
        // A module without a circuit is written in one file.
        if !scope.sig.facets.iter().any(|f| f == "circuit") {
            return Ok(Home::Body);
        }
        let program = self.program();
        let belongs = |owner: Option<DefId>| -> Result<(), Diagnostic> {
            if owner.is_none_or(|o| o == scope.def) {
                return Ok(());
            }
            let other = owner.map_or("", |o| program.def(o).name.as_str());
            let message = format!(
                "the {} file of `{}` belongs to `{other}`, not to `{}`",
                facet.name(),
                self.writable(scope.file)?,
                scope.name()
            );
            let hint = format!(
                "move `{}` into a file of its own, or state the fact in the module that uses it",
                scope.name()
            );
            Err(error(codes::FACET_OWNER, message).with_hint(hint))
        };
        if let Some((_, file)) = program.facet_files(scope.file).find(|(f, _)| *f == facet) {
            belongs(self.checked.signatures.facet_modules.get(&file).copied())?;
            return Ok(Home::File(file));
        }
        belongs(program.facet_module(scope.file))?;
        let path = self.writable(scope.file)?.to_string();
        let stem = path.strip_suffix(".zap").unwrap_or(&path);
        let path = format!("{stem}.{}.zap", facet.suffix());
        Ok(Home::New(crate::ops::project::path(&path)?))
    }

    /// The statement as a call.
    pub fn call(&self, file: FileIx, stmt: &'a Stmt) -> Option<Call<'a>> {
        let (name, expr) = match &stmt.kind {
            StmtKind::Expr(e) => (None, e),
            StmtKind::Let(l) => match &l.pattern.kind {
                PatternKind::Name(path) => (path.first(), &l.value),
                _ => return None,
            },
            _ => return None,
        };
        let ExprKind::Call { callee, args } = &expr.kind else {
            return None;
        };
        let params = match self.reference(file, callee) {
            Some(Ref::Def(def)) => match &self.program().stmt(*def).kind {
                StmtKind::Fn(f) => Some(f.params.as_slice()),
                _ => None,
            },
            _ => None,
        };
        Some(Call {
            file,
            stmt,
            name,
            expr,
            callee,
            args,
            params,
        })
    }

    /// The call of a `default M(..)`; `None` for `default M`.
    pub fn default_call(&self, file: FileIx, stmt: &'a Stmt, call: &'a Expr) -> Option<Call<'a>> {
        let ExprKind::Call { callee, args } = &call.kind else {
            return None;
        };
        Some(Call {
            file,
            stmt,
            name: None,
            expr: call,
            callee,
            args,
            params: None,
        })
    }
    /// The statements of the module that call the std function `std::<module>::<function>`.
    pub fn calls(&self, scope: &Scope<'a>, module: &str, function: &str) -> Vec<Call<'a>> {
        let Some(def) = self.program().std_def(module, Space::Value, function) else {
            return Vec::new();
        };
        let all = self
            .statements(scope)
            .into_iter()
            .filter_map(|(file, s)| self.call(file, s));
        all.filter(|c| self.reference(c.file, c.callee) == Some(&Ref::Def(def)))
            .collect()
    }

    /// The function `name` that states facts, and the facet of its facts: one the circuit file or the file of the facet sees,
    /// else the only one of std.
    pub fn fact_function(
        &self,
        scope: &Scope<'a>,
        facet: Option<&str>,
        name: &str,
    ) -> Result<(DefId, String), Diagnostic> {
        let program = self.program();
        let mut found: Vec<(DefId, String)> = Vec::new();
        let stated = |def: DefId| Some((def, self.stated_facet(def)?));
        if let Found::Def(def) = program.lookup(scope.file, &[], Space::Value, name) {
            found.extend(stated(def));
        }
        if found.is_empty() {
            let std = program.file_ixs().filter(|f| program.is_std(*f));
            found.extend(
                std.flat_map(|f| program.file(f).declared(Space::Value, name).to_vec())
                    .filter_map(stated),
            );
        }
        // `place` states a pose of the layout and one of the drawing.
        if let (Some(facet), true) = (facet, found.len() > 1) {
            found.retain(|(_, own)| own == facet);
        }
        match found.as_slice() {
            [one] => Ok(one.clone()),
            [] => Err(unknown(name, "function that states a fact")),
            many => {
                let facets: Vec<&str> = many.iter().map(|(_, f)| f.as_str()).collect();
                let message = format!(
                    "`{name}` states facts of the facets {}; say which",
                    facets.join(" and ")
                );
                Err(error(codes::AMBIGUOUS_PATH, message))
            }
        }
    }

    pub fn stated_facet(&self, function: DefId) -> Option<String> {
        let mut result = &self.checked.signatures.functions.get(&function)?.result;
        while let Ty::List(of) | Ty::Option(of) = result {
            result = of;
        }
        let Ty::Struct(def, _) = result else { return None };
        self.checked.signatures.structs.get(def)?.fact.clone()
    }

    pub fn is_function(&self, file: FileIx, callee: &Expr, def: DefId) -> bool {
        self.reference(file, callee) == Some(&Ref::Def(def))
    }

    pub fn parameters(&self, function: DefId) -> Vec<String> {
        let sig = self.checked.signatures.functions.get(&function);
        sig.map_or_else(Vec::new, |s| {
            s.params
                .iter()
                .map(|p| p.name.clone().unwrap_or_default())
                .collect()
        })
    }

    /// The parameters whose arguments are part of the identity of a fact.
    pub fn key_parameters(&self, function: DefId) -> Vec<String> {
        let sig = self.checked.signatures.functions.get(&function);
        let keys = sig
            .into_iter()
            .flat_map(|s| &s.params)
            .filter(|p| p.key && !p.rest);
        keys.filter_map(|p| p.name.clone()).collect()
    }
    // ---- expressions -------------------------------------------------------------------------------------------------

    pub fn reference(&self, file: FileIx, e: &Expr) -> Option<&'a Ref> {
        self.checked.types.get(file.0 as usize)?.refs.get(&e.id)
    }

    pub fn ty(&self, file: FileIx, e: &Expr) -> Option<&'a Ty> {
        self.checked.types.get(file.0 as usize)?.ty(e.id)
    }

    pub fn canonical_arg(&self, arg: &Arg) -> String {
        canonical(self.slice(arg.span))
    }
    /// The canonical text of an expression as written.
    pub fn canonical(&self, e: &Expr) -> String {
        canonical(self.slice(e.span))
    }
}

/// `led` of `led[2]`, `u` of `u#decouple`.
pub(super) fn base_name(segment: &str) -> &str {
    segment.split(['[', '(', '#']).next().unwrap_or("").trim()
}

/// A text with canonical spaces and without trailing commas, to compare what is written.
pub(super) fn canonical(text: &str) -> String {
    let parsed = zap_syntax::parse(FileId(0), text);
    let line = inline(&parsed.syntax());
    line.replace(",)", ")").replace(",]", "]").replace(", }", " }")
}

/// `text` as one expression on one line in canonical spacing, with its spelling.
pub(super) fn expr_text(text: &str) -> Result<String, Diagnostic> {
    let bad = || {
        error(
            codes::INVALID_VALUE,
            format!("`{text}` is not one expression on one line"),
        )
    };
    let text = text.trim();
    if text.is_empty() || text.contains(['\n', '\r']) {
        return Err(bad());
    }
    const BEFORE: &str = "let probe = ";
    let probe = format!("{BEFORE}{text}");
    let parsed = zap_syntax::parse(FileId(0), &probe);
    let file = parsed.ast();
    let one = match file.stmts.as_slice() {
        [stmt] if !parsed.has_errors() && !stmt.broken => {
            matches!(stmt.kind, StmtKind::Let(_)) && stmt.span.end as usize == probe.len()
        }
        _ => false,
    };
    let line = inline(&parsed.syntax());
    line.strip_prefix(BEFORE)
        .filter(|_| one)
        .map(str::to_owned)
        .ok_or_else(bad)
}

pub(super) fn canonical_path(text: &str) -> Result<String, Diagnostic> {
    expr_text(text)
}

/// Checks that `name` can be the name of a declaration.
pub(super) fn name_text(name: &str) -> Result<(), Diagnostic> {
    let parsed = zap_syntax::parse(FileId(0), &format!("let {name} = 1"));
    let plain = !parsed.has_errors()
        && parsed.ast().stmts.iter().all(|s| match &s.kind {
            StmtKind::Let(l) => matches!(&l.pattern.kind, PatternKind::Name(path) if matches!(path.as_slice(), [n] if n.name == name)),
            _ => false,
        });
    if plain {
        Ok(())
    } else {
        Err(error(
            codes::INVALID_NAME,
            format!("`{name}` is not a plain name"),
        ))
    }
}

/// Checks that `name` can stand before the `:` of an argument or an entry, where keywords are names too (`because`).
pub(super) fn label_text(name: &str) -> Result<(), Diagnostic> {
    let parsed = zap_syntax::parse(FileId(0), &format!("f({name}: 1)"));
    let label = |s: &Stmt| match &s.kind {
        StmtKind::Expr(e) => {
            matches!(&e.kind, ExprKind::Call { args, .. } if matches!(args.as_slice(), [a] if a.name.as_ref().is_some_and(|n| n.name == name)))
        }
        _ => false,
    };
    if !parsed.has_errors() && parsed.ast().stmts.iter().all(label) {
        Ok(())
    } else {
        Err(error(
            codes::INVALID_NAME,
            format!("`{name}` is not the name of a parameter"),
        ))
    }
}
/// `s` as a string literal.
pub(super) fn string(s: &str) -> Result<String, Diagnostic> {
    if s.contains(['\n', '\r']) {
        return Err(error(
            codes::INVALID_VALUE,
            "the text of a note, a task or a reason is one line",
        ));
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            // A brace starts an expression.
            '{' | '}' => out.extend([c, c]),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}
