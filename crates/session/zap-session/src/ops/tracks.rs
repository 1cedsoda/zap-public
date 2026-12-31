//! Tracks: chains of items with ids (docs/07-layout.typ, "Storing tracks"). What an operation changes it finds by
//! those ids; new items get one that the track never had.

use std::collections::BTreeSet;

use zap_base::diag::{Diagnostic, Span};
use zap_lang::Facet;
use zap_protocol::op::PathItem;
use zap_syntax::ast::{Arg, Expr, ExprKind};

use super::circuit::refuse_taken;
use super::draft::Draft;
use super::facts::{mm, point};
use super::names::remove_name;
use super::view::{Call, ProjectView, Scope, error, expr_text, name_text, string, unknown};
use super::visit;
use crate::ops::codes;

pub(super) struct NewTrack<'o> {
    pub name: &'o str,
    pub ends: (&'o str, &'o str),
    pub vertices: &'o [(i64, i64)],
    /// The vertices that are vias, by position in `vertices`.
    pub vias: &'o [usize],
    pub width: Option<i64>,
    pub layer: Option<&'o str>,
}

pub(super) fn add<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    new: &NewTrack<'_>,
) -> Result<(), Diagnostic> {
    name_text(new.name)?;
    refuse_taken(scope, new.name)?;
    let mut line = format!(
        "let {} = track([{}, {}]",
        new.name,
        expr_text(new.ends.0)?,
        expr_text(new.ends.1)?
    );
    if let Some(width) = new.width {
        line.push_str(&format!(", width: {}", mm(width)));
    }
    if let Some(layer) = new.layer {
        line.push_str(&format!(", on: {}", expr_text(layer)?));
    }
    let item = |(i, at): (usize, &(i64, i64))| {
        let (kind, id) = if new.vias.contains(&i) {
            ("via", 'v')
        } else {
            ("node", 'n')
        };
        format!("{kind}(id: \"{id}{}\", at: {})", i + 1, point(*at))
    };
    let items: Vec<String> = new.vertices.iter().enumerate().map(item).collect();
    if !items.is_empty() {
        line.push_str(&format!(", path: [{}]", items.join(", ")));
    }
    line.push(')');
    draft.add_fact(scope, Facet::Layout, "track", &line)
}

fn no_track(track: &str) -> Diagnostic {
    unknown(track, "track")
}

/// The track a module binds to a name.
fn find<'a>(view: &ProjectView<'a>, scope: &Scope<'a>, track: &str) -> Result<Call<'a>, Diagnostic> {
    let calls = view.calls(scope, "layout", "track").into_iter();
    let mut named = calls.filter(|c| c.name.is_some_and(|n| n.name == track));
    named.next().ok_or_else(|| no_track(track))
}

/// The items of the path as written.
fn items<'a>(call: &Call<'a>, track: &str) -> Result<&'a [Expr], Diagnostic> {
    match call.arg("path").map(|a| &a.value.kind) {
        None => Ok(&[]),
        Some(ExprKind::List(items)) => Ok(items),
        Some(_) => {
            let message = format!("the path of `{track}` is computed; change what computes it");
            Err(error(codes::READ_ONLY, message).with_path(track.to_owned()))
        }
    }
}

fn arguments(item: &Expr) -> &[Arg] {
    match &item.kind {
        ExprKind::Call { args, .. } => args,
        _ => &[],
    }
}

fn argument<'a>(item: &'a Expr, name: &str) -> Option<&'a Arg> {
    arguments(item)
        .iter()
        .find(|a| a.name.as_ref().is_some_and(|n| n.name == name))
}

/// The `id` of an item: given by name, or first.
fn id_of(item: &Expr) -> Option<String> {
    let args = arguments(item);
    let arg = argument(item, "id").or_else(|| args.first().filter(|a| a.name.is_none()))?;
    match &arg.value.kind {
        ExprKind::String(parts) => match parts.as_slice() {
            [zap_syntax::ast::StringPart::Text(text)] => Some(text.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// The item with an id, in a guided span too.
fn item<'a>(items: &'a [Expr], id: &str) -> Option<&'a Expr> {
    items.iter().find_map(|e| {
        if id_of(e).as_deref() == Some(id) {
            return Some(e);
        }
        match arguments(e).first().map(|a| &a.value.kind) {
            Some(ExprKind::List(inner)) => item(inner, id),
            _ => None,
        }
    })
}

/// Sets the position of an item. One that hangs on something (`rel(anchor, by)`) keeps it and gets a new offset.
pub(super) fn set_node<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    track: &str,
    node: &str,
    at: (i64, i64),
) -> Result<(), Diagnostic> {
    let call = find(draft.view, scope, track)?;
    let item = item(items(&call, track)?, node).ok_or_else(|| no_track(&format!("{track}.{node}")))?;
    set_position(draft, &call, item, at);
    Ok(())
}

fn set_position<'a>(draft: &mut Draft<'_, 'a>, call: &Call<'a>, item: &'a Expr, at: (i64, i64)) {
    let Some(old) = argument(item, "at") else {
        let after = argument(item, "id")
            .or(arguments(item).first())
            .map_or(item.span.end - 1, |a| a.span.end);
        draft.insert(call.file, after, format!(", at: {}", point(at)));
        return;
    };
    let offset = match &old.value.kind {
        ExprKind::Call { callee, args } if callee.as_name().is_some_and(|n| n.name == "rel") => args.get(1),
        _ => None,
    };
    draft.replace(
        call.file,
        offset.map_or(old.value.span, |o| o.value.span),
        &point(at),
    );
}

