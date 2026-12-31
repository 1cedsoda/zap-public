//! The machinery of the error-tolerant parser: token access, tree building, newline modes and recovery. The
//! grammar is in [`grammar`].
//!
//! The parser never fails. The first problem of a statement (or of an element of a bracketed list) is reported and
//! puts the parser into recovery, in which every function returns without reporting; the enclosing statement or
//! list then skips to its next element, wraps what it skipped in an `ERROR` node and goes on.

mod grammar;
#[cfg(test)]
mod tests;

use rowan::{Checkpoint, GreenNode, GreenNodeBuilder};
use zap_base::diag::{Code, Diagnostic, FileId, Span};

use super::kind::SyntaxKind::{self, *};
use super::lexer::{self, LexErrorKind, Token, clamp};
use crate::codes;

/// Nesting limit of brackets, blocks and prefix operators (spec section 3.3).
const MAX_DEPTH: u32 = 256;

/// Parses a whole file: the green tree and all syntax diagnostics in source order.
pub(crate) fn parse_text(file: FileId, text: &str) -> (GreenNode, Vec<Diagnostic>) {
    let (tokens, lex_errors) = lexer::lex(text);
    let mut diags: Vec<Diagnostic> = lex_errors
        .iter()
        .map(|e| {
            let span = Span::new(file, e.start, e.end);
            match e.kind {
                LexErrorKind::InvalidCharacter => Diagnostic::error(
                    codes::INVALID_CHARACTER,
                    span,
                    "this character is not part of Zap syntax",
                ),
                LexErrorKind::UnterminatedString => Diagnostic::error(
                    codes::UNTERMINATED_STRING,
                    span,
                    "string literal is not closed before the end of the line",
                ),
            }
        })
        .collect();
    let mut p = Parser::new(file, text, tokens);
    grammar::source_file(&mut p);
    diags.append(&mut p.diags);
    diags.sort_by_key(|d| (d.span.start, d.span.end));
    (p.builder.finish(), diags)
}

struct Parser<'a> {
    src: &'a str,
    file: FileId,
    tokens: Vec<Token>,
    /// For each opening bracket the index of its closing partner.
    partners: Vec<Option<u32>>,
    /// Index of the current token; never trivia, `tokens.len()` at the end.
    pos: usize,
    /// `tokens[..emitted]` are in the tree.
    emitted: usize,
    builder: GreenNodeBuilder<'static>,
    diags: Vec<Diagnostic>,
    /// Innermost last: whether line ends mean nothing here (inside parentheses and brackets).
    free_lines: Vec<bool>,
    /// In the condition of a guard or a module header, where `{` opens the body.
    no_record: bool,
    /// In the title of a header or port, where `is` starts the next clause.
    no_is: bool,
    depth: u32,
    recovering: bool,
    /// Where the current statement or list element starts: a token there is on a new line and still expected.
    begin: usize,
    /// Where the last unclosed bracket was noticed, so that the brackets around it stay silent.
    unclosed_at: Option<usize>,
}

impl<'a> Parser<'a> {
    fn new(file: FileId, src: &'a str, tokens: Vec<Token>) -> Parser<'a> {
        let partners = partners(&tokens);
        let mut p = Parser {
            src,
            file,
            tokens,
            partners,
            pos: 0,
            emitted: 0,
            builder: GreenNodeBuilder::new(),
            diags: Vec::new(),
            free_lines: vec![false],
            no_record: false,
            no_is: false,
            depth: 0,
            recovering: false,
            begin: 0,
            unclosed_at: None,
        };
        p.skip_trivia();
        p
    }

    // ---- token access ---------------------------------------------------------------------------------------

    fn skip_trivia(&mut self) {
        while self.tokens.get(self.pos).is_some_and(|t| t.kind.is_trivia()) {
            self.pos += 1;
        }
    }

    fn kind_at(&self, index: usize) -> SyntaxKind {
        self.tokens.get(index).map_or(EOF, |t| t.kind)
    }

    fn current(&self) -> SyntaxKind {
        self.kind_at(self.pos)
    }

    fn at(&self, kind: SyntaxKind) -> bool {
        self.current() == kind
    }

    fn at_any(&self, kinds: &[SyntaxKind]) -> bool {
        kinds.contains(&self.current())
    }

    /// Index of the `n`-th real token after `from`.
    fn after(&self, from: usize, n: usize) -> usize {
        let mut i = from;
        for _ in 0..n {
            i += 1;
            while self.tokens.get(i).is_some_and(|t| t.kind.is_trivia()) {
                i += 1;
            }
        }
        i.min(self.tokens.len())
    }

    fn nth(&self, n: usize) -> SyntaxKind {
        self.kind_at(self.after(self.pos, n))
    }

    fn text_at(&self, index: usize) -> &'a str {
        self.tokens.get(index).map_or("", |t| t.text(self.src))
    }

