//! Where an instance is declared in the source, and the literal values of that declaration that an
//! inspector can show and edit (`value: 10kΩ ± 1%`). Read from the replica's text with the lexer of
//! zap-syntax; editing a value replaces exactly its bytes, so the rest of the file is untouched.

use std::collections::BTreeMap;
use std::ops::Range;

use zap_protocol::FileState;
use zap_protocol::context::ModuleInfo;
use zap_syntax::SyntaxKind;
use zap_syntax::lexer::{Token, lex};

/// The `let` statement that declares an instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    pub file: String,
    /// Zero-based line of `let`.
    pub line: u32,
    /// The statement on one line (whitespace runs collapsed).
    pub text: String,
    pub values: Vec<SourceValue>,
}

/// A literal quantity of a declaration, with its byte range in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceValue {
    /// The argument name (`value`), or `value 2` for a positional one.
    pub label: String,
    pub text: String,
    pub start: u32,
    pub end: u32,
}

/// The name an instance path is declared under: its last segment without an index (`psu.r[2]` → `r`).
pub fn declared_name(path: &str) -> &str {
    let last = super::tree::segments(path).pop().unwrap_or(path);
    last.split('[').next().unwrap_or(last)
}

/// The declaration of the instance `path`: in the module that `modules` say it stands in, whatever has the same name in
/// others. Without a design it is searched in `root` first, then in the other `.zap` files by path.
pub fn find_declaration(
    files: &BTreeMap<String, FileState>,
    modules: &[ModuleInfo],
    root: &str,
    path: &str,
) -> Option<Declaration> {
    let name = declared_name(path);
    if name.is_empty() {
        return None;
    }
    if modules.iter().any(|m| !m.instances.is_empty()) {
        let module = &module_around(modules, path)?.module;
        let text = &files.get(&module.file)?.text;
        return declaration_within(&module.file, text, name, body_of(text, &module.name)?);
    }
    let mut order: Vec<&String> = files.keys().filter(|p| p.ends_with(".zap")).collect();
    order.sort_by_key(|p| (p.as_str() != root, p.as_str()));
    order
        .into_iter()
        .find_map(|file| declaration_in(file, &files.get(file)?.text, name))
}

/// The module whose body declares the instance `path`; `None` for something inside a part, which the project does not
/// declare.
fn module_around<'m>(modules: &'m [ModuleInfo], path: &str) -> Option<&'m ModuleInfo> {
    let above = match super::tree::segments(path).as_slice() {
        [above @ .., _] => above.join("."),
        [] => return None,
    };
    modules.iter().find(|m| m.instances.contains(&above))
}

/// The bytes between the braces of the module `name`.
fn body_of(text: &str, name: &str) -> Option<Range<u32>> {
    let (tokens, _) = lex(text);
    let mut tokens = tokens.iter().filter(|t| !t.kind.is_trivia());
    let mut before = "";
    tokens.find(|t| {
        let is_declared =
            matches!(before, "module" | "component" | "board" | "panel") && t.text(text) == name;
        before = t.text(text);
        is_declared
    })?;
    let mut depth = 0i32;
    let mut start = None;
    for token in tokens {
        match token.kind {
            SyntaxKind::L_BRACE if depth == 0 => {
                start = Some(token.end);
                depth += 1;
            }
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACK | SyntaxKind::L_BRACE => depth += 1,
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACK | SyntaxKind::R_BRACE => {
                depth -= 1;
                if depth == 0
                    && let Some(start) = start
                {
                    return Some(start..token.start);
                }
            }
            _ => {}
        }
    }
    None
}

/// The first `let <name>` statement of `text`.
pub fn declaration_in(file: &str, text: &str, name: &str) -> Option<Declaration> {
    declaration_within(file, text, name, 0..u32::MAX)
}

