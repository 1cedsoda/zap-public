//! "Move to module": what a layout states about the inside of one instance goes into the layout of its module, with the
//! paths and points made relative. All copies of the module follow then. A copy that said the same says nothing any more,
//! one that said something else keeps it as an `override`; there is no other link between them.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_base::num::{Angle, Decimal, Nm, Point2, Vec2};
use zap_geom::board::Placement;
use zap_geom::sketch::Frame;
use zap_lang::{DefId, Dim, Facet, Ref, Space, Ty};
use zap_model::Placed;
use zap_protocol::op::ObjectPath;
use zap_syntax::ast::{Expr, ExprKind, Stmt, UnaryOp};

use super::circuit::set_override;
use super::draft::Draft;
use super::facts::{about, an_instance, degrees, layout_statements, own_instance, point};
use super::view::{Call, ProjectView, Scope, base_name, canonical, error, unknown};
use super::visit;
use crate::ops::codes;

/// Relations that name an axis of the module they stand in, besides those with an argument `axis`.
const DIRECTED: [&str; 7] = [
    "dist_x",
    "dist_y",
    "angle",
    "dir",
    "horizontal",
    "vertical",
    "symmetric",
];

/// An instance with its place in the module that uses it.
struct Copy {
    /// `ch[0]`
    name: String,
    /// From its own frame to that of the user.
    frame: Frame,
    bottom: bool,
}

/// A statement about the inside of one instance only.
struct Inside<'a> {
    call: Call<'a>,
    function: String,
    /// The parts of the text that name the instance, with the dot behind it.
    prefixes: Vec<Span>,
}

/// A statement as the module says it.
struct Moved {
    function: String,
    /// The first argument, which with the function says what it is about.
    subject: String,
    /// The arguments by parameter.
    arguments: Vec<(String, String)>,
    name: Option<String>,
    text: String,
}

pub(super) fn move_to_module(draft: &mut Draft<'_, '_>, path: &ObjectPath) -> Result<(), Diagnostic> {
    let view = draft.view;
    let (user, name) = own_instance(view, path)?;
    let design = view.design.ok_or_else(|| unknown(path, "instance"))?;
    let holder = an_instance(view, &user).and_then(|at| design.instances.get(at));
    let holder = holder.ok_or_else(|| unknown(path, "instance"))?;
    let children = &holder.fragment.children;
    let of = |name: &str| children.iter().find(|c| c.path.to_string() == name);
    let module = of(&name).ok_or_else(|| unknown(path, "instance"))?.module;
    let target = view.scope(module).ok_or_else(|| unknown(path, "module"))?;
    view.writable(target.file)?;

    let around = holder.path.to_string();
    let copy = |name: String| {
        let path = if around.is_empty() {
            name.clone()
        } else {
            format!("{around}.{name}")
        };
        let placed = view.placements.iter().find(|(p, _)| p.to_string() == path);
        let placed: Option<&Placed> = placed.map(|(_, p)| p);
        Copy {
            name,
            frame: placed.map_or(Frame::IDENTITY, |p| Placement::from_placed(p).frame()),
            bottom: placed.is_some_and(|p| p.bottom),
        }
    };
    let one = copy(name.clone());
    let others = children
        .iter()
        .filter(|c| c.module == module && base_name(&c.path.to_string()) == base_name(&name));
    let others: Vec<Copy> = others
        .map(|c| c.path.to_string())
        .filter(|other| *other != name)
        .map(copy)
        .collect();

    let mut taken = names(view, &target);
    let mut renamed: BTreeMap<Span, String> = BTreeMap::new();
    let statements = inside(view, &user, &one.name);
    for statement in &statements {
        if let Some(own) = statement.call.name {
            let name = free_name(&own.name, &taken);
            taken.insert(name.clone());
            renamed.insert(own.span, name);
        }
    }
    let mut moved = Vec::new();
    for statement in &statements {
        moved.push(rewritten(view, statement, &one, &renamed)?);
    }
    // One call for all copies says the same of each: the module says it once.
    let collection = base_name(&name).to_owned();
    if collection != name {
        for statement in inside(view, &user, &collection) {
            if is_same_for_all(view, &statement) {
                let all = Copy {
                    name: collection.clone(),
                    frame: Frame::IDENTITY,
                    bottom: false,
                };
                moved.push(rewritten(view, &statement, &all, &renamed)?);
                draft.remove_statement(statement.call.file, statement.call.stmt);
            }
        }
    }
    if moved.is_empty() {
        let message = format!(
            "the layout of `{}` states nothing about the inside of `{name}`",
            user.name()
        );
        return Err(error(codes::NOT_MOVABLE, message).with_path(path.to_string()));
    }

    for statement in &statements {
        draft.remove_statement(statement.call.file, statement.call.stmt);
    }
    for said in &moved {
        if said.function == "place" && !about(view, &target, "layout", "place", &said.subject).is_empty() {
            let message = format!("`{}` places `{}` already", target.name(), said.subject);
            return Err(error(codes::NOT_MOVABLE, message).with_path(path.to_string()));
        }
        draft.add_fact(&target, Facet::Layout, &said.function, &said.text)?;
    }
    for other in &others {
        follow(draft, &user, other, &moved)?;
    }
    Ok(())
}

