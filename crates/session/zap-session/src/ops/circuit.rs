//! The circuit: instances with their arguments and connections, ports, imports, overrides.

use zap_base::diag::Diagnostic;
use zap_base::diag::Span;
use zap_lang::{DefId, FileIx, Ref, Space};
use zap_protocol::op::{ObjectPath, SYMBOL_STYLES};
use zap_syntax::ast::{Arg, Change, EntryKind, Expr, ExprKind, PatternKind, Record, Stmt, StmtKind};

use super::chain::{self, Chain};
use super::draft::Draft;
use super::view::{
    ProjectView, Scope, base_name, canonical, error, expr_text, label_text, name_text, unknown,
};
use super::visit;
use crate::ops::codes;

/// The value of an instance: `M(args) { record }`.
pub(super) struct Instance<'a> {
    pub file: FileIx,
    pub stmt: &'a Stmt,
    /// The name where it is bound.
    pub name: Span,
    value: &'a Expr,
    call: Option<CallParts<'a>>,
    record: Option<&'a Record>,
}

impl Instance<'_> {
    /// The module it is an instance of.
    pub fn module(&self, view: &ProjectView<'_>) -> Option<DefId> {
        self.call
            .and_then(|(callee, ..)| module_of(view, self.file, callee))
    }
}

/// What is called, with which arguments, and the call as a whole.
type CallParts<'a> = (&'a Expr, &'a [Arg], &'a Expr);
fn parts(value: &Expr) -> (Option<CallParts<'_>>, Option<&Record>) {
    match &value.kind {
        ExprKind::Call { callee, args } => (Some((callee, args, value)), None),
        ExprKind::With {
            base,
            record,
            update: false,
        } => (parts(base).0, Some(record)),
        _ => (None, None),
    }
}

/// The `let` of the module that binds `name`.
pub(super) fn find<'a>(view: &ProjectView<'a>, scope: &Scope<'a>, name: &str) -> Option<Instance<'a>> {
    view.statements(scope).into_iter().find_map(|(file, stmt)| {
        let StmtKind::Let(l) = &stmt.kind else { return None };
        let PatternKind::Name(path) = &l.pattern.kind else {
            return None;
        };
        let bound = path.first().filter(|n| n.name == name)?;
        let (call, record) = parts(&l.value);
        Some(Instance {
            file,
            stmt,
            name: bound.span,
            value: &l.value,
            call,
            record,
        })
    })
}

/// The `let` an operation on `path` is about; `None` for an element of a collection and for what a `gen` block makes, which
/// only an `override` reaches.
fn target<'a>(view: &ProjectView<'a>, path: &ObjectPath) -> Result<Option<Instance<'a>>, Diagnostic> {
    let (scope, rest) = view.split(path)?;
    let [name] = rest.as_slice() else {
        if !rest.first().is_some_and(|first| scope.declares(base_name(first))) {
            return Err(unknown(path, "instance"));
        }
        let message =
            format!("`{path}` lies inside an instance; change its module or add an override at the path");
        return Err(error(codes::INDIRECT_PATH, message).with_path(path.to_string()));
    };
    if let Some(found) = find(view, &scope, name) {
        return Ok(Some(found));
    }
    if scope.declares(base_name(name)) {
        return Ok(None);
    }
    Err(unknown(path, "instance"))
}

fn module_of(view: &ProjectView<'_>, file: FileIx, callee: &Expr) -> Option<DefId> {
    match view.reference(file, callee) {
        Some(Ref::Def(def)) if view.scope(*def).is_some() => Some(*def),
        _ => None,
    }
}

