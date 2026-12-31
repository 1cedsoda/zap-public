//! The lexer (spec section 2). Every byte of the input is in exactly one token, so the token
//! texts concatenate to the input. Problems are reported next to the tokens; lexing never stops early.

use super::kind::{CONTEXTUAL, SyntaxKind};

#[cfg(test)]
mod tests;

/// One token: its kind and byte range in the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: SyntaxKind,
    pub start: u32,
    pub end: u32,
}

impl Token {
    pub fn text<'a>(&self, source: &'a str) -> &'a str {
        source.get(self.start as usize..self.end as usize).unwrap_or("")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LexErrorKind {
    InvalidCharacter,
    UnterminatedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexError {
    pub kind: LexErrorKind,
    pub start: u32,
    pub end: u32,
}

/// Splits `source` into tokens. Text past `u32::MAX` bytes becomes one `UNKNOWN` token, because spans are 32-bit.
pub fn lex(source: &str) -> (Vec<Token>, Vec<LexError>) {
    let mut lexer = Lexer {
        src: source,
        pos: 0,
        tokens: Vec::new(),
        errors: Vec::new(),
    };
    let mut limit = source.len().min(u32::MAX as usize);
    while !source.is_char_boundary(limit) {
        limit -= 1;
    }
    lexer.run(limit);
    if source.len() > limit {
        let start = lexer.pos;
        lexer.pos = source.len();
        lexer.push(SyntaxKind::UNKNOWN, start);
        lexer.error(LexErrorKind::InvalidCharacter, start);
    }
    (lexer.tokens, lexer.errors)
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '°'
}

fn is_name_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '°'
}

/// Whether `text` is one word that may stand as a name (it is no hard keyword).
pub fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(is_name_start)
        && chars.all(is_name_continue)
        && SyntaxKind::keyword(text).is_none()
}

