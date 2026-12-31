// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The queries fit the grammar and say what they should about a small file.

use std::collections::BTreeMap;

use streaming_iterator::StreamingIterator;
use tree_sitter::{Parser, Query, QueryCursor, Tree};
use tree_sitter_zap::{FOLDS_QUERY, HIGHLIGHTS_QUERY, INDENTS_QUERY, LANGUAGE};
use zap_syntax::SyntaxKind;
use zap_syntax::kind::CONTEXTUAL;

const TEXT: &str = "\
use std::units::*
/// The board.
board Main(n: Int = 2) title \"Main\" {
  port vin: Power is Supply
  net sw
  let r = Resistor(value: 10 kΩ ± 1%) {
    a: vin.vcc
    b: sw
  }
  place(r, at: (1mm, 2mm))
  assert r.value >= 9kΩ and not false
}
";

fn parse(text: &str) -> Tree {
    let mut parser = Parser::new();
    parser.set_language(&LANGUAGE.into()).unwrap();
    parser.parse(text, None).unwrap()
}

/// The captures of `query` in source order: the lines or the text of the node, and the name. Of several on the same node
/// the last pattern counts.
fn captures(query: &str, text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let query = Query::new(&LANGUAGE.into(), query).unwrap_or_else(|e| panic!("{e}"));
    let tree = parse(text);
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(&query, tree.root_node(), text.as_bytes());
    let mut found: BTreeMap<(usize, usize), (usize, String)> = BTreeMap::new();
    while let Some(m) = matches.next() {
        for capture in m.captures() {
            let range = capture.node.byte_range();
            let name = query.capture_names()[capture.index as usize].to_owned();
            let slot = found.entry((range.start, range.end)).or_default();
            if m.pattern_index >= slot.0 {
                *slot = (m.pattern_index, name);
            }
        }
    }
    found
        .into_iter()
        .map(|((start, end), (_, name))| (start..end, name))
        .collect()
}

#[test]
fn highlights() {
    let found = captures(HIGHLIGHTS_QUERY, TEXT);
    let mut from = 0;
    for (word, wanted) in [
        ("use", "keyword.import"),
        ("std", "module"),
        ("/// The board.", "comment.documentation"),
        ("board", "keyword.type"),
        ("Main", "module.definition"),
        ("n", "variable.parameter"),
        ("Int", "type"),
        ("2", "number"),
        ("title", "keyword"),
        ("\"Main\"", "string"),
        ("port", "keyword"),
        ("vin", "variable.member"),
        ("Power", "type"),
        ("is", "keyword"),
        ("Supply", "attribute"),
        ("net", "keyword"),
        ("sw", "variable.member"),
        ("Resistor", "constructor"),
        ("value", "variable.parameter"),
        ("10 kΩ", "number"),
        ("±", "operator"),
        ("a", "property"),
        ("vin", "variable"),
        ("vcc", "property"),
        ("place", "function.call"),
        ("value", "property"),
        ("and", "keyword.operator"),
        ("false", "boolean"),
    ] {
        let at = from + TEXT[from..].find(word).unwrap_or_else(|| panic!("no `{word}`"));
        let name = found.iter().find(|(r, _)| *r == (at..at + word.len()));
        assert_eq!(name.map(|(_, n)| n.as_str()), Some(wanted), "`{word}` at {at}");
        from = at + word.len();
    }
}

#[test]
fn blocks_fold_and_indent() {
    let folds = captures(FOLDS_QUERY, TEXT);
    let first_lines: Vec<&str> = folds
        .iter()
        .filter(|(r, _)| TEXT[r.clone()].contains('\n'))
        .map(|(r, _)| TEXT[..r.start].lines().last().unwrap_or(""))
        .collect();
    assert_eq!(
        first_lines,
        [
            "board Main(n: Int = 2) title \"Main\" ",
            "  let r = Resistor(value: 10 kΩ ± 1%) "
        ]
    );
    let indents = captures(INDENTS_QUERY, TEXT);
    let count = |name: &str| indents.iter().filter(|(_, n)| n == name).count();
    assert!(count("indent.begin") >= 2, "{indents:?}");
}

/// The scanner and the grammar carry the word lists of zap-syntax.
#[test]
fn the_words_are_those_of_zap_syntax() {
    let (grammar, scanner) = (include_str!("../grammar.js"), include_str!("../src/scanner.c"));
    let list = |text: &str, from: &str, quote: char| -> Vec<String> {
        let (_, rest) = text.split_once(from).unwrap();
        let (list, _) = rest.split_once(';').unwrap();
        list.split(quote).skip(1).step_by(2).map(str::to_owned).collect()
    };
    let keywords: Vec<&str> = SyntaxKind::KEYWORDS.iter().map(|(word, _)| *word).collect();
    assert_eq!(list(grammar, "const KEYWORDS = [", '\''), keywords);
    assert_eq!(list(scanner, "KEYWORDS[] = {", '"'), keywords);
    assert_eq!(list(scanner, "CONTEXTUAL[] = {", '"'), CONTEXTUAL);
}

/// The nesting of `text`'s brackets does not change what a half-typed statement does to the ones after it.
#[test]
fn a_mistake_stays_in_its_statement() {
    let tree = parse("board Main() {\n  let r = Resistor(value: )\n  net sw\n}\nfn f(x: Int) -> Int { x }\n");
    assert!(tree.root_node().has_error());
    let shape = tree.root_node().to_sexp();
    assert!(
        shape.contains("(net name:") && shape.contains("(fn name:"),
        "{shape}"
    );
}