/// Why there is no `let` to remove for `name`: it is an element of a collection, made by code, or not there at all.
pub(super) fn not_removable(scope: &Scope<'_>, path: &ObjectPath, name: &str) -> Diagnostic {
    if !scope.declares(base_name(name)) {
        return unknown(path, "instance");
    }
    let message =
        format!("`{path}` has no statement of its own; the code or the collection that makes it does");
    let hint = format!("write `override {name} {{ fitted: false }}`, or change what makes it");
    error(codes::READ_ONLY, message)
        .with_path(path.to_string())
        .with_hint(hint)
}
/// `ops.indexed_value`: the value of a collection reads the element's own key.
fn refuse_indexed(
    view: &ProjectView<'_>,
    path: &ObjectPath,
    what: &str,
    value: &Expr,
) -> Result<(), Diagnostic> {
    let mut indexed = false;
    visit::expr(value, &mut |item| {
        if let visit::Item::Expr(e) = item {
            indexed |= e.as_name().is_some_and(|n| n.name == "index");
        }
    });
    if !indexed {
        return Ok(());
    }
    let written = view.canonical(value);
    let message = format!(
        "`{what}` of `{path}` is `{written}`, one value per element; one value would replace them all"
    );
    let hint = format!(
        "set one element instead (`{path}[0]`, written as `override`), or write the value in terms of `index`"
    );
    Err(error(codes::INDEXED_VALUE, message)
        .with_path(path.to_string())
        .with_hint(hint))
}

pub(super) fn set_argument(
    draft: &mut Draft<'_, '_>,
    path: &ObjectPath,
    param: &str,
    value: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let Some(found) = target(view, path)? else {
        return add_override(draft, path, param, value);
    };
    let value = expr_text(value)?;
    let Some((callee, args, call)) = found.call else {
        let message = format!("`{path}` is not made by a call of a module");
        return Err(error(codes::NOT_A_CALL, message).with_path(path.to_string()));
    };
    let module = module_of(view, found.file, callee).and_then(|d| view.scope(d));
    if let Some(module) = module
        && module.sig.param(param).is_none()
        && !matches!(param, "fitted" | "title")
    {
        let message = format!("`{}` has no parameter `{param}`", module.name());
        return Err(error(codes::UNKNOWN_PARAM, message).with_path(path.to_string()));
    }
    if let Some(arg) = args
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.name == param))
    {
        refuse_indexed(view, path, param, &arg.value)?;
        if view.canonical(&arg.value) != canonical(&value) {
            draft.replace(found.file, arg.value.span, &value);
        }
        return Ok(());
    }
    match args.last() {
        Some(last) => draft.insert(found.file, last.span.end, format!(", {param}: {value}")),
        None => draft.insert(
            found.file,
            call.span.end.saturating_sub(1),
            format!("{param}: {value}"),
        ),
    }
    Ok(())
}

pub(super) fn set_field(
    draft: &mut Draft<'_, '_>,
    path: &ObjectPath,
    field: &str,
    value: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let Some(found) = target(view, path)? else {
        return add_override(draft, path, field, value);
    };
    let module = found
        .call
        .and_then(|(callee, ..)| module_of(view, found.file, callee))
        .and_then(|d| view.scope(d));
    // A parameter is an argument; the block holds what is connected.
    if module.is_some_and(|m| m.sig.param(field).is_some()) {
        return set_argument(draft, path, field, value);
    }
    if let Some(module) = module
        && !module.sig.open
        && module.sig.port(base_name(field)).is_none()
    {
        let message = format!("`{}` has no port or parameter `{field}`", module.name());
        return Err(error(codes::UNKNOWN_FIELD, message).with_path(path.to_string()));
    }
    let (field, value) = (expr_text(field)?, expr_text(value)?);
    match found.record {
        Some(record) => {
            for entry in &record.entries {
                if let EntryKind::Named { name, value: old } = &entry.kind
                    && name.name == field
                {
                    refuse_indexed(view, path, &field, old)?;
                }
            }
            draft.set_entry(found.file, record, &field, &value);
        }
        None => draft.insert(
            found.file,
            found.value.span.end,
            format!(" {{ {field}: {value} }}"),
        ),
    }
    Ok(())
}

/// `override <path> { field: value }` where the path is used.
pub(super) fn add_override(
    draft: &mut Draft<'_, '_>,
    path: &ObjectPath,
    field: &str,
    value: &str,
) -> Result<(), Diagnostic> {
    let (scope, target) = draft.view.scoped(path)?;
    label_text(field)?;
    let value = expr_text(value)?;
    set_override(draft, &scope, &target, &[(field, value)])
}