    /// The current token is the contextual word `word`.
    fn at_word(&self, word: &str) -> bool {
        self.at(IDENT) && self.text_at(self.pos) == word
    }

    /// Whether a line end lies directly before the token at `index` (or it is the first of the file).
    fn starts_line(&self, index: usize) -> bool {
        for i in (0..index).rev() {
            match self.tokens.get(i) {
                Some(t) if t.kind == WHITESPACE && t.text(self.src).contains('\n') => return true,
                Some(t) if t.kind.is_trivia() => {}
                _ => return false,
            }
        }
        true
    }

    /// The current token does not start a new line, or line ends mean nothing here.
    fn same_line(&self) -> bool {
        self.free_lines.last() == Some(&true) || !self.starts_line(self.pos)
    }

    fn next_starts_line(&self) -> bool {
        self.starts_line(self.after(self.pos, 1))
    }

    /// No trivia between the token at `index` and the one before it.
    fn glued_at(&self, index: usize) -> bool {
        index > 0 && !self.kind_at(index - 1).is_trivia()
    }

    fn glued(&self) -> bool {
        self.glued_at(self.pos)
    }

    fn previous(&self) -> Option<Token> {
        let before = self.tokens.get(..self.pos)?;
        before.iter().rev().find(|t| !t.kind.is_trivia()).copied()
    }

    // ---- building -------------------------------------------------------------------------------------------

    fn emit(&mut self, index: usize) {
        if let Some(t) = self.tokens.get(index) {
            self.builder
                .token(rowan::SyntaxKind(t.kind as u16), t.text(self.src));
        }
        self.emitted = index + 1;
    }

    fn emit_until(&mut self, end: usize) {
        while self.emitted < end {
            self.emit(self.emitted);
        }
    }

    fn bump(&mut self) {
        if self.at(EOF) {
            return;
        }
        self.emit_until(self.pos + 1);
        self.pos += 1;
        self.skip_trivia();
    }

    fn eat(&mut self, kind: SyntaxKind) -> bool {
        let found = self.at(kind);
        if found {
            self.bump();
        }
        found
    }

    fn start(&mut self, kind: SyntaxKind) {
        self.emit_until(self.pos);
        self.builder.start_node(rowan::SyntaxKind(kind as u16));
    }

    fn finish(&mut self) {
        self.builder.finish_node();
    }

    fn node(&mut self, kind: SyntaxKind, content: impl FnOnce(&mut Self)) {
        self.start(kind);
        content(self);
        self.finish();
    }

    fn checkpoint(&mut self) -> Checkpoint {
        self.emit_until(self.pos);
        self.builder.checkpoint()
    }

    /// Like [`Parser::checkpoint`], but comments on lines of their own directly above the current token stay
    /// pending, so that they end up inside the node started here.
    fn checkpoint_attached(&mut self) -> Checkpoint {
        self.emit_until(self.attached_from());
        self.builder.checkpoint()
    }

    fn start_at(&mut self, checkpoint: Checkpoint, kind: SyntaxKind) {
        self.builder
            .start_node_at(checkpoint, rowan::SyntaxKind(kind as u16));
    }

    fn attached(&mut self, kind: SyntaxKind, content: impl FnOnce(&mut Self)) {
        let checkpoint = self.checkpoint_attached();
        self.start_at(checkpoint, kind);
        content(self);
        self.finish();
    }

    /// First index of the run of comments that belongs to the current token.
    fn attached_from(&self) -> usize {
        let mut from = self.pos;
        for i in (self.emitted..self.pos).rev() {
            let Some(t) = self.tokens.get(i) else { break };
            if t.kind == WHITESPACE {
                if t.text(self.src).matches('\n').count() >= 2 {
                    break;
                }
            } else if self.starts_line(i) {
                from = i;
            } else {
                break;
            }
        }
        from
    }

    // ---- modes ----------------------------------------------------------------------------------------------

    /// Runs `content` with the condition modes set to the given values.
    fn with_modes(&mut self, no_record: bool, no_is: bool, content: impl FnOnce(&mut Self)) {
        let saved = (self.no_record, self.no_is);
        (self.no_record, self.no_is) = (no_record, no_is);
        content(self);
        (self.no_record, self.no_is) = saved;
    }

