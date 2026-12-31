//! "Swap": two members of a swap group trade their nets. The source says it the way it said the connections before: the
//! port block of the instance trades two values, and what names one member names the other. That is all of the
//! back-annotation; no list of swaps lies beside the design.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_lang::{FileIx, Ty};
use zap_model::{Path, Segment};
use zap_protocol::op::ObjectPath;
use zap_syntax::ast::{BinaryOp, EntryKind, Expr, ExprKind, Record, StmtKind};

use super::circuit::find;
use super::draft::Draft;
use super::facts::own_instance;
use super::view::{ProjectView, Scope, base_name, canonical_path, error, unknown};
use super::visit;
use crate::ops::codes;

/// The members to swap, as the module around their part names them.
struct Pair {
    /// `amp`
    part: String,
    /// `ch[0]` and `ch[1]`
    members: [String; 2],
    /// Where both are elements of one collection of the part: its name, their places and its length.
    collection: Option<(String, [usize; 2], usize)>,
}

impl Pair {
    /// The other member for one of them, with what follows it: `ch[1].in_p` for `ch[0].in_p`.
    fn other(&self, text: &str) -> Option<String> {
        (0..2).find_map(|k| {
            let rest = text.strip_prefix(self.members[k].as_str())?;
            (rest.is_empty() || rest.starts_with('.')).then(|| format!("{}{rest}", self.members[1 - k]))
        })
    }

    /// What follows the collection in `text`.
    fn after_collection<'t>(&self, text: &'t str) -> Option<&'t str> {
        let (name, ..) = self.collection.as_ref()?;
        let rest = text.strip_prefix(name.as_str())?;
        (rest.is_empty() || rest.starts_with('.')).then_some(rest)
    }

    /// The elements of the collection in the order after the swap.
    fn order(&self) -> Vec<usize> {
        let Some((_, [a, b], len)) = self.collection else {
            return Vec::new();
        };
        let mut order: Vec<usize> = (0..len).collect();
        order.swap(a, b);
        order
    }

    fn list(&self, element: impl Fn(usize) -> String) -> String {
        let elements: Vec<String> = self.order().into_iter().map(element).collect();
        format!("[{}]", elements.join(", "))
    }
}

pub(super) fn swap(draft: &mut Draft<'_, '_>, path: &ObjectPath, a: &str, b: &str) -> Result<(), Diagnostic> {
    let view = draft.view;
    let (scope, name) = own_instance(view, path)?;
    let members = [canonical_path(a)?, canonical_path(b)?];
    let parts = parts(view, &scope, &name);
    let part = parts.first().ok_or_else(|| unknown(path, "instance"))?;
    let groups = &view.build.elaborated().swaps;
    let is_stated = groups.iter().any(|g| {
        let has = |name: &String| g.members.iter().any(|m| m.name.to_string() == *name);
        g.part == *part && members[0] != members[1] && members.iter().all(has)
    });
    if !is_stated {
        let message = format!(
            "`{name}` does not say that `{}` and `{}` can take each other's place: state it with `swappable(..)`",
            members[0], members[1]
        );
        return Err(error(codes::NOT_SWAPPABLE, message).with_path(path.to_string()));
    }
    let pair = Pair {
        collection: collection(view, part, &members),
        part: name.clone(),
        members,
    };
    let mut edits: BTreeMap<(FileIx, u32), (Span, String)> = BTreeMap::new();
    // The elements of a collection of parts share their block.
    if base_name(&name) == name
        && let Some(instance) = find(view, &scope, &name)
        && let StmtKind::Let(l) = &instance.stmt.kind
        && let ExprKind::With { record, .. } = &l.value.kind
    {
        for (span, text) in in_block(view, instance.file, record, &pair) {
            edits.insert((instance.file, span.start), (span, text));
        }
    }
    for (file, stmt) in view.statements(&scope) {
        if view.slice(stmt.span).starts_with("swappable(") {
            continue;
        }
        let mut done: Vec<Span> = Vec::new();
        visit::exprs(stmt, &mut |e| {
            let is_done = |s: &Span| s.start <= e.span.start && e.span.end <= s.end;
            if done.iter().any(is_done) {
                return;
            }
            if let Some(text) = reference(view, file, e, &pair, &mut done) {
                done.push(e.span);
                edits.entry((file, e.span.start)).or_insert((e.span, text));
            }
        });
    }
    if edits.is_empty() {
        return Err(refused(&pair).with_path(path.to_string()));
    }
    for ((file, _), (span, text)) in edits {
        draft.replace(file, span, &text);
    }
    Ok(())
}

