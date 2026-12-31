//! Declaration-level reparsing. An edit inside one top-level declaration rarely affects any other one. When that is
//! guaranteed, only this declaration is parsed again and its subtree swapped in; every other declaration keeps
//! its green node.
//!
//! The fast path is taken only when the old parse has no diagnostics, the edit lies behind the first token of one
//! declaration (all that the declaration before it looked at), line ends separate the declaration from its
//! neighbours, and the declaration alone is again exactly one declaration without diagnostics.

use rowan::NodeOrToken;

use super::kind::{SyntaxElement, SyntaxKind};
use super::{Parse, TextEdit, parse};

#[cfg(test)]
mod tests;

/// See [`Parse::reparse`]. An edit that does not apply to `old_text` leaves the parse unchanged.
pub(super) fn reparse(old: &Parse, old_text: &str, edit: &TextEdit) -> Parse {
    let Some(new_text) = edit.apply(old_text) else {
        return old.clone();
    };
    incremental(old, edit, &new_text).unwrap_or_else(|| parse(old.file, &new_text))
}

fn breaks_line(element: Option<SyntaxElement>) -> bool {
    match element {
        None => true,
        Some(NodeOrToken::Token(t)) => t.kind() == SyntaxKind::WHITESPACE && t.text().contains('\n'),
        Some(NodeOrToken::Node(_)) => false,
    }
}

fn incremental(old: &Parse, edit: &TextEdit, new_text: &str) -> Option<Parse> {
    if !old.diagnostics.is_empty() {
        return None;
    }
    let root = old.syntax();
    let item = root.children().find(|n| {
        let r = n.text_range();
        u32::from(r.start()) <= edit.start && edit.end <= u32::from(r.end())
    })?;
    let first = item
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())?;
    if edit.start < u32::from(first.text_range().end())
        || !breaks_line(item.prev_sibling_or_token())
        || !breaks_line(item.next_sibling_or_token())
    {
        return None;
    }
    let start = usize::from(item.text_range().start());
    let removed = (edit.end - edit.start) as usize;
    let new_end = (usize::from(item.text_range().end()) + edit.insert.len()).checked_sub(removed)?;
    let sub = parse(old.file, new_text.get(start..new_end)?);
    if !sub.diagnostics.is_empty() || sub.green.children().len() != 1 {
        return None;
    }
    let new_item = sub.green.children().next()?.into_node()?.to_owned();
    Some(Parse {
        file: old.file,
        green: old.green.replace_child(item.index(), NodeOrToken::Node(new_item)),
        diagnostics: Vec::new(),
    })
}
