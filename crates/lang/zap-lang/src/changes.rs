//! What an edit left as it was: where a place of the program before it is now.

use zap_base::diag::{FileId, Span};

use super::program::Program;
use super::query::value::Loc;
use super::sig::{LetSig, Member, ModuleSig, ParamSig};

/// The part of a file that has another text, by its bytes.
#[derive(Clone, Copy, Debug)]
struct Hunk {
    file: FileId,
    start: u32,
    old_end: u32,
    new_end: u32,
    /// It lies within one word that is as long as before: no place begins or ends inside it, and all stay.
    is_still: bool,
}

impl Hunk {
    fn between(file: FileId, old: &[u8], new: &[u8]) -> Option<Hunk> {
        let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let (old_rest, new_rest) = (old.get(start..)?, new.get(start..)?);
        let same = old_rest.iter().rev().zip(new_rest.iter().rev());
        let same = same.take_while(|(a, b)| a == b).count();
        let (was, is) = (
            old.get(start..old.len() - same)?,
            new.get(start..new.len() - same)?,
        );
        let is_word = |text: &[u8]| text.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_');
        Some(Hunk {
            is_still: was.len() == is.len() && is_word(was) && is_word(is),
            file,
            start: u32::try_from(start).ok()?,
            old_end: u32::try_from(old.len() - same).ok()?,
            new_end: u32::try_from(new.len() - same).ok()?,
        })
    }

    fn after(&self, at: u32) -> Option<u32> {
        at.checked_sub(self.old_end)?.checked_add(self.new_end)
    }

    /// `None` for a place that begins or ends inside it.
    fn now(&self, span: Span) -> Option<Span> {
        let start = if span.start >= self.old_end {
            self.after(span.start)?
        } else if span.start <= self.start {
            span.start
        } else {
            return None;
        };
        let end = if span.start == span.end {
            start
        } else if span.end <= self.start {
            span.end
        } else {
            self.after(span.end)?
        };
        Some(Span { start, end, ..span })
    }
}

/// Where the places of a program are after an edit.
#[derive(Clone, Debug, Default)]
pub(super) struct Places(Vec<Hunk>);

impl Places {
    /// `None` between programs of different files.
    pub fn between(before: &Program, now: &Program) -> Option<Places> {
        if before.files.len() != now.files.len()
            || before.languages != now.languages
            || before.dependencies != now.dependencies
        {
            return None;
        }
        let mut hunks = Vec::new();
        for (old, new) in before.files.iter().zip(&now.files) {
            if old.id != new.id || old.path != new.path || old.facet != new.facet {
                return None;
            }
            if old.text != new.text {
                hunks.push(Hunk::between(old.id, old.text.as_bytes(), new.text.as_bytes())?);
            }
        }
        Some(Places(hunks.into_iter().filter(|h| !h.is_still).collect()))
    }

    /// Whether every place is where it was.
    pub fn are_still(&self) -> bool {
        self.0.is_empty()
    }

    pub fn now(&self, span: Span) -> Option<Span> {
        match self.0.iter().find(|h| h.file == span.file) {
            Some(hunk) => hunk.now(span),
            None => Some(span),
        }
    }

    /// Whether `new` of the program `now` is where `old` of the one before it went.
    pub fn is_same(&self, (before, old): (&Program, Loc), (now, new): (&Program, Loc)) -> bool {
        self.now(old.span(before)) == Some(new.span(now))
    }

    fn params(&self, of: &[ParamSig]) -> Option<Vec<ParamSig>> {
        let moved = |p: &ParamSig| {
            Some(ParamSig {
                span: self.now(p.span)?,
                ..p.clone()
            })
        };
        of.iter().map(moved).collect()
    }

    fn members(&self, of: &[Member]) -> Option<Vec<Member>> {
        let moved = |m: &Member| {
            Some(Member {
                span: self.now(m.span)?,
                ..m.clone()
            })
        };
        of.iter().map(moved).collect()
    }

    fn lets(&self, of: &[LetSig]) -> Option<Vec<LetSig>> {
        let moved = |l: &LetSig| {
            let names = l.names.iter().map(|(n, at)| Some((n.clone(), self.now(*at)?)));
            Some(LetSig {
                span: self.now(l.span)?,
                names: names.collect::<Option<_>>()?,
                ..l.clone()
            })
        };
        of.iter().map(moved).collect()
    }

    /// Whether `now` is the signature `before` at the places after the edit. What a default is counts as the body does: the
    /// instances that take it are other ones then.
    pub fn is_same_module(&self, before: &ModuleSig, now: &ModuleSig) -> bool {
        let Some(mut moved) = self.module(before) else {
            return false;
        };
        // Expressions are numbered through the file, so one more or less anywhere above gives a default another number.
        for (was, is) in moved.params.iter_mut().zip(&now.params) {
            if was.default.is_some() && is.default.is_some() {
                was.default = is.default;
            }
        }
        moved == *now
    }

    fn module(&self, of: &ModuleSig) -> Option<ModuleSig> {
        Some(ModuleSig {
            params: self.params(&of.params)?,
            ports: self.members(&of.ports)?,
            nets: self.members(&of.nets)?,
            outs: self.members(&of.outs)?,
            lets: self.lets(&of.lets)?,
            ..of.clone()
        })
    }
}
