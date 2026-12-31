use zap_base::diag::FileId;

use super::super::tests::{main, run};
use super::{Completion, ItemKind, Symbol};
use super::{completions, definition, document_symbols, hover, references};
use crate::{Checked, FileIx};

const BOARD: &str = "/// The series resistance.\nlet limit = 1kΩ\nenum Mode { Fast, Slow(rate: Int) }\n\
    /// Two in a row.\nmodule Main(n: Int = 2, mode: Mode = Fast) {\n  /// The input.\n  port a: Net\n  net mid\n  \
    let r = Resistor(value: limit) { a: a, b: mid }\n  out total: Resistance = r.value\n  assert total >= 2kΩ\n}\n";

fn root(checked: &Checked) -> (FileId, &str) {
    let source = checked.program.file(FileIx(0));
    (source.id, &source.text)
}

/// The offset `delta` bytes behind the start of the `nth` `needle` of the root file.
fn at(checked: &Checked, needle: &str, nth: usize, delta: usize) -> u32 {
    let found = root(checked).1.match_indices(needle).nth(nth);
    (found.unwrap_or_else(|| panic!("no `{needle}`")).0 + delta) as u32
}

fn shown(checked: &Checked, needle: &str, nth: usize, delta: usize) -> Option<(Vec<String>, Vec<String>)> {
    let info = hover(checked, root(checked).0, at(checked, needle, nth, delta))?;
    Some((info.code, info.notes))
}

fn slice(checked: &Checked, span: zap_base::diag::Span) -> String {
    let file = checked.program.files.iter().find(|f| f.id == span.file).unwrap();
    file.text[span.start as usize..span.end as usize].to_owned()
}

fn code(text: &str, doc: &str) -> Option<(Vec<String>, Vec<String>)> {
    let notes = [doc].into_iter().filter(|d| !d.is_empty());
    Some((vec![text.to_owned()], notes.map(str::to_owned).collect()))
}

#[test]
fn hovering_a_name_shows_its_declaration_and_its_documentation() {
    let checked = main(BOARD);
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let limit = code("let limit: Resistance", "The series resistance.");
    assert_eq!(shown(&checked, "limit", 0, 2), limit);
    assert_eq!(shown(&checked, "limit", 1, 0), limit);
    assert_eq!(shown(&checked, "a, b", 0, 0), code("port a: Net", "The input."));
    assert_eq!(shown(&checked, "n: Int", 0, 0), code("n: Int = 2", ""));
    assert_eq!(shown(&checked, "Fast", 1, 0), code("Mode::Fast", ""));
    assert_eq!(
        shown(&checked, "Main", 0, 1),
        code("module Main(n: Int = 2, mode: Mode = Fast)", "Two in a row.")
    );
    let (resistor, notes) = shown(&checked, "Resistor(", 0, 0).unwrap();
    assert!(resistor[0].starts_with("component Resistor("), "{resistor:?}");
    assert!(notes[0].starts_with("A resistor"), "{notes:?}");
}

#[test]
fn hovering_a_literal_shows_its_type_and_a_blank_shows_nothing() {
    let checked = main(BOARD);
    assert_eq!(shown(&checked, "2kΩ", 0, 0), code("Resistance", ""));
    assert_eq!(shown(&checked, "\n  port a", 0, 1), None);
}

#[test]
fn the_way_through_a_module_names_its_ports() {
    let checked = main(
        "module Fuse() through line -> load {\n  port load: Net\n  port line: Net\n}\n\
         module Main() {\n  port x: Net\n  port y: Net\n  let f = Fuse()\n  connect x -> f -> y\n}\n",
    );
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let file = root(&checked).0;
    for (name, port) in [("line ->", "line: Net"), ("load {", "load: Net")] {
        let to = definition(&checked, file, at(&checked, name, 0, 0)).unwrap();
        assert_eq!(to.start, at(&checked, port, 0, 0));
        assert_eq!(references(&checked, file, to.start, false).len(), 1);
    }
    let link = definition(&checked, file, at(&checked, "f -> y", 0, 0)).unwrap();
    assert_eq!(link.start, at(&checked, "f = Fuse", 0, 0));
}