/// Sets entries of the `override` of `target` in the body of the module, or adds it.
pub(super) fn set_override<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    target: &str,
    entries: &[(&str, String)],
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let found = scope.module.body.stmts().iter().find_map(|s| match &s.kind {
        StmtKind::Override {
            target: t,
            change: Change::Set(record),
        } if view.canonical(t) == target => Some(record),
        _ => None,
    });
    if let Some(record) = found {
        for (name, value) in entries {
            draft.set_entry(scope.file, record, name, value);
        }
        return Ok(());
    }
    let entries: Vec<String> = entries.iter().map(|(n, v)| format!("{n}: {v}")).collect();
    let line = format!("override {target} {{ {} }}", entries.join(", "));
    draft.add_to_body(scope, |s| matches!(s.kind, StmtKind::Override { .. }), &line)
}

pub(super) fn add_instance<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    module: &str,
    name: &str,
    args: &[(String, String)],
) -> Result<(), Diagnostic> {
    name_text(name)?;
    refuse_taken(scope, name)?;
    let segments: Vec<String> = module.split("::").map(|s| s.trim().to_owned()).collect();
    let called = match segments.as_slice() {
        [path @ .., last] if !path.is_empty() => {
            draft.import(scope.file, path, last)?;
            last.clone()
        }
        _ => expr_text(module)?,
    };
    let mut parts = Vec::with_capacity(args.len());
    for (param, value) in args {
        label_text(param)?;
        parts.push(format!("{param}: {}", expr_text(value)?));
    }
    let line = format!("let {name} = {called}({})", parts.join(", "));
    let stmts = scope.module.body.stmts();
    let is_let = |s: &Stmt| matches!(s.kind, StmtKind::Let(_));
    let head = |s: &Stmt| matches!(s.kind, StmtKind::Port(_) | StmtKind::Net(_));
    if stmts.iter().any(is_let) {
        return draft.add_to_body(scope, is_let, &line);
    }
    // The first instance starts a group of its own behind the ports and nets.
    match stmts.iter().rfind(|s| head(s)) {
        Some(last) => draft.insert_after(scope.file, last, &line, true),
        None => draft.add_to_body(scope, head, &line)?,
    }
    Ok(())
}

pub(super) fn refuse_taken(scope: &Scope<'_>, name: &str) -> Result<(), Diagnostic> {
    if scope.declares(name) {
        let message = format!("`{name}` is already used in `{}`", scope.name());
        return Err(error(codes::NAME_TAKEN, message));
    }
    Ok(())
}

pub(super) fn add_import<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    path: &str,
) -> Result<(), Diagnostic> {
    let invalid = || {
        error(
            codes::INVALID_VALUE,
            format!("`{path}` is not an import path (`std::passive::Resistor`)"),
        )
    };
    let line = format!("use {}", path.trim());
    let parsed = zap_syntax::parse(zap_base::diag::FileId(0), &line);
    let stmts = parsed.ast().stmts;
    if parsed.has_errors()
        || !path.contains("::")
        || !matches!(stmts.as_slice(), [s] if matches!(s.kind, StmtKind::Use(_)))
    {
        return Err(invalid());
    }
    let already = || error(codes::ALREADY_IMPORTED, format!("`{line}` is already written"));
    let stated = &draft.view.program().file(scope.file).ast.stmts;
    if stated
        .iter()
        .any(|s| canonical(draft.view.slice(s.span)) == canonical(&line))
    {
        return Err(already());
    }
    let segments: Vec<String> = path.split("::").map(|s| s.trim().to_owned()).collect();
    match segments.as_slice() {
        [of @ .., last] if !of.is_empty() && name_text(last).is_ok() && !path.contains(['.', '/']) => {
            if !draft.import(scope.file, of, last)? {
                return Err(already());
            }
        }
        _ => draft.add_use(scope.file, &line),
    }
    Ok(())
}

pub(super) fn add_port<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    name: &str,
    ty: &str,
    net: bool,
) -> Result<(), Diagnostic> {
    name_text(name)?;
    refuse_taken(scope, name)?;
    let line = format!("{} {name}: {}", if net { "net" } else { "port" }, canonical(ty));
    let parsed = zap_syntax::parse(zap_base::diag::FileId(0), &line);
    if parsed.has_errors() || ty.contains('\n') || parsed.ast().stmts.len() != 1 {
        return Err(error(codes::INVALID_VALUE, format!("`{ty}` is not a type")));
    }
    let stmts = scope.module.body.stmts();
    let port = |s: &Stmt| matches!(s.kind, StmtKind::Port(_));
    let same = |s: &Stmt| {
        if net {
            matches!(s.kind, StmtKind::Net(_))
        } else {
            port(s)
        }
    };
    if stmts.iter().any(same) {
        return draft.add_to_body(scope, same, &line);
    }
    match stmts.first() {
        // The first port stands above everything else, the first net below the ports.
        Some(first) if !stmts.iter().any(port) => {
            draft.insert(scope.file, first.node.start, format!("{line}\n\n  "));
            Ok(())
        }
        _ => draft.add_to_body(scope, port, &line),
    }
}

