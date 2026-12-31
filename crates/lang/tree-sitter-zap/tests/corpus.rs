// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The grammar against `zap_syntax` over every file of `spec/corpus` and `spec/std`: a text without syntax
//! errors has no `ERROR` node, the same tokens and the same tree.

use std::path::Path;

use tree_sitter::{Node, Parser};
use zap_base::diag::FileId;
use zap_syntax::format::{FormatOptions, Spelling, format_with};
use zap_syntax::{SyntaxKind, SyntaxNode, SyntaxToken, parse};
use zap_test::discover;

/// A node by its name (that of its `SyntaxKind` in snake case) and the bytes from its first to its last token.
type Shape = (String, usize, usize);

/// Named nodes that are tokens in the tree of zap-syntax, or parts of one.
const TOKENS: [&str; 10] = [
    "identifier",
    "number",
    "quantity",
    "date",
    "string",
    "string_content",
    "escape_sequence",
    "interpolation",
    "comment",
    "doc_comment",
];

/// Every text of the corpus and of std with a label, as written and formatted in both spellings.
fn texts() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for dir in ["corpus", "std"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../spec")
            .join(dir);
        let (files, failures) = discover(&path);
        assert!(!files.is_empty() && failures.is_empty(), "{dir}");
        for file in files {
            for case in &file.cases {
                for (path, text) in case.all_files() {
                    let label = format!("{}[{}]/{path}", file.stem(), case.name);
                    for spelling in [Spelling::Unicode, Spelling::Ascii] {
                        let formatted = format_with(text, &FormatOptions { spelling });
                        out.extend(formatted.map(|t| (format!("{label}, {spelling:?}"), t)));
                    }
                    out.push((label, text.to_owned()));
                }
            }
        }
    }
    out
}

fn parser() -> Parser {
    let mut parser = Parser::new();
    parser.set_language(&tree_sitter_zap::LANGUAGE.into()).unwrap();
    parser
}

fn wanted_nodes(node: &SyntaxNode, out: &mut Vec<Shape>) {
    let tokens = || {
        node.descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| !t.kind().is_trivia())
    };
    if let (Some(first), Some(last)) = (tokens().next(), tokens().last()) {
        let (start, end) = (first.text_range().start(), last.text_range().end());
        out.push((
            format!("{:?}", node.kind()).to_lowercase(),
            start.into(),
            end.into(),
        ));
    }
    node.children().for_each(|c| wanted_nodes(&c, out));
}

fn found_nodes(node: Node<'_>, text: &str, out: &mut Vec<Shape>) {
    if node.is_named() && !TOKENS.contains(&node.kind()) && !node.byte_range().is_empty() {
        let kind = match node.kind() {
            "name_pat" if &text[node.byte_range()] == "_" => "wildcard_pat",
            kind => kind,
        };
        out.push((kind.to_owned(), node.start_byte(), node.end_byte()));
    }
    for child in node.children(&mut node.walk()) {
        found_nodes(child, text, out);
    }
}

/// The bytes of every token outside of strings.
fn wanted_tokens(root: &SyntaxNode) -> Vec<(usize, usize)> {
    let is_string = |t: &SyntaxToken| {
        use SyntaxKind::{STRING, STRING_END, STRING_MIDDLE, STRING_START};
        matches!(t.kind(), STRING | STRING_START | STRING_MIDDLE | STRING_END)
    };
    root.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.text().trim().is_empty() && !is_string(t))
        .map(|t| (t.text_range().start().into(), t.text_range().end().into()))
        .collect()
}

fn found_tokens(node: Node<'_>, out: &mut Vec<(usize, usize)>) {
    let in_string = node
        .parent()
        .is_some_and(|p| matches!(p.kind(), "string" | "string_expr" | "interpolation"));
    if node.child_count() == 0 {
        let of_string = node.kind() == "string_content" || node.kind() == "escape_sequence";
        let mark = in_string && matches!(node.kind(), "\"" | "{" | "}");
        if !of_string && !mark && !node.byte_range().is_empty() {
            out.push((node.start_byte(), node.end_byte()));
        }
    }
    for child in node.children(&mut node.walk()) {
        found_tokens(child, out);
    }
}

/// The first place where two lists differ, with the text there.
fn difference<T: PartialEq + std::fmt::Debug>(
    wanted: &[T],
    found: &[T],
    start: impl Fn(&T) -> usize,
    text: &str,
) -> Option<String> {
    let at = (0..wanted.len().max(found.len())).find(|i| wanted.get(*i) != found.get(*i))?;
    let (w, f) = (wanted.get(at), found.get(at));
    let byte = w.or(f).map_or(0, start);
    let line = text[..byte].matches('\n').count();
    let source = text.lines().nth(line).unwrap_or("");
    Some(format!(
        "line {}: wanted {w:?}, found {f:?}\n    {source}",
        line + 1
    ))
}

#[test]
fn the_corpus_and_std_parse_like_in_zap_syntax() {
    let mut parser = parser();
    let (mut sound, mut failures) = (0, Vec::new());
    for (label, text) in texts() {
        let wanted = parse(FileId(0), &text);
        if wanted.has_errors() {
            continue;
        }
        sound += 1;
        let tree = parser.parse(&text, None).unwrap();
        let root = tree.root_node();
        let (mut nodes, mut other_nodes) = (Vec::new(), Vec::new());
        wanted_nodes(&wanted.syntax(), &mut nodes);
        found_nodes(root, &text, &mut other_nodes);
        // The root covers the comments at the ends of the file here and not there.
        nodes.retain(|n| n.0 != "source_file");
        other_nodes.retain(|n| n.0 != "source_file");
        let mut tokens = Vec::new();
        found_tokens(root, &mut tokens);
        let problem = difference(&nodes, &other_nodes, |n| n.1, &text)
            .or_else(|| difference(&wanted_tokens(&wanted.syntax()), &tokens, |t| t.0, &text))
            .or_else(|| root.has_error().then(|| "a syntax error".to_owned()));
        failures.extend(problem.map(|p| format!("{label}: {p}")));
    }
    assert!(sound > 900, "only {sound} texts");
    assert!(
        failures.is_empty(),
        "{} of {sound} texts:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