/// The length of the string literal at the start of `text` (its opening quote included) and the byte ranges of
/// its interpolated expressions; `None` if it is not closed on its line.
fn scan_string(text: &str) -> Option<(usize, Vec<(usize, usize)>)> {
    let bytes = text.as_bytes();
    let mut holes = Vec::new();
    let mut i = 1;
    let mut depth = 0usize;
    let mut open = 0;
    loop {
        match *bytes.get(i)? {
            b'\n' => return None,
            b'\\' if depth == 0 => {
                // The escaped character may be longer than one byte.
                let escaped = text.get(i + 1..)?.chars().next()?;
                if escaped == '\n' {
                    return None;
                }
                i += 1 + escaped.len_utf8();
                // The braces of `\u{3a9}` open no expression.
                if escaped == 'u' && bytes.get(i) == Some(&b'{') {
                    let digits = text.get(i + 1..)?;
                    let end = digits.find(|c: char| !c.is_ascii_hexdigit())?;
                    if digits.get(end..)?.starts_with('}') {
                        i += end + 2;
                    }
                }
                continue;
            }
            b'{' if depth == 0 && bytes.get(i + 1) == Some(&b'{') => i += 1,
            b'}' if depth == 0 && bytes.get(i + 1) == Some(&b'}') => i += 1,
            b'{' => {
                if depth == 0 {
                    open = i + 1;
                }
                depth += 1;
            }
            b'}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    holes.push((open, i));
                }
            }
            b'"' if depth == 0 => return Some((i + 1, holes)),
            // A string inside an interpolated expression.
            b'"' => {
                i += scan_string(text.get(i..)?)?.0;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
}

struct Lexer<'a> {
    src: &'a str,
    pos: usize,
    tokens: Vec<Token>,
    errors: Vec<LexError>,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        self.src.get(self.pos..).unwrap_or("")
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn eat_while(&mut self, pred: impl Fn(char) -> bool) {
        let rest = self.rest();
        self.pos += rest.find(|c| !pred(c)).unwrap_or(rest.len());
    }

    fn push(&mut self, kind: SyntaxKind, start: usize) {
        self.tokens.push(Token {
            kind,
            start: clamp(start),
            end: clamp(self.pos),
        });
    }

    fn error(&mut self, kind: LexErrorKind, start: usize) {
        self.errors.push(LexError {
            kind,
            start: clamp(start),
            end: clamp(self.pos),
        });
    }

    fn run(&mut self, limit: usize) {
        while self.pos < limit {
            let start = self.pos;
            if self.peek() == Some('"') {
                self.string(start);
                continue;
            }
            let kind = self.token();
            // A comment inside an interpolated expression ends with the expression.
            self.pos = self.pos.min(limit);
            self.push(kind, start);
        }
    }

    /// The pieces of a string and the tokens between them.
    fn string(&mut self, start: usize) {
        let Some((len, holes)) = scan_string(self.rest()) else {
            self.eat_while(|c| c != '\n');
            self.push(SyntaxKind::STRING, start);
            self.error(LexErrorKind::UnterminatedString, start);
            return;
        };
        let mut piece = start;
        for (i, &(from, to)) in holes.iter().enumerate() {
            self.pos = start + from;
            let kind = if i == 0 {
                SyntaxKind::STRING_START
            } else {
                SyntaxKind::STRING_MIDDLE
            };
            self.push(kind, piece);
            self.run(start + to);
            piece = start + to;
        }
        self.pos = start + len;
        let kind = if holes.is_empty() {
            SyntaxKind::STRING
        } else {
            SyntaxKind::STRING_END
        };
        self.push(kind, piece);
    }

    fn token(&mut self) -> SyntaxKind {
        use SyntaxKind::*;
        let start = self.pos;
        let Some(c) = self.peek() else { return EOF };
        self.pos += c.len_utf8();
        match c {
            c if c.is_whitespace() => {
                self.eat_while(char::is_whitespace);
                WHITESPACE
            }
            '/' if self.peek() == Some('/') => {
                let doc = self.rest().starts_with("//") && !self.rest().starts_with("///");
                self.eat_while(|c| c != '\n');
                if doc { DOC_COMMENT } else { COMMENT }
            }
            c if c.is_ascii_digit() => {
                if self.date(start) {
                    DATE
                } else {
                    self.number(start)
                }
            }
            c if is_name_start(c) => {
                self.eat_while(is_name_continue);
                SyntaxKind::keyword(self.src.get(start..self.pos).unwrap_or("")).unwrap_or(IDENT)
            }
            '(' => L_PAREN,
            ')' => R_PAREN,
            '[' => L_BRACK,
            ']' => R_BRACK,
            '{' => L_BRACE,
            '}' => R_BRACE,
            ',' => COMMA,
            ';' => SEMI,
            ':' => self.either(":", COLON2, COLON),
            '.' => self.either(".", DOT2, DOT),
            '=' if self.eat("=") => EQ2,
            '=' => self.either(">", FAT_ARROW, EQ),
            '!' if self.eat("=") => NEQ,
            '<' if self.eat("->") => BI_ARROW,
            '<' => self.either("=", LTE, LT),
            '>' => self.either("=", GTE, GT),
            '+' => self.either("-", PLUS_MINUS, PLUS),
            '-' => self.either(">", THIN_ARROW, MINUS),
            '*' => STAR,
            '/' => SLASH,
            '^' => CARET,
            '&' => AMP,
            '|' => PIPE,
            '±' => PLUS_MINUS,
            '%' => PERCENT,
            '#' => HASH,
            '@' => AT,
            _ => {
                self.error(LexErrorKind::InvalidCharacter, start);
                UNKNOWN
            }
        }
    }

    fn eat(&mut self, text: &str) -> bool {
        let found = self.rest().starts_with(text);
        if found {
            self.pos += text.len();
        }
        found
    }

    fn either(&mut self, second: &str, joined: SyntaxKind, single: SyntaxKind) -> SyntaxKind {
        if self.eat(second) { joined } else { single }
    }

    /// `YYYY-MM-DD`, not followed by a name character or `.`; its first digit is consumed already.
    fn date(&mut self, start: usize) -> bool {
        let text = self.src.get(start..).unwrap_or("");
        let bytes = text.as_bytes();
        let shaped = (0..10).all(|i| {
            bytes.get(i).is_some_and(|b| {
                if i == 4 || i == 7 {
                    *b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
        });
        let after = text.get(10..).and_then(|rest| rest.chars().next());
        if !shaped || after.is_some_and(|c| is_name_continue(c) || c == '.') {
            return false;
        }
        self.pos = start + 10;
        true
    }

    fn number(&mut self, start: usize) -> SyntaxKind {
        self.pos = start + number_len(self.src.get(start..).unwrap_or("")).max(1);
        if self.eat("%") {
            return SyntaxKind::QUANTITY;
        }
        if self.peek().is_some_and(is_name_start) {
            self.eat_while(is_name_continue);
            return SyntaxKind::QUANTITY;
        }
        match self.spaced_suffix() {
            Some(end) => {
                self.pos = end;
                SyntaxKind::QUANTITY
            }
            None => SyntaxKind::NUMBER,
        }
    }

    /// The end of a unit suffix after spaces and tabs (`10 kΩ`, `25 %`): a word that is neither a hard keyword nor
    /// a contextual word and that no `(`, `::` or `:` follows directly.
    fn spaced_suffix(&self) -> Option<usize> {
        let rest = self.rest();
        let word = rest.trim_start_matches([' ', '\t']);
        let start = self.pos + (rest.len() - word.len());
        if start == self.pos {
            return None;
        }
        if word.starts_with('%') {
            return Some(start + 1);
        }
        if !word.starts_with(is_name_start) {
            return None;
        }
        let len = word.find(|c| !is_name_continue(c)).unwrap_or(word.len());
        let (name, after) = word.split_at(len);
        if SyntaxKind::keyword(name).is_some() || CONTEXTUAL.contains(&name) || after.starts_with(['(', ':'])
        {
            return None;
        }
        Some(start + len)
    }
}

/// A byte offset as a 32-bit span offset, saturating (spans are 32-bit, `zap_base::diag`).
pub(crate) fn clamp(pos: usize) -> u32 {
    u32::try_from(pos).unwrap_or(u32::MAX)
}

/// The length in bytes of the number at the start of `text`: digits with `_`, an optional fraction (only
/// when a digit follows the dot, so `0..8` stays a range) and an optional exponent (only when a digit
/// follows `e`, `e+` or `e-`).
pub(crate) fn number_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        from + bytes.get(from..).map_or(0, |rest| {
            rest.iter()
                .take_while(|b| b.is_ascii_digit() || **b == b'_')
                .count()
        })
    };
    let mut end = digits(0);
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end = digits(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
            end = digits(exponent);
        }
    }
    end
}

/// Splits a quantity literal into its number and its unit suffix (`"4.7uF"` into `"4.7"` and `"uF"`). The
/// spaces or tabs of a spaced literal (`"4.7 uF"`) belong to neither part. Which part of the suffix is a
/// prefix is semantic; this split is lexical only.
pub fn split_quantity(text: &str) -> (&str, &str) {
    let i = number_len(text);
    let suffix = text.get(i..).unwrap_or("").trim_start_matches([' ', '\t']);
    (text.get(..i).unwrap_or(text), suffix)
}
