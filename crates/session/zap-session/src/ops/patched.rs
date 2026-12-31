//! Values that a patch gives. Writing one at the `let` or the `place` would change nothing in the design, so an operation
//! on it is refused with `ops.patched`: the refusal names the patch and offers the edit of it, and an `override` at the
//! path where that one wins. What a transform made has no statement at all and is `ops.read_only`.

use zap_base::diag::edits::apply;
use zap_base::diag::{Diagnostic, FileId, Fix, Span, TextEdit};
use zap_lang::query::design::{Design, Instance};
use zap_lang::query::facts::{Fact, Identity};
use zap_lang::query::fragment::Patched;
use zap_lang::query::origin::{Stated, stated, statement};
use zap_lang::query::patch::PatchKind;
use zap_lang::query::value::Value;
use zap_protocol::op::{ObjectPath, Operation, Side};
use zap_syntax::ast::{ExprKind, ModuleBody, StmtKind};

use super::facts::{about, degrees, point};
use super::view::{Call, ProjectView, Scope, canonical};
use crate::ops::codes;
use crate::ops::edits::{FileChange, TextEdits};

/// A value an operation sets while a patch holds it.
struct Held<'a> {
    /// What an `override` in the module names to set it: an instance or a fact.
    target: String,
    field: String,
    /// The value the operation wants, as text; `None` takes it away.
    wanted: Option<String>,
    patched: &'a Patched,
    by: Stated,
}

