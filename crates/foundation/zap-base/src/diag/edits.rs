//! The algebra on the edits of one text: applying, inverting, composing two edit sets into one (several
//! operations as one transaction), and moving stored edits past later changes (undo of one participant
//! after others edited, two people typing at once).

use crate::diag::TextEdit;

/// Sorts `edits`, drops those that change nothing; `None` if two overlap (two insertions at one point count
/// as overlapping, because their order would be arbitrary).
pub fn normalize(mut edits: Vec<TextEdit>) -> Option<Vec<TextEdit>> {
    edits.retain(|e| !(e.start == e.end && e.insert.is_empty()));
    edits.sort_by_key(|a| (a.start, a.end));
    for pair in edits.windows(2) {
        if let [a, b] = pair
            && (b.start < a.end || (a.start == a.end && b.start == b.end && a.start == b.start))
        {
            return None;
        }
    }
    Some(edits)
}

/// `text` with the sorted, non-overlapping `edits` applied; `None` if one is out of range.
pub fn apply(text: &str, edits: &[TextEdit]) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut at = 0usize;
    for e in edits {
        let (start, end) = (e.start as usize, e.end as usize);
        if start < at || end < start {
            return None;
        }
        out.push_str(text.get(at..start)?);
        out.push_str(&e.insert);
        at = end;
    }
    out.push_str(text.get(at..)?);
    Some(out)
}

/// The edits that turn the result of applying `edits` to `text` back into `text`.
pub fn inverse(text: &str, edits: &[TextEdit]) -> Option<Vec<TextEdit>> {
    let mut out = Vec::with_capacity(edits.len());
    let mut delta: i64 = 0;
    for e in edits {
        let start = u32::try_from(i64::from(e.start) + delta).ok()?;
        let end = start.checked_add(u32::try_from(e.insert.len()).ok()?)?;
        let old = text.get(e.start as usize..e.end as usize)?;
        out.push(TextEdit {
            start,
            end,
            insert: old.to_owned(),
        });
        delta += e.insert.len() as i64 - i64::from(e.end - e.start);
    }
    Some(out)
}

/// One edit replacing what differs between `old` and `new` (common prefix and suffix kept).
pub fn replace_all(old: &str, new: &str) -> Vec<TextEdit> {
    let prefix = common_prefix(old, new);
    let suffix = common_suffix(&old[prefix..], &new[prefix..]);
    let (end_old, end_new) = (old.len() - suffix, new.len() - suffix);
    if prefix == end_old && prefix == end_new {
        return Vec::new();
    }
    vec![TextEdit {
        start: prefix as u32,
        end: end_old as u32,
        insert: new[prefix..end_new].to_owned(),
    }]
}

fn common_prefix(a: &str, b: &str) -> usize {
    a.char_indices()
        .zip(b.chars())
        .find(|((_, x), y)| x != y)
        .map_or_else(|| a.len().min(b.len()), |((i, _), _)| i)
}

fn common_suffix(a: &str, b: &str) -> usize {
    let mut n = 0usize;
    for (x, y) in a.chars().rev().zip(b.chars().rev()) {
        if x != y {
            break;
        }
        n += x.len_utf8();
    }
    n
}

/// A piece of the intermediate text: a range of the original, or inserted text.
#[derive(Clone, Debug)]
enum Piece {
    Orig(usize, usize),
    New(String),
}

impl Piece {
    fn len(&self) -> usize {
        match self {
            Piece::Orig(s, e) => e - s,
            Piece::New(t) => t.len(),
        }
    }

    /// The part `lo..hi` (offsets within the piece).
    fn slice(&self, lo: usize, hi: usize) -> Option<Piece> {
        Some(match self {
            Piece::Orig(s, _) => Piece::Orig(s + lo, s + hi),
            Piece::New(t) => Piece::New(t.get(lo..hi)?.to_owned()),
        })
    }
}