pub(super) fn add_assert<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    condition: &str,
) -> Result<(), Diagnostic> {
    let line = format!("assert {}", expr_text(condition)?);
    let is_assert = |s: &Stmt| matches!(s.kind, StmtKind::Assert(_));
    draft.add_to_body(scope, is_assert, &line)
}

/// Changes the `default Symbol` that decides. A context is over the root component, and a component inside never decides
/// against either, so nothing else needs to be read.
pub(super) fn set_symbol_style(draft: &mut Draft<'_, '_>, style: &str) -> Result<(), Diagnostic> {
    if !SYMBOL_STYLES.contains(&style) {
        let message = format!(
            "`{style}` is not a symbol style; one of {}",
            SYMBOL_STYLES.join(", ")
        );
        return Err(error(codes::INVALID_VALUE, message));
    }
    let view = draft.view;
    let root = view.module(None)?;
    let contexts = view.design.map_or(&[][..], |d| &d.context.chain);
    let scopes = contexts.iter().filter_map(|def| view.scope(*def)).chain([root]);
    let symbol = view.program().std_def("symbol", Space::Value, "Symbol");
    let stated = scopes
        .flat_map(|scope| view.statements(&scope))
        .find_map(|(file, stmt)| {
            let StmtKind::Default { call, .. } = &stmt.kind else {
                return None;
            };
            let of = view.default_call(file, stmt, call);
            let names = view.reference(file, of.map_or(call, |of| of.callee));
            matches!(names, Some(Ref::Def(def)) if symbol == Some(*def)).then_some((file, call, of))
        });
    match stated {
        Some((_, _, Some(of))) => draft.set_arguments(&of, &[("style", Some(style.to_owned()))]),
        Some((file, call, None)) => draft.insert(file, call.span.end, format!("(style: {style})")),
        None => {
            draft.import_std(root.file, "symbol", "Symbol")?;
            let is_default = |s: &Stmt| matches!(s.kind, StmtKind::Default { .. });
            draft.add_to_body(&root, is_default, &format!("default Symbol(style: {style})"))?;
        }
    }
    Ok(())
}
// ---- connections -------------------------------------------------------------------------------------------------------

/// A place in the source that joins two points.
enum Joint<'a> {
    /// `connect a, b, ..`.
    Connect(&'a Stmt, &'a [Expr]),
    /// `connect a -> r -> b`.
    Chain(&'a Stmt, &'a [Expr]),
    /// `port: net` in the block of an instance; `net x { r.a }`.
    Entry(&'a Record, usize),
}