/// What an operation sets values of, in the module it names.
enum Subject {
    Object(String),
    /// The `place` of an object in the facet, `layout` or `schematic`.
    Pose(&'static str, String),
    /// A fact the module states: its facet, if the operation says one, and its identity without `#`.
    Fact(Option<String>, String),
}

struct Wanted<'a, 'o> {
    scope: Scope<'a>,
    subject: Subject,
    fields: Vec<(&'o str, Option<String>)>,
}
/// `Err` if a patch holds a value that `op` sets, or a transform made the object that `op` rewrites.
pub(super) fn refuse(view: &ProjectView<'_>, op: &Operation) -> Result<(), Diagnostic> {
    let Some(design) = view.design else { return Ok(()) };
    if let Some(refusal) = made(view, design, op) {
        return Err(refusal);
    }
    // What is wrong with the path, the operation itself says best.
    let Some(wanted) = wanted(view, op) else {
        return Ok(());
    };
    let scope = wanted.scope;
    refusal(view, design, op, &scope, &held(view, design, op, wanted)).map_or(Ok(()), Err)
}

/// `Err` if a patch holds the position of the part `path`, which `op` rewrites to `at` because of what it says of the part.
pub(super) fn refuse_at(
    view: &ProjectView<'_>,
    op: &Operation,
    scope: &Scope<'_>,
    path: &str,
    at: String,
) -> Result<(), Diagnostic> {
    let Some(design) = view.design else { return Ok(()) };
    let wanted = Wanted {
        scope: *scope,
        subject: Subject::Pose("layout", canonical(path)),
        fields: vec![("at", Some(at))],
    };
    let own = about(view, scope, "layout", "place", path).is_empty();
    refusal(view, design, op, scope, &held_by(view, design, wanted, own)).map_or(Ok(()), Err)
}

/// `Err` if a patch holds an argument that `edits` change in the call of a fact, for the operations that name a fact by
/// its call and not by its fields.
pub(super) fn refuse_edits(
    view: &ProjectView<'_>,
    op: &Operation,
    edits: &TextEdits,
) -> Result<(), Diagnostic> {
    let in_component = match op {
        Operation::SetFact { in_component, .. }
        | Operation::SetLayout { in_component, .. }
        | Operation::SetTrackNode { in_component, .. }
        | Operation::AddTrackNode { in_component, .. }
        | Operation::SetTrackPath { in_component, .. }
        | Operation::SetWire { in_component, .. } => in_component,
        _ => return Ok(()),
    };
    let Some(design) = view.design else { return Ok(()) };
    let scope = view.module(in_component.as_deref())?;
    let Some(of) = instances(design, &scope).next() else {
        return Ok(());
    };
    for edit in &edits.files {
        let FileChange::Edit(changes) = &edit.change else {
            continue;
        };
        for (file, stmt) in view.statements(&scope) {
            if view.writable(file).ok().as_ref() != Some(&edit.path) {
                continue;
            }
            let Some(call) = view.call(file, stmt) else {
                continue;
            };
            let fields = changed(view, &call, changes);
            if fields.is_empty() {
                continue;
            }
            let program = view.program();
            let states = |f: &&Fact| {
                let at = f.loc.span(program);
                f.by.is_none()
                    && at.file == stmt.span.file
                    && stmt.span.start <= at.start
                    && at.end <= stmt.span.end
            };
            // Where one call states several facts and only some are patched, it still counts for the others.
            let facts: Vec<&Fact> = of.fragment.facts.iter().filter(states).collect();
            let per_fact = facts.iter().map(|fact| {
                let name = canonical(fact.identity.to_string().trim_start_matches('#'));
                let wanted = Wanted {
                    scope,
                    subject: Subject::Fact(Some(fact.facet.to_string()), name),
                    fields: fields.iter().map(|(n, v)| (*n, v.clone())).collect(),
                };
                refusal(view, design, op, &scope, &held(view, design, op, wanted))
            });
            let refusals: Option<Vec<Diagnostic>> = per_fact.collect();
            if let Some(first) = refusals.and_then(|r| r.into_iter().next()) {
                return Err(first);
            }
        }
    }
    Ok(())
}

/// `Err` if what `op` leaves behind is not what it says: a patch holds an argument of a fact it adds (an `override` can stand
/// there before the fact does), or `orphaned`, a patch has lost the fact that `op` removed.
pub(super) fn refuse_result(
    before: &ProjectView<'_>,
    op: &Operation,
    after: &ProjectView<'_>,
    orphaned: bool,
) -> Result<(), Diagnostic> {
    let (Some(old), Some(new)) = (before.design, after.design) else {
        return Ok(());
    };
    let scope = match op {
        Operation::AddTrack { in_component, .. }
        | Operation::SetFact { in_component, .. }
        | Operation::SetLayout { in_component, .. }
        | Operation::SetWire { in_component, .. }
        | Operation::SetLabel { in_component, .. } => after.module(in_component.as_deref())?,
        Operation::SetPlacement { instance, .. } | Operation::SetSymbolPlacement { instance, .. } => {
            after.split(instance)?.0
        }
        Operation::RemoveTrack { .. }
        | Operation::RemoveFact { .. }
        | Operation::RemoveLayout { .. }
        | Operation::RemoveWire { .. }
        | Operation::RemoveLabel { .. } => {
            let lost = if orphaned { removed(before, old, new) } else { None };
            return lost.map_or(Ok(()), |(target, by)| {
                let message = format!(
                    "{} in `{}` names `{target}` and would name nothing after `{}`",
                    kind(by.kind),
                    by.scope,
                    op.name(),
                );
                Err(Diagnostic::error(codes::PATCHED, by.statement, message)
                    .with_path(target)
                    .with_label(by.statement, "this patch stays")
                    .with_hint("remove the patch first"))
            });
        }
        _ => return Ok(()),
    };
    let Some(of) = instances(new, &scope).next() else {
        return Ok(());
    };
    let program = after.program();
    for (file, stmt) in after.statements(&scope) {
        let Some(call) = after.call(file, stmt) else {
            continue;
        };
        let stated_here = |f: &&Fact| {
            let at = f.loc.span(program);
            f.by.is_none()
                && !f.patched.is_empty()
                && at.file == stmt.span.file
                && stmt.span.start <= at.start
                && at.end <= stmt.span.end
        };
        for fact in of.fragment.facts.iter().filter(stated_here) {
            if has(old, &of.path.to_string(), fact) {
                continue;
            }
            let Some(patched) = fact.patched.iter().find(|p| call.arg(&p.name).is_some()) else {
                continue;
            };
            let Some(by) = stated(program, patched) else {
                continue;
            };
            let target = fact.identity.to_string();
            let message = format!(
                "`{}` of `{target}` would come from {} in `{}` and not from `{}`",
                patched.name,
                kind(by.kind),
                by.scope,
                op.name(),
            );
            // The spans are those of the text after the operation, which nobody has.
            let stands = before.slice(by.statement) == after.slice(by.statement);
            let at = if stands { by.statement } else { Span::DETACHED };
            return Err(Diagnostic::error(codes::PATCHED, at, message)
                .with_path(target)
                .with_hint("change or remove the patch first"));
        }
    }
    Ok(())
}

/// Whether a design states a fact at an instance.
fn has(design: &Design, at: &str, fact: &Fact) -> bool {
    let same = |f: &Fact| f.by.is_none() && f.facet == fact.facet && f.identity == fact.identity;
    let mut there = design.instances.iter().filter(|i| i.path.to_string() == at);
    there.any(|i| i.fragment.facts.iter().any(same))
}

/// A fact that `new` has no more and an `override` gives a value of, with the patch.
fn removed(view: &ProjectView<'_>, old: &Design, new: &Design) -> Option<(String, Stated)> {
    old.instances.iter().find_map(|i| {
        let at = i.path.to_string();
        let own = i.fragment.facts.iter().filter(|f| f.by.is_none());
        own.filter(|f| !f.patched.is_empty() && !has(new, &at, f))
            .find_map(|f| {
                let held = f.patched.iter().find(|p| p.kind == PatchKind::Override)?;
                Some((format!("{at}{}", f.identity), stated(view.program(), held)?))
            })
    })
}

/// The arguments of a call that edits give another value, with it; `None` where they leave it out. Empty where the
/// statement is not such a call any more.
fn changed<'a>(
    view: &ProjectView<'a>,
    call: &Call<'a>,
    edits: &[TextEdit],
) -> Vec<(&'a str, Option<String>)> {
    let (from, to) = (call.stmt.span.start, call.stmt.span.end);
    let inside: Vec<TextEdit> = edits
        .iter()
        // What is inserted at an end stands beside the statement.
        .filter(|e| from <= e.start && e.end <= to && !(e.start == e.end && (e.end == from || e.start == to)))
        .map(|e| TextEdit {
            start: e.start - from,
            end: e.end - from,
            insert: e.insert.clone(),
        })
        .collect();
    if inside.is_empty() {
        return Vec::new();
    }
    let Some(new) = apply(view.slice(call.stmt.span), &inside) else {
        return Vec::new();
    };
    let ast = zap_syntax::parse(FileId(0), &new).ast();
    let value = match ast.stmts.first().map(|s| &s.kind) {
        Some(StmtKind::Expr(e)) => e,
        Some(StmtKind::Let(l)) => &l.value,
        _ => return Vec::new(),
    };
    let ExprKind::Call { callee, args } = &value.kind else {
        return Vec::new();
    };
    let text = |span: Span| canonical(new.get(span.start as usize..span.end as usize).unwrap_or(""));
    if text(callee.span) != view.canonical(call.callee) {
        return Vec::new();
    }
    let values = call.parameters().map(|param| {
        let old = call.arg(param).map(|a| view.canonical(&a.value));
        let new = call.arg_of(args, param).map(|a| text(a.value.span));
        (param, old, new)
    });
    values
        .filter(|(_, old, new)| old != new)
        .map(|(param, _, new)| (param, new))
        .collect()
}

/// Why `op` is refused, if a patch holds something it sets.
fn refusal(
    view: &ProjectView<'_>,
    design: &Design,
    op: &Operation,
    scope: &Scope<'_>,
    held: &[Held<'_>],
) -> Option<Diagnostic> {
    let first = held.first()?;
    let names: Vec<String> = held.iter().map(|h| format!("`{}`", h.field)).collect();
    let message = format!(
        "{} of `{}` {} from {} in `{}`; `{}` would change nothing",
        names.join(", "),
        first.target,
        if held.len() == 1 { "comes" } else { "come" },
        kind(first.by.kind),
        first.by.scope,
        op.name(),
    );
    let mut out =
        Diagnostic::error(codes::PATCHED, first.by.statement, message).with_path(first.target.clone());
    for h in held {
        out = out.with_label(
            h.by.value.unwrap_or(h.by.statement),
            format!("this gives `{}`", h.field),
        );
    }
    // One fix for all: a pose is set as a whole.
    let edits = held.iter().filter(|h| view.is_writable(h.patched.by.file));
    let edits: Vec<_> = edits
        .filter_map(|h| Some((h.by.value?, h.wanted.clone()?)))
        .collect();
    if edits.len() == held.len() {
        let others = match first.by.kind {
            PatchKind::Override => "",
            _ => "; other instances may get it, too",
        };
        let label = format!(
            "change it in {} of `{}`{others}",
            kind(first.by.kind),
            first.by.scope
        );
        let fix = Fix::new(label);
        out = out.with_fix(
            edits
                .into_iter()
                .fold(fix, |fix, (at, text)| fix.with_edit(at, text)),
        );
    }
    let fields: Option<Vec<String>> = held
        .iter()
        .map(|h| Some(format!("{}: {}", h.field, h.wanted.as_ref()?)))
        .collect();
    if let Some(fields) = fields
        && held.iter().all(|h| yields(view, design, scope, h.patched))
    {
        out = out.with_fix(add_override(view, scope, &first.target, &fields.join(", ")));
    }
    Some(out)
}

/// What an operation sets, with the values as text.
fn wanted<'a, 'o>(view: &ProjectView<'a>, op: &'o Operation) -> Option<Wanted<'a, 'o>> {
    let inside = |path: &ObjectPath| {
        let (scope, rest) = view.split(path).ok()?;
        Some((scope, canonical(&rest.join("."))))
    };
    let set = |text: &str| Some(text.to_owned());
    let (scope, subject, fields) = match op {
        Operation::SetArgument {
            instance,
            param: field,
            value_text,
        }
        | Operation::SetField {
            instance,
            field,
            value_text,
        }
        | Operation::AddOverride {
            path: instance,
            field,
            value_text,
        } => {
            let (scope, path) = inside(instance)?;
            (
                scope,
                Subject::Object(path),
                vec![(field.as_str(), set(value_text))],
            )
        }
        Operation::SetPlacement {
            instance,
            x_nm,
            y_nm,
            rot_udeg,
            side,
            locked,
        }
        | Operation::OverridePlacement {
            path: instance,
            x_nm,
            y_nm,
            rot_udeg,
            side,
            locked,
        } => {
            let side = match side {
                Side::Top => "top",
                Side::Bottom => "bottom",
            };
            let fields = vec![
                ("at", Some(point((*x_nm, *y_nm)))),
                ("rot", Some(degrees(*rot_udeg))),
                ("side", set(side)),
                ("locked", Some(locked.to_string())),
            ];
            let (scope, path) = inside(instance)?;
            (scope, Subject::Pose("layout", path), fields)
        }
        Operation::SetSymbolPlacement {
            instance,
            x_nm,
            y_nm,
            rot_udeg,
            mirror,
        } => {
            let fields = vec![
                ("at", Some(point((*x_nm, *y_nm)))),
                ("rot", rot_udeg.map(degrees)),
                ("mirror", Some(mirror.to_string())),
            ];
            let (scope, path) = inside(instance)?;
            (scope, Subject::Pose("schematic", path), fields)
        }
        Operation::SetLabel {
            in_component,
            target,
            style,
        } => {
            let scope = view.module(in_component.as_deref()).ok()?;
            let subject = Subject::Fact(set("schematic"), format!("label@{}", canonical(target)));
            (scope, subject, vec![("style", set(style))])
        }
        Operation::SetFactArgument {
            in_component,
            fact,
            param,
            value_text,
        } => {
            let scope = view.module(in_component.as_deref()).ok()?;
            let fact = fact.trim().trim_start_matches('#');
            let subject = match fact.split_once("::") {
                Some((facet, name)) => Subject::Fact(set(facet), canonical(name)),
                None => Subject::Fact(None, canonical(fact)),
            };
            (scope, subject, vec![(param.as_str(), value_text.clone())])
        }
        _ => return None,
    };
    Some(Wanted {
        scope,
        subject,
        fields,
    })
}

/// The instances of a module.
fn instances<'a>(design: &'a Design, scope: &Scope<'_>) -> impl Iterator<Item = &'a Instance> {
    let def = scope.def;
    design.instances.iter().filter(move |i| i.fragment.module == def)
}

/// The object `path` of the module in one of its instances.
fn below<'a>(design: &'a Design, of: &Instance, path: &str) -> Option<&'a Instance> {
    let wanted = canonical(path);
    design.instances.iter().find(|i| {
        let rest = i.path.below(&of.path).filter(|p| !p.is_root());
        rest.is_some_and(|p| p.to_string() == wanted)
    })
}

