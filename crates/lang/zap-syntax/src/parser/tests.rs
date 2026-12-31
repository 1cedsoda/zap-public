use zap_base::diag::FileId;

use super::super::parse;

/// The codes of the diagnostics with the text they point at.
fn problems(source: &str) -> Vec<(String, String)> {
    let parsed = parse(FileId(0), source);
    assert_eq!(parsed.text(), source);
    parsed
        .diagnostics()
        .iter()
        .map(|d| {
            let text = source.get(d.span.start as usize..d.span.end as usize);
            (d.code.as_str().to_owned(), text.unwrap_or("?").to_owned())
        })
        .collect()
}

fn codes(source: &str) -> Vec<String> {
    problems(source).into_iter().map(|(code, _)| code).collect()
}

#[test]
fn a_statement_with_an_error_does_not_touch_the_next() {
    let source = "module Main() {\n  net match\n  net b\n}\nlet = 3\nlet c = 4\n";
    assert_eq!(codes(source), ["syntax.expected_ident", "syntax.expected_ident"]);
    let file = parse(FileId(0), source).ast();
    assert_eq!(file.stmts.len(), 3);
    assert!(!file.stmts.last().unwrap().broken);
}

#[test]
fn a_reserved_word_in_the_place_of_a_name_is_called_one() {
    let said = |source: &str| parse(FileId(0), source).diagnostics()[0].message.clone();
    assert_eq!(
        said("let can = 1\n"),
        "expected a name or a pattern, found `can`, which is a reserved word"
    );
    assert_eq!(said("net 3\n"), "expected a name, found `3`");
}

#[test]
fn the_logical_operators_of_other_languages_are_named_by_their_words() {
    let said = |source: &str| parse(FileId(0), source).diagnostics()[0].message.clone();
    assert_eq!(
        said("let a = b || c\n"),
        "expected an expression, found `|`: write `or` for `||`"
    );
    assert_eq!(
        said("let a = b && c\n"),
        "expected an expression, found `&`: write `and` for `&&`"
    );
    assert!(
        said("let a = if i % 2 == 0 then 1 else 2\n").ends_with("found `%`: the remainder is `rem(a, b)`")
    );
}

#[test]
fn line_ends_end_statements_outside_brackets_only() {
    assert!(codes("let a = 1 +\n  2\nlet b = f(1,\n  2)\nlet c = x\n  .y\n").is_empty());
    assert_eq!(codes("let a = 1\n  + 2\n"), ["syntax.expected_expression"]);
}

#[test]
fn a_chain_goes_on_behind_its_arrow_only() {
    let body = |line: &str| codes(&format!("module Main() {{\n  {line}\n  net after\n}}\n"));
    assert_eq!(body("connect a -> r ->\n    b"), [""; 0]);
    assert_eq!(body("connect a, b,\n    c"), [""; 0]);
    assert_eq!(body("connect a -> r\n    -> b"), ["syntax.expected_expression"]);
    assert_eq!(body("connect a -> r, b"), ["syntax.unexpected_token"]);
    assert_eq!(body("connect a, r -> b"), ["syntax.unexpected_token"]);
    assert_eq!(body("connect a ->"), ["syntax.expected_expression"]);
    assert_eq!(codes("module A() through a -> b title \"x\" {\n}\n"), [""; 0]);
    assert_eq!(codes("module A() through a {\n}\n"), ["syntax.unexpected_token"]);
}

#[test]
fn an_unclosed_bracket_is_reported_where_it_opens() {
    assert_eq!(
        problems("let list = [1, 2\n"),
        [("syntax.unclosed_delimiter".to_owned(), "[".to_owned())]
    );
    // A statement keyword on the next line is taken for the next statement, unless it is a label.
    assert_eq!(
        codes("let list = f(1,\nlet b = 2\n"),
        ["syntax.unclosed_delimiter"]
    );
    assert!(codes("let list = f(1,\n  net: 2)\n").is_empty());
}

#[test]
fn nesting_has_a_limit() {
    let nested = |n: usize| format!("let deep = {}{}\n", "[".repeat(n), "]".repeat(n));
    assert!(codes(&nested(200)).is_empty());
    assert_eq!(codes(&nested(300)), ["syntax.too_deep"]);
    // Far beyond the limit neither parsing nor dropping the tree overflows the stack.
    assert_eq!(codes(&nested(50_000)), ["syntax.too_deep"]);
}

#[test]
fn every_prefix_and_every_deletion_parses_losslessly() {
    let source = "use a::{b, c}\nmodule M(n: Int = 4) title \"t {n}\" {\n  port p: SPI(n: 2) is A + B { x: 1V .. 2V }\n  \
                  let r: [R; n] = R(v: 1kΩ ± 1%) { a: p, _: nc }\n  match n { 1 => { net a }, _ => 3 }\n  \
                  override r[*]#layout::place@t(b: u) { at: (1mm, 2mm) }\n}\n";
    assert!(codes(source).is_empty(), "{:?}", problems(source));
    for (at, c) in source.char_indices() {
        problems(&source[..at]);
        let without = format!("{}{}", &source[..at], &source[at + c.len_utf8()..]);
        problems(&without);
        // Lowering accepts every broken tree.
        parse(FileId(0), &without).ast();
    }
}
