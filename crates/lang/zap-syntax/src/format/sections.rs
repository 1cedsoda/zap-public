//! The order of statements: imports above declarations, the sections of a module body.

use super::super::kind::SyntaxKind::*;
use super::super::kind::{SyntaxNode, SyntaxToken};
use super::all_tokens;

/// A module gets section comments from this number of sections on ..
pub const COMMENT_SECTIONS: usize = 3;
/// .. if it also has this many statements.
pub const COMMENT_STATEMENTS: usize = 10;

/// The kinds whose bodies are designs, where order means nothing. The bodies of other kinds stay as they are: a `check` or a
/// `test` runs in order, and what a project's own kind does the formatter cannot know.
const DESIGN_KINDS: &[&str] = &["module", "component", "board", "panel"];

/// The sections of a module body, in canonical order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    /// `port`.
    Interface,
    /// `net`.
    Nets,
    /// Instances, values, `with`, `gen`, guards with structure, and the facts about one instance.
    Content,
    /// `connect`.
    Wiring,
    /// Relations, `assert`, patches, fact calls.
    Rules,
    /// `out`.
    Results,
}

impl Section {
    pub const ALL: [Section; 6] = [
        Section::Interface,
        Section::Nets,
        Section::Content,
        Section::Wiring,
        Section::Rules,
        Section::Results,
    ];

    /// The word of the section comment.
    pub fn title(self) -> &'static str {
        match self {
            Section::Interface => "Interface",
            Section::Nets => "Nets",
            Section::Content => "Content",
            Section::Wiring => "Wiring",
            Section::Rules => "Rules",
            Section::Results => "Results",
        }
    }

    /// The section a comment line like `// Nets` announces.
    pub fn of_comment(comment: &str) -> Option<Section> {
        let word = comment.strip_prefix("//")?.trim();
        Section::ALL.into_iter().find(|s| s.title() == word)
    }
}

/// The section of a statement of a module body, from its form alone.
pub fn section_of(statement: &SyntaxNode) -> Section {
    match statement.kind() {
        PORT | PORT_ALL => Section::Interface,
        NET => Section::Nets,
        CONNECT => Section::Wiring,
        OUT => Section::Results,
        LET | WITH | GEN | FOR | IF => Section::Content,
        WHEN => of_blocks(statement),
        EXPR_STMT if statement.children().any(|c| c.kind() == MATCH_EXPR) => of_blocks(statement),
        _ => Section::Rules,
    }
}

/// A guard with structure is content, one with rules only is a rule.
fn of_blocks(statement: &SyntaxNode) -> Section {
    let structure = statement
        .descendants()
        .any(|n| matches!(n.kind(), LET | NET | CONNECT | GEN));
    if structure {
        Section::Content
    } else {
        Section::Rules
    }
}

/// Whether the statements of this block may change places.
pub(super) fn is_sorted_body(block: &SyntaxNode) -> bool {
    let Some(module) = block
        .parent()
        .filter(|p| block.kind() == BLOCK && p.kind() == MODULE)
    else {
        return false;
    };
    // The body of an `extern module` is its signature.
    module.parent().is_none_or(|p| p.kind() != EXTERN)
        && module
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia())
            .is_some_and(|kind| DESIGN_KINDS.contains(&kind.text()))
}

/// `text` with imports and sections in order; line structure inside a statement and indentation stay.
pub(super) fn arrange(root: &SyntaxNode, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut splice = |from: usize, to: usize, new: &str| {
        out.push_str(text.get(at..from).unwrap_or(""));
        out.push_str(new);
        at = to;
    };
    let hoisted = hoist_uses(root, text);
    let body_text = hoisted.as_deref().unwrap_or(text);
    if hoisted.is_some() {
        // Offsets changed: start again from the new text.
        let parsed = super::super::parse(zap_base::diag::FileId(0), body_text);
        return arrange(&parsed.syntax(), body_text);
    }
    for block in root
        .children()
        .filter(|n| n.kind() == MODULE)
        .flat_map(|m| m.children())
        .filter(is_sorted_body)
    {
        if let Some((from, to, new)) = sort_body(&block, text) {
            splice(from, to, &new);
        }
    }
    out.push_str(text.get(at..).unwrap_or(""));
    out
}