#[test]
fn a_name_is_declared_in_another_file() {
    let checked = run(&[
        (
            "main.zap",
            "use std::electrical::Net\nuse ./bar::Bar\nmodule Main {\n  net x\n  let b = Bar(size: 2) { p: x }\n}\n",
        ),
        (
            "bar.zap",
            "use std::electrical::Net\nmodule Bar(size: Int) {\n  port p: Net\n}\n",
        ),
    ]);
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let file = root(&checked).0;
    for (needle, name) in [("Bar(", "Bar"), ("size", "size"), ("p: x", "p")] {
        let to = definition(&checked, file, at(&checked, needle, 0, 0)).unwrap();
        assert_ne!(to.file, file, "{needle}");
        assert_eq!(slice(&checked, to), name);
    }
    // A unit too, and the whole program is searched for uses.
    let port = definition(&checked, file, at(&checked, "p: x", 0, 0)).unwrap();
    let uses = references(&checked, port.file, port.start, true);
    assert_eq!(uses.len(), 2, "{uses:?}");
    assert_eq!((uses[0], uses[1].file), (port, file));
    assert_eq!(references(&checked, port.file, port.start, false), uses[1..]);
}

#[test]
fn a_unit_leads_to_its_declaration() {
    let checked = main(BOARD);
    let to = definition(&checked, root(&checked).0, at(&checked, "kΩ", 0, 1)).unwrap();
    assert_eq!(slice(&checked, to), "Ω");
}

#[test]
fn the_outline_has_declarations_with_their_members() {
    fn names(symbols: &[Symbol]) -> Vec<(&str, ItemKind)> {
        symbols.iter().map(|s| (s.name.as_str(), s.kind)).collect()
    }
    let checked = main(&format!(
        "{BOARD}fn twice(x: Int) -> Int {{ x * 2 }}\nmodule Row {{\n  gen {{\n    for i in 0..2 {{ net n[i] }}\n  }}\n}}\n"
    ));
    let symbols = document_symbols(&checked, root(&checked).0);
    let wanted = [
        ("limit", ItemKind::Let),
        ("Mode", ItemKind::Enum),
        ("Main", ItemKind::Component),
        ("twice", ItemKind::Other),
        ("Row", ItemKind::Component),
    ];
    assert_eq!(names(&symbols), wanted);
    assert_eq!(
        names(&symbols[1].children),
        [("Fast", ItemKind::Variant), ("Slow", ItemKind::Variant)]
    );
    let members = [
        ("n", ItemKind::Param),
        ("mode", ItemKind::Param),
        ("a", ItemKind::Port),
        ("mid", ItemKind::Variable),
        ("r", ItemKind::Variable),
        ("total", ItemKind::Field),
    ];
    assert_eq!(names(&symbols[2].children), members);
    assert_eq!(symbols[2].children[2].detail.as_deref(), Some("Net"));
    assert_eq!(symbols[3].detail.as_deref(), Some("fn twice(x: Int) -> Int"));
    // A parameter of a function and the index of a loop are known in one statement only.
    assert!(symbols[3].children.is_empty());
    assert!(!names(&symbols[4].children).contains(&("i", ItemKind::Variable)));
}

/// What is offered at the `|` of the text.
fn offered(text: &str) -> Vec<Completion> {
    let cursor = text.find('|').unwrap();
    let checked = main(&text.replacen('|', "", 1));
    let (file, source) = root(&checked);
    let usual = source.len() + 1 - text.len();
    completions(&checked, file, (usual + cursor) as u32)
}

fn labels(items: &[Completion]) -> Vec<&str> {
    items.iter().map(|c| c.label.as_str()).collect()
}

#[test]
fn completion_offers_the_names_known_at_the_cursor() {
    let items = offered(
        "let limit = 1kΩ\nmodule Other { net far }\nmodule Main(n: Int) {\n  port a: Net\n  \
         let r = Resistor(value: li|)\n}\n",
    );
    let labels = labels(&items);
    for name in ["limit", "a", "n", "r", "Resistor", "Net", "Other", "assert"] {
        assert!(labels.contains(&name), "no `{name}`");
    }
    assert!(!labels.contains(&"far"));
    let resistor = items.iter().find(|c| c.label == "Resistor").unwrap();
    assert!(
        resistor
            .detail
            .as_ref()
            .unwrap()
            .starts_with("component Resistor(")
    );
}