/// Whether an operation writes an `override` because no statement of its own could change.
fn overrides<'a>(view: &ProjectView<'a>, op: &Operation, scope: &Scope<'a>, subject: &Subject) -> bool {
    match (op, subject) {
        (Operation::AddOverride { .. } | Operation::OverridePlacement { .. }, _) => true,
        // An element of a collection has none; what lies inside an instance is refused.
        (_, Subject::Object(path)) => path.contains('[') && !path.contains('.'),
        (Operation::SetPlacement { .. }, Subject::Pose(_, path)) => {
            !path.contains('.') && about(view, scope, "layout", "place", path).is_empty()
        }
        (Operation::SetFactArgument { fact, .. }, _) => {
            super::facts::stated(view, scope, fact).is_ok_and(|s| !s.alone)
        }
        _ => false,
    }
}

fn held<'a, 'v>(
    view: &ProjectView<'v>,
    design: &'a Design,
    op: &Operation,
    wanted: Wanted<'v, '_>,
) -> Vec<Held<'a>> {
    let own = overrides(view, op, &wanted.scope, &wanted.subject);
    held_by(view, design, wanted, own)
}

/// The values wanted that a patch holds, in every instance of the module: where only some have the patch, the statement of
/// the module still counts for the others. `own`: the operation writes an `override`, see [`overrides`].
fn held_by<'a, 'v>(
    view: &ProjectView<'v>,
    design: &'a Design,
    wanted: Wanted<'v, '_>,
    own: bool,
) -> Vec<Held<'a>> {
    let Wanted {
        scope,
        subject,
        fields,
    } = wanted;
    let find = |of: &'a Instance, field: &str| -> Option<(String, &'a Patched)> {
        let (holder, fact) = match &subject {
            Subject::Object(path) => {
                let at = below(design, of, path)?;
                return Some((path.clone(), design.patched(&at.path, field)?));
            }
            Subject::Pose(facet, path) => pose_of(design, below(design, of, path)?, facet)?,
            Subject::Fact(facet, name) => {
                let is = |f: &&Fact| {
                    f.by.is_none()
                        && facet.as_ref().is_none_or(|w| *f.facet == **w)
                        && canonical(f.identity.to_string().trim_start_matches('#')) == *name
                };
                (of, of.fragment.facts.iter().find(is)?)
            }
        };
        let patched = design.patched_fact(&holder.path, &fact.facet, &fact.identity, field)?;
        Some((fact_path(of, holder, fact)?, patched))
    };
    // Where not every instance of the module has the object, those that have it count.
    let there = |of: &&Instance| match &subject {
        Subject::Object(path) | Subject::Pose(_, path) => below(design, of, path).is_some(),
        Subject::Fact(..) => true,
    };
    let held = fields.into_iter().filter_map(|(field, wanted)| {
        let mut found = instances(design, &scope).filter(there).map(|of| find(of, field));
        let (target, patched) = found.next()??;
        if !found.all(|other| other.is_some_and(|(_, p)| p == patched)) {
            return None;
        }
        let by = stated(view.program(), patched)?;
        if own && (yields(view, design, &scope, patched) || names(view, &by, &target)) {
            return None;
        }
        Some(Held {
            target,
            field: field.to_owned(),
            wanted,
            patched,
            by,
        })
    });
    held.collect()
}

