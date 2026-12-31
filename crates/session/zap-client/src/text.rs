//! Keeping a local text buffer (a code view) and the replica's text of the same file in step while both
//! change: our own edits go out one change at a time, other participants' changes come in as deltas, and
//! neither overwrites the other.
//!
//! [`TextSync`] holds the server's text as the deltas left it and our change in flight; what was typed since
//! is the difference between those two together and the buffer. A remote change moves the change in flight
//! exactly as the server does (the server rebases an `EditText` made against an older revision) with the
//! server's own rule ([`zap_base::diag::edits::rebase_tie`], theirs first at a tie), and then what was typed
//! since. The two are moved one after the other, never as one difference: a single one would place our text
//! where the server does not, and the next difference would "correct" the server by deleting text. When our
//! local edits and the remote change touch the same text, both stay, without conflict markers: the text the
//! remote change replaced is theirs, what we deleted around it still goes, and what we typed is put in where
//! our edit started, after their text when that start lies inside it ([`kept_apart`], [`Merge::Overlapped`]);
//! the caller says so, since the result is neither side's exact intent.

use zap_base::diag::TextEdit;
use zap_protocol::TextRange;

/// The single replacement that turns `old` into `new` (common prefix and suffix kept, cut at char
/// boundaries); `None` when they are equal.
pub fn diff(old: &str, new: &str) -> Option<TextRange> {
    if old == new {
        return None;
    }
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((i, _), _)| i);
    let prefix = floor_boundary(new, floor_boundary(old, prefix));
    let (old_rest, new_rest) = (&old[prefix..], &new[prefix..]);
    let suffix = old_rest
        .chars()
        .rev()
        .zip(new_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>()
        .min(old_rest.len())
        .min(new_rest.len());
    let start = u32::try_from(prefix).ok()?;
    let end = u32::try_from(old.len() - suffix).ok()?;
    Some(TextRange {
        start,
        end,
        insert: new[prefix..new.len() - suffix].to_owned(),
    })
}

fn floor_boundary(text: &str, mut i: usize) -> usize {
    i = i.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Where the byte offset `at` of `old` is in `new`: with the text around it, or at the same line and column
/// when that text itself changed (a formatter touches many lines at once).
pub fn carried(old: &str, new: &str, at: usize) -> usize {
    let at = floor_boundary(old, at);
    let Some(change) = diff(old, new) else { return at };
    if at <= change.start as usize {
        return at;
    }
    if at >= change.end as usize {
        return new.len() - (old.len() - at);
    }
    let before = &old[..at];
    let line = before.matches('\n').count();
    let column = before.chars().rev().take_while(|c| *c != '\n').count();
    let Some(text) = new.split('\n').nth(line) else {
        return new.len();
    };
    let start: usize = new.split_inclusive('\n').take(line).map(str::len).sum();
    start + text.char_indices().nth(column).map_or(text.len(), |(i, _)| i)
}

fn to_ops(edits: &[TextRange]) -> Vec<TextEdit> {
    edits
        .iter()
        .map(|r| TextEdit {
            start: r.start,
            end: r.end,
            insert: r.insert.clone(),
        })
        .collect()
}

fn to_protocol(edits: Vec<TextEdit>) -> Vec<TextRange> {
    edits
        .into_iter()
        .map(|e| TextRange {
            start: e.start,
            end: e.end,
            insert: e.insert,
        })
        .collect()
}

/// `edits` (sorted, non-overlapping) applied to `text`; `None` when one does not fit.
pub fn apply(text: &str, edits: &[TextRange]) -> Option<String> {
    zap_base::diag::edits::apply(text, &to_ops(edits))
}

/// `edits` moved past `through` (both against the same text) as the editor server moves an `EditText`
/// past the changes made since its base: of two insertions at one offset, `through`'s goes first. `None`
/// when they overlap.
pub fn rebase(edits: &[TextRange], through: &[TextRange]) -> Option<Vec<TextRange>> {
    zap_base::diag::edits::rebase_tie(&to_ops(edits), &to_ops(through), true).map(to_protocol)
}

/// The other side of [`rebase`]: someone else's `edits` moved past our change `through`, going first at a
/// tie, so that both orders give one text.
fn rebase_before(edits: &[TextRange], through: &[TextRange]) -> Option<Vec<TextRange>> {
    zap_base::diag::edits::rebase_tie(&to_ops(edits), &to_ops(through), false).map(to_protocol)
}

/// `ours` (against the same text as `theirs`) split so it no longer overlaps `theirs`, sorted and
/// non-overlapping: the text `theirs` replaced is left to them, the rest of our deletion stays, and our
/// insertion goes where our edit starts, or just after the change of theirs that replaced the text there. Each
/// piece then moves past `theirs` with [`rebase`].
pub fn kept_apart(ours: &TextRange, theirs: &[TextRange]) -> Vec<TextRange> {
    let (start, end) = (ours.start, ours.end);
    let at = theirs
        .iter()
        .find(|t| t.start <= start && start < t.end)
        .map_or(start, |t| t.end);
    let mut cuts: Vec<(u32, u32)> = theirs
        .iter()
        .filter(|t| t.start < end && t.end > start)
        .map(|t| (t.start, t.end))
        .collect();
    cuts.sort_unstable();
    let mut pieces = Vec::new();
    let mut from = start;
    for (a, b) in cuts {
        if a > from {
            pieces.push((from, a));
        }
        from = from.max(b);
    }
    if from < end {
        pieces.push((from, end));
    }
    let mut out: Vec<TextRange> = pieces
        .into_iter()
        .map(|(start, end)| TextRange {
            start,
            end,
            insert: String::new(),
        })
        .collect();
    match out.first_mut() {
        Some(first) if first.start == at => first.insert.clone_from(&ours.insert),
        _ if !ours.insert.is_empty() => out.insert(
            0,
            TextRange {
                start: at,
                end: at,
                insert: ours.insert.clone(),
            },
        ),
        _ => {}
    }
    out
}

/// What a remote change did to the buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merge {
    /// The buffer is unchanged (it had nothing of its own, and the change was ours or empty).
    Same,
    /// The buffer becomes this text: the remote change with our unsent edits on top.
    Merged(String),
    /// Our edits overlapped the remote change: the buffer becomes this text, with both ([`kept_apart`]);
    /// worth a notice, since neither side's edit stays exactly as made.
    Overlapped(String),
    /// The change does not fit the text we hold: take the replica's with [`TextSync::synced`].
    OutOfStep,
}