/// `Err` unless exactly the pins of the two members have each other's nets after the swap.
pub(super) fn refuse_result(
    before: &ProjectView<'_>,
    after: &ProjectView<'_>,
    path: &ObjectPath,
    [a, b]: [&str; 2],
) -> Result<(), Diagnostic> {
    let (scope, name) = own_instance(before, path)?;
    let members = [canonical_path(a)?, canonical_path(b)?];
    let [Some(a), Some(b)] = [Path::parse(&members[0]), Path::parse(&members[1])] else {
        return Err(unknown(path, "port"));
    };
    let parts = parts(before, &scope, &name);
    let swapped = |pin: &Path| -> Path {
        let of = parts.iter().find_map(|part| {
            let (a, b) = (part.join(&a), part.join(&b));
            let to_b = pin.below(&a).map(|rest| b.join(&rest));
            to_b.or_else(|| Some(a.join(&pin.below(&b)?)))
        });
        of.unwrap_or_else(|| pin.clone())
    };
    let nets = |view: &ProjectView<'_>, name: &dyn Fn(&Path) -> Path| -> BTreeSet<BTreeSet<Path>> {
        let nets = view.build.elaborated().nets.iter();
        nets.map(|n| n.pins.iter().map(name).collect()).collect()
    };
    if nets(before, &swapped) == nets(after, &Path::clone) {
        return Ok(());
    }
    let pair = Pair {
        part: name,
        members,
        collection: None,
    };
    Err(refused(&pair).with_path(path.to_string()))
}

fn refused(pair: &Pair) -> Diagnostic {
    let [a, b] = &pair.members;
    let message = format!(
        "the source does not connect `{a}` and `{b}` of `{}` one by one",
        pair.part
    );
    let hint = format!("name each in the port block: `{a}: .., {b}: ..`");
    error(codes::NOT_SWAPPABLE, message).with_hint(hint)
}

/// The instances `name` of the module, one in each instance of it.
fn parts(view: &ProjectView<'_>, scope: &Scope<'_>, name: &str) -> Vec<Path> {
    let instances = view.design.iter().flat_map(|d| &d.instances);
    let around = instances.filter(|i| {
        i.fragment.module == scope.def && i.fragment.children.iter().any(|c| c.path.to_string() == name)
    });
    around
        .filter_map(|i| {
            let path = i.path.to_string();
            let whole = if path.is_empty() {
                name.to_owned()
            } else {
                format!("{path}.{name}")
            };
            Path::parse(&whole)
        })
        .collect()
}

fn collection(
    view: &ProjectView<'_>,
    part: &Path,
    members: &[String; 2],
) -> Option<(String, [usize; 2], usize)> {
    let element = |text: &String| {
        let path = Path::parse(text)?;
        let Some(Segment::Index(i)) = path.last() else {
            return None;
        };
        Some((path.parent()?, *i as usize))
    };
    let (a, b) = (element(&members[0])?, element(&members[1])?);
    if a.0 != b.0 {
        return None;
    }
    let part = part.to_string();
    let part = view
        .design?
        .instances
        .iter()
        .find(|i| i.path.to_string() == part)?;
    let points = part
        .fragment
        .points
        .iter()
        .filter_map(|p| Path::parse(&p.path.to_string()));
    let places = points.filter_map(|p| match p.below(&a.0)?.segments().first() {
        Some(Segment::Index(i)) => Some(*i as usize),
        _ => None,
    });
    let len = places.max()? + 1;
    (a.1 < len && b.1 < len).then(|| (a.0.to_string(), [a.1, b.1], len))
}

