//! `moved old -> new` (spec section 8.12): an object the tools renamed or moved keeps its identity for
//! everything keyed by its old path: the lock file's entries and designators, layout and schematic
//! statements in other files, waivers and overrides written before the rename. The statement is relative
//! to the instance whose body states it; [`Moves`] holds it absolute, once per instance.
//!
//! A move is *used* when something in the sources was matched through it. Whether anything outside the
//! sources (the lock) still names the old path is the reader's to decide ([`Moves::stale`]); a move nothing
//! needs any more can be deleted.

use zap_base::diag::Span;

use crate::Path;

/// One `moved old -> new`, absolute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub old: Path,
    pub new: Path,
    /// The statement.
    pub span: Span,
    /// The statement's whole lines (indentation and the line end included): what deleting it removes.
    pub lines: Span,
    /// Something in the sources was matched through it.
    pub used: bool,
}

/// The moves of a design, in the order of their old paths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moves {
    list: Vec<Move>,
}

impl Moves {
    /// The moves, sorted by old path; of two with the same old path the first is kept.
    pub fn new(mut list: Vec<Move>) -> Moves {
        list.sort_by(|a, b| a.old.cmp(&b.old).then(a.span.cmp(&b.span)));
        list.dedup_by(|b, a| a.old == b.old);
        Moves { list }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Move> {
        self.list.iter()
    }

    /// The move whose old path is `path` or the nearest prefix of it, with `path` carried over: `fb.r1.a`
    /// under `moved fb -> div` is `div.r1.a`. `None` if no move covers `path`.
    pub fn follow(&self, path: &Path) -> Option<(usize, Path)> {
        let (index, m) = self
            .list
            .iter()
            .enumerate()
            .filter(|(_, m)| path.starts_with(&m.old))
            .max_by_key(|(_, m)| m.old.segments().len())?;
        let rest = &path.segments()[m.old.segments().len()..];
        let mut out = m.new.clone();
        for segment in rest {
            out = out.with(segment.clone());
        }
        Some((index, out))
    }

    /// The path text `key` (a lock file's key) under the moves: the new path if a move covers it, else
    /// `key` itself.
    pub fn follow_text(&self, key: &str) -> String {
        Path::parse(key)
            .and_then(|p| self.follow(&p))
            .map_or_else(|| key.to_owned(), |(_, p)| p.to_string())
    }

    /// Marks the move at `index` (from [`Moves::follow`]) used.
    pub fn mark_used(&mut self, index: usize) {
        if let Some(m) = self.list.get_mut(index) {
            m.used = true;
        }
    }

    /// The old paths that lead to `path`: for each move whose new path is `path` or a prefix of it, its
    /// old path with the rest of `path` carried over.
    pub fn origins<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = Path> + 'a {
        self.list.iter().filter(|m| path.starts_with(&m.new)).map(|m| {
            let mut out = m.old.clone();
            for segment in &path.segments()[m.new.segments().len()..] {
                out = out.with(segment.clone());
            }
            out
        })
    }

    /// The moves no source matched and none of `keys` (paths outside the sources, such as the lock's) lies
    /// at or below: nothing needs them any more.
    pub fn stale<'a>(&'a self, keys: &'a [Path]) -> impl Iterator<Item = &'a Move> + 'a {
        self.list
            .iter()
            .filter(|m| !m.used && !keys.iter().any(|k| k.starts_with(&m.old)))
    }
}

#[cfg(test)]
mod tests;