/// The statements that join `a` and `b` (canonical texts).
fn joints<'a>(view: &ProjectView<'a>, scope: &Scope<'a>, a: &str, b: &str) -> Vec<Joint<'a>> {
    let mut out = Vec::new();
    let pair = |x: &str, y: &str| x == a && y == b || x == b && y == a;
    for stmt in scope.module.body.stmts() {
        match &stmt.kind {
            StmtKind::Connect(items) => {
                let texts: Vec<String> = items.iter().map(|e| view.canonical(e)).collect();
                if texts.iter().any(|t| t == a) && texts.iter().any(|t| t == b) {
                    out.push(Joint::Connect(stmt, items));
                }
            }
            StmtKind::Chain(links) => {
                let chain = Chain::read(view, scope, links);
                if chain.nets().iter().any(|n| n.contains(&a) && n.contains(&b)) {
                    out.push(Joint::Chain(stmt, links));
                }
            }
            StmtKind::Let(l) => {
                let PatternKind::Name(path) = &l.pattern.kind else {
                    continue;
                };
                let (Some(name), (_, Some(record))) = (path.first(), parts(&l.value)) else {
                    continue;
                };
                for (i, entry) in record.entries.iter().enumerate() {
                    let (port, value) = match &entry.kind {
                        EntryKind::Named { name, value } => (name.name.clone(), view.canonical(value)),
                        EntryKind::Keyed { key, value } => (view.canonical(key), view.canonical(value)),
                        EntryKind::Value(e) => (view.canonical(e), view.canonical(e)),
                        _ => continue,
                    };
                    if pair(&format!("{}.{port}", name.name), &value) {
                        out.push(Joint::Entry(record, i));
                    }
                }
            }
            StmtKind::Net(zap_syntax::ast::Net {
                name,
                record: Some(record),
                ..
            })
            | StmtKind::Port(zap_syntax::ast::Port {
                name,
                record: Some(record),
                ..
            }) => {
                for (i, entry) in record.entries.iter().enumerate() {
                    if let EntryKind::Value(e) = &entry.kind
                        && pair(&name.name, &view.canonical(e))
                    {
                        out.push(Joint::Entry(record, i));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub(super) fn connect<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    a: &str,
    b: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let (a, b) = (expr_text(a)?, expr_text(b)?);
    if !joints(view, scope, &a, &b).is_empty() {
        return Err(error(
            codes::ALREADY_CONNECTED,
            format!("`{a}` and `{b}` are already connected"),
        ));
    }
    // A port that was left open on purpose is connected where that is said.
    for (point, other) in [(&a, &b), (&b, &a)] {
        if let Some(Joint::Entry(record, i)) = joints(view, scope, point, "nc").first()
            && let Some(EntryKind::Named { value, .. } | EntryKind::Keyed { value, .. }) =
                record.entries.get(*i).map(|e| &e.kind)
        {
            draft.replace(scope.file, value.span, other);
            return Ok(());
        }
    }
    // `nc` stands only at a port: in the block of its instance.
    for (point, other) in [(&a, &b), (&b, &a)] {
        if other == "nc"
            && let Some((instance, port)) = point.split_once('.')
        {
            let path = ObjectPath::new([scope.name(), instance]);
            return set_field(draft, &path, port, "nc");
        }
    }
    let line = format!("connect {a}, {b}");
    let is_connect = |s: &Stmt| matches!(s.kind, StmtKind::Connect(_) | StmtKind::Chain(_));
    let is_let = |s: &Stmt| matches!(s.kind, StmtKind::Let(_));
    let any = scope.module.body.stmts().iter().any(is_connect);
    draft.add_to_body(scope, |s| if any { is_connect(s) } else { is_let(s) }, &line)
}

pub(super) fn disconnect<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    a: &str,
    b: &str,
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let (a, b) = (expr_text(a)?, expr_text(b)?);
    let found = joints(view, scope, &a, &b);
    if found.is_empty() {
        let message = format!("no statement of `{}` connects `{a}` and `{b}`", scope.name());
        return Err(error(codes::NOT_CONNECTED, message));
    }
    for joint in found {
        match joint {
            Joint::Connect(stmt, items) if items.len() <= 2 => draft.remove_statement(scope.file, stmt),
            Joint::Chain(stmt, links) => {
                let gone = if a.contains('.') { &a } else { &b };
                let left = Chain::read(view, scope, links).without_point(gone);
                chain::write(draft, scope.file, stmt, &left);
            }
            Joint::Connect(_, items) => {
                // The pin leaves the net, not the net the pin.
                let gone = if a.contains('.') { &a } else { &b };
                let spans: Vec<Span> = items.iter().map(|e| e.span).collect();
                draft.remove_elements(scope.file, &spans, |i| view.canonical(&items[i]) == *gone);
            }
            Joint::Entry(record, i) => remove_entries(draft, scope.file, record, |k| k == i),
        }
    }
    super::facts::drop_wires(draft, scope, &a, &b);
    Ok(())
}

/// Removes entries of a record, and the record with the last one.
pub(super) fn remove_entries(
    draft: &mut Draft<'_, '_>,
    file: FileIx,
    record: &Record,
    gone: impl Fn(usize) -> bool,
) {
    let spans: Vec<Span> = record.entries.iter().map(|e| e.span).collect();
    if (0..spans.len()).all(&gone) {
        let text = draft.view.text(file);
        let before = text
            .get(..record.span.start as usize)
            .unwrap_or("")
            .trim_end()
            .len();
        draft.delete(file, before as u32, record.span.end);
    } else {
        draft.remove_elements(file, &spans, gone);
    }
}
