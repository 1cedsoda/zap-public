//! Renaming a declaration and removing an instance: everything that refers to a name.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, FileId, Span};
use zap_lang::{Def, DefId, DefKind, FileIx, Found, Ref, Space, Ty};
use zap_protocol::op::ObjectPath;
use zap_syntax::ast::{
    self, Change, EntryKind, Expr, ExprKind, Ident, ModuleBody, PatternKind, Record, Site, Stmt, StmtKind,
};

use super::chain::{self, Chain};
use super::circuit::{find, not_removable, remove_entries};
use super::draft::Draft;
use super::view::{ProjectView, Scope, error, name_text, unknown};
use super::visit::{self, Item};
use crate::ops::codes;
use crate::ops::known::in_lock;

// ---- rename ---------------------------------------------------------------------------------------------------------------

pub(super) fn rename(draft: &mut Draft<'_, '_>, path: &ObjectPath, new: &str) -> Result<(), Diagnostic> {
    name_text(new)?;
    let view = draft.view;
    let taken = || {
        let message = format!("`{new}` is already used in the scope of `{path}`");
        Err(error(codes::NAME_TAKEN, message).with_path(path.to_string()))
    };
    if let [name] = path.segments.as_slice()
        && let Ok(def) = view.declaration(name)
    {
        let file = view.program().def(def).file;
        view.writable(file)?;
        if view.program().lookup(file, &[], Space::Value, new) != Found::None {
            return taken();
        }
        // A file that imports the declaration sees it under the new name.
        let sees = |ix: FileIx, name: &str| view.program().lookup(ix, &[], Space::Value, name);
        let mut importers = view.program().file_ixs().filter(|ix| view.is_writable(*ix));
        if importers.any(|ix| sees(ix, name) == Found::Def(def) && sees(ix, new) != Found::None) {
            return taken();
        }
        rename_declaration(draft, def, new);
        return Ok(());
    }
    let (scope, rest) = view.split(path)?;
    let [old] = rest.as_slice() else {
        let message = format!("`{path}` is not declared directly in a module or a file");
        return Err(error(codes::INDIRECT_PATH, message).with_path(path.to_string()));
    };
    let at = scope.declaration(old).ok_or_else(|| unknown(path, "name"))?;
    if scope.declares(new) {
        return taken();
    }
    rename_member(draft, &scope, at, old, new)
}

/// The spans to rename, each once.
#[derive(Default)]
struct Spots(BTreeSet<(FileIx, u32, u32)>);

impl Spots {
    fn add(&mut self, file: FileIx, span: Span) {
        self.0.insert((file, span.start, span.end));
    }

    fn write(self, draft: &mut Draft<'_, '_>, new: &str, except: Option<(FileIx, Span)>) {
        for (file, start, end) in self.0 {
            if except.is_some_and(|(f, s)| f == file && s.start <= start && end <= s.end) {
                continue;
            }
            let id = draft.view.program().file(file).id;
            draft.replace(file, Span::new(id, start, end), new);
        }
    }
}

fn rename_declaration(draft: &mut Draft<'_, '_>, def: DefId, new: &str) {
    let view = draft.view;
    let program = view.program();
    let Def {
        name: old,
        span,
        file,
        ..
    } = program.def(def).clone();
    let mut spots = Spots::default();
    spots.add(file, span);
    for ix in program.file_ixs().filter(|ix| view.is_writable(*ix)) {
        let means =
            |name: &Ident| name.name == old && program.lookup(ix, &[], Space::Value, &old) == Found::Def(def);
        visit::statements(&program.file(ix).ast.stmts, &mut |item| match item {
            Item::Expr(e) => {
                if let (Some(Ref::Def(d)), ExprKind::Name(path)) = (view.reference(ix, e), &e.kind)
                    && *d == def
                    && let Some(last) = path.iter().rfind(|n| n.name == old)
                {
                    spots.add(ix, last.span);
                }
            }
            Item::Type(path) => spots.0.extend(
                path.last()
                    .filter(|n| means(n))
                    .map(|n| (ix, n.span.start, n.span.end)),
            ),
            Item::Import(name) if means(name) => spots.add(ix, name.span),
            _ => {}
        });
    }
    spots.write(draft, new, None);
}