/// The edits against `text` that have the effect of `first` and then `second` (against the text after
/// `first`). Unchanged stretches between the two stay unchanged, so separate operations stay separate edits.
pub fn compose(text: &str, first: &[TextEdit], second: &[TextEdit]) -> Option<Vec<TextEdit>> {
    let mut pieces = Vec::new();
    let mut pos = 0usize;
    for e in first {
        let (start, end) = (e.start as usize, e.end as usize);
        if start < pos || end < start || end > text.len() {
            return None;
        }
        if start > pos {
            pieces.push(Piece::Orig(pos, start));
        }
        if !e.insert.is_empty() {
            pieces.push(Piece::New(e.insert.clone()));
        }
        pos = end;
    }
    if pos < text.len() {
        pieces.push(Piece::Orig(pos, text.len()));
    }
    let mut ordered: Vec<&TextEdit> = second.iter().collect();
    ordered.sort_by_key(|a| core::cmp::Reverse((a.start, a.end)));
    for e in ordered {
        pieces = replace_range(&pieces, e.start as usize, e.end as usize, &e.insert)?;
    }
    to_edits(text, &pieces)
}

fn replace_range(pieces: &[Piece], start: usize, end: usize, insert: &str) -> Option<Vec<Piece>> {
    let total: usize = pieces.iter().map(Piece::len).sum();
    if start > end || end > total {
        return None;
    }
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut off = 0usize;
    for p in pieces {
        let len = p.len();
        let (lo, hi) = (off, off + len);
        if lo < start {
            before.push(p.slice(0, start.min(hi) - lo)?);
        }
        if hi > end {
            after.push(p.slice(end.max(lo) - lo, len)?);
        }
        off = hi;
    }
    let mut out = before;
    out.push(Piece::New(insert.to_owned()));
    out.extend(after);
    let mut merged: Vec<Piece> = Vec::with_capacity(out.len());
    for p in out {
        if p.len() == 0 {
            continue;
        }
        match (merged.last_mut(), p) {
            (Some(Piece::New(prev)), Piece::New(t)) => prev.push_str(&t),
            (_, p) => merged.push(p),
        }
    }
    Some(merged)
}

fn to_edits(text: &str, pieces: &[Piece]) -> Option<Vec<TextEdit>> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    let mut pending = String::new();
    let flush = |pos: usize, until: usize, pending: &mut String, out: &mut Vec<TextEdit>| -> Option<()> {
        if until > pos || !pending.is_empty() {
            let old = text.get(pos..until)?;
            let new = std::mem::take(pending);
            for mut e in replace_all(old, &new) {
                e.start += pos as u32;
                e.end += pos as u32;
                out.push(e);
            }
        }
        Some(())
    };
    for p in pieces {
        match p {
            Piece::Orig(s, e) => {
                if *s < pos {
                    return None;
                }
                flush(pos, *s, &mut pending, &mut out)?;
                pos = *e;
            }
            Piece::New(t) => pending.push_str(t),
        }
    }
    flush(pos, text.len(), &mut pending, &mut out)?;
    Some(out)
}

/// `edits` moved past `through` (both against the same text) so that they apply after it; `None` if an
/// edit of one overlaps an edit of the other. An insertion at the start of a stored edit's range goes
/// before it; of two insertions at the same offset, `through`'s goes first ([`rebase_tie`]).
pub fn rebase(edits: &[TextEdit], through: &[TextEdit]) -> Option<Vec<TextEdit>> {
    rebase_tie(edits, through, true)
}

/// [`rebase`] with the order of two insertions at the same offset given: `through_first` puts the
/// insertion of `through` before the one of `edits`. Moving `a` past `b` with `true` and `b` past `a`
/// with `false` makes both agree on one order, so applying either way gives the same text (TP1).
pub fn rebase_tie(edits: &[TextEdit], through: &[TextEdit], through_first: bool) -> Option<Vec<TextEdit>> {
    let mut out = Vec::with_capacity(edits.len());
    for x in edits {
        let mut delta: i64 = 0;
        for c in through {
            let tie = c.start == c.end && x.start == x.end && c.start == x.start;
            if tie {
                if through_first {
                    delta += c.insert.len() as i64;
                }
            } else if c.end <= x.start {
                delta += c.insert.len() as i64 - i64::from(c.end - c.start);
            } else if c.start >= x.end {
                // after `x`: no effect
            } else {
                return None;
            }
        }
        let start = u32::try_from(i64::from(x.start) + delta).ok()?;
        let end = u32::try_from(i64::from(x.end) + delta).ok()?;
        out.push(TextEdit {
            start,
            end,
            insert: x.insert.clone(),
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests;