/// A fact as an `override` in the module of `of` names it, with the facet where another one has the same name.
fn fact_path(of: &Instance, holder: &Instance, fact: &Fact) -> Option<String> {
    let inside = holder.path.below(&of.path)?;
    let same = |f: &&Fact| f.by.is_none() && f.identity == fact.identity;
    if holder.fragment.facts.iter().filter(same).count() < 2 {
        return Some(format!("{inside}{}", fact.identity));
    }
    let name = fact.identity.to_string();
    Some(format!(
        "{inside}#{}::{}",
        fact.facet,
        name.trim_start_matches('#')
    ))
}

/// Whether a patch is the `override` of exactly this target, whose entries an operation sets in place.
fn names(view: &ProjectView<'_>, by: &Stated, target: &str) -> bool {
    let text = canonical(view.slice(by.statement));
    let rest = text
        .strip_prefix("override ")
        .and_then(|t| t.strip_prefix(target));
    by.kind == PatchKind::Override && rest.is_some_and(|r| r.trim_start().starts_with('{'))
}

/// The `place` of a facet that gives an instance its position, with the instance that states it.
fn pose_of<'a>(design: &'a Design, at: &Instance, facet: &str) -> Option<(&'a Instance, &'a Fact)> {
    design.instances.iter().rev().find_map(|i| {
        let subject = at.path.below(&i.path).filter(|p| !p.is_root())?.to_string();
        let states = |f: &&Fact| match &f.identity {
            Identity::Site(site) => {
                *site.function == *"place" && site.subject.as_ref().is_some_and(|s| s.to_string() == subject)
            }
            // The name of the `let` hides the function.
            Identity::Named(_) => {
                let of = match f.value.field("subject").map(Value::plain) {
                    Some(Value::Instance(child)) => i
                        .fragment
                        .children
                        .get(*child as usize)
                        .map(|c| c.path.to_string()),
                    Some(Value::Object(path)) => Some(path.to_string()),
                    _ => None,
                };
                of.is_some_and(|of| of == subject) && f.value.field("at").is_some()
            }
        };
        let mut facts = i
            .fragment
            .facts
            .iter()
            .filter(|f| f.by.is_none() && *f.facet == *facet);
        Some((i, facts.find(states)?))
    })
}