fn rename_member<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    at: Span,
    old: &str,
    new: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let program = view.program();
    let mut spots = Spots::default();
    if let Some(file) = view.file_of(at.file) {
        spots.add(file, at);
    }
    let is_let = scope
        .sig
        .lets
        .iter()
        .flat_map(|l| &l.names)
        .any(|(_, s)| *s == at);
    // A member of an instance of the module, or of a module derived from it.
    let is_ours = |def: DefId| derives(view, def, scope.def);
    let own: BTreeSet<FileIx> = view.statements(scope).iter().map(|(f, _)| *f).collect();
    // `moved` tells of a name as it was: its left side stays, although it leads to the object of today.
    let mut told: Vec<(FileIx, Span)> = Vec::new();
    for ix in program.file_ixs().filter(|ix| view.is_writable(*ix)) {
        let labels = |record: &Record, spots: &mut Spots| {
            for entry in &record.entries {
                match &entry.kind {
                    EntryKind::Named { name, .. } if name.name == old => spots.add(ix, name.span),
                    EntryKind::Value(e) => {
                        spots.0.extend(
                            e.as_name()
                                .filter(|n| n.name == old)
                                .map(|n| (ix, n.span.start, n.span.end)),
                        );
                    }
                    EntryKind::Keyed { key: e, .. } | EntryKind::Replace { target: e, .. } => {
                        let first = first_name(e).filter(|n| n.name == old);
                        spots.0.extend(first.map(|n| (ix, n.span.start, n.span.end)));
                    }
                    _ => {}
                }
            }
        };
        let called = |callee: &Expr| matches!(view.reference(ix, callee), Some(Ref::Def(d)) if is_ours(*d));
        visit::statements(&program.file(ix).ast.stmts, &mut |item| match item {
            Item::Expr(e) => match &e.kind {
                ExprKind::Name(path) => {
                    if matches!(view.reference(ix, e), Some(Ref::Local(s) | Ref::OwnPin(s)) if *s == at)
                        && let Some(first) = path.first()
                    {
                        spots.add(ix, first.span);
                    }
                }
                ExprKind::Member { base, member } if member.name == old => {
                    if instance_of(view.ty(ix, base)).is_some_and(is_ours) {
                        spots.add(ix, member.span);
                    }
                }
                ExprKind::Call { callee, args } if called(callee) => {
                    let named = args
                        .iter()
                        .filter_map(|a| a.name.as_ref())
                        .filter(|n| n.name == old);
                    named.for_each(|n| spots.add(ix, n.span));
                }
                ExprKind::With { base, record, .. } => {
                    let of = match &base.kind {
                        ExprKind::Call { callee, .. } => callee,
                        _ => base,
                    };
                    if called(of) {
                        labels(record, &mut spots);
                    }
                }
                // The subject of a fact is a name of the module that states it.
                ExprKind::Fact(fact) => {
                    let sites: Vec<&Expr> = match &fact.site {
                        Some(Site::Path(e)) => vec![e],
                        Some(Site::List(items)) => items.iter().collect(),
                        _ => Vec::new(),
                    };
                    let inside = match &fact.instance {
                        None => own.contains(&ix) && within(scope, e.span),
                        Some(of) => instance_of(view.ty(ix, of)).is_some_and(is_ours),
                    };
                    if inside {
                        let named = sites.into_iter().filter_map(first_name).filter(|n| n.name == old);
                        named.for_each(|n| spots.add(ix, n.span));
                        if is_let && fact.name.name == old && fact.site.is_none() {
                            spots.add(ix, fact.name.span);
                        }
                    }
                }
                _ => {}
            },
            Item::Stmt(stmt) => {
                if let StmtKind::Moved { old, .. } = &stmt.kind {
                    told.push((ix, old.span));
                }
                // `through a -> b` in the header of the module, or of one derived from it.
                if let StmtKind::Module(module) = &stmt.kind
                    && let Some((enter, leave)) = &module.through
                    && scope.sig.port(old).is_some()
                    && program
                        .def_ids()
                        .any(|d| program.def(d).span == module.name.span && is_ours(d))
                {
                    let named = [enter, leave].into_iter().filter(|n| n.name == old);
                    named.for_each(|n| spots.add(ix, n.span));
                }
                if let StmtKind::Override {
                    target,
                    change: Change::Set(record),
                } = &stmt.kind
                    && instance_of(view.ty(ix, target)).is_some_and(is_ours)
                {
                    labels(record, &mut spots);
                }
            }
            _ => {}
        });
    }
    spots.0.retain(|(file, start, end)| {
        let within = |(f, s): &(FileIx, Span)| f == file && s.start <= *start && *end <= s.end;
        !told.iter().any(within)
    });
    let except = if scope
        .module
        .params
        .iter()
        .flatten()
        .any(|p| p.name.as_ref().is_some_and(|n| n.span == at))
    {
        None
    } else {
        moved(draft, scope, old, new)?
    };
    spots.write(draft, new, except.map(|s| (scope.file, s)));
    Ok(())
}