pub(super) fn add_node<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    track: &str,
    after: &str,
    node: &str,
    at: (i64, i64),
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let call = find(view, scope, track)?;
    let all = items(&call, track)?;
    if item(all, node).is_some() {
        let message = format!("track `{track}` already has an item `{node}`");
        return Err(error(codes::NAME_TAKEN, message));
    }
    name_text(node)?;
    let text = format!("node(id: \"{node}\", at: {})", point(at));
    if let Some(found) = all.iter().find(|e| id_of(e).as_deref() == Some(after)) {
        draft.insert(call.file, found.span.end, format!(", {text}"));
        return Ok(());
    }
    // `after` is the end the track starts at.
    let starts = match call.first().map(|a| &a.value.kind) {
        Some(ExprKind::List(ends)) => ends
            .first()
            .is_some_and(|e| view.canonical(e) == super::view::canonical(after)),
        _ => false,
    };
    if !starts {
        return Err(no_track(&format!("{track}.{after}")));
    }
    match all.first() {
        Some(first) => draft.insert(call.file, first.span.start, format!("{text}, ")),
        None => draft.set_arguments(&call, &[("path", Some(format!("[{text}]")))]),
    }
    Ok(())
}

pub(super) fn remove<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    track: &str,
) -> Result<(), Diagnostic> {
    let call = find(draft.view, scope, track)?;
    let name = call.name.ok_or_else(|| no_track(track))?;
    remove_name(draft, scope, call.file, call.stmt, name.span);
    Ok(())
}

/// Replaces the items strictly between two ids, or an end of the track. An item given with the id of one that stands in the
/// stretch is that one: what the operation does not say about it stays as written.
pub(super) fn set_path<'a>(
    draft: &mut Draft<'_, 'a>,
    scope: &Scope<'a>,
    track: &str,
    (after, before): (Option<&str>, Option<&str>),
    new: &[PathItem],
) -> Result<(), Diagnostic> {
    let view = draft.view;
    let call = find(view, scope, track)?;
    let all = items(&call, track)?;
    let place = |id: &str| -> Result<usize, Diagnostic> {
        let at = all.iter().position(|e| id_of(e).as_deref() == Some(id));
        at.ok_or_else(|| no_track(&format!("{track}.{id}")))
    };
    let from = after.map(place).transpose()?.map_or(0, |i| i + 1);
    let to = before.map(place).transpose()?.unwrap_or(all.len());
    if from > to {
        let message = format!(
            "`{}` does not stand before `{}` in `{track}`",
            after.unwrap_or(""),
            before.unwrap_or("")
        );
        return Err(error(codes::INVALID_VALUE, message));
    }
    let stretch = all.get(from..to).unwrap_or(&[]);
    let outside: BTreeSet<String> = ids(&all[..from]).chain(ids(&all[to..])).collect();
    let mut writer = Writer {
        view,
        track,
        stretch,
        used: outside,
        next: first_free(view, scope, track, all),
    };
    let mut texts = Vec::with_capacity(new.len());
    for item in new {
        texts.push(writer.text(item)?);
    }
    let text = texts.join(", ");
    match (stretch.first(), stretch.last()) {
        (Some(first), Some(last)) if !texts.is_empty() => {
            let span = Span::new(first.span.file, first.span.start, last.span.end);
            draft.replace(call.file, span, &text);
        }
        (Some(_), Some(_)) if stretch.len() == all.len() => draft.set_arguments(&call, &[("path", None)]),
        (Some(_), Some(_)) => {
            let spans: Vec<Span> = all.iter().map(|e| e.span).collect();
            draft.remove_elements(call.file, &spans, |i| (from..to).contains(&i));
        }
        _ if texts.is_empty() => {}
        _ => match (from.checked_sub(1).and_then(|i| all.get(i)), all.get(to)) {
            (Some(before), _) => draft.insert(call.file, before.span.end, format!(", {text}")),
            (None, Some(next)) => draft.insert(call.file, next.span.start, format!("{text}, ")),
            (None, None) => draft.set_arguments(&call, &[("path", Some(format!("[{text}]")))]),
        },
    }
    Ok(())
}

fn ids(items: &[Expr]) -> impl Iterator<Item = String> + '_ {
    items.iter().flat_map(|e| {
        let inner: Vec<String> = match arguments(e).first().map(|a| &a.value.kind) {
            Some(ExprKind::List(inner)) => ids(inner).collect(),
            _ => Vec::new(),
        };
        id_of(e).into_iter().chain(inner)
    })
}

