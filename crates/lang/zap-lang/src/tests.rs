use zap_base::diag::Diagnostic;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_syntax::ast::{ExprId, ExprKind, ModuleBody, StmtKind};

use super::{Checked, DefKind, FileTypes, Ref, Space, Ty, check};
use crate::project::stdlib::embedded;
use crate::project::{ProjectLinks, ProjectWorld};

pub(super) const USES: &str =
    "use std::units::*\nuse std::electrical::Net\nuse std::passive::{Resistor, TestPoint}\n";

pub(super) fn run(files: &[(&str, &str)]) -> Checked {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(builder.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(files[0].0).unwrap())
        .unwrap();
    check(&world, root, &ProjectLinks::default())
}

/// The program of `main.zap` with the usual imports before `text`.
pub(super) fn main(text: &str) -> Checked {
    run(&[("main.zap", &format!("{USES}{text}"))])
}

/// Each finding as its code and the text it points at.
fn found(checked: &Checked) -> Vec<(String, String)> {
    let show = |d: &Diagnostic| {
        let file = checked
            .program
            .files
            .iter()
            .find(|f| f.id == d.span.file)
            .unwrap();
        let text = &file.text[d.span.start as usize..d.span.end as usize];
        (d.code.as_str().to_owned(), text.to_owned())
    };
    checked.diagnostics.iter().map(show).collect()
}

fn expect(checked: &Checked, wanted: &[(&str, &str)]) {
    let wanted: Vec<_> = wanted
        .iter()
        .map(|(c, t)| ((*c).to_owned(), (*t).to_owned()))
        .collect();
    assert_eq!(found(checked), wanted, "{:#?}", checked.diagnostics);
}

#[test]
fn every_expression_of_a_sound_program_has_a_type() {
    let checked = main(
        "module Main(n: Int = 2) {\n  port a: Net\n  port b: Net\n  \
         let r: [Resistor; n] = Resistor(value: 1kΩ ± 1%) { a: a, b: b }\n  \
         out total: Resistance = r[0].value + r[1].value\n  assert total >= 1kΩ\n}\n",
    );
    expect(&checked, &[]);
    let FileTypes { types, refs, .. } = &*checked.types[0];
    let untyped = |i: &usize| types[*i].is_none() && !refs.contains_key(&ExprId(*i as u32));
    let missing: Vec<usize> = (0..types.len()).filter(untyped).collect();
    assert!(
        !types.is_empty() && missing.is_empty(),
        "{missing:?} in {:#?}",
        checked.program.files[0].ast
    );
}

#[test]
fn a_reference_names_its_declaration() {
    let checked = main("let limit = 1kΩ\nmodule Main() { assert limit <= 2kΩ }\n");
    expect(&checked, &[]);
    let limit = checked
        .program
        .file(super::FileIx(0))
        .declared(Space::Value, "limit")[0];
    assert_eq!(checked.program.def(limit).kind, DefKind::Let);
    assert!(checked.types[0].refs.values().any(|r| *r == Ref::Def(limit)));
    let main = checked
        .program
        .file(super::FileIx(0))
        .ast
        .stmts
        .iter()
        .find_map(|s| match &s.kind {
            StmtKind::Module(m) => Some(m),
            _ => None,
        })
        .unwrap();
    let ModuleBody::Block(body) = &main.body else {
        panic!("a block")
    };
    let StmtKind::Assert(assert) = &body[0].kind else {
        panic!("an assert")
    };
    assert_eq!(checked.types[0].ty(assert.id), Some(&Ty::Bool));
    let ExprKind::Binary { left, .. } = &assert.kind else {
        panic!("a comparison")
    };
    assert_eq!(checked.types[0].refs.get(&left.id), Some(&Ref::Def(limit)));
}

#[test]
fn one_mistake_gives_one_finding() {
    // What depends on the unknown name stays silent.
    let checked =
        main("module Main() {\n  let x = missing + 1kΩ\n  let y = x * 2\n  assert y.nominal < 1V\n}\n");
    expect(&checked, &[("name.unresolved", "missing")]);
}