fn within(scope: &Scope<'_>, span: Span) -> bool {
    let body = scope.module.body.stmts();
    // A facet file belongs to the module as a whole.
    span.file != scope.module.name.span.file
        || matches!((body.first(), body.last()), (Some(a), Some(b)) if a.span.start <= span.start && span.end <= b.span.end)
}

fn derives(view: &ProjectView<'_>, def: DefId, from: DefId) -> bool {
    let base = |d: &DefId| view.checked.signatures.modules.get(d)?.base;
    // No chain of bases is longer than the modules there are; one that goes round is an error of the program.
    let chain = std::iter::successors(Some(def), base).take(view.program().defs.len());
    chain.into_iter().any(|d| d == from)
}

/// The module of an instance, of an element of a collection of instances, or of an optional one.
fn instance_of(ty: Option<&Ty>) -> Option<DefId> {
    match ty? {
        Ty::Instance(def) => Some(*def),
        Ty::List(of) | Ty::Map(_, of) | Ty::Option(of) | Ty::Set(of) => instance_of(Some(of)),
        _ => None,
    }
}

/// `led` of `led[0].anode`.
pub(super) fn first_name(e: &Expr) -> Option<&Ident> {
    match &e.kind {
        ExprKind::Name(path) => path.first(),
        ExprKind::Member { base, .. } | ExprKind::Index { base, .. } => first_name(base),
        _ => None,
    }
}

/// Says with `moved old -> new` that an object known outside the session has another name now. A rename back removes the
/// statement that said so, and returns its place.
fn moved<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    old: &str,
    new: &str,
) -> Result<Option<Span>, Diagnostic> {
    let view = draft.view;
    let stated: Vec<(&Stmt, String, String)> = scope
        .module
        .body
        .stmts()
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Moved { old, new } => Some((s, view.canonical(old), view.canonical(new))),
            _ => None,
        })
        .collect();
    if let Some((stmt, ..)) = stated.iter().find(|(_, from, to)| from == new && to == old) {
        draft.remove_statement(scope.file, stmt);
        return Ok(Some(stmt.span));
    }
    if stated.iter().any(|(_, from, _)| from == old) || !known_outside(view, scope, old) {
        return Ok(None);
    }
    let line = format!("moved {old} -> {new}");
    draft.add_to_body(scope, |s| matches!(s.kind, StmtKind::Moved { .. }), &line)?;
    Ok(None)
}

/// Whether something outside the session can know the object `name` of the module: the project had it as it was opened or
/// last committed, or `zap.lock` records something for it. In doubt it does (see [`crate::ops::moved`]).
fn known_outside(view: &ProjectView<'_>, scope: &Scope<'_>, name: &str) -> bool {
    let modules = |text: &str| -> BTreeMap<String, bool> {
        let file = zap_syntax::parse(FileId(0), text).ast();
        let of = |s: &Stmt| match &s.kind {
            StmtKind::Module(m) => Some((m.name.name.clone(), declares(&m.body, name))),
            _ => None,
        };
        file.stmts.iter().filter_map(of).collect()
    };
    let Ok(path) = view.writable(scope.file) else {
        return false;
    };
    let seen = view.project.known().any(|known| {
        if let Some(had) = known
            .text(&path)
            .and_then(|t| modules(&t).get(scope.name()).copied())
        {
            return had;
        }
        // The module had another name or stood in another file: any that is gone now may be it.
        known.changed_since().iter().any(|path| {
            let now = view.project.text(path).map(|t| modules(&t)).unwrap_or_default();
            let then = known.text(path).map(|t| modules(&t)).unwrap_or_default();
            then.iter().any(|(module, had)| *had && !now.contains_key(module))
        })
    });
    let at_root = view.module(None).is_ok_and(|root| root.def == scope.def);
    seen || in_lock(view.project, at_root, name)
}

/// Whether the body has an instance, port or net of this name, or says that one had it.
fn declares(body: &ModuleBody, name: &str) -> bool {
    let mut found = false;
    visit::statements(body.stmts(), &mut |item| {
        if let Item::Stmt(stmt) = item {
            found |= match &stmt.kind {
                StmtKind::Let(l) => match &l.pattern.kind {
                    PatternKind::Name(path) => path.first().is_some_and(|n| n.name == name),
                    PatternKind::Indexed { name: n, .. } => n.name == name,
                    _ => false,
                },
                StmtKind::Port(p) => p.name.name == name,
                StmtKind::Net(n) => n.name.name == name,
                StmtKind::Moved { old, .. } => old.as_name().is_some_and(|n| n.name == name),
                _ => false,
            };
        }
    });
    found
}

