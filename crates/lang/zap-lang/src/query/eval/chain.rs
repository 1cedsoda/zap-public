//! Chains and maps of connection points (spec sections 7.6 and 7.8).

use zap_base::diag::Span;
use zap_syntax::ast::{EntryKind, Expr, ExprKind, Record};

use super::super::super::chain;
use super::super::super::ty::Ty;
use super::super::codes;
use super::super::fragment::{Finding, Match, PointRole};
use super::super::path::Key;
use super::super::value::{PointRef, Value};
use super::Eval;

impl<'a> Eval<'a, '_> {
    /// `connect a -> r -> b`: what leaves a link is joined with what enters the next one.
    pub(super) fn chain(&mut self, links: &'a [Expr]) {
        let values: Vec<Value> = links.iter().map(|e| self.eval(e)).collect();
        let last = links.len().saturating_sub(1);
        let mut ways = Vec::with_capacity(links.len());
        for (i, (link, value)) in links.iter().zip(&values).enumerate() {
            let ty = self.ty(link);
            ways.push(self.way(link, value, ty, i == 0 || i == last));
        }
        let Some(ways) = ways.into_iter().collect::<Option<Vec<(Value, Value)>>>() else {
            return self.links_broken(&values);
        };
        for (ends, links) in ways.windows(2).zip(links.windows(2)) {
            let ([(_, from), (to, _)], [a, b]) = (ends, links) else {
                continue;
            };
            let at = Span {
                end: b.span.end,
                ..a.span
            };
            let loc = self.w.loc(self.file, at);
            if !self.connect(from, to, loc, at) {
                return self.links_broken(&values);
            }
        }
    }

    /// The points a link is entered and left by; `None` where it has none, which the checker reported unless only the
    /// value says which module it is.
    fn way(
        &mut self,
        link: &'a Expr,
        value: &Value,
        ty: Option<&Ty>,
        is_end: bool,
    ) -> Option<(Value, Value)> {
        if value.is_error() {
            return None;
        }
        if let Some(items) = value.elements() {
            let keyed = matches!(value.plain(), Value::Map(_));
            let of = ty.and_then(Ty::element);
            let (mut enter, mut leave) = (Vec::new(), Vec::new());
            for (key, item) in items {
                let (a, b) = self.way(link, &item, of, is_end)?;
                enter.push((key.clone(), a));
                leave.push((key, b));
            }
            return Some((Value::collection(enter, keyed), Value::collection(leave, keyed)));
        }
        match value.plain() {
            Value::Instance(child) => {
                let child = *child;
                // The connections of a part that a patch replaced stay at the ports of the same names.
                let (def, is_known) = match ty {
                    Some(Ty::Instance(def)) => (*def, true),
                    _ => (self.kid_module(child as usize)?.0, false),
                };
                let sig = self.w.signatures.modules.get(&def)?.clone();
                if let (Some((enter, leave)), false) = (&sig.through, is_end) {
                    return Some((self.child_member(child, enter), self.child_member(child, leave)));
                }
                if !is_known {
                    let source = &self.w.program.file(self.file).text;
                    let text = source.get(link.span.start as usize..link.span.end as usize);
                    let text = text.unwrap_or_default();
                    let (code, (message, hint)) = if is_end {
                        (codes::CONNECT_CHAIN_END, chain::open_end(Some(&sig), text))
                    } else {
                        (codes::CONNECT_NO_WAY, chain::no_way(&sig, text, self.w.name(def)))
                    };
                    let loc = self.w.loc(self.file, link.span);
                    self.out
                        .findings
                        .push(Finding::error(code, loc, message).with_hint(hint));
                }
                None
            }
            Value::Tuple(items) => match &**items {
                [enter, leave] if !is_end => Some((enter.clone(), leave.clone())),
                _ => None,
            },
            point => Some((point.clone(), point.clone())),
        }
    }

    /// The points of the links of a chain with an error count as matched, those of its parts too.
    fn links_broken(&mut self, links: &[Value]) {
        for link in links {
            match link.plain() {
                Value::Instance(child) => {
                    let child = *child;
                    self.build(child as usize);
                    let Some(body) = &self.body.kids[child as usize].body else {
                        continue;
                    };
                    let ports = body.points.iter().enumerate();
                    let ports = ports.filter(|(_, p)| p.role == PointRole::Port);
                    let ports = ports.filter_map(|(i, _)| u32::try_from(i).ok());
                    let broken = ports.map(|i| Match::Broken(PointRef::Child(child, i)));
                    self.out.matches.extend(broken);
                }
                Value::Tuple(items) => self.links_broken(items),
                _ => match link.elements() {
                    Some(items) => {
                        let items: Vec<Value> = items.into_iter().map(|(_, v)| v).collect();
                        self.links_broken(&items);
                    }
                    None => self.name_broken(std::slice::from_ref(link)),
                },
            }
        }
    }

    /// The entry of `{ Left: x, Right: y }` for the element `key` of a collection with `keys`. `None` where the keys of the
    /// two are not the same, with a finding.
    pub(super) fn entry_of(
        &mut self,
        record: &'a Record,
        key: &Value,
        keys: &[Key],
        at: Span,
    ) -> Option<&'a Expr> {
        let mut entries: Vec<(Key, &'a Expr)> = Vec::with_capacity(record.entries.len());
        let mut unknown = Vec::new();
        for entry in &record.entries {
            let (found, written, value) = match &entry.kind {
                EntryKind::Named { name, value } => {
                    let is = |k: &&Key| match k {
                        Key::Variant(_, n) | Key::Name(n) => **n == *name.name,
                        _ => false,
                    };
                    (keys.iter().find(is).cloned(), name.name.clone(), value)
                }
                EntryKind::Keyed { key, value } => {
                    let written = self.eval(key);
                    let found = self.w.key(&written);
                    let text = found.as_ref().map(ToString::to_string).unwrap_or_default();
                    (found.filter(|k| keys.contains(k)), text, value)
                }
                // The checker has reported it.
                _ => return None,
            };
            let Some(found) = found else {
                unknown.push(written);
                continue;
            };
            if entries.iter().any(|(k, _)| *k == found) {
                let message = format!("the key `{found}` stands here twice");
                self.report(codes::DUPLICATE_KEY, entry.span, message);
                return None;
            }
            entries.push((found, value));
        }
        // That an enum has no such variant, the checker has reported.
        if !unknown.is_empty() && matches!(keys.first(), Some(Key::Variant(..))) {
            return None;
        }
        let missing: Vec<String> = keys
            .iter()
            .filter(|k| entries.iter().all(|(e, _)| e != *k))
            .map(|k| format!("`{k}`"))
            .collect();
        if !unknown.is_empty() || !missing.is_empty() {
            let mut message = "a map has one entry for each key of the collection".to_owned();
            if !missing.is_empty() {
                message.push_str(&format!("; missing here: {}", missing.join(", ")));
            }
            if !unknown.is_empty() {
                message.push_str(&format!("; no key of it: `{}`", unknown.join("`, `")));
            }
            self.report(codes::BROADCAST_KEYS, at, message);
            for (_, value) in entries {
                if !matches!(value.kind, ExprKind::Nc | ExprKind::Record(_)) {
                    let value = self.eval(value);
                    self.name_broken(&[value]);
                }
            }
            return None;
        }
        let key = self.w.key(key)?;
        entries.into_iter().find(|(k, _)| *k == key).map(|(_, e)| e)
    }
}

/// Whether `{ .. }` after a port lists members of its interface, and no keys of the collection the part belongs to.
pub(super) fn is_block(record: &Record, target: &Value) -> bool {
    let mut at = target.plain().clone();
    while let Some(items) = at.elements() {
        let Some((_, first)) = items.into_iter().next() else {
            return true;
        };
        at = first.plain().clone();
    }
    let Value::Bundle(bundle) = &at else { return false };
    let is_member = |name: &str| bundle.members.iter().any(|(n, _)| **n == *name);
    fn root(e: &Expr) -> Option<&str> {
        match &e.kind {
            ExprKind::Index { base, .. } | ExprKind::Member { base, .. } => root(base),
            _ => e.as_name().map(|n| n.name.as_str()),
        }
    }
    record.entries.is_empty()
        || record.entries.iter().any(|entry| match &entry.kind {
            EntryKind::Rest => true,
            EntryKind::Named { name, .. } => is_member(&name.name),
            EntryKind::Value(e) | EntryKind::Keyed { key: e, .. } => root(e).is_some_and(is_member),
            _ => false,
        })
}
