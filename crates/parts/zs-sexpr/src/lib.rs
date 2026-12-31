//! A small S-expression reader and writer, enough for KiCad (`.kicad_mod`, `.kicad_sym`) and LibrePCB
//! (`.lp`) files: lists, bare atoms and quoted strings with backslash escapes.

use std::fmt::Write as _;

#[derive(Clone, Debug, PartialEq)]
pub enum Sexpr {
    Atom(String),
    Str(String),
    List(Vec<Sexpr>),
}

#[derive(Debug, PartialEq)]
pub struct ParseError {
    pub offset: usize,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for ParseError {}

pub fn parse(text: &str) -> Result<Sexpr, ParseError> {
    let bytes = text.as_bytes();
    let mut pos = 0;
    skip_ws(bytes, &mut pos);
    let v = parse_one(text, bytes, &mut pos)?;
    Ok(v)
}

fn skip_ws(b: &[u8], pos: &mut usize) {
    while *pos < b.len() && b[*pos].is_ascii_whitespace() {
        *pos += 1;
    }
}

fn parse_one(text: &str, b: &[u8], pos: &mut usize) -> Result<Sexpr, ParseError> {
    let err = |offset: usize, m: &str| ParseError {
        offset,
        message: m.to_owned(),
    };
    if *pos >= b.len() {
        return Err(err(*pos, "unexpected end"));
    }
    match b[*pos] {
        b'(' => {
            *pos += 1;
            let mut items = Vec::new();
            loop {
                skip_ws(b, pos);
                if *pos >= b.len() {
                    return Err(err(*pos, "unclosed list"));
                }
                if b[*pos] == b')' {
                    *pos += 1;
                    return Ok(Sexpr::List(items));
                }
                items.push(parse_one(text, b, pos)?);
            }
        }
        b'"' => {
            *pos += 1;
            let mut s = String::new();
            let start = *pos;
            let mut chunk_start = start;
            while *pos < b.len() {
                match b[*pos] {
                    b'"' => {
                        s.push_str(&text[chunk_start..*pos]);
                        *pos += 1;
                        return Ok(Sexpr::Str(s));
                    }
                    b'\\' if *pos + 1 < b.len() => {
                        s.push_str(&text[chunk_start..*pos]);
                        let c = b[*pos + 1];
                        s.push(match c {
                            b'n' => '\n',
                            b't' => '\t',
                            other => other as char,
                        });
                        *pos += 2;
                        chunk_start = *pos;
                    }
                    _ => *pos += 1,
                }
            }
            Err(err(start, "unclosed string"))
        }
        b')' => Err(err(*pos, "unexpected )")),
        _ => {
            let start = *pos;
            while *pos < b.len() && !b[*pos].is_ascii_whitespace() && b[*pos] != b'(' && b[*pos] != b')' {
                *pos += 1;
            }
            Ok(Sexpr::Atom(text[start..*pos].to_owned()))
        }
    }
}

impl Sexpr {
    pub fn list(head: &str, items: Vec<Sexpr>) -> Sexpr {
        let mut v = vec![Sexpr::Atom(head.to_owned())];
        v.extend(items);
        Sexpr::List(v)
    }
    pub fn atom(s: impl Into<String>) -> Sexpr {
        Sexpr::Atom(s.into())
    }
    pub fn str(s: impl Into<String>) -> Sexpr {
        Sexpr::Str(s.into())
    }
    pub fn num(v: f64) -> Sexpr {
        let s = format!("{:.6}", v);
        let s = s.trim_end_matches('0').trim_end_matches('.');
        Sexpr::Atom(if s == "-0" { "0".into() } else { s.to_owned() })
    }

    /// The head atom of a list: `footprint` for `(footprint "X" ...)`.
    pub fn head(&self) -> Option<&str> {
        match self {
            Sexpr::List(v) => match v.first() {
                Some(Sexpr::Atom(a)) => Some(a),
                _ => None,
            },
            _ => None,
        }
    }

    pub fn items(&self) -> &[Sexpr] {
        match self {
            Sexpr::List(v) => v,
            _ => &[],
        }
    }