// ---- remove ---------------------------------------------------------------------------------------------------------------

/// Removes an instance with its connections and the facts about it, or a port or net that nothing uses.
pub(super) fn remove(draft: &mut Draft<'_, '_>, path: &ObjectPath) -> Result<(), Diagnostic> {
    let view = draft.view;
    let (scope, rest) = view.split(path)?;
    let [name] = rest.as_slice() else {
        let message =
            format!("`{path}` lies inside an instance; remove it from its module, or set `fitted: false`");
        return Err(error(codes::INDIRECT_PATH, message).with_path(path.to_string()));
    };
    let Some(found) = find(view, &scope, name) else {
        let all = view.statements(&scope);
        let declared = all.iter().find(|(_, stmt)| match &stmt.kind {
            StmtKind::Port(p) => p.name.name == *name,
            StmtKind::Net(n) => n.name.name == *name,
            _ => false,
        });
        let Some((file, stmt)) = declared else {
            return Err(not_removable(&scope, path, name));
        };
        return remove_net(draft, &all, (*file, stmt), path, name);
    };
    let kind = found.module(view);
    remove_name(draft, &scope, found.file, found.stmt, found.name);
    if let Some(kind) = kind {
        drop_unused_import(draft, found.file, kind, found.stmt);
    }
    Ok(())
}

