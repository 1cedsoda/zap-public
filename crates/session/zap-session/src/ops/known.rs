//! What the project had before an operation: the paths its lock names, and its errors.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Code, Diagnostic, Diagnostics, LineIndex, SourceLookup, Span, locate};
use zap_base::files::{LOCK, LOCK_PARTS};
use zap_base::world::{MemoryWorld, World};
use zap_model::Segment;
use zap_solvers::board::pinned;
use zap_solvers::solver::{PinFile, pins};
use zap_solvers::supply::Lock;

use crate::ops::codes;
use crate::ops::project::{Project, path};

/// Whether the lock or a pinned result in it names a path through `name`. The lock's paths start at the root component, whose own
/// objects are their first names; for another component any later name counts, wherever its instances are.
/// A lock that cannot be read may name anything.
pub(crate) fn in_lock(project: &Project, at_root: bool, name: &str) -> bool {
    let text_of = |name: &str| path(name).ok().and_then(|p| project.text(&p));
    let mut paths = BTreeSet::new();
    if let Some(text) = text_of(LOCK_PARTS).or_else(|| text_of(LOCK)) {
        let Ok(lock) = Lock::from_toml(&text) else {
            return true;
        };
        paths.extend(lock.paths());
    }
    for path in project.paths().filter(|p| pins::parse_path(p.as_str()).is_some()) {
        let Some(file) = project.text(&path).and_then(|t| PinFile::from_text(&t).ok()) else {
            return true;
        };
        paths.append(&mut pinned::paths(&file));
    }
    let is_name = |s: &Segment| matches!(s, Segment::Name(n) if n.as_str() == name);
    paths.iter().any(|p| match p.segments() {
        [first, ..] if at_root => is_name(first),
        [_, rest @ ..] => rest.iter().any(is_name),
        [] => false,
    })
}

type Key = (Code, String, Option<String>);

fn key(d: &Diagnostic, world: &MemoryWorld) -> Key {
    let file = (!d.span.is_detached())
        .then(|| world.path(d.span.file).map(|p| p.to_string()))
        .flatten();
    (d.code, d.message.clone(), file)
}

/// The errors of `after` that `before` does not have (compared by code, message and file, as spans move).
pub(crate) fn new_errors(
    before: &Diagnostics,
    before_world: &MemoryWorld,
    after: &Diagnostics,
    after_world: &MemoryWorld,
) -> Vec<Diagnostic> {
    let mut counts: BTreeMap<Key, usize> = BTreeMap::new();
    for d in before.errors() {
        *counts.entry(key(d, before_world)).or_default() += 1;
    }
    let mut out = Vec::new();
    for d in after.errors() {
        match counts.get_mut(&key(d, after_world)) {
            Some(n) if *n > 0 => *n -= 1,
            _ => out.push(d.clone()),
        }
    }
    out
}

/// The refusal of an operation whose result has `errors` the project did not have.
pub(crate) fn rejected(errors: &[Diagnostic], world: &MemoryWorld) -> Diagnostic {
    let first = errors.first();
    let span = first.map_or(Span::DETACHED, |d| d.span);
    let mut d = Diagnostic::error(
        codes::REJECTED,
        span,
        format!(
            "the operation would introduce {} error(s): {}{}",
            errors.len(),
            first.map_or("", |d| d.message.as_str()),
            first.map_or_else(String::new, |d| quoted(d.span, world))
        ),
    );
    for e in errors {
        let file = world
            .path(e.span.file)
            .map_or_else(String::new, |p| format!("{p}: "));
        d = d.with_label(e.span, format!("{}{} [{}]", file, e.message, e.code));
    }
    d
}

/// ` in `src/main.zap`: `assert ..``: the line at `span` itself, not its number, which is that of a text nobody sees.
fn quoted(span: Span, world: &MemoryWorld) -> String {
    let Some(at) = locate(span, world) else {
        return String::new();
    };
    let line = world
        .text(span.file)
        .and_then(|text| {
            let index = LineIndex::new(text);
            index.line_text(index.line_of(span.start))
        })
        .map_or("", str::trim);
    format!(" in `{}`: `{line}`", at.file)
}
