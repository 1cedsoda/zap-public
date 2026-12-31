//! Chains and maps of connection points (spec sections 7.6 and 7.8).

use zap_base::diag::{Diagnostic, Span};
use zap_syntax::ast::{EntryKind, Expr, ExprKind, Record};

use super::super::sig::Member;
use super::super::ty::{Key, Ty};
use super::super::{chain, codes};
use super::Checker;

impl<'p> Checker<'p> {
    /// `connect a -> r -> b`.
    pub(super) fn chain(&mut self, links: &'p [Expr]) {
        let types: Vec<Ty> = links.iter().map(|e| self.infer(e, None)).collect();
        let last = links.len().saturating_sub(1);
        let mut ways = Vec::with_capacity(links.len());
        for (i, (link, ty)) in links.iter().zip(&types).enumerate() {
            ways.push(self.link(link, ty, i == 0 || i == last));
        }
        for (ends, links) in ways.windows(2).zip(links.windows(2)) {
            if let ([Some((_, from)), Some((to, _))], [a, b]) = (ends, links) {
                let at = Span {
                    end: b.span.end,
                    ..a.span
                };
                self.connect(at, &[from.clone(), to.clone()]);
            }
        }
    }

    /// The types of the points a link is entered and left by.
    fn link(&mut self, link: &'p Expr, ty: &Ty, is_end: bool) -> Option<(Ty, Ty)> {
        match ty {
            Ty::List(t) | Ty::Map(_, t) => {
                let (enter, leave) = self.link(link, t, is_end)?;
                Some((ty.with_element(enter), ty.with_element(leave)))
            }
            // Which module it is, elaboration knows.
            Ty::AnyInstance => Some((Ty::Any, Ty::Any)),
            Ty::Instance(def) => {
                let sig = self.module(*def);
                let text = self.text(link.span);
                if is_end {
                    let (message, hint) = chain::open_end(Some(&sig), &text);
                    self.hinted(codes::CONNECT_CHAIN_END, link.span, message, hint);
                    return None;
                }
                let Some((enter, leave)) = &sig.through else {
                    let (message, hint) = chain::no_way(&sig, &text, &self.p.def(*def).name);
                    self.hinted(codes::CONNECT_NO_WAY, link.span, message, hint);
                    return None;
                };
                Some((self.member(ty, enter)?, self.member(ty, leave)?))
            }
            Ty::Tuple(items) => {
                if is_end {
                    self.error(
                        codes::CONNECT_CHAIN_END,
                        link.span,
                        "a chain ends at one connection point; a pair is a way through a part in the middle",
                    );
                    return None;
                }
                let [enter, leave] = &**items else {
                    let message =
                        "a way through a part is a pair: the port it is entered by and the one it is left by";
                    self.error(codes::TYPE_MISMATCH, link.span, message);
                    return None;
                };
                (self.is_link_point(link, enter) && self.is_link_point(link, leave))
                    .then(|| (enter.clone(), leave.clone()))
            }
            t => self.is_link_point(link, t).then(|| (t.clone(), t.clone())),
        }
    }

    fn is_link_point(&mut self, link: &Expr, ty: &Ty) -> bool {
        let is = self.point_kind(ty).is_ok();
        if !is {
            let message = format!("{} is no connection point", self.show(ty));
            self.error(codes::CONNECT_KIND_MISMATCH, link.span, message);
        }
        is
    }

    pub(super) fn hinted(&mut self, code: zap_base::diag::Code, at: Span, message: String, hint: String) {
        self.report(Diagnostic::error(code, at, message).with_hint(hint));
    }

    /// `connect a, b, ..`: a map among the operands has the keys of the collection it stands beside.
    pub(super) fn connect_all(&mut self, at: Span, points: &'p [Expr]) {
        let is_map = |e: &Expr| matches!(e.kind, ExprKind::Record(_));
        let mut types: Vec<Option<Ty>> = Vec::with_capacity(points.len());
        for point in points {
            types.push((!is_map(point)).then(|| self.infer(point, None)));
        }
        let beside = types.iter().flatten().find(|t| matches!(t, Ty::Map(..))).cloned();
        let types: Vec<Ty> = points
            .iter()
            .zip(types)
            .map(|(e, ty)| ty.unwrap_or_else(|| self.infer(e, beside.as_ref())))
            .collect();
        self.connect(at, &types);
    }

    /// Whether `{ .. }` after an interface port lists members of it, and no keys of the collection the port belongs to.
    pub(super) fn is_block(record: &Record, members: &[Member]) -> bool {
        let is_member = |name: &str| members.iter().any(|m| m.name == name);
        record.entries.is_empty()
            || record.entries.iter().any(|entry| match &entry.kind {
                EntryKind::Rest => true,
                EntryKind::Named { name, .. } => is_member(&name.name),
                EntryKind::Value(e) => e.as_name().is_some_and(|n| is_member(&n.name)),
                EntryKind::Keyed { key, .. } => root(key).is_some_and(|n| is_member(&n.name)),
                _ => false,
            })
    }

    /// `b: { Left: x, Right: y }` in the port block of a keyed collection: one entry for each element.
    pub(super) fn per_key(&mut self, record: &'p Record, to: &Ty, key: &Key) {
        for entry in &record.entries {
            let value = match &entry.kind {
                EntryKind::Named { name, value } => {
                    self.map_key(name, Some(key));
                    value
                }
                EntryKind::Keyed { key: k, value } => {
                    let want = match key {
                        Key::Of(t) => (**t).clone(),
                        Key::Names(_) => Ty::String,
                    };
                    self.check(k, &want);
                    value
                }
                _ => {
                    self.error(
                        codes::TYPE_MISMATCH,
                        entry.span,
                        "an entry of a map is `key: point`",
                    );
                    continue;
                }
            };
            self.join(entry.span, value, to);
        }
    }
}

/// The name a path like `cs[0]` starts with.
pub(super) fn root(e: &Expr) -> Option<&zap_syntax::ast::Ident> {
    match &e.kind {
        ExprKind::Index { base, .. } | ExprKind::Member { base, .. } => root(base),
        _ => e.as_name(),
    }
}