/// Removes the port or net `name`. One in use stays: what it connects would fall apart, and nobody asked for that.
fn remove_net<'a>(
    draft: &mut Draft<'_, 'a>,
    all: &[(FileIx, &'a Stmt)],
    (file, stmt): (FileIx, &'a Stmt),
    path: &ObjectPath,
    name: &str,
) -> Result<(), Diagnostic> {
    let others = all.iter().filter(|(f, s)| (*f, s.node) != (file, stmt.node));
    let mut user = None;
    for (_, other) in others {
        visit::statements(std::slice::from_ref(*other), &mut |item| {
            if let Item::Expr(e) = item
                && first_name(e).is_some_and(|n| n.name == name)
            {
                user.get_or_insert(e.span);
            }
        });
    }
    if let Some(at) = user {
        let line = draft.view.slice(at);
        let message = format!("`{name}` is in use (`{line}`): take its connections away first");
        return Err(error(codes::READ_ONLY, message).with_path(path.to_string()));
    }
    draft.remove_statement(file, stmt);
    Ok(())
}
/// Takes `def` out of the imports of `file` when nothing but the statement `gone` uses it there.
fn drop_unused_import(draft: &mut Draft<'_, '_>, file: FileIx, def: DefId, gone: &Stmt) {
    let view = draft.view;
    let program = view.program();
    let name = &program.def(def).name;
    let mut used = false;
    // A facet file sees the imports of its circuit file.
    let facets = program.facet_files(file).map(|(_, facet)| facet);
    for ix in std::iter::once(file).chain(facets) {
        let other = |span: Span| ix != file || span.start < gone.span.start || gone.span.end < span.end;
        visit::statements(&program.file(ix).ast.stmts, &mut |item| {
            used |= match item {
                Item::Expr(e) => {
                    other(e.span)
                        && first_name(e).is_some_and(|n| n.name == *name)
                        && !matches!(view.reference(ix, e), Some(Ref::Local(_) | Ref::OwnPin(_)))
                }
                Item::Type(path) => path.iter().any(|n| n.name == *name && other(n.span)),
                _ => false,
            };
        });
    }
    if !used {
        draft.remove_import(file, name);
    }
}

/// Removes a `let` and what cannot stand without its name: operands of `connect`, entries of port blocks, facts and
/// patches. What a fact binds in turn goes the same way.
pub(super) fn remove_name<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    file: FileIx,
    stmt: &'a Stmt,
    name: Span,
) {
    let view = draft.view;
    let all = view.statements(scope);
    let mut names = vec![name];
    let mut gone: Vec<(FileIx, &'a Stmt)> = vec![(file, stmt)];
    let mentions = |names: &[Span], file: FileIx, e: &Expr| {
        let mut found = false;
        visit::expr(e, &mut |item| {
            if let Item::Expr(e) = item {
                found |= names.iter().any(|at| refers(view, file, e, *at));
            }
        });
        found
    };
    // First whole statements, until no more follow.
    loop {
        let before = gone.len();
        for (file, stmt) in &all {
            if gone.iter().any(|(f, s)| f == file && s.node == stmt.node) {
                continue;
            }
            let hit = |e: &Expr| mentions(&names, *file, e);
            let falls = match &stmt.kind {
                StmtKind::Connect(items) => {
                    let left = items.iter().filter(|e| !hit(e)).count();
                    left < items.len() && left < 2
                }
                StmtKind::Chain(links) => {
                    let of = Chain::read(view, scope, links);
                    let left = of.without_links(|i| hit(&links[i]));
                    left.is_empty()
                }
                StmtKind::Override { target, .. } => hit(target) || fact_mentions(target, &names, view),
                StmtKind::Moved { new, .. } => hit(new),
                _ => match view.call(*file, stmt) {
                    Some(call) if is_function(view, *file, call.callee) => call
                        .args
                        .iter()
                        .any(|a| hit(&a.value) && shortened(a, &hit).is_none()),
                    _ => false,
                },
            };
            if falls {
                gone.push((*file, stmt));
                if let StmtKind::Let(l) = &stmt.kind
                    && let PatternKind::Name(path) = &l.pattern.kind
                {
                    names.extend(path.first().map(|n| n.span));
                }
            }
        }
        if gone.len() == before {
            break;
        }
    }
    for (file, stmt) in &gone {
        draft.remove_statement(*file, stmt);
    }
    // Then the parts of those that stay.
    for (file, stmt) in &all {
        if gone.iter().any(|(f, s)| f == file && s.node == stmt.node) {
            continue;
        }
        let hit = |e: &Expr| mentions(&names, *file, e);
        let record = |record: &Record, draft: &mut Draft<'_, 'a>| {
            let gone: Vec<bool> = record
                .entries
                .iter()
                .map(|e| match &e.kind {
                    EntryKind::Named { value, .. }
                    | EntryKind::Keyed { value, .. }
                    | EntryKind::Value(value) => hit(value),
                    _ => false,
                })
                .collect();
            if gone.contains(&true) {
                remove_entries(draft, *file, record, |i| gone[i]);
            }
        };
        match &stmt.kind {
            StmtKind::Connect(items) => {
                let spans: Vec<Span> = items.iter().map(|e| e.span).collect();
                draft.remove_elements(*file, &spans, |i| hit(&items[i]));
            }
            StmtKind::Chain(links) if links.iter().any(&hit) => {
                let left = Chain::read(view, scope, links).without_links(|i| hit(&links[i]));
                chain::write(draft, *file, stmt, &left);
            }
            StmtKind::Net(ast::Net { record: Some(r), .. })
            | StmtKind::Port(ast::Port { record: Some(r), .. }) => {
                record(r, draft);
            }
            StmtKind::Let(ast::Let {
                value:
                    Expr {
                        kind:
                            ExprKind::With {
                                record: r,
                                update: false,
                                ..
                            },
                        ..
                    },
                ..
            }) => {
                record(r, draft);
            }
            _ => {
                let Some(call) = view
                    .call(*file, stmt)
                    .filter(|c| is_function(view, *file, c.callee))
                else {
                    continue;
                };
                for arg in call.args {
                    if let Some(items) = shortened(arg, &hit) {
                        let spans: Vec<Span> = items.iter().map(|e| e.span).collect();
                        draft.remove_elements(*file, &spans, |i| hit(&items[i]));
                    }
                }
            }
        }
    }
}

fn refers(view: &ProjectView<'_>, file: FileIx, e: &Expr, at: Span) -> bool {
    matches!(view.reference(file, e), Some(Ref::Local(span)) if *span == at)
}

fn is_function(view: &ProjectView<'_>, file: FileIx, callee: &Expr) -> bool {
    matches!(view.reference(file, callee), Some(Ref::Def(d)) if view.program().def(*d).kind == DefKind::Fn)
}

/// The list of an argument that still says something without the elements that `hit`: two others are left.
fn shortened<'a>(arg: &'a ast::Arg, hit: &dyn Fn(&Expr) -> bool) -> Option<&'a [Expr]> {
    let ExprKind::List(items) = &arg.value.kind else {
        return None;
    };
    let left = items.iter().filter(|e| !hit(e)).count();
    (left >= 2 && left < items.len()).then_some(items)
}

/// Whether the selector `#place@r` names a fact about one of `names`.
fn fact_mentions(target: &Expr, names: &[Span], view: &ProjectView<'_>) -> bool {
    let ExprKind::Fact(fact) = &target.kind else {
        return false;
    };
    let is = |e: &Expr| first_name(e).is_some_and(|n| names.iter().any(|at| view.slice(*at) == n.name));
    fact.instance.is_none()
        && match &fact.site {
            Some(Site::Path(e)) => is(e),
            Some(Site::List(items)) => items.iter().any(is),
            Some(Site::Text(_)) => false,
            None => names.iter().any(|at| view.slice(*at) == fact.name.name),
        }
}