fn declaration_within(file: &str, text: &str, name: &str, range: Range<u32>) -> Option<Declaration> {
    let (tokens, _) = lex(text);
    let significant = tokens.iter().copied().filter(|t| !t.kind.is_trivia());
    let significant: Vec<Token> = significant.filter(|t| range.contains(&t.start)).collect();
    let start = significant.windows(2).position(|w| {
        w[0].kind == SyntaxKind::LET_KW && w[1].kind == SyntaxKind::IDENT && w[1].text(text) == name
    })?;
    let first = significant[start];
    // The statement ends at the first line break or `;` outside brackets.
    let mut depth = 0i32;
    let mut end = text.len() as u32;
    for token in tokens.iter().filter(|t| t.start >= first.start) {
        match token.kind {
            SyntaxKind::L_PAREN | SyntaxKind::L_BRACK | SyntaxKind::L_BRACE => depth += 1,
            SyntaxKind::R_PAREN | SyntaxKind::R_BRACK | SyntaxKind::R_BRACE => {
                depth -= 1;
                if depth < 0 {
                    end = token.start;
                    break;
                }
            }
            SyntaxKind::SEMI if depth == 0 => {
                end = token.start;
                break;
            }
            SyntaxKind::WHITESPACE | SyntaxKind::COMMENT if depth == 0 && token.text(text).contains('\n') => {
                end = token.start;
                break;
            }
            _ => {}
        }
    }
    let statement: Vec<Token> = significant
        .iter()
        .copied()
        .filter(|t| t.start >= first.start && t.end <= end)
        .collect();
    let line = text
        .get(..first.start as usize)
        .map_or(0, |before| before.matches('\n').count()) as u32;
    let body = text.get(first.start as usize..end as usize).unwrap_or("");
    Some(Declaration {
        file: file.to_owned(),
        line,
        text: body.split_whitespace().collect::<Vec<_>>().join(" "),
        values: values(&statement, text),
    })
}

/// The literal quantities that stand alone as an argument: `name: 10kΩ`, `(4.7uF)`, `5mA ± 20%`,
/// `3V .. 3.6V`. A quantity inside an expression (`2 * 10k`) is not editable on its own and left out.
fn values(statement: &[Token], text: &str) -> Vec<SourceValue> {
    let kind = |i: usize| statement.get(i).map(|t| t.kind);
    let mut out = Vec::new();
    let mut positional = 0;
    let mut i = 0;
    while i < statement.len() {
        if kind(i) != Some(SyntaxKind::QUANTITY) {
            i += 1;
            continue;
        }
        let before = i.checked_sub(1).and_then(kind);
        let opens = matches!(
            before,
            Some(SyntaxKind::COLON | SyntaxKind::L_PAREN | SyntaxKind::COMMA | SyntaxKind::EQ)
        );
        // A tolerance (`± 1%`) or an upper bound (`.. 3.6V`) belongs to the value.
        let tolerance = kind(i + 1) == Some(SyntaxKind::PLUS_MINUS)
            && matches!(kind(i + 2), Some(SyntaxKind::QUANTITY | SyntaxKind::NUMBER));
        let range = kind(i + 1) == Some(SyntaxKind::DOT2) && kind(i + 2) == Some(SyntaxKind::QUANTITY);
        let last = if tolerance || range { i + 2 } else { i };
        let closes = matches!(
            kind(last + 1),
            None | Some(SyntaxKind::COMMA | SyntaxKind::R_PAREN | SyntaxKind::R_BRACE)
        );
        if opens && closes {
            let label = match (before, i.checked_sub(2).and_then(|j| statement.get(j))) {
                (Some(SyntaxKind::COLON), Some(name)) if name.kind == SyntaxKind::IDENT => {
                    name.text(text).to_owned()
                }
                _ => {
                    positional += 1;
                    format!("#{positional}")
                }
            };
            let (start, end) = (statement[i].start, statement[last].end);
            out.push(SourceValue {
                label,
                text: text.get(start as usize..end as usize).unwrap_or("").to_owned(),
                start,
                end,
            });
        }
        i = last + 1;
    }
    out
}
