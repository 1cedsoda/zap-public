//! Taking a connection or a part out of `connect a -> r -> b`: what is left on each side stays a statement.

use zap_base::diag::Span;
use zap_lang::{FileIx, Ty, chain::way};
use zap_syntax::ast::{Expr, ExprKind, Stmt};

use super::draft::Draft;
use super::view::{ProjectView, Scope};

struct Link {
    span: Span,
    /// The point, or the one the chain enters the part by, as canonical text.
    enter: String,
    leave: String,
    is_part: bool,
}

pub(super) struct Chain<'v, 'a> {
    view: &'v ProjectView<'a>,
    links: Vec<Link>,
}

impl<'v, 'a> Chain<'v, 'a> {
    pub fn read(view: &'v ProjectView<'a>, scope: &Scope<'a>, links: &[Expr]) -> Chain<'v, 'a> {
        let link = |e: &Expr| {
            let (enter, leave, is_part) = match &e.kind {
                ExprKind::Tuple(pair) if pair.len() == 2 => {
                    (view.canonical(&pair[0]), view.canonical(&pair[1]), true)
                }
                _ => {
                    let text = view.canonical(e);
                    let ty = view.ty(scope.file, e);
                    let through = ty.and_then(|ty| way(ty, &view.checked.signatures));
                    match through {
                        Some((enter, leave)) => (format!("{text}.{enter}"), format!("{text}.{leave}"), true),
                        None => (text.clone(), text, ty.is_some_and(is_instance)),
                    }
                }
            };
            Link {
                span: e.span,
                enter,
                leave,
                is_part,
            }
        };
        Chain {
            view,
            links: links.iter().map(link).collect(),
        }
    }

    /// The points that each stretch between two parts makes one net.
    pub fn nets(&self) -> Vec<Vec<&str>> {
        let mut out = vec![Vec::new()];
        for link in &self.links {
            if let Some(net) = out.last_mut() {
                net.push(link.enter.as_str());
            }
            if link.is_part {
                out.push(vec![link.leave.as_str()]);
            }
        }
        out
    }

    /// The statements that are left when the point `gone` leaves its net.
    pub fn without_point(&self, gone: &str) -> Vec<String> {
        let cuts = |i: usize| {
            let enters = self.links.get(i).is_some_and(|l| l.is_part && l.enter == gone);
            let left = i.checked_sub(1).and_then(|i| self.links.get(i));
            enters || left.is_some_and(|l| l.is_part && l.leave == gone)
        };
        self.left(cuts, |i| !self.links[i].is_part && self.links[i].enter == gone)
    }

    /// The statements that are left without the links for which `gone` holds. Where a part is taken out the chain is open,
    /// not joined.
    pub fn without_links(&self, gone: impl Fn(usize) -> bool) -> Vec<String> {
        let is_part = |i: usize| self.links[i].is_part && gone(i);
        let cuts = |i: usize| i < self.links.len() && is_part(i) || i > 0 && is_part(i - 1);
        self.left(cuts, &gone)
    }

    /// `cuts(i)`: the chain is open before link `i`.
    fn left(&self, cuts: impl Fn(usize) -> bool, gone: impl Fn(usize) -> bool) -> Vec<String> {
        let mut pieces: Vec<Vec<usize>> = vec![Vec::new()];
        for i in 0..self.links.len() {
            if cuts(i) {
                pieces.push(Vec::new());
            }
            if !gone(i)
                && let Some(piece) = pieces.last_mut()
            {
                piece.push(i);
            }
        }
        pieces.iter().filter_map(|p| self.statement(p)).collect()
    }

    fn statement(&self, piece: &[usize]) -> Option<String> {
        let (first, last) = (*piece.first()?, *piece.last()?);
        if first == last {
            return None;
        }
        let is_chain = piece
            .iter()
            .any(|i| *i != first && *i != last && self.links[*i].is_part);
        let mut out = "connect ".to_owned();
        let mut before: Option<usize> = None;
        for &i in piece {
            let link = &self.links[i];
            if let Some(before) = before {
                let between = Span {
                    start: self.links[before].span.end,
                    end: link.span.start,
                    ..link.span
                };
                match (is_chain, before + 1 == i) {
                    (true, true) => out.push_str(self.view.slice(between)),
                    (true, false) => out.push_str(" -> "),
                    (false, _) => out.push_str(", "),
                }
            }
            // A part at an end is there with the port that is still joined.
            out.push_str(match link.is_part {
                true if i == first => &link.leave,
                true if i == last => &link.enter,
                _ => self.view.slice(link.span),
            });
            before = Some(i);
        }
        Some(out)
    }
}

fn is_instance(ty: &Ty) -> bool {
    match ty {
        Ty::Instance(_) | Ty::AnyInstance => true,
        Ty::List(t) | Ty::Map(_, t) => is_instance(t),
        _ => false,
    }
}

/// Puts the statements `left` in place of the chain `stmt`.
pub(super) fn write(draft: &mut Draft<'_, '_>, file: FileIx, stmt: &Stmt, left: &[String]) {
    if left.is_empty() {
        draft.remove_statement(file, stmt);
        return;
    }
    let text = draft.view.text(file);
    let start = text
        .get(..stmt.span.start as usize)
        .and_then(|t| t.rfind('\n'))
        .map_or(0, |i| i + 1);
    let indent: String = text[start..]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    draft.replace(file, stmt.span, &left.join(&format!("\n{indent}")));
}
