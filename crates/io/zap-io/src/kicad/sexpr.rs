//! KiCad's S-expressions: the lossless tree every KiCad file is (`.kicad_sch`, `.kicad_pcb`, `.kicad_sym`,
//! `.kicad_mod`, `.net`). Symbols and quoted strings stay apart, so a tree written back reads the same.

use zap_base::num::{Angle, Nm};

use crate::kicad::error::KicadError;
use crate::kicad::units::{parse_angle, parse_nm};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Sexpr {
    /// A bare word or number (`segment`, `1.27`, `yes`).
    Atom(String),
    /// A quoted string, unescaped.
    Str(String),
    List(Vec<Sexpr>),
}

/// Reads one S-expression (the whole file); text after it other than whitespace is an error.
pub fn parse(text: &str) -> Result<Sexpr, KicadError> {
    let mut p = Parser {
        bytes: text.as_bytes(),
        text,
        pos: 0,
    };
    p.skip();
    let tree = p.expr()?;
    p.skip();
    if p.pos < p.bytes.len() {
        return Err(KicadError::syntax(p.pos, "end of file".to_owned()));
    }
    Ok(tree)
}

struct Parser<'a> {
    bytes: &'a [u8],
    text: &'a str,
    pos: usize,
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn expr(&mut self) -> Result<Sexpr, KicadError> {
        match self.bytes.get(self.pos) {
            None => Err(KicadError::syntax(self.pos, "an expression".to_owned())),
            Some(b'(') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip();
                    match self.bytes.get(self.pos) {
                        None => return Err(KicadError::syntax(self.pos, "`)`".to_owned())),
                        Some(b')') => {
                            self.pos += 1;
                            return Ok(Sexpr::List(items));
                        }
                        Some(_) => items.push(self.expr()?),
                    }
                }
            }
            Some(b')') => Err(KicadError::syntax(self.pos, "an expression".to_owned())),
            Some(b'"') => {
                self.pos += 1;
                let mut out = String::new();
                let mut start = self.pos;
                loop {
                    match self.bytes.get(self.pos) {
                        None => return Err(KicadError::syntax(self.pos, "`\"`".to_owned())),
                        Some(b'"') => {
                            out.push_str(&self.text[start..self.pos]);
                            self.pos += 1;
                            return Ok(Sexpr::Str(out));
                        }
                        Some(b'\\') => {
                            out.push_str(&self.text[start..self.pos]);
                            let escaped = self.bytes.get(self.pos + 1).copied();
                            match escaped {
                                Some(b'n') => out.push('\n'),
                                Some(b'r') => out.push('\r'),
                                Some(b't') => out.push('\t'),
                                Some(c @ (b'\\' | b'"')) => out.push(char::from(c)),
                                // An unknown escape keeps its backslash, as KiCad's reader does.
                                Some(_) => {
                                    out.push('\\');
                                    self.pos += 1;
                                    start = self.pos;
                                    continue;
                                }
                                None => return Err(KicadError::syntax(self.pos, "`\"`".to_owned())),
                            }
                            self.pos += 2;
                            start = self.pos;
                        }
                        Some(_) => self.pos += 1,
                    }
                }
            }
            Some(_) => {
                let start = self.pos;
                while self.pos < self.bytes.len()
                    && !self.bytes[self.pos].is_ascii_whitespace()
                    && !matches!(self.bytes[self.pos], b'(' | b')' | b'"')
                {
                    self.pos += 1;
                }
                Ok(Sexpr::Atom(self.text[start..self.pos].to_owned()))
            }
        }
    }
}

impl Sexpr {
    pub fn list(head: &str, rest: Vec<Sexpr>) -> Sexpr {
        let mut items = vec![Sexpr::atom(head)];
        items.extend(rest);
        Sexpr::List(items)
    }

    pub fn atom(text: impl Into<String>) -> Sexpr {
        Sexpr::Atom(text.into())
    }

    pub fn string(text: impl Into<String>) -> Sexpr {
        Sexpr::Str(text.into())
    }

    /// The items of a list; empty for an atom.
    pub fn items(&self) -> &[Sexpr] {
        match self {
            Sexpr::List(items) => items,
            _ => &[],
        }
    }

    pub fn items_mut(&mut self) -> Option<&mut Vec<Sexpr>> {
        match self {
            Sexpr::List(items) => Some(items),
            _ => None,
        }
    }