    /// Arguments after the head.
    pub fn args(&self) -> &[Sexpr] {
        self.items().get(1..).unwrap_or(&[])
    }

    /// Atom or string text.
    pub fn text(&self) -> Option<&str> {
        match self {
            Sexpr::Atom(s) | Sexpr::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn f64(&self) -> Option<f64> {
        self.text()?.parse().ok()
    }

    /// The first child list with this head.
    pub fn get(&self, head: &str) -> Option<&Sexpr> {
        self.args().iter().find(|c| c.head() == Some(head))
    }

    /// All child lists with this head.
    pub fn all<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a Sexpr> + 'a {
        self.args().iter().filter(move |c| c.head() == Some(head))
    }

    /// The nth argument's text.
    pub fn arg(&self, n: usize) -> Option<&str> {
        self.args().get(n)?.text()
    }

    pub fn argf(&self, n: usize) -> Option<f64> {
        self.args().get(n)?.f64()
    }

    /// `(head a b ...)` → the numbers of a child list (`(at 1 2 90)` → [1, 2, 90]).
    pub fn nums(&self, head: &str) -> Vec<f64> {
        self.get(head)
            .map(|c| c.args().iter().filter_map(Sexpr::f64).collect())
            .unwrap_or_default()
    }

    /// Whether a bare atom appears among the arguments (`(pin passive line ...)` has `passive`).
    pub fn has_atom(&self, atom: &str) -> bool {
        self.args()
            .iter()
            .any(|a| matches!(a, Sexpr::Atom(s) if s == atom))
    }

    /// Pretty-printed, one nested list per line, like KiCad writes its files.
    pub fn to_pretty(&self) -> String {
        let mut out = String::new();
        write_pretty(self, 0, &mut out);
        out.push('\n');
        out
    }
}

fn simple(s: &Sexpr) -> bool {
    s.items().iter().all(|c| !matches!(c, Sexpr::List(_)))
}

fn write_atom(s: &Sexpr, out: &mut String) {
    match s {
        Sexpr::Atom(a) => out.push_str(a),
        Sexpr::Str(t) => {
            out.push('"');
            for c in t.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Sexpr::List(_) => {}
    }
}

fn write_flat(s: &Sexpr, out: &mut String) {
    match s {
        Sexpr::List(v) => {
            out.push('(');
            for (i, c) in v.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                write_flat(c, out);
            }
            out.push(')');
        }
        other => write_atom(other, out),
    }
}

fn write_pretty(s: &Sexpr, depth: usize, out: &mut String) {
    let Sexpr::List(v) = s else {
        write_atom(s, out);
        return;
    };
    let nested_deep = v.iter().any(|c| matches!(c, Sexpr::List(_)) && !simple(c));
    if simple(s) || (!nested_deep && v.len() <= 6) {
        write_flat(s, out);
        return;
    }
    out.push('(');
    let mut first = true;
    for c in v {
        if matches!(c, Sexpr::List(_)) {
            out.push('\n');
            let _ = write!(out, "{}", "  ".repeat(depth + 1));
            write_pretty(c, depth + 1, out);
        } else {
            if !first {
                out.push(' ');
            }
            write_atom(c, out);
        }
        first = false;
    }
    out.push('\n');
    let _ = write!(out, "{}", "  ".repeat(depth));
    out.push(')');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_writes_back() {
        let t = r#"(footprint "SOT-23-5" (layer "F.Cu") (pad "1" smd roundrect (at -1.1375 -0.95) (size 1.325 0.6)) (descr "a \"q\""))"#;
        let s = parse(t).unwrap();
        assert_eq!(s.head(), Some("footprint"));
        assert_eq!(s.arg(0), Some("SOT-23-5"));
        let pad = s.get("pad").unwrap();
        assert!(pad.has_atom("smd"));
        assert_eq!(pad.nums("at"), vec![-1.1375, -0.95]);
        assert_eq!(s.get("descr").unwrap().arg(0), Some("a \"q\""));
        let again = parse(&s.to_pretty()).unwrap();
        assert_eq!(again, s);
    }
}