/// The refusal of an operation that rewrites what a transform made. Its pose is a statement of a layout, not of the
/// transform.
fn made(view: &ProjectView<'_>, design: &Design, op: &Operation) -> Option<Diagnostic> {
    let (object, setting) = match op {
        Operation::RemoveInstance { instance } => (instance, Some("fitted: false".to_owned())),
        Operation::RenameDeclaration { path, .. } => (path, None),
        Operation::SetArgument {
            instance,
            param: field,
            value_text,
        }
        | Operation::SetField {
            instance,
            field,
            value_text,
        } => (instance, Some(format!("{field}: {value_text}"))),
        _ => return None,
    };
    let (scope, rest) = view.split(object).ok()?;
    let path = rest.join(".");
    let object = instances(design, &scope).find_map(|of| below(design, of, &path))?;
    let by = statement(view.program(), design.made(&object.path)?)?;
    let message = format!(
        "a transform in `{}` makes `{path}`; `{}` finds no statement to change",
        by.scope,
        op.name(),
    );
    let out = Diagnostic::error(codes::READ_ONLY, by.statement, message)
        .with_path(path.clone())
        .with_label(by.statement, "made here")
        .with_hint("change the transform, or write an `override` at the path");
    Some(match setting {
        Some(setting) => out.with_fix(add_override(view, &scope, &path, &setting)),
        None => out,
    })
}

