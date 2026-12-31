use super::*;

fn formatted(source: &str) -> String {
    let out = format(source).unwrap_or_else(|| panic!("not formatted: {source}"));
    assert_eq!(format(&out).as_deref(), Some(out.as_str()), "not idempotent");
    out
}

#[test]
fn spacing_and_indentation() {
    assert_eq!(
        formatted(
            "module   Main( n:Int=4 ){\nlet r:[R;n]=R( value:4.7 kΩ±1 % ){a:p,_:nc}\n\n\n\n  connect a,b\n}"
        ),
        "module Main(n: Int = 4) {\n  let r: [R; n] = R(value: 4.7kΩ ± 1%) { a: p, _: nc }\n\n  connect a, b\n}\n"
    );
}

#[test]
fn statements_move_to_their_section_with_their_comments() {
    let source = "\
module Main() {
  connect a, b
  // the filter
  let r = R()
  net a // first
  port p: Net
  net b
}
";
    assert_eq!(
        formatted(source),
        "\
module Main() {
  port p: Net
  net a // first
  net b
  // the filter
  let r = R()
  connect a, b
}
"
    );
}

#[test]
fn a_chain_keeps_its_lines_and_stands_with_the_wiring() {
    let source = "\
module Main()through a->b {
  connect a->r  ->led->
b
  let r = R()
  port a: Net
  port b: Net
  connect a -> (z.k,z.a)->b // back
}
";
    let want = "\
module Main() through a -> b {
  port a: Net
  port b: Net
  let r = R()
  connect a -> r -> led ->
    b
  connect a -> (z.k, z.a) -> b // back
}
";
    assert_eq!(formatted(source), want);
    // The arrow has one spelling.
    for spelling in [Spelling::Ascii, Spelling::Unicode] {
        assert_eq!(format_with(want, &FormatOptions { spelling }).unwrap(), want);
    }
}

#[test]
fn imports_stand_first() {
    let out = formatted("let a = 1\nuse std::units::*\n");
    assert!(out.starts_with("use std::units::*\n"), "{out}");
    assert!(out.ends_with("let a = 1\n"), "{out}");
}

#[test]
fn transforms_keep_their_order() {
    let source = "module Main() {\n  transform A: f\n  transform B: g\n  let r = R()\n}\n";
    let out = formatted(source);
    let at = |s: &str| out.find(s).unwrap();
    assert!(at("let r") < at("transform A") && at("transform A") < at("transform B"));
}

#[test]
fn bodies_that_run_in_order_stay() {
    let source = "check C() for electrical {\n  finding(a)\n  let b = 2\n}\n";
    assert_eq!(formatted(source), source);
}

#[test]
fn an_existing_section_comment_asks_for_all() {
    let out = formatted("module Main() {\n  // Nets\n  net a\n  let r = R()\n}\n");
    assert!(out.contains("// Nets") && out.contains("// Content"), "{out}");
}

#[test]
fn spelling_changes_and_returns() {
    let with = |text: &str, spelling| format_with(text, &FormatOptions { spelling }).unwrap();
    let unicode = "let r = 4.7kΩ ± 1%\nlet t = 25°C\n";
    let ascii = with(unicode, Spelling::Ascii);
    assert_eq!(ascii, "let r = 4.7kOhm +- 1%\nlet t = 25degC\n");
    assert_eq!(with(&ascii, Spelling::Unicode), unicode);
}

#[test]
fn text_with_errors_is_left_alone() {
    assert_eq!(format("let = 3\n"), None);
}

/// Formats `canonical` with the first `old` replaced by `new`, both ways.
fn after(canonical: &str, old: &str, new: &str) -> (Option<String>, Option<String>) {
    assert_eq!(format(canonical).as_deref(), Some(canonical));
    let start = canonical.find(old).unwrap();
    let edit = TextEdit {
        start: start as u32,
        end: (start + old.len()) as u32,
        insert: new.to_owned(),
    };
    let whole = format(&edit.apply(canonical).unwrap());
    (format_after(canonical, &edit), whole)
}

#[test]
fn an_edited_let_is_formatted_alone() {
    let text = "module Main() {\n  port a: Pin\n\n  let r = R(value: 4.7kΩ ± 1%) { a: a, _: nc } // pull-up\n  \
                purpose(r, \"x\")\n  let c = C(value: 1nF)\n  connect r.b, c.a\n}\n";
    for (old, new) in [
        ("4.7kΩ ± 1%", "10 kΩ"),
        ("4.7kΩ ± 1%", "10kΩ±5 %"),
        ("_: nc", "b:c.a,_: nc"),
        ("1nF", "f(1nF ,{x:2})"),
        (" 1%) { a: a, _: nc }", " 2%)"),
    ] {
        let (alone, whole) = after(text, old, new);
        assert!(alone.is_some(), "{old} to {new}");
        assert_eq!(alone, whole, "{old} to {new}");
    }
}

#[test]
fn what_an_edit_does_to_more_than_a_let_asks_for_the_whole_text() {
    let text = "module Main() {\n  let r = R(\n    value: 1kΩ,\n  )\n  let e = 3\n  assert e > 2\n}\n";
    for (old, new) in [
        ("1kΩ", "2kΩ"),
        ("let e = 3", "net e"),
        ("e = 3", "f = 3"),
        ("= 3", "= 3\n  net n"),
        ("= 3", "= (3"),
        ("= 3", "= 3 } module N() {"),
        ("e > 2", "e > 3"),
    ] {
        assert_eq!(after(text, old, new).0, None, "{old} to {new}");
    }
}