#[test]
fn a_broken_statement_hides_nothing_around_it() {
    let checked = main(
        "module Main() {\n  port a: Net\n  let r = Resistor(value: ) { a: a }\n  let t = TestPoint() { p: a }\n  \
         assert unknown\n}\n",
    );
    let codes: Vec<String> = found(&checked).into_iter().map(|(code, _)| code).collect();
    assert_eq!(
        codes.last().map(String::as_str),
        Some("name.unresolved"),
        "{codes:?}"
    );
    assert!(codes.iter().any(|c| c.starts_with("syntax.")), "{codes:?}");
}

#[test]
fn a_facet_file_belongs_to_the_module_of_its_name() {
    let module = format!("{USES}board Main() {{ port a: Net\n  let t = TestPoint() {{ p: a }} }}\n");
    let files = [
        ("main.zap", module.as_str()),
        (
            "main.pcb.zap",
            "place(t, at: (1mm, 2mm))\nplace(u, at: (1mm, 2mm))\n",
        ),
    ];
    let checked = run(&files);
    expect(&checked, &[("name.unresolved", "u")]);
    // Asked about the facet file, the program is the one of its module.
    let from_facet = run(&[files[1], files[0]]);
    assert_eq!(found(&from_facet), found(&checked));
}

#[test]
fn imports_that_lead_nowhere_say_why() {
    let checked = run(&[
        (
            "main.zap",
            "use ./lib::{one, two}\nuse ./gone::x\nuse other::y\nuse std::units::Nope\nlet a = one\n",
        ),
        ("lib.zap", "let one = 1\n"),
    ]);
    expect(
        &checked,
        &[
            ("name.unresolved", "two"),
            ("name.unresolved", "gone"),
            ("name.unresolved", "other"),
            ("name.unresolved", "Nope"),
        ],
    );
}

#[test]
fn a_type_may_name_the_keys_of_an_earlier_parameter() {
    let checked = main(
        "fn first(p: Pattern, v: {keys(p): Length}) -> {keys(p): Length} { v }\n\
         fn wrong(v: {keys(q): Length}) -> Length { 1mm }\n",
    );
    expect(&checked, &[("name.unresolved", "q")]);
}

#[test]
fn a_header_names_the_pins_of_its_own_component() {
    let checked = main(
        "component C(pads: {Pin: String} = {a: \"1\", b.x: \"2\"}, order: [Pin] = [a, zz]) {\n  port a: Net\n  \
         port b: Net\n}\n",
    );
    let found = found(&checked);
    assert!(found.iter().any(|(_, text)| text == "zz"), "{found:?}");
    assert!(
        !found.iter().any(|(_, text)| text == "a" || text == "b"),
        "{found:?}"
    );
}

#[test]
fn checking_is_deterministic() {
    let text = "module Main() {\n  let x = one + two\n  let y = three(4)\n  assert x == y\n}\n";
    let (a, b) = (main(text), main(text));
    assert_eq!(a.diagnostics, b.diagnostics);
    assert_eq!(a.types, b.types);
}

/// The radian of std is written `180 / 3.14159…`: a quotient with a rounded irrational is no exact number.
#[test]
fn a_scale_is_exact_unless_an_irrational_is_part_of_it() {
    use zap_base::num::{Bound, Rational};
    let checked = main("");
    let scale = |name: &str| {
        let program = &checked.program;
        let def = program
            .def_ids()
            .find(|d| program.def(*d).kind == DefKind::Unit && program.def(*d).name == name)
            .unwrap();
        checked.units.scale(program, def)
    };
    let radian = scale("rad").unwrap();
    assert!(!radian.is_exact());
    assert!(radian.enclosure().contains(180.0 / core::f64::consts::PI));
    assert_eq!(scale("deg"), Some(Bound::ONE));
    assert_eq!(scale("mil"), Rational::new(254, 10_000_000).map(Bound::Exact));
    assert_eq!(scale("dB"), None);
}