/// Adds `override <target> { .. }` as the last statement of the module.
fn add_override(view: &ProjectView<'_>, scope: &Scope<'_>, target: &str, settings: &str) -> Fix {
    let text = format!("override {target} {{ {settings} }}");
    let fix = Fix::new(format!("add `{text}`"));
    let (ModuleBody::Block(_), Some(last)) = (&scope.module.body, scope.module.body.stmts().last()) else {
        return fix;
    };
    let source = view.text(scope.file);
    let before = source.get(..last.span.start as usize).unwrap_or("");
    let line = before.rsplit('\n').next().unwrap_or("");
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    // After a comment that stands behind the statement.
    let rest = source.get(last.span.end as usize..).unwrap_or("");
    let rest = rest.split('\n').next().unwrap_or("");
    let behind = if rest.trim_start().starts_with("//") {
        rest.len()
    } else {
        0
    };
    let at = last.span.end + u32::try_from(behind).unwrap_or(0);
    let end = Span {
        start: at,
        end: at,
        ..last.span
    };
    fix.with_edit(end, format!("\n{indent}{text}"))
}

/// Whether an `override` in the module wins over the patch.
fn yields(view: &ProjectView<'_>, design: &Design, scope: &Scope<'_>, patched: &Patched) -> bool {
    let program = view.program();
    match patched.kind {
        PatchKind::Default | PatchKind::Preset => true,
        // Transforms run after every override.
        PatchKind::Transform => false,
        PatchKind::Override => {
            let stands = |of: &Instance| {
                let def = program.def(of.fragment.module);
                (def.file, def.stmt) == (patched.patch.file, patched.patch.stmt as usize)
            };
            // Stated further in, by an instance below this module.
            instances(design, scope).next().is_some_and(|of| {
                let mut inside = design
                    .instances
                    .iter()
                    .filter(|i| i.path != of.path && i.path.below(&of.path).is_some());
                inside.any(stands)
            })
        }
    }
}

fn kind(kind: PatchKind) -> &'static str {
    match kind {
        PatchKind::Default => "the `default`",
        PatchKind::Override => "the `override`",
        PatchKind::Transform => "the `transform`",
        PatchKind::Preset => "the derived module",
    }
}