/// A statement with everything that moves with it.
struct Chunk {
    section: Section,
    /// The `let` whose instance this fact is about.
    about: Option<String>,
    declares: Vec<String>,
    /// Comments above, the statement, a comment on its last line.
    text: String,
    /// A blank line stood above.
    spaced: bool,
}

/// The text between the braces of `block` in section order; `None` if it is in order already or on one line.
fn sort_body(block: &SyntaxNode, text: &str) -> Option<(usize, usize, String)> {
    let start = usize::from(block.text_range().start()) + 1;
    let end = usize::from(block.text_range().end()).checked_sub(1)?;
    if !text.get(start..end)?.contains('\n') {
        return None;
    }
    let (chunks, had_comment, tail) = chunks(block, text)?;
    if chunks.is_empty() {
        return None;
    }
    let mut ordered = order(chunks);
    let sections = ordered
        .iter()
        .enumerate()
        .filter(|(i, c)| *i == 0 || ordered.get(i - 1).is_some_and(|p| p.section != c.section))
        .count();
    let comments = had_comment || sections >= COMMENT_SECTIONS && ordered.len() >= COMMENT_STATEMENTS;
    let mut out = String::from("\n");
    let mut current = None;
    for (i, chunk) in ordered.iter_mut().enumerate() {
        let new_section = current != Some(chunk.section);
        if i > 0 && (chunk.spaced || new_section && comments) {
            out.push('\n');
        }
        if new_section && comments {
            out.push_str("// ");
            out.push_str(chunk.section.title());
            out.push('\n');
        }
        current = Some(chunk.section);
        out.push_str(&chunk.text);
        out.push('\n');
    }
    if !tail.is_empty() {
        out.push('\n');
        out.push_str(&tail);
        out.push('\n');
    }
    Some((start, end, out))
}

/// The statements of `block`, whether a section comment stood among them, and the comments behind the last one.
fn chunks(block: &SyntaxNode, text: &str) -> Option<(Vec<Chunk>, bool, String)> {
    let mut chunks: Vec<Chunk> = Vec::new();
    let mut had_comment = false;
    let mut comments: Vec<String> = Vec::new();
    let mut spaced = false;
    // Whether the next comment stands on the line of the last statement.
    let mut same_line = false;
    let mut take_comment = |t: &SyntaxToken, comments: &mut Vec<String>| {
        if Section::of_comment(t.text()).is_some() {
            had_comment = true;
        } else {
            comments.push(t.text().trim_end().to_owned());
        }
    };
    for element in block.children_with_tokens() {
        match element {
            rowan::NodeOrToken::Token(t) => match t.kind() {
                WHITESPACE => {
                    let breaks = t.text().matches('\n').count();
                    same_line &= breaks == 0;
                    // A blank line between comments stays with them.
                    if breaks > 1 {
                        if comments.is_empty() {
                            spaced = true;
                        } else {
                            comments.push(String::new());
                        }
                    }
                }
                COMMENT | DOC_COMMENT => match chunks.last_mut() {
                    Some(last) if same_line => {
                        last.text.push(' ');
                        last.text.push_str(t.text().trim_end());
                    }
                    _ => take_comment(&t, &mut comments),
                },
                _ => {}
            },
            rowan::NodeOrToken::Node(node) => {
                // Section comments directly above a statement are inside its node.
                let first = all_tokens(&node).find(|t| !t.kind().is_trivia())?;
                for t in all_tokens(&node).take_while(|t| *t != first) {
                    if t.kind().is_comment() {
                        take_comment(&t, &mut comments);
                    }
                }
                let from = usize::from(first.text_range().start());
                let to = usize::from(node.text_range().end());
                // A blank line that only separated a section comment from the statement goes with the comment.
                while comments.first().is_some_and(String::is_empty) {
                    comments.remove(0);
                    spaced = true;
                }
                let mut lines: Vec<String> = std::mem::take(&mut comments);
                lines.push(text.get(from..to)?.to_owned());
                chunks.push(Chunk {
                    section: section_of(&node),
                    about: fact_subject(&node),
                    declares: declared(&node),
                    text: lines.join("\n"),
                    spaced: std::mem::take(&mut spaced),
                });
                same_line = true;
            }
        }
    }
    while comments.last().is_some_and(String::is_empty) {
        comments.pop();
    }
    Some((chunks, had_comment, comments.join("\n")))
}