/// The number behind every `n<k>` of the track, also of one that only a statement still names: that statement must not
/// come to mean a new item.
fn first_free<'a>(view: &ProjectView<'a>, scope: &Scope<'a>, track: &str, all: &[Expr]) -> u64 {
    let mut taken: Vec<String> = ids(all).collect();
    for (_, stmt) in view.statements(scope) {
        visit::exprs(stmt, &mut |e| {
            if let ExprKind::Member { base, member } = &e.kind
                && base.as_name().is_some_and(|n| n.name == track)
            {
                taken.push(member.name.clone());
            }
        });
    }
    let numbers = taken
        .iter()
        .filter_map(|id| id.strip_prefix('n')?.parse::<u64>().ok());
    numbers.max().unwrap_or(0) + 1
}

/// Writes new items with their ids.
struct Writer<'w, 'a> {
    view: &'w ProjectView<'a>,
    track: &'w str,
    stretch: &'a [Expr],
    used: BTreeSet<String>,
    next: u64,
}

impl Writer<'_, '_> {
    fn id(&mut self, wanted: Option<&str>) -> Result<String, Diagnostic> {
        let id = match wanted {
            Some(id) => {
                name_text(id)?;
                id.to_owned()
            }
            None => {
                let id = format!("n{}", self.next);
                self.next += 1;
                id
            }
        };
        if !self.used.insert(id.clone()) {
            let message = format!("track `{}` would have two items `{id}`", self.track);
            return Err(error(codes::NAME_TAKEN, message));
        }
        Ok(id)
    }

    /// An item of the stretch with other arguments; the others stay.
    fn kept(&self, id: Option<&str>, kind: &str, changes: &[(&str, Option<String>)]) -> Option<String> {
        let old = item(self.stretch, id?)?;
        let ExprKind::Call { callee, args } = &old.kind else {
            return None;
        };
        if self.view.canonical(callee) != kind {
            return None;
        }
        let mut parts: Vec<String> = Vec::new();
        for arg in args {
            let name = arg.name.as_ref().map(|n| n.name.as_str());
            let change = changes.iter().find(|(n, v)| Some(*n) == name && v.is_some());
            parts.push(match change {
                Some((name, Some(value))) => format!("{name}: {value}"),
                _ => self.view.canonical_arg(arg),
            });
        }
        for (name, value) in changes {
            let there = args
                .iter()
                .any(|a| a.name.as_ref().is_some_and(|n| n.name == *name));
            if let (false, Some(value)) = (there, value) {
                parts.push(format!("{name}: {value}"));
            }
        }
        Some(format!("{kind}({})", parts.join(", ")))
    }

    fn positioned(
        &mut self,
        kind: &str,
        id: Option<&str>,
        changes: Vec<(&str, Option<String>)>,
    ) -> Result<String, Diagnostic> {
        let kept = self.kept(id, kind, &changes);
        let id = self.id(id)?;
        if let Some(kept) = kept {
            return Ok(kept);
        }
        let mut out = format!("{kind}(id: {}", string(&id)?);
        for (name, value) in changes {
            if let Some(value) = value {
                out.push_str(&format!(", {name}: {value}"));
            }
        }
        out.push(')');
        Ok(out)
    }

    fn text(&mut self, new: &PathItem) -> Result<String, Diagnostic> {
        match new {
            PathItem::Node { id, at_nm, width_nm } => {
                let changes = vec![("at", at_nm.map(point)), ("width", width_nm.map(mm))];
                self.positioned("node", id.as_deref(), changes)
            }
            PathItem::Via {
                id,
                at_nm,
                span,
                kind,
                size_nm,
            } => {
                let span = match span {
                    Some((from, to)) => Some(format!("({}, {})", expr_text(from)?, expr_text(to)?)),
                    None => None,
                };
                let kind = kind.as_deref().map(expr_text).transpose()?;
                let changes = vec![
                    ("at", at_nm.map(point)),
                    ("span", span),
                    ("kind", kind),
                    ("drill", size_nm.map(|(_, drill)| mm(drill))),
                    ("diameter", size_nm.map(|(diameter, _)| mm(diameter))),
                ];
                self.positioned("via", id.as_deref(), changes)
            }
            PathItem::Manual => Ok("manual".to_owned()),
            PathItem::Junction { id, at_nm } => {
                self.positioned("junction", id.as_deref(), vec![("at", at_nm.map(point))])
            }
            PathItem::Auto { layer, width_nm } => {
                let mut parts = Vec::new();
                if let Some(layer) = layer {
                    parts.push(format!("layer: {}", expr_text(layer)?));
                }
                parts.extend(width_nm.map(|w| format!("width: {}", mm(w))));
                Ok(format!("auto({})", parts.join(", ")))
            }
            PathItem::Guided { through } => {
                let inner = through
                    .iter()
                    .map(|i| self.text(i))
                    .collect::<Result<Vec<_>, _>>()?;
                Ok(format!("guided([{}])", inner.join(", ")))
            }
        }
    }
}
