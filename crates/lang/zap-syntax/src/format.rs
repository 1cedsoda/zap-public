//! The canonical formatter.
//!
//! - The line structure of a statement is the author's: lines are neither joined nor split. Indentation, the
//!   spaces between tokens, blank lines (at most one, none next to a bracket) and the end of the file are canonical.
//! - `use` declarations stand above the others, in their order.
//! - The statements of a design module stand in *sections* ([`Section`], spec section 6.1): interface, nets, content,
//!   wiring, rules, results. A statement in another section is moved, with the comments that belong to it; within a
//!   section the order stays, so a chain of `transform`s keeps its meaning. A fact call about one instance (`purpose(r, ..)`)
//!   follows the `let` of that instance.
//! - A section comment (`// Nets`) stands above each section of a module with at least [`COMMENT_SECTIONS`] sections and
//!   [`COMMENT_STATEMENTS`] statements, and of every module that has one already.
//! - Tokens keep their spelling unless [`FormatOptions::spelling`] asks for ASCII or Unicode.
//!
//! A file with syntax errors is not formatted. The result is checked against the input: the same statements with the
//! same tokens and the same comments; should that fail, nothing is returned rather than a changed file.

use std::borrow::Cow;

use zap_base::diag::{FileId, TextEdit};

use super::kind::SyntaxKind::{self, *};
use super::kind::{SyntaxNode, SyntaxToken};
use super::{lexer, parse};
use crate::spelling;
pub use crate::spelling::Spelling;

mod sections;
#[cfg(test)]
mod tests;

pub use sections::{COMMENT_SECTIONS, COMMENT_STATEMENTS, Section, section_of};

const INDENT: &str = "  ";

/// Options of [`format_with`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FormatOptions {
    pub spelling: Spelling,
}

/// Formats `text`, keeping every token's spelling as written. `None` when the text has syntax errors.
pub fn format(text: &str) -> Option<String> {
    format_with(text, &FormatOptions::default())
}

/// Formats `text` with `options`. `None` when the text has syntax errors.
pub fn format_with(text: &str, options: &FormatOptions) -> Option<String> {
    let parsed = parse(FileId(0), text);
    if parsed.has_errors() {
        return None;
    }
    let arranged = sections::arrange(&parsed.syntax(), text);
    // A text is read again only where it became another one.
    let read = |new: &str, old: &str| (new != old).then(|| parse(FileId(0), new));
    let moved = read(&arranged, text);
    let in_order = moved.as_ref().unwrap_or(&parsed);
    if in_order.has_errors() {
        return None;
    }
    let out = print(&in_order.syntax(), &arranged, options.spelling);
    let printed = read(&out, &arranged);
    if moved.is_none() && printed.is_none() {
        return Some(out);
    }
    let check = printed.as_ref().unwrap_or(in_order);
    (!check.has_errors() && content(&check.syntax()) == content(&parsed.syntax())).then_some(out)
}

/// [`format`] of `canonical`, a text that it made, after `edit`: in no more time than the statement takes, where the edit
/// is to the right of the `=` of a `let` on one line of a body. `None` anywhere else, and for a syntax error.
pub fn format_after(canonical: &str, edit: &TextEdit) -> Option<String> {
    let (start, end) = (edit.start as usize, edit.end as usize);
    let (before, behind) = (canonical.get(..start)?, canonical.get(end..)?);
    let from = before.rfind('\n')? + 1;
    let to = end + behind.find('\n')?;
    let old = canonical.get(from..to)?;
    let (head, tail) = (canonical.get(from..start)?, canonical.get(end..to)?);
    let is_let = head.starts_with("  let ") && head.contains('=');
    let above = canonical.get(..from)?;
    let below = canonical.get(to + 1..)?;
    // On a line further in a statement goes on.
    if !is_let || old.contains('\n') || below.starts_with("   ") {
        return None;
    }
    let was = alone(old)?;
    let (name, now) = alone(&format!("{head}{}{tail}", edit.insert))?;
    // Under the same name the statement keeps its place, and what is about it.
    (was == (name, old.to_owned())).then(|| format!("{above}{now}\n{below}"))
}

/// The name and the canonical form of a `let` that is one line of a body, and that line alone.
fn alone(line: &str) -> Option<(String, String)> {
    const OPEN: &str = "module M {\n";
    const CLOSE: &str = "\n}\n";
    if line.contains('\n') {
        return None;
    }
    let text = format!("{OPEN}{line}{CLOSE}");
    let parsed = parse(FileId(0), &text).syntax();
    let mut items = parsed.children();
    let module = items.next().filter(|_| items.next().is_none())?;
    let block = module.children().find(|n| n.kind() == BLOCK)?;
    let mut statements = block.children();
    let statement = statements.next().filter(|_| statements.next().is_none())?;
    let name = statement
        .children()
        .find(|n| statement.kind() == LET && n.kind() == NAME_PAT)?;
    let out = format(&text)?;
    let line = out.strip_prefix(OPEN)?.strip_suffix(CLOSE)?;
    (!line.contains('\n')).then(|| (name.text().to_string(), line.to_owned()))
}