fn order(chunks: Vec<Chunk>) -> Vec<Chunk> {
    let (facts, mut ordered): (Vec<Chunk>, Vec<Chunk>) = {
        let declared: Vec<String> = chunks.iter().flat_map(|c| c.declares.clone()).collect();
        chunks
            .into_iter()
            .partition(|c| c.about.as_ref().is_some_and(|name| declared.contains(name)))
    };
    ordered.sort_by_key(|c| c.section);
    // Backwards, so that the facts about one instance keep their order.
    for mut fact in facts.into_iter().rev() {
        let Some(at) = ordered
            .iter()
            .position(|c| c.declares.iter().any(|d| Some(d) == fact.about.as_ref()))
        else {
            continue;
        };
        fact.section = Section::Content;
        fact.spaced = false;
        ordered.insert(at + 1, fact);
    }
    ordered
}

/// The names a `let` declares.
fn declared(node: &SyntaxNode) -> Vec<String> {
    if node.kind() != LET {
        return Vec::new();
    }
    node.children()
        .find(|c| c.kind() == NAME_PAT)
        .map(|p| p.text().to_string())
        .into_iter()
        .collect()
}

/// `r` for a statement `f(r, ..)`.
fn fact_subject(node: &SyntaxNode) -> Option<String> {
    if node.kind() != EXPR_STMT {
        return None;
    }
    let call = node.children().find(|c| c.kind() == CALL_EXPR)?;
    let args = call.children().find(|c| c.kind() == ARG_LIST)?;
    let first = args.children().find(|c| c.kind() == ARG)?;
    let named = first
        .children_with_tokens()
        .any(|e| e.as_token().is_some_and(|t| t.kind() == COLON));
    let subject = first.children().find(|c| c.kind() == NAME_EXPR)?;
    (!named).then(|| subject.text().to_string())
}

/// Moves `use` declarations below another declaration up to the other imports. `None` when nothing moves.
fn hoist_uses(root: &SyntaxNode, text: &str) -> Option<String> {
    let items: Vec<SyntaxNode> = root.children().collect();
    let first_other = items.iter().position(|n| n.kind() != USE)?;
    let late: Vec<&SyntaxNode> = items
        .iter()
        .skip(first_other)
        .filter(|n| n.kind() == USE)
        .collect();
    if late.is_empty() {
        return None;
    }
    let mut cuts = Vec::new();
    let mut moved = Vec::new();
    for node in late {
        let start = usize::from(node.text_range().start());
        let end = end_of_line_comment(node);
        let cut_from = match node.prev_sibling_or_token() {
            Some(rowan::NodeOrToken::Token(t)) if t.kind() == WHITESPACE => {
                usize::from(t.text_range().start())
            }
            _ => start,
        };
        cuts.push((cut_from, end));
        moved.push(text.get(start..end)?);
    }
    let moved = moved.join("\n");
    let (insert_at, insertion) = match first_other.checked_sub(1).and_then(|i| items.get(i)) {
        Some(last_use) => (end_of_line_comment(last_use), format!("\n{moved}")),
        None => (
            usize::from(items.first()?.text_range().start()),
            format!("{moved}\n\n"),
        ),
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push_str(text.get(..insert_at)?);
    out.push_str(&insertion);
    let mut at = insert_at;
    for (from, to) in cuts {
        out.push_str(text.get(at..from)?);
        at = to;
    }
    out.push_str(text.get(at..)?);
    Some(out)
}

/// The end of `node`, or of a comment on its last line.
fn end_of_line_comment(node: &SyntaxNode) -> usize {
    let mut end = usize::from(node.text_range().end());
    let mut next = node.next_sibling_or_token();
    while let Some(rowan::NodeOrToken::Token(t)) = next {
        match t.kind() {
            WHITESPACE if !t.text().contains('\n') => {}
            COMMENT | DOC_COMMENT => {
                end = usize::from(t.text_range().end());
                break;
            }
            _ => break,
        }
        next = t.next_sibling_or_token();
    }
    end
}