/// Our change that waits for the server's reply. There is at most one: a second one sent before the reply
/// would be against a text that only we have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Flight {
    #[default]
    None,
    /// Not seen by the server as far as we know; against `server`.
    Sent(TextRange),
    /// Its echo arrived: `server` has it.
    Echoed,
    /// It overlaps a change the server made first, so the server refuses it. Its text is in the buffer only
    /// and goes again after the reply.
    Overtaken,
}

/// One file's buffer against the server's text of it; see the module docs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSync {
    server: String,
    flight: Flight,
}

impl TextSync {
    /// In step with `text` (the replica's), nothing in flight.
    pub fn new(text: &str) -> TextSync {
        TextSync {
            server: text.to_owned(),
            flight: Flight::None,
        }
    }

    /// The server's text as the deltas seen so far left it.
    pub fn server(&self) -> &str {
        &self.server
    }

    /// Whether a change of ours is waiting for its reply.
    pub fn in_flight(&self) -> bool {
        self.flight != Flight::None
    }

    /// The buffer changed locally: the change to send (against the replica's revision), unless one is in
    /// flight already (the rest goes after its reply).
    pub fn local(&mut self, buffer: &str) -> Option<TextRange> {
        if self.in_flight() {
            return None;
        }
        let change = diff(&self.server, buffer)?;
        self.flight = Flight::Sent(change.clone());
        Some(change)
    }

    /// A delta changed the file by `edits` (against the server text before it). `ours` marks the echo of
    /// our own change in flight; anything else is someone else's change, merged into `buffer`.
    pub fn remote(&mut self, edits: &[TextRange], ours: bool, buffer: &str) -> Merge {
        let Some(next) = apply(&self.server, edits) else {
            return Merge::OutOfStep;
        };
        // The text the buffer's unsent edits are against, and what the delta does to that text.
        let (base, change) = match &self.flight {
            Flight::Sent(sent) => {
                let sent = std::slice::from_ref(sent);
                let Some(with_sent) = apply(&self.server, sent) else {
                    return Merge::OutOfStep;
                };
                if ours {
                    self.flight = Flight::Echoed;
                    // Nothing, unless the server put our change elsewhere than we moved it.
                    let change = diff(&with_sent, &next).into_iter().collect();
                    (with_sent, change)
                } else if let (Some(mut moved), Some(change)) =
                    (rebase(sent, edits), rebase_before(edits, sent))
                    && let Some(moved) = moved.pop()
                {
                    self.flight = Flight::Sent(moved);
                    (with_sent, change)
                } else {
                    self.flight = Flight::Overtaken;
                    (self.server.clone(), edits.to_vec())
                }
            }
            Flight::None | Flight::Echoed | Flight::Overtaken => (self.server.clone(), edits.to_vec()),
        };
        self.server = next;
        merge(&base, &change, buffer)
    }

    /// The reply to our change in flight. `refused`: the server did not take it (stale or conflicting);
    /// what the buffer still has on top of the server text is sent again. Returns the next change to send.
    pub fn reply(&mut self, refused: bool, buffer: &str) -> Option<TextRange> {
        let flight = std::mem::take(&mut self.flight);
        // Refused though nothing overlapped it, and nothing typed since: the server will not take it; stop
        // rather than loop.
        if refused
            && let Flight::Sent(sent) = flight
            && diff(&self.server, buffer).as_ref() == Some(&sent)
        {
            return None;
        }
        self.local(buffer)
    }

    /// The replica was replaced by a snapshot with `text`: kept as the server's text; a buffer with
    /// nothing of its own follows it.
    pub fn synced(&mut self, text: &str, buffer: &str) -> Merge {
        let own = buffer != self.server;
        self.server = text.to_owned();
        self.flight = Flight::None;
        if own || buffer == text {
            Merge::Same
        } else {
            Merge::Merged(text.to_owned())
        }
    }
}

/// `buffer`, an edited `base`, with `change` (against `base`) merged under its edits.
fn merge(base: &str, change: &[TextRange], buffer: &str) -> Merge {
    let Some(changed) = apply(base, change) else {
        return Merge::OutOfStep;
    };
    let own: Vec<TextRange> = diff(base, buffer).into_iter().collect();
    if let Some(text) = rebase(&own, change).and_then(|moved| apply(&changed, &moved)) {
        return if text == buffer {
            Merge::Same
        } else {
            Merge::Merged(text)
        };
    }
    let kept: Vec<TextRange> = own.iter().flat_map(|own| kept_apart(own, change)).collect();
    match rebase(&kept, change).and_then(|moved| apply(&changed, &moved)) {
        Some(text) => Merge::Overlapped(text),
        None => Merge::OutOfStep,
    }
}

#[cfg(test)]
mod tests;