/// `Err` if a stated place is another one after the move.
pub(super) fn refuse_result(before: &ProjectView<'_>, after: &ProjectView<'_>) -> Result<(), Diagnostic> {
    let pose = |p: &Placed| (p.position, p.rotation, p.mirror, p.bottom);
    let moved = before.placements.iter().find(|(path, placed)| {
        let now = after.placements.get(*path);
        now.map(pose) != Some(pose(placed))
    });
    let Some((path, _)) = moved else { return Ok(()) };
    let message = format!("`{path}` would lie elsewhere after the move");
    Err(error(codes::NOT_MOVABLE, message).with_path(path.to_string()))
}
/// Takes away what a copy says like the module now, and lets it override what it says differently.
fn follow<'a>(
    draft: &mut Draft<'_, 'a>,
    user: &Scope<'a>,
    copy: &Copy,
    moved: &[Moved],
) -> Result<(), Diagnostic> {
    let view = draft.view;
    for statement in inside(view, user, &copy.name) {
        let key = subject(view, &statement);
        let Some(module) = moved
            .iter()
            .find(|m| m.function == statement.function && m.subject == key)
        else {
            continue;
        };
        let own = rewritten(view, &statement, copy, &BTreeMap::new())?;
        let differs = |(param, value): &&(String, String)| {
            !module
                .arguments
                .iter()
                .any(|(p, v)| p == param && canonical(v) == canonical(value))
        };
        let mut entries: Vec<(&str, String)> = own
            .arguments
            .iter()
            .filter(differs)
            .map(|(p, v)| (p.as_str(), v.clone()))
            .collect();
        for (param, _) in &module.arguments {
            if !own.arguments.iter().any(|(p, _)| p == param) {
                let default = match param.as_str() {
                    "rot" => "0deg",
                    "side" => "top",
                    "locked" => "false",
                    _ => "none",
                };
                entries.push((param, default.to_owned()));
            }
        }
        if entries.is_empty() {
            draft.remove_statement(statement.call.file, statement.call.stmt);
            continue;
        }
        let target = match (&module.name, statement.function.as_str()) {
            (Some(name), _) => format!("{}#{name}", copy.name),
            (None, "place") => format!("{}#place@{}", copy.name, module.subject),
            // Anything else holds beside what the module says.
            _ => continue,
        };
        draft.remove_statement(statement.call.file, statement.call.stmt);
        draft.import_lengths(user);
        set_override(draft, user, &target, &entries)?;
    }
    Ok(())
}