/// The node printed on one line with canonical spacing; comments are dropped and line ends become spaces.
pub fn inline(node: &SyntaxNode) -> String {
    let mut out = String::new();
    let mut prev: Option<SyntaxToken> = None;
    for token in all_tokens(node).filter(|t| !t.kind().is_trivia()) {
        if prev
            .as_ref()
            .is_some_and(|p| needs_space(p, &token, Spelling::Keep))
        {
            out.push(' ');
        }
        out.push_str(&printed(&token, Spelling::Keep));
        prev = Some(token);
    }
    out
}

fn all_tokens(node: &SyntaxNode) -> impl Iterator<Item = SyntaxToken> + use<> {
    node.descendants_with_tokens().filter_map(|e| e.into_token())
}

// ---- printing ------------------------------------------------------------------------------------------------------

struct Tok {
    token: SyntaxToken,
    /// Line ends between the token before and this one.
    breaks: usize,
}

fn print(root: &SyntaxNode, text: &str, spelling: Spelling) -> String {
    let line_ends: Vec<usize> = text.match_indices('\n').map(|(i, _)| i).collect();
    let line_of =
        |token: &SyntaxToken| line_ends.partition_point(|&p| p < usize::from(token.text_range().start()));

    let mut toks = Vec::new();
    let mut breaks = 0;
    for token in all_tokens(root) {
        if token.kind() == WHITESPACE {
            breaks += token.text().matches('\n').count();
        } else {
            toks.push(Tok { token, breaks });
            breaks = 0;
        }
    }

    let mut indents = vec![0usize; line_ends.len() + 1];
    let mut out = String::with_capacity(text.len());
    let mut prev: Option<&SyntaxToken> = None;
    for (i, Tok { token, breaks }) in toks.iter().enumerate() {
        match prev {
            Some(prev) if *breaks == 0 => {
                if needs_space(prev, token, spelling) {
                    out.push(' ');
                }
            }
            _ => {
                if let Some(prev) = prev {
                    out.push('\n');
                    if *breaks > 1 && !is_opener(prev) && closed_by(token).is_none() {
                        out.push('\n');
                    }
                }
                let level = indent(&toks, i, &indents, &line_of);
                if let Some(slot) = indents.get_mut(line_of(token)) {
                    *slot = level;
                }
                out.push_str(&INDENT.repeat(level));
            }
        }
        out.push_str(&printed(token, spelling));
        prev = Some(token);
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// The text of a token in `spelling`; a quantity also loses the spaces between its number and its suffix.
fn printed(token: &SyntaxToken, spelling: Spelling) -> Cow<'_, str> {
    match token.kind() {
        PLUS_MINUS => Cow::Borrowed(spelling::plus_minus_text(token.text(), spelling)),
        QUANTITY => Cow::Owned(spelling::quantity_text(token.text(), spelling)),
        COMMENT | DOC_COMMENT => Cow::Borrowed(token.text().trim_end()),
        _ => Cow::Borrowed(token.text()),
    }
}

fn indent(toks: &[Tok], i: usize, indents: &[usize], line_of: &dyn Fn(&SyntaxToken) -> usize) -> usize {
    let Some(Tok { token, .. }) = toks.get(i) else {
        return 0;
    };
    let indent_of = |t: &SyntaxToken| indents.get(line_of(t)).copied().unwrap_or(0);

    // A line that starts with closing brackets lines up with the line that opened the outermost of them.
    let outermost = toks
        .iter()
        .skip(i)
        .enumerate()
        .take_while(|(n, t)| *n == 0 || t.breaks == 0)
        .map_while(|(_, t)| closed_by(&t.token))
        .last();
    if let Some(container) = outermost {
        return opener_of(&container).map_or(0, |o| indent_of(&o));
    }

    // One level more than the line that opened the innermost container around the token, and another one for
    // the later lines of a statement or element.
    let scope = token
        .parent_ancestors()
        .find(|n| opener_of(n).is_some_and(|o| o != *token));
    let base = scope
        .as_ref()
        .and_then(opener_of)
        .map_or(0, |o| indent_of(&o) + 1);
    let element = token
        .parent_ancestors()
        .take_while(|n| Some(n) != scope.as_ref() && n.parent().is_some())
        .last();
    let continues = element.is_some_and(|e| {
        all_tokens(&e)
            .find(|t| !t.kind().is_trivia())
            .is_some_and(|first| first.text_range().start() < token.text_range().start())
    });
    base + usize::from(continues)
}

/// The opening bracket of a node that is one bracketed group.
fn opener_of(node: &SyntaxNode) -> Option<SyntaxToken> {
    let bracketed = matches!(
        node.kind(),
        BLOCK
            | TABLE
            | USE_LIST
            | PARAM_LIST
            | FIELD_LIST
            | VARIANT_LIST
            | MEMBER_LIST
            | MEANING_BODY
            | GENERICS
            | TYPE_ARGS
            | LIST_TYPE
            | MAP_TYPE
            | TUPLE_TYPE
            | PAREN_EXPR
            | TUPLE_EXPR
            | LIST_EXPR
            | RECORD
            | ARG_LIST
            | INDEX_LIST
            | ARM_LIST
            | LAMBDA_PARAMS
            | TUPLE_PAT
    );
    // These hold their brackets next to other tokens.
    let mixed = matches!(
        node.kind(),
        EXCLUSIVE | FACETS_CLAUSE | CAN_CLAUSE | MODULE_TYPE | SIGNATURE_PART | CALL_PAT | RECORD_PAT
    );
    let mut direct = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let is_open = |t: &SyntaxToken| matches!(t.kind(), L_BRACE | L_PAREN | L_BRACK | LT);
    if bracketed {
        direct.next().filter(is_open)
    } else if mixed {
        direct.find(is_open)
    } else {
        None
    }
}

/// The group that `token` closes.
fn closed_by(token: &SyntaxToken) -> Option<SyntaxNode> {
    if !matches!(token.kind(), R_BRACE | R_PAREN | R_BRACK | GT) {
        return None;
    }
    let parent = token.parent()?;
    opener_of(&parent).map(|_| parent)
}

fn is_opener(token: &SyntaxToken) -> bool {
    token
        .parent()
        .and_then(|p| opener_of(&p))
        .is_some_and(|o| o == *token)
}

// ---- spacing --------------------------------------------------------------------------------------------------------

/// Whether a space goes between two tokens on one line: the canonical rule, and wherever gluing would lex
/// differently.
fn needs_space(a: &SyntaxToken, b: &SyntaxToken, spelling: Spelling) -> bool {
    let in_string = |t: &SyntaxToken| matches!(t.kind(), STRING_START | STRING_MIDDLE | STRING_END);
    if in_string(a) && a.kind() != STRING_END || in_string(b) && b.kind() != STRING_START {
        return false;
    }
    space_rule(a, b) || !glue_safe(a, b, spelling)
}

fn glue_safe(a: &SyntaxToken, b: &SyntaxToken, spelling: Spelling) -> bool {
    // Pieces of strings do not lex alone, and nothing that touches them can merge with them.
    let punctuation = |k: SyntaxKind| !k.is_word() && !matches!(k, NUMBER | QUANTITY | DATE);
    if matches!(a.kind(), STRING | STRING_END) || matches!(b.kind(), STRING | STRING_START) {
        return punctuation(a.kind()) && punctuation(b.kind());
    }
    let joined = format!("{}{}", printed(a, spelling), printed(b, spelling));
    let (tokens, errors) = lexer::lex(&joined);
    errors.is_empty() && matches!(tokens.as_slice(), [x, y] if x.kind == a.kind() && y.kind == b.kind())
}

fn space_rule(a: &SyntaxToken, b: &SyntaxToken) -> bool {
    let (ka, kb) = (a.kind(), b.kind());
    let parent = |t: &SyntaxToken| t.parent().map_or(ERROR, |p| p.kind());
    let (pa, pb) = (parent(a), parent(b));
    if kb.is_comment() {
        return true;
    }
    if matches!(ka, L_PAREN | L_BRACK) || matches!(kb, R_PAREN | R_BRACK | COMMA | SEMI | COLON) {
        return false;
    }
    if ka == L_BRACE && pa == MAP_TYPE || kb == R_BRACE && pb == MAP_TYPE {
        return false;
    }
    if matches!(ka, COMMA | SEMI | COLON | USE_KW) {
        return true;
    }
    // `port ..inner`, and the glue inside paths and fact identities.
    if ka == PORT_KW && kb == DOT2 {
        return true;
    }
    if matches!(ka, COLON2 | DOT | HASH | AT | CARET) || matches!(kb, COLON2 | DOT | AT | CARET) {
        return false;
    }
    if kb == HASH {
        return b.parent().and_then(|p| p.first_token()).as_ref() == Some(b);
    }
    if pa == USE && matches!(ka, DOT2 | SLASH) || pb == USE && kb == SLASH {
        return false;
    }
    if ka == L_BRACE || kb == R_BRACE {
        // `{}` and `{ a }`; a map from strings or keys is written like the others.
        return !(ka == L_BRACE && kb == R_BRACE) && !is_tight_map(a, b);
    }
    if kb == L_BRACE {
        return true;
    }
    let angle = |k| matches!(k, GENERICS | TYPE_ARGS);
    if kb == LT && angle(pb) || ka == LT && angle(pa) || kb == GT && angle(pb) {
        return false;
    }
    // Lists that belong to the word before them.
    if kb == L_PAREN && matches!(pb, ARG_LIST | PARAM_LIST | FACT_MARKER | MODULE_TYPE | CALL_PAT) {
        return false;
    }
    if kb == L_BRACK && pb == INDEX_LIST {
        return false;
    }
    if ka == MINUS && matches!(pa, PREFIX_EXPR | LITERAL_PAT)
        || matches!(ka, PLUS | MINUS) && pa == TOLERANCE_EXPR
    {
        return false;
    }
    // `..rest`, but `a .. b`.
    if ka == DOT2 && matches!(pa, PARAM | RECORD_ENTRY | PORT_ALL) {
        return false;
    }
    // `index[0..n]` and `for i in 0..3`: a range of plain counts is tight if it is written so.
    if (ka == DOT2 && pa == BINARY_EXPR || kb == DOT2 && pb == BINARY_EXPR) && is_count_range(a, b) {
        return false;
    }
    true
}

/// Next to the brace of a record whose entries are all `key: value` and that stands alone (`{"L1": "L2"}`): written
/// without spaces, as its type is.
fn is_tight_map(a: &SyntaxToken, b: &SyntaxToken) -> bool {
    let brace = if a.kind() == L_BRACE { a } else { b };
    let Some(record) = brace.parent().filter(|p| p.kind() == RECORD) else {
        return false;
    };
    let alone = record.parent().is_some_and(|p| {
        matches!(
            p.kind(),
            ARG | PARAM | FIELD_DEF | LET | ENTRY | RECORD_ENTRY | PREFIXES
        )
    });
    let first = record.children().next();
    alone && first.is_some_and(|e| e.children().next().is_some_and(|k| k.kind() == LITERAL))
}

/// `0..3`, `i..n`: both ends of the range around `..` are one token that is no quantity.
fn is_count_range(a: &SyntaxToken, b: &SyntaxToken) -> bool {
    let dots = if a.kind() == DOT2 { a } else { b };
    let Some(range) = dots.parent() else { return false };
    range.children().count() == 2
        && range.children().all(|c| {
            matches!(c.kind(), LITERAL | NAME_EXPR)
                && all_tokens(&c).all(|t| matches!(t.kind(), NUMBER | IDENT))
        })
}

// ---- the check -----------------------------------------------------------------------------------------------------

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone)]
enum Shape {
    Node(SyntaxKind, Vec<Shape>),
    Token(SyntaxKind, String),
}