    /// Enters one nesting level; reports and returns false at the limit.
    fn enter(&mut self) -> bool {
        if self.depth >= MAX_DEPTH {
            self.error(codes::TOO_DEEP, "nesting is too deep (256 levels at most)");
            return false;
        }
        self.depth += 1;
        true
    }

    // ---- problems -------------------------------------------------------------------------------------------

    fn current_span(&self) -> Span {
        match self.tokens.get(self.pos) {
            Some(t) => Span::new(self.file, t.start, t.end),
            None => {
                let end = clamp(self.src.len());
                Span::new(self.file, end, end)
            }
        }
    }

    fn report(&mut self, diagnostic: Diagnostic) {
        // A character that is no token is reported by the lexer.
        if !self.recovering && !self.at(UNKNOWN) {
            self.diags.push(diagnostic);
        }
        self.recovering = true;
    }

    fn error(&mut self, code: Code, message: impl Into<String>) {
        self.report(Diagnostic::error(code, self.current_span(), message));
    }

    /// Reports that `expected` is missing: at the current token, or behind the token before when the statement
    /// ended there.
    fn expected(&mut self, code: Code, expected: &str) {
        let ended = self.at(EOF) || self.pos != self.begin && !self.same_line();
        match self.previous() {
            Some(t) if ended => {
                let span = Span::new(self.file, t.end, t.end);
                self.report(Diagnostic::error(code, span, format!("expected {expected}")));
            }
            _ => {
                let found = self.text_at(self.pos);
                let reserved = code == codes::EXPECTED_IDENT && self.current().is_keyword();
                let doubled = code == codes::EXPECTED_EXPRESSION
                    && self.previous().is_some_and(|t| t.kind == self.current());
                let why = if reserved {
                    ", which is a reserved word"
                } else if doubled && self.at(PIPE) {
                    ": write `or` for `||`"
                } else if doubled && self.at(AMP) {
                    ": write `and` for `&&`"
                } else if self.at(PERCENT) {
                    ": the remainder is `rem(a, b)`"
                } else {
                    ""
                };
                self.error(code, format!("expected {expected}, found `{found}`{why}"));
            }
        }
    }

    fn expect(&mut self, kind: SyntaxKind, what: &str) -> bool {
        let found = !self.recovering && self.eat(kind);
        if !found {
            self.expected(codes::UNEXPECTED_TOKEN, what);
        }
        found
    }

    fn unclosed(&mut self, open: Span) {
        if self.unclosed_at != Some(self.pos) {
            let bracket = self.src.get(open.start as usize..open.end as usize).unwrap_or("");
            self.report(Diagnostic::error(
                codes::UNCLOSED_DELIMITER,
                open,
                format!("`{bracket}` is not closed"),
            ));
        }
        self.unclosed_at = Some(self.pos);
        self.recovering = true;
    }

    /// Ends recovery: puts everything up to the next place where `stop` holds outside of brackets into an `ERROR`
    /// node.
    fn skip_until(&mut self, stop: impl Fn(&Self) -> bool) {
        self.recovering = false;
        if self.at(EOF) || stop(self) {
            return;
        }
        self.start(ERROR);
        while !self.at(EOF) && !stop(self) {
            match self.partners.get(self.pos).copied().flatten() {
                Some(partner) => {
                    while self.pos <= partner as usize && !self.at(EOF) {
                        self.bump();
                    }
                }
                None => self.bump(),
            }
        }
        self.finish();
    }
}

/// The closing partner of every opening bracket; a bracket without one gets `None`.
fn partners(tokens: &[Token]) -> Vec<Option<u32>> {
    let mut partners = vec![None; tokens.len()];
    let mut open: Vec<(SyntaxKind, usize)> = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let close = match token.kind {
            L_PAREN => R_PAREN,
            L_BRACK => R_BRACK,
            L_BRACE => R_BRACE,
            STRING_START => STRING_END,
            kind @ (R_PAREN | R_BRACK | R_BRACE | STRING_END) => {
                if let Some(at) = open.iter().rposition(|(close, _)| *close == kind) {
                    if let Some(slot) = open.get(at).and_then(|&(_, o)| partners.get_mut(o)) {
                        *slot = Some(clamp(i));
                    }
                    open.truncate(at);
                }
                continue;
            }
            _ => continue,
        };
        open.push((close, i));
    }
    partners
}