/// The names a module and its layout have.
fn names(view: &ProjectView<'_>, scope: &Scope<'_>) -> BTreeSet<String> {
    let sig = scope.sig;
    let members = sig.ports.iter().chain(&sig.nets).chain(&sig.outs);
    let lets = sig.lets.iter().flat_map(|l| &l.names).map(|(n, _)| n.clone());
    let layout = layout_statements(view, scope);
    let layout = layout
        .into_iter()
        .filter_map(|(file, s)| Some(view.call(file, s)?.name?.name.clone()));
    members
        .map(|m| m.name.clone())
        .chain(lets)
        .chain(layout)
        .collect()
}

fn free_name(name: &str, taken: &BTreeSet<String>) -> String {
    let numbered = (2..).map(|n: u32| format!("{name}_{n}"));
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(|n| !taken.contains(n))
        .unwrap_or_default()
}

/// The statements of the layout of `user` that are about the inside of `instance` alone, in order. One that a statement
/// left behind refers to stays with it.
fn inside<'a>(view: &ProjectView<'a>, user: &Scope<'a>, instance: &str) -> Vec<Inside<'a>> {
    let all = layout_statements(view, user);
    let mut found: Vec<(Inside<'a>, BTreeSet<Span>)> = all
        .iter()
        .filter_map(|(file, stmt)| read(view, view.call(*file, stmt)?, instance))
        .collect();
    let named = |of: &[(Inside<'a>, BTreeSet<Span>)]| -> BTreeSet<Span> {
        of.iter().filter_map(|(s, _)| Some(s.call.name?.span)).collect()
    };
    loop {
        let lets = named(&found);
        let stays = |stmt: &Stmt| !found.iter().any(|(s, _)| s.call.stmt.node == stmt.node);
        let mut held = BTreeSet::new();
        for (file, stmt) in all.iter().filter(|(_, s)| stays(s)) {
            visit::exprs(stmt, &mut |e| {
                if let Some(Ref::Local(at)) = view.reference(*file, e) {
                    held.insert(*at);
                }
            });
        }
        let before = found.len();
        found.retain(|(s, uses)| {
            uses.is_subset(&lets) && s.call.name.is_none_or(|name| !held.contains(&name.span))
        });
        if found.len() == before {
            return found.into_iter().map(|(s, _)| s).collect();
        }
    }
}

/// `call` as a statement about `instance`, with the other names of the module it uses. `None` where it is about something
/// else, too, or no fact of std.
fn read<'a>(view: &ProjectView<'a>, call: Call<'a>, instance: &str) -> Option<(Inside<'a>, BTreeSet<Span>)> {
    let Some(Ref::Def(def)) = view.reference(call.file, call.callee) else {
        return None;
    };
    let facet = view.stated_facet(*def)?;
    let function = std_function(view, *def)?;
    if !matches!(facet.as_str(), "layout" | "any") {
        return None;
    }
    let mut prefixes: Vec<Span> = Vec::new();
    let mut uses = BTreeSet::new();
    let mut is_known = true;
    visit::exprs(call.stmt, &mut |e| {
        if prefixes
            .iter()
            .any(|p| p.start <= e.span.start && e.span.end <= p.end)
        {
            return;
        }
        if let ExprKind::Member { base, member } = &e.kind
            && view.canonical(base) == instance
        {
            prefixes.push(Span {
                end: member.span.start,
                ..base.span
            });
            return;
        }
        match view.reference(call.file, e) {
            Some(Ref::Local(at)) => {
                uses.insert(*at);
            }
            Some(Ref::Element | Ref::OwnPin(_)) => is_known = false,
            _ => {}
        }
    });
    let statement = Inside {
        call,
        function,
        prefixes,
    };
    (is_known && !statement.prefixes.is_empty()).then_some((statement, uses))
}

fn std_function(view: &ProjectView<'_>, def: DefId) -> Option<String> {
    let program = view.program();
    let def = program.def(def);
    program.is_std(def.file).then(|| def.name.clone())
}

/// Whether one call about a whole collection says the same of each element.
fn is_same_for_all(view: &ProjectView<'_>, statement: &Inside<'_>) -> bool {
    let call = &statement.call;
    let types = view.checked.types.get(call.file.0 as usize);
    let spread = |e: &Expr| {
        let is_subject = statement.prefixes.iter().any(|p| p.start == e.span.start);
        !is_subject && types.is_some_and(|t| t.broadcasts.contains(&e.id))
    };
    statement.function == "place" && !call.args.iter().any(|a| spread(&a.value))
}

/// The first argument without the instance.
fn subject(view: &ProjectView<'_>, statement: &Inside<'_>) -> String {
    let of = statement.call.first().map(|a| {
        let edits = cuts(statement);
        canonical(&applied(view, a.value.span, edits))
    });
    of.unwrap_or_default()
}

type Edit = (Span, String);

fn cuts(statement: &Inside<'_>) -> Vec<Edit> {
    statement.prefixes.iter().map(|p| (*p, String::new())).collect()
}

/// The text of `span` with the edits that lie in it.
fn applied(view: &ProjectView<'_>, span: Span, mut edits: Vec<Edit>) -> String {
    edits.retain(|(at, _)| at.file == span.file && span.start <= at.start && at.end <= span.end);
    edits.sort_by_key(|(at, _)| (at.start, at.end));
    let mut out = String::new();
    let mut from = span.start;
    for (at, text) in edits {
        out.push_str(view.slice(Span {
            start: from,
            end: at.start,
            ..span
        }));
        out.push_str(&text);
        from = at.end;
    }
    out.push_str(view.slice(Span { start: from, ..span }));
    out
}

/// The statement as the module of `copy` says it: without the instance in its paths, its points in the frame of the module.
fn rewritten(
    view: &ProjectView<'_>,
    statement: &Inside<'_>,
    copy: &Copy,
    renamed: &BTreeMap<Span, String>,
) -> Result<Moved, Diagnostic> {
    let call = &statement.call;
    let mut edits = cuts(statement);
    if let Some(name) = call.name
        && let Some(new) = renamed.get(&name.span)
    {
        edits.push((name.span, new.clone()));
    }
    visit::exprs(call.stmt, &mut |e| {
        if let (ExprKind::Name(_), Some(Ref::Local(at))) = (&e.kind, view.reference(call.file, e))
            && let Some(new) = renamed.get(at)
        {
            edits.push((e.span, new.clone()));
        }
    });
    // The pose of a part is stated in the frame of what contains it, wherever it is written.
    if statement.function != "place" && copy.frame != Frame::IDENTITY {
        in_module(view, statement, copy, &mut edits)?;
    }
    let mut arguments = Vec::new();
    for param in call.parameters() {
        if let Some(arg) = call.arg(param)
            && call.first().is_none_or(|first| first.span != arg.span)
        {
            arguments.push((param.to_owned(), applied(view, arg.value.span, edits.clone())));
        }
    }
    let named = call.name.map(|n| renamed.get(&n.span).unwrap_or(&n.name).clone());
    Ok(Moved {
        function: statement.function.clone(),
        subject: subject(view, statement),
        arguments,
        name: named,
        text: applied(view, call.stmt.span, edits),
    })
}

/// The edits that give what `statement` says about places in the frame of the module.
fn in_module(
    view: &ProjectView<'_>,
    statement: &Inside<'_>,
    copy: &Copy,
    edits: &mut Vec<Edit>,
) -> Result<(), Diagnostic> {
    let call = &statement.call;
    let stays = |why: &str| {
        let text = canonical(view.slice(call.stmt.span));
        let message = format!("`{text}` cannot move into the module: {why}");
        Err(error(codes::NOT_MOVABLE, message).with_path(copy.name.clone()))
    };
    let turns = copy.frame.rotation.normalized() != Angle::ZERO || copy.frame.mirror;
    if turns && (DIRECTED.contains(&statement.function.as_str()) || call.arg("axis").is_some()) {
        return stays("the copy is turned, and the axis would be another one");
    }
    if copy.bottom && (call.arg("on").is_some() || call.arg("path").is_some()) {
        return stays("the copy lies on the other side, where its layers are others");
    }
    let Some(inverse) = copy.frame.inverse() else {
        return stays("its frame has no inverse");
    };
    let types = view.checked.types.get(call.file.0 as usize);
    let mut areas: Vec<Span> = Vec::new();
    for arg in call.args {
        let ty = types.and_then(|t| t.ty(arg.value.id));
        if !matches!(ty, Some(Ty::Region)) {
            continue;
        }
        if copy.frame.mirror {
            return stays("the copy is mirrored, and the area would have to be, too");
        }
        // An area without a place lies at the origin, so the whole of it is moved.
        let by = copy.frame.translation;
        let text = applied(view, arg.value.span, edits.clone());
        let mut text = format!("translate({text}, by: {})", point((-by.x.0, -by.y.0)));
        if turns {
            text = format!("rotate({text}, by: {})", degrees(-copy.frame.rotation.0));
        }
        edits.retain(|(at, _)| !(arg.value.span.start <= at.start && at.end <= arg.value.span.end));
        edits.push((arg.value.span, text));
        areas.push(arg.value.span);
    }
    // The offset of `rel(anchor, by)` is in the frame of the part.
    let mut own: Vec<Span> = areas;
    let mut wrong: Option<&Expr> = None;
    let of_length = view
        .program()
        .std_def("units", Space::Dim, "Length")
        .map(Dim::base);
    let is_length = |ty: &Ty| matches!(ty, Ty::Quantity(dim) if Some(dim) == of_length.as_ref());
    visit::exprs(call.stmt, &mut |e| {
        if own.iter().any(|s| s.start <= e.span.start && e.span.end <= s.end) {
            return;
        }
        if let ExprKind::Call { callee, .. } = &e.kind
            && callee.as_name().is_some_and(|n| n.name == "rel")
        {
            own.push(e.span);
            return;
        }
        let is_point = types.and_then(|t| t.ty(e.id)).is_some_and(
            |ty| matches!(ty, Ty::Tuple(of) if matches!(&**of, [x, y] if is_length(x) && is_length(y))),
        );
        if !is_point {
            return;
        }
        // What names an object of the instance moves with it.
        if statement
            .prefixes
            .iter()
            .any(|p| e.span.start <= p.start && p.end <= e.span.end)
        {
            return;
        }
        let there = literal(e).and_then(|p| inverse.apply_point(p));
        match there {
            Some(p) => {
                edits.push((e.span, point((p.x.0, p.y.0))));
                own.push(e.span);
            }
            None => wrong = wrong.or(Some(e)),
        }
    });
    match wrong {
        Some(e) => stays(&format!(
            "the point `{}` is computed; write it as two lengths",
            view.canonical(e)
        )),
        None => Ok(()),
    }
}

/// A point that is written as two lengths.
fn literal(e: &Expr) -> Option<Point2> {
    let ExprKind::Tuple(items) = &e.kind else {
        return None;
    };
    let [x, y] = items.as_slice() else { return None };
    let at = Vec2::new(length(x)?, length(y)?);
    Point2::ORIGIN.checked_add(at)
}

fn length(e: &Expr) -> Option<Nm> {
    match &e.kind {
        ExprKind::Quantity { number, suffix } => {
            let scale = match suffix.name.as_str() {
                "mm" => 6,
                "um" | "µm" | "μm" => 3,
                "cm" => 7,
                _ => return None,
            };
            let value = Decimal::parse(number).ok()?.to_scaled_i128(scale)?;
            Some(Nm(i64::try_from(value).ok()?))
        }
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => Some(Nm(length(operand)?.0.checked_neg()?)),
        _ => None,
    }
}