/// What formatting must keep: the tree without white space, every token in ASCII spelling, with the declarations of
/// the file and the statements of a design module as sorted lists; the transforms of each body in order; and the
/// comments, without section comments, as a sorted list.
fn content(root: &SyntaxNode) -> (Shape, Vec<String>, Vec<String>) {
    let mut comments: Vec<String> = all_tokens(root)
        .filter(|t| t.kind().is_comment() && Section::of_comment(t.text()).is_none())
        .map(|t| printed(&t, Spelling::Keep).into_owned())
        .collect();
    comments.sort();
    let ordered = root
        .descendants()
        .filter(|n| n.kind() == TRANSFORM)
        .map(|n| inline_ascii(&n))
        .collect();
    (shape(root), ordered, comments)
}

fn inline_ascii(node: &SyntaxNode) -> String {
    all_tokens(node)
        .filter(|t| !t.kind().is_trivia())
        .map(|t| printed(&t, Spelling::Ascii).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

fn shape(node: &SyntaxNode) -> Shape {
    let sorted = node.kind() == SOURCE_FILE || sections::is_sorted_body(node);
    let mut parts: Vec<Shape> = node
        .children_with_tokens()
        .filter_map(|element| match element {
            rowan::NodeOrToken::Node(n) => Some(shape(&n)),
            rowan::NodeOrToken::Token(t) if t.kind().is_trivia() => None,
            // Between statements that move, a `;` becomes a line end.
            rowan::NodeOrToken::Token(t) if sorted && t.kind() == SEMI => None,
            rowan::NodeOrToken::Token(t) => {
                Some(Shape::Token(t.kind(), printed(&t, Spelling::Ascii).into_owned()))
            }
        })
        .collect();
    if sorted {
        parts.sort();
    }
    Shape::Node(node.kind(), parts)
}
