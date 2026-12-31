//! KiCad names (pin names with overbars, net labels with slashes, references, library ids) as Zap
//! identifiers, unique within one scope.

use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

/// Words an identifier must not be: the hard and contextual keywords of the language, the kinds, and the names that the
/// written files use themselves.
#[rustfmt::skip]
const RESERVED: &[&str] = &[
    "use", "let", "port", "net", "connect", "assert", "when", "match", "with", "default", "override",
    "transform", "moved", "gen", "if", "then", "else", "for", "in", "where", "and", "or", "not", "true",
    "false", "nc", "because", "prefer", "is", "can", "fn", "struct", "enum", "interface", "connection",
    "meaning", "type", "out", "kind", "extern", "dim", "unit", "prefixes", "sketch", "title", "sealed",
    "ambient", "resolved", "key", "exclusive", "pairs", "fact", "of", "from", "extends", "field", "across",
    "through", "offset", "disconnect", "module", "component", "board", "package", "symbol", "panel",
    "device", "cabinet", "context", "check", "test", "quote", "translations", "Main", "Net", "Package",
    "Symbol", "Pin", "PadId", "Unspecified", "Fixed", "Box", "Auto", "String", "value", "pads", "part",
    "density", "land", "designator", "fitted", "self", "index", "place", "label", "board_outline",
    "polygon", "fits", "all", "zone", "track", "node", "via", "junction", "manual", "auto", "guided",
    "solid", "thermal", "top", "bottom", "inner", "input", "output", "bidir", "power", "ground", "name",
    "nets", "ports", "instances", "pins", "tracks", "min", "max", "abs",
];

/// `text` as an identifier: letters and digits kept (lowercased with `lower`), an overbar `~{X}` as a
/// suffix `_n`, a `+` as `_p`, a trailing `-` as `_n`, everything else as `_`; empty when nothing is left.
pub fn ident(text: &str, lower: bool) -> String {
    let mut out = String::new();
    let mut negated = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '~' if chars.peek() == Some(&'{') => {
                chars.next();
                negated = true;
            }
            '~' | '{' | '}' => {}
            '+' => out.push_str("_p_"),
            '-' if chars.peek().is_none() => out.push_str("_n"),
            c if c.is_ascii_alphanumeric() => {
                out.push(if lower { c.to_ascii_lowercase() } else { c });
            }
            _ => out.push('_'),
        }
    }
    if negated {
        out.push_str("_n");
    }
    let mut collapsed = String::with_capacity(out.len());
    for c in out.chars() {
        if c == '_' && collapsed.ends_with('_') {
            continue;
        }
        collapsed.push(c);
    }
    let trimmed = collapsed.trim_matches('_');
    trimmed.to_owned()
}

/// Hands out identifiers unique within one scope.
#[derive(Clone, Debug, Default)]
pub struct Scope {
    taken: BTreeSet<String>,
}

impl Scope {
    pub fn new() -> Scope {
        Scope::default()
    }

    /// Marks a name as used without checking it.
    pub fn reserve(&mut self, name: &str) {
        self.taken.insert(name.to_owned());
    }

    /// A fresh identifier from `base` (already sanitized, may be empty): `fallback` when empty, a `_`
    /// prefix before a digit, a `_` suffix on a reserved word, `_2`, `_3`, .. when taken.
    pub fn fresh(&mut self, base: &str, fallback: &str) -> String {
        let mut name = if base.is_empty() {
            fallback.to_owned()
        } else {
            base.to_owned()
        };
        if name.starts_with(|c: char| c.is_ascii_digit()) {
            name = format!("_{name}");
        }
        if RESERVED.contains(&name.as_str()) {
            name.push('_');
        }
        let mut candidate = name.clone();
        let mut n = 2;
        while self.taken.contains(&candidate) {
            candidate = format!("{name}_{n}");
            n += 1;
        }
        self.taken.insert(candidate.clone());
        candidate
    }
}

/// A Zap string literal of the text itself: a brace would open an expression.
pub fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '{' | '}' => {
                out.push(c);
                out.push(c);
            }
            '\n' | '\r' | '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
