use zap_syntax::highlight::Class;
use zap_syntax::{SyntaxKind, parse};

use super::super::tests::{main, run};
use super::semantic_tokens;
use crate::project::stdlib::embedded;
use crate::{Checked, FileIx};

/// The classes of the words `wanted` names behind `after`, in source order, in the file at `file`.
fn check(checked: &Checked, file: u32, after: &str, wanted: &[(&str, Class)]) {
    assert!(checked.diagnostics.is_empty(), "{:#?}", checked.diagnostics);
    let source = checked.program.file(FileIx(file));
    let tokens = semantic_tokens(checked, source.id);
    for pair in tokens.windows(2) {
        assert!(pair[0].end <= pair[1].start, "{pair:?} overlap");
    }
    let mut from = source.text.find(after).expect("the start");
    for (word, class) in wanted {
        let at = from
            + source.text[from..]
                .find(word)
                .unwrap_or_else(|| panic!("no `{word}`"));
        let found = tokens.iter().find(|t| t.start as usize == at);
        assert_eq!(found.map(|t| t.class), Some(*class), "`{word}` at {at}");
        assert_eq!(found.map(|t| t.end as usize), Some(at + word.len()), "`{word}`");
        from = at + word.len();
    }
}

#[test]
fn a_used_name_has_the_class_of_what_it_names() {
    let checked = main(
        "let limit = 1kΩ\nmodule Main(n: Int = 2) {\n  port a: Net\n  net mid\n  \
         let r = Resistor(value: limit) { a: a, b: mid }\n  let k = n + 1\n  \
         out total: Resistance = r.value\n  assert total >= limit\n  assert k > 1\n  connect r.a, a\n}\n",
    );
    check(
        &checked,
        0,
        "use std::units",
        &[
            ("std", Class::Namespace),
            ("electrical", Class::Namespace),
            ("Net", Class::Type),
            ("Resistor", Class::Component),
            ("limit", Class::Constant),
            ("Main", Class::Module),
            ("Net", Class::Type),
            ("r", Class::Instance),
            ("Resistor", Class::Component),
            ("limit", Class::Constant),
            ("a", Class::Port),
            ("a", Class::Port),
            ("b", Class::Port),
            ("mid", Class::Net),
            ("k", Class::Variable),
            ("n", Class::Parameter),
            ("Resistance", Class::Type),
            ("r", Class::Instance),
            ("value", Class::Parameter),
            ("total", Class::Member),
            ("limit", Class::Constant),
            ("k", Class::Variable),
            ("r", Class::Instance),
            ("a", Class::Port),
            ("a", Class::Port),
        ],
    );
}

#[test]
fn a_variant_in_a_pattern_is_no_binding() {
    let checked = main(
        "enum Mode { slow, Fast(Int) }\nfn speed(mode: Mode) -> Int {\n  match mode {\n    slow => 1\n    \
         Fast(x) => x\n  }\n}\nmodule Main() { assert speed(Mode::slow) > 0 }\n",
    );
    check(
        &checked,
        0,
        "match mode",
        &[
            ("mode", Class::Parameter),
            ("slow", Class::Variant),
            ("Fast", Class::Variant),
            ("x", Class::Variable),
            ("x", Class::Variable),
            ("speed", Class::Function),
            ("Mode", Class::Type),
            ("slow", Class::Variant),
        ],
    );
}

#[test]
fn a_facet_file_uses_the_names_of_its_module() {
    let checked = run(&[
        (
            "main.zap",
            "use std::electrical::Net\nuse std::passive::TestPoint\nboard Main() {\n  port a: Net\n  \
             let t = TestPoint() { p: a }\n}\n",
        ),
        ("main.pcb.zap", "place(t, at: (1mm, 2mm))\n"),
    ]);
    let facet = checked
        .program
        .files
        .iter()
        .position(|f| f.facet.is_some())
        .expect("the facet file");
    check(
        &checked,
        facet as u32,
        "place",
        &[
            ("place", Class::Fact),
            ("t", Class::Instance),
            ("at", Class::Parameter),
            ("1mm", Class::Quantity),
        ],
    );
}

#[test]
fn a_broken_statement_keeps_the_classes_of_the_tree() {
    let checked = main("module Main() {\n  port a: Net\n  let r = Resistor(value: ) { a: a }\n}\n");
    let source = checked.program.file(FileIx(0));
    let tokens = semantic_tokens(&checked, source.id);
    let at = source.text.rfind("Resistor").expect("the call") as u32;
    assert!(tokens.iter().any(|t| t.start == at));
    assert!(semantic_tokens(&checked, zap_base::diag::FileId(9999)).is_empty());
}

/// Every name of std has a class, and what the tree calls a declaration keeps its class or gets a finer one.
#[test]
fn every_name_of_std_has_a_class() {
    let uses: Vec<String> = embedded()
        .into_iter()
        // A layout is no file of its own.
        .filter(|(name, _)| !name.ends_with(".pcb.zap"))
        .filter_map(|(name, _)| {
            Some(format!(
                "use std::{}::*\n",
                name.strip_suffix(".zap")?.replace('/', "::")
            ))
        })
        .collect();
    let checked = run(&[("main.zap", &uses.concat())]);
    let mut missing = Vec::new();
    for file in &checked.program.files {
        let tokens = semantic_tokens(&checked, file.id);
        for token in parse(file.id, &file.text).syntax().descendants_with_tokens() {
            let start = u32::from(token.text_range().start());
            // `_` in a pattern is written like a name and names nothing.
            let name = token.kind() == SyntaxKind::IDENT && token.to_string() != "_";
            if name && !tokens.iter().any(|t| t.start == start) {
                let line = file.text[..start as usize].matches('\n').count() + 1;
                missing.push(format!("{}:{line} {token}", file.path.path));
            }
        }
    }
    assert!(
        checked.program.files.len() > 20,
        "{} files",
        checked.program.files.len()
    );
    assert!(missing.is_empty(), "{}:\n{}", missing.len(), missing.join("\n"));
}