    /// The text of an atom or a string.
    pub fn text(&self) -> Option<&str> {
        match self {
            Sexpr::Atom(t) | Sexpr::Str(t) => Some(t),
            Sexpr::List(_) => None,
        }
    }

    /// The first item of a list when it is an atom: the node's kind (`footprint`, `pad`).
    pub fn head(&self) -> Option<&str> {
        match self.items().first() {
            Some(Sexpr::Atom(t)) => Some(t),
            _ => None,
        }
    }

    /// The `i`-th argument after the head, as text.
    pub fn arg(&self, i: usize) -> Option<&str> {
        self.items().get(i + 1).and_then(Sexpr::text)
    }

    /// The `i`-th argument as a length in millimeters.
    pub fn mm(&self, i: usize) -> Option<Nm> {
        self.arg(i).and_then(parse_nm)
    }

    /// The `i`-th argument as an angle in degrees.
    pub fn angle(&self, i: usize) -> Option<Angle> {
        self.arg(i).and_then(parse_angle)
    }

    /// The first child list with this head.
    pub fn child(&self, head: &str) -> Option<&Sexpr> {
        self.items().iter().find(|s| s.head() == Some(head))
    }

    pub fn child_mut(&mut self, head: &str) -> Option<&mut Sexpr> {
        self.items_mut()?.iter_mut().find(|s| s.head() == Some(head))
    }

    /// Every child list with this head.
    pub fn children<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a Sexpr> + 'a {
        self.items().iter().filter(move |s| s.head() == Some(head))
    }

    /// The first argument of the child `head` (`(layer "F.Cu")` -> `F.Cu`).
    pub fn value(&self, head: &str) -> Option<&str> {
        self.child(head).and_then(|c| c.arg(0))
    }

    /// Whether a bare word is among the arguments (`hide` in KiCad 6), or a child `(word yes)` /
    /// `(word)` says so (KiCad 9's `(hide yes)`, `(power)`).
    pub fn flag(&self, word: &str) -> bool {
        self.items()
            .iter()
            .skip(1)
            .any(|s| matches!(s, Sexpr::Atom(t) if t == word))
            || self
                .child(word)
                .is_some_and(|c| c.arg(0).is_none_or(|v| v == "yes"))
    }

    /// `(at x y [angle])`-like children: the point (KiCad coordinates).
    pub fn point(&self, head: &str) -> Option<(Nm, Nm)> {
        let c = self.child(head)?;
        Some((c.mm(0)?, c.mm(1)?))
    }

    /// Writes the tree as KiCad does: a list on one line when it holds only atoms (or nothing nested
    /// deeper than `(xy ..)` points), otherwise one child per line, indented with tabs.
    pub fn write(&self) -> String {
        let mut out = String::new();
        self.write_into(&mut out, 0);
        out.push('\n');
        out
    }

    fn flat(&self) -> bool {
        let lists = self
            .items()
            .iter()
            .filter(|s| matches!(s, Sexpr::List(_)))
            .count();
        lists == 0
            || lists <= 4
                && self.items().iter().all(|s| match s {
                    Sexpr::List(items) => s.head() == Some("xy") && items.iter().all(|i| i.text().is_some()),
                    _ => true,
                })
    }

    fn write_into(&self, out: &mut String, depth: usize) {
        match self {
            Sexpr::Atom(t) => out.push_str(t),
            Sexpr::Str(t) => out.push_str(&quote(t)),
            Sexpr::List(items) => {
                out.push('(');
                if self.flat() {
                    for (i, item) in items.iter().enumerate() {
                        if i > 0 {
                            out.push(' ');
                        }
                        item.write_into(out, depth + 1);
                    }
                    out.push(')');
                    return;
                }
                let mut first = true;
                for item in items {
                    if first {
                        item.write_into(out, depth + 1);
                        first = false;
                    } else if matches!(item, Sexpr::List(_)) {
                        out.push('\n');
                        for _ in 0..=depth {
                            out.push('\t');
                        }
                        item.write_into(out, depth + 1);
                    } else {
                        out.push(' ');
                        item.write_into(out, depth + 1);
                    }
                }
                out.push('\n');
                for _ in 0..depth {
                    out.push('\t');
                }
                out.push(')');
            }
        }
    }
}

/// A KiCad string literal: in double quotes, with `\` and `"` escaped and line breaks as `\n`.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