#[test]
fn completion_behind_a_dot_offers_members_while_the_statement_is_unfinished() {
    let text =
        "module Main {\n  net x\n  net y\n  let r = Resistor(value: 1kΩ) { a: x, b: y }\n  assert r.|\n}\n";
    let items = offered(text);
    let items = labels(&items);
    assert!(items.contains(&"a") && items.contains(&"value"), "{items:?}");
    assert!(!items.contains(&"assert") && !items.contains(&"x"), "{items:?}");
    let list = "module Main {\n  let r: [Resistor; 2] = Resistor(value: 1kΩ)\n  connect r[0].|\n}\n";
    assert!(labels(&offered(list)).contains(&"b"));
}

#[test]
fn completion_behind_a_path_offers_variants_and_declarations() {
    let text = "enum Mode { Fast, Slow }\nmodule Main(m: Mode = Mode::|) { }\n";
    assert_eq!(labels(&offered(text)), ["Fast", "Slow"]);
    assert!(labels(&offered("use std::passive::|\n")).contains(&"Resistor"));
}

#[test]
fn completion_behind_a_number_offers_units_in_place_of_the_suffix() {
    let items = offered("module Main { let r = Resistor(value: 10k|) }\n");
    let ohm = items.iter().find(|c| c.label == "kΩ").unwrap();
    assert_eq!(
        (ohm.kind, ohm.detail.as_deref()),
        (ItemKind::Unit, Some("Resistance"))
    );
    let replace = ohm.replace.unwrap();
    assert_eq!(replace.end - replace.start, 1);
    assert!(!labels(&items).contains(&"V"));
}

const MODE: &str = "enum Mode { Fast, Slow(rate: Int) }\n";

#[test]
fn completion_offers_what_the_arm_around_the_cursor_binds() {
    let module = |body: &str| format!("{MODE}module Main(m: Mode = Fast) {{\n{body}}}\n");
    let arms = "  let n = match m { Slow(speed) => sp|, Fast => 1 }\n";
    let items = offered(&module(arms));
    let speed = items.iter().find(|c| c.label == "speed").unwrap();
    assert_eq!(speed.kind, ItemKind::Variable);
    // The other arm does not know it, and a variant is no new name.
    let items = offered(&module(
        "  let n = match m { Slow(speed) => speed, Fast => |1 }\n",
    ));
    assert!(!labels(&items).contains(&"speed"));
    assert!(!labels(&items).contains(&"Fast"));
    // So do the statements of a block, with the names of their own.
    let block = "  net x\n  net y\n  match m {\n    Slow(speed) => {\n      \
                 let part = Resistor(value: 1kΩ) { a: x, b: y }\n      assert part.|\n    }\n    Fast => {}\n  }\n";
    let items = offered(&module(block));
    assert!(labels(&items).contains(&"value"), "{:?}", labels(&items));
    let items = offered(&module(&block.replace("part.|", "|")));
    let items = labels(&items);
    assert!(items.contains(&"part") && items.contains(&"speed"), "{items:?}");
}

#[test]
fn completion_offers_the_parameters_of_the_lambdas_around_the_cursor() {
    let module = |body: &str| {
        format!(
            "module Main {{\n  net x\n  net y\n  let rs: [Resistor; 2] = Resistor(value: 1kΩ)\n{body}}}\n"
        )
    };
    let items = offered(&module("  let v = rs.map((one) => one.|)\n"));
    assert!(labels(&items).contains(&"value"), "{:?}", labels(&items));
    let items = offered(&module("  let v = rs.map((one) => |one.value)\n"));
    let empty = offered(&module("  let v = rs.map((one) => |)\n"));
    assert!(labels(&empty).contains(&"one"));
    let one = items.iter().find(|c| c.label == "one").unwrap();
    assert!(one.detail.as_deref().unwrap().contains("Resistor"), "{one:?}");
    let items = offered(&module("  let v = rs.map((one) => one.value)\n  assert |\n"));
    assert!(!labels(&items).contains(&"one"));
    let items = offered(&module("  let v = rs.map((x: Resistor) => x.|)\n"));
    assert!(labels(&items).contains(&"value"), "{:?}", labels(&items));
    let items = offered(&module("  let v = rs.map((x: Resistor) => |x.value)\n"));
    let x = items.iter().find(|c| c.label == "x").unwrap();
    assert_eq!(
        (x.kind, x.detail.as_deref()),
        (ItemKind::Param, Some("x: Resistor"))
    );
}