/// What stands for a reference to one of the members, or to the collection of them, after the swap.
fn reference(
    view: &ProjectView<'_>,
    file: FileIx,
    e: &Expr,
    pair: &Pair,
    done: &mut Vec<Span>,
) -> Option<String> {
    if !matches!(e.kind, ExprKind::Member { .. } | ExprKind::Index { .. }) {
        return None;
    }
    let text = view.canonical(e);
    let below = text.strip_prefix(pair.part.as_str())?.strip_prefix('.')?;
    if let Some(other) = pair.other(below) {
        return Some(format!("{}.{other}", pair.part));
    }
    let rest = pair.after_collection(below)?;
    if rest.contains('[') {
        return None;
    }
    if !matches!(view.ty(file, e), Some(Ty::List(_))) {
        // `amp.ch.len` is the same for any order.
        done.push(e.span);
        return None;
    }
    let (name, ..) = pair.collection.as_ref()?;
    Some(pair.list(|i| format!("{}.{name}[{i}]{rest}", pair.part)))
}

/// The edits of the port block of the instance itself.
fn in_block(view: &ProjectView<'_>, file: FileIx, record: &Record, pair: &Pair) -> Vec<(Span, String)> {
    let itself = format!("{}.", pair.part);
    let keys: Vec<(String, Span, Option<&Expr>)> = record
        .entries
        .iter()
        .filter_map(|entry| match &entry.kind {
            EntryKind::Named { name, value } => Some((name.name.clone(), name.span, Some(value))),
            EntryKind::Keyed { key, value } => Some((view.canonical(key), key.span, Some(value))),
            EntryKind::Value(e) => Some((view.canonical(e), e.span, None)),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    for (key, span, value) in &keys {
        if let Some(other) = pair.other(key) {
            let counterpart = keys.iter().find(|(k, ..)| *k == other).and_then(|(_, _, v)| *v);
            let is_plain = |e: &Expr| !view.canonical(e).contains(&itself);
            match (value, counterpart) {
                (Some(own), Some(theirs)) if is_plain(own) && is_plain(theirs) => {
                    out.push((own.span, view.slice(theirs.span).to_owned()));
                }
                (Some(_), _) => out.push((*span, other)),
                (None, _) => out.push((*span, format!("{other}: {key}"))),
            }
            continue;
        }
        let (Some(_), Some(value)) = (pair.after_collection(key), value) else {
            continue;
        };
        if let ExprKind::List(items) = &value.kind
            && let Some((_, [a, b], len)) = pair.collection
            && items.len() == len
        {
            out.push((items[a].span, view.slice(items[b].span).to_owned()));
            out.push((items[b].span, view.slice(items[a].span).to_owned()));
        } else if let Some(elements) = elements(view, file, value, pair) {
            out.push((value.span, pair.list(|i| elements[i].clone())));
        }
    }
    out
}

/// The elements of a value for the whole collection. `None` for one net for all of them, and where their number is not
/// clear.
fn elements(view: &ProjectView<'_>, file: FileIx, value: &Expr, pair: &Pair) -> Option<Vec<String>> {
    if !matches!(view.ty(file, value), Some(Ty::List(_))) {
        return None;
    }
    let mut pieces = Vec::new();
    summands(value, &mut pieces);
    let known: usize = pieces
        .iter()
        .map(|p| match &p.kind {
            ExprKind::List(items) => items.len(),
            _ => 0,
        })
        .sum();
    let open = pieces.iter().filter(|p| !matches!(p.kind, ExprKind::List(_)));
    let (_, _, len) = pair.collection.as_ref()?;
    if open.count() > 1 {
        return None;
    }
    let open = len.checked_sub(known)?;
    let mut out = Vec::new();
    for piece in pieces {
        match &piece.kind {
            ExprKind::List(items) => out.extend(items.iter().map(|e| view.slice(e.span).to_owned())),
            ExprKind::Name(_) | ExprKind::Member { .. } => {
                let text = view.canonical(piece);
                out.extend((0..open).map(|i| format!("{text}[{i}]")));
            }
            _ => return None,
        }
    }
    (out.len() == *len).then_some(out)
}

fn summands<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } => {
            summands(left, out);
            summands(right, out);
        }
        _ => out.push(e),
    }
}