/// The checker reads a statement at every point of its being typed, and says nothing about it but the syntax error.
#[test]
fn a_statement_is_checked_while_it_is_typed() {
    let whole = "let v = rs.map((one) => match m { Slow(s) => one.value * s, Fast => one.value })";
    let mut text = format!("{MODE}module Whole {{ }}\n");
    for (n, (end, _)) in whole.char_indices().enumerate() {
        text.push_str(&format!(
            "module M{n}(m: Mode = Fast) {{\n  let rs: [Resistor; 2] = Resistor(value: 1kΩ)\n  {}\n}}\n",
            &whole[..end]
        ));
    }
    let checked = main(&text);
    assert!(
        checked
            .diagnostics
            .iter()
            .any(|d| d.code.as_str().starts_with("syntax."))
    );
    let cut =
        "module Main(m: Mode = Fast) {\n  net x\n  let r = Resistor(value: 1kΩ) { a: x, b: nowhere. }\n}\n";
    let codes = main(&format!("{MODE}{cut}")).diagnostics;
    assert!(
        codes.iter().all(|d| d.code.as_str().starts_with("syntax.")),
        "{codes:#?}"
    );
}

/// A snippet with every place left at its proposal.
fn filled(snippet: &str) -> String {
    let mut out = String::new();
    let mut rest = snippet;
    while let Some((before, place)) = rest.split_once('$') {
        out.push_str(before);
        rest = match place.strip_prefix('{') {
            Some(place) => {
                let (place, rest) = place.split_once('}').unwrap();
                out.push_str(place.split_once(':').unwrap().1);
                rest
            }
            None => place.trim_start_matches(|c: char| c.is_ascii_digit()),
        };
    }
    out + rest
}

/// The snippets offered at the `|` of `text`, by label. Each one leaves a file without a syntax error.
fn snippets(text: &str) -> std::collections::BTreeMap<String, String> {
    let items = offered(text).into_iter();
    let found: std::collections::BTreeMap<_, _> = items.filter_map(|c| Some((c.label, c.snippet?))).collect();
    for snippet in found.values() {
        let text = text.replacen('|', &filled(snippet), 1);
        let codes = main(&text).diagnostics;
        let syntax: Vec<_> = codes
            .iter()
            .filter(|d| d.code.as_str().starts_with("syntax."))
            .collect();
        assert!(syntax.is_empty(), "{text}\n{syntax:#?}");
    }
    found
}

#[test]
fn completion_writes_declarations_instances_and_facts() {
    let top = snippets("|\nmodule Main() {\n  port a: Net\n}\n");
    let labels: Vec<&str> = top.keys().map(String::as_str).collect();
    assert_eq!(
        labels,
        [
            "board Main() { }",
            "component Name() { }",
            "context Default { }",
            "context Series extends Default { }",
            "interface Name { }",
            "module Name() { }"
        ]
    );

    let board = "module Two(n: Int, m: Int = 1) {\n  port x: Net\n  port y: Net\n}\nboard Main() {\n  net x\n  net y\n";
    let value = snippets(&format!("{board}  let r = |\n}}\n"));
    assert_eq!(value["Two"], "Two(n: ${1:n}) { x: ${2:x}, y: ${3:y} }");
    assert_eq!(
        value["Resistor"],
        "Resistor(value: ${1:value}) { a: ${2:a}, b: ${3:b} }"
    );
    assert!(!value.contains_key("place"));

    let body = snippets(&format!("{board}  |\n}}\n"));
    assert!(body.contains_key("let name = Module()") && !body.contains_key("Resistor"));

    // Where the names of `std::layout` are known without a `use`: here, and in `main.pcb.zap`.
    let body = snippets("package Land() -> [layout] {\n  |\n}\nmodule Main() {}\n");
    assert_eq!(body["place"], "place(${1:subject}, at: ${2:at})");
    assert_eq!(body["zone"], "zone(${1:net1}, on: ${2:on})");
    assert_eq!(body["track"], "track(${1:ends}, width: ${2:width})");

    // What is there already is not written twice, and a name in another place is only a name.
    for text in [
        "  let r = |(value: 1kΩ)\n}\n",
        "  let r = Two(n: |)\n}\n",
        "  assert x == |\n}\n",
    ] {
        assert!(snippets(&format!("{board}{text}")).is_empty(), "{text}");
    }
}
