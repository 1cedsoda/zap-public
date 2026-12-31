// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Where the patched values of a design come from, and patches put on a design from outside.

use std::path::Path;

use zap_base::diag::Span;
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design::{Design, build, build_root};
use zap_lang::query::eval::{Args, stated_by};
use zap_lang::query::facts::Identity;
use zap_lang::query::origin::{stated, statement};
use zap_lang::query::path::Path as LocalPath;
use zap_lang::query::world::World as QueryWorld;
use zap_lang::{Checked, check};
use zap_test::{CASE_PATH, discover};

fn checked(files: &[(&str, &str)]) -> Checked {
    checked_from(files, CASE_PATH)
}

fn checked_from(files: &[(&str, &str)], root: &str) -> Checked {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(builder.build().expect("a world"), embedded());
    let path = VPath::new(root).expect("a path");
    let root = world.resolve(&Root::Project, &path).expect("a file");
    check(&world, root, &ProjectLinks::default())
}

fn text(checked: &Checked, span: Span) -> &str {
    let files = checked.program.file_ixs().map(|ix| checked.program.file(ix));
    let file = files.into_iter().find(|f| f.id == span.file).expect("a file");
    &file.text[span.start as usize..span.end as usize]
}

/// The instance whose path reads so.
fn at(design: &Design, path: &str) -> LocalPath {
    let mut paths = design.instances.iter().map(|i| &i.path);
    paths
        .find(|p| p.to_string() == path)
        .unwrap_or_else(|| panic!("no {path}"))
        .clone()
}

const DESIGN: &str = r#"
use std::units::*
use std::electrical::*
use std::passive::{Resistor, Capacitor}

component Shunt = Resistor with { tolerance: 1% }
module Cell(gain: Int = 1) {
  port a: Net
  port b: Net
  let r = Resistor(value: 1kΩ) { a: a, b: b }
  let s = Resistor(value: 1kΩ) { a: a, b: b }
  let t = Resistor(value: 1kΩ) { a: a, b: b }
}
module Two = Cell with { gain: 2, r.value: 2kΩ, s = Shunt(value: 3kΩ) }
module Main() {
  port a: Net
  port b: Net
  let i = Two() { a: a, b: b }
  let j = Two() { a: a, b: b }
  let k = Cell(gain: 4) { a: a, b: b }
  let c = Capacitor(value: 1uF) { a: a, b: b }
  default Resistor(tolerance: 5%)
  override j.r { value: 6kΩ, fitted: false }
  override j.t = Shunt(value: 7kΩ)
  transform Capacitor: (c) => { c; let d = Capacitor(value: 8uF) { a: c.a, b: c.b } }
  transform Capacitor: (c) => c with { v_rated: 9V }
}
"#;

#[test]
fn every_kind_of_patch_is_named_with_the_value_it_gives() {
    let checked = checked(&[(CASE_PATH, DESIGN)]);
    let w = QueryWorld::new(&checked);
    let design = build(&w).expect("a design");
    let said = |path: &str, name: &str| {
        let patched = design.patched(&at(&design, path), name)?;
        let of = stated(&checked.program, patched).expect("a statement");
        assert_eq!(of.kind, patched.kind);
        let value = text(&checked, of.value.expect("a value"));
        Some(format!("{} in {}: {value}", of.kind.name(), of.scope))
    };
    let cases = [
        // A derived module: its parameters, and what is inside.
        ("i", "gain", Some("derived module in Two: 2")),
        ("i.r", "value", Some("derived module in Two: 2kΩ")),
        ("i.s", "module", Some("derived module in Two: Shunt(value: 3kΩ)")),
        ("i.s", "value", Some("derived module in Two: 3kΩ")),
        ("i.s", "tolerance", Some("derived module in Shunt: 1%")),
        // The first of the order that exists wins.
        ("j.r", "value", Some("override in Main: 6kΩ")),
        ("j.r", "fitted", Some("override in Main: false")),
        ("j.t", "module", Some("override in Main: Shunt(value: 7kΩ)")),
        ("j.t", "value", Some("override in Main: 7kΩ")),
        ("i.t", "tolerance", Some("default in Main: 5%")),
        // The `let` and the header say these.
        ("i.t", "value", None),
        ("k", "gain", None),
        ("k.r", "value", None),
        ("c", "value", None),
        ("c", "v_rated", Some("transform in Main: 9V")),
    ];
    for (path, name, wanted) in cases {
        assert_eq!(said(path, name).as_deref(), wanted, "{path}.{name}");
    }
    let made = at(&design, "c#lambda.d");
    let by = statement(&checked.program, design.made(&made).expect("a transform")).expect("a statement");
    assert!(text(&checked, by.statement).starts_with("transform Capacitor: (c) => { c;"));
    assert_eq!(design.made(&at(&design, "c")), None);
}

#[test]
fn a_patched_fact_names_the_patch_of_each_field() {
    let files = [
        (
            CASE_PATH,
            "use std::units::*\nuse std::electrical::Net\nuse ./cell::Cell\nmodule Main() {\n  port a: Net\n  \
             let c = Cell() { a: a }\n  override c#place@t { at: (2mm, 0mm) }\n}\n",
        ),
        (
            "cell.zap",
            "use std::electrical::Net\nuse std::passive::TestPoint\nmodule Cell() {\n  port a: Net\n  \
             let t = TestPoint() { p: a }\n}\n",
        ),
        ("cell.pcb.zap", "place(t, at: (1mm, 0mm), locked: true)\n"),
    ];
    let checked = checked(&files);
    let w = QueryWorld::new(&checked);
    let design = build(&w).expect("a design");
    let cell = at(&design, "c");
    let instance = &design.instances[design.instance(&cell).unwrap()];
    let place = instance
        .fragment
        .facts
        .iter()
        .find(|f| f.identity.to_string() == "#place@t")
        .expect("a pose");
    let identity: &Identity = &place.identity;
    let patched = design
        .patched_fact(&cell, &place.facet, identity, "at")
        .expect("a patch");
    let of = stated(&checked.program, patched).expect("a statement");
    assert_eq!(
        (of.scope.as_str(), text(&checked, of.value.unwrap())),
        ("Main", "(2mm, 0mm)")
    );
    assert_eq!(design.patched_fact(&cell, &place.facet, identity, "locked"), None);
}

/// A context that is not the default one, as a tool builds it: its patches are arguments of the root.
#[test]
fn the_patches_of_a_context_win_over_those_of_the_design() {
    let source = format!(
        "{DESIGN}\ncontext Wide {{\n  root: Main()\n  override j.r {{ value: 60kΩ }}\n  override c {{ value: 2uF }}\n}}\n\
         context Child extends Wide {{\n  override c {{ value: 3uF }}\n}}\n"
    );
    let checked = checked(&[(CASE_PATH, &source)]);
    let w = QueryWorld::new(&checked);
    let def = |name: &str| {
        let mut defs = checked.program.def_ids();
        defs.find(|d| checked.program.def(*d).name == name)
            .expect("a declaration")
    };
    let args = Args {
        patches: stated_by(&w, def("Child")),
        ..Args::default()
    };
    let design = build_root(&w, def("Main"), args).expect("a design");
    for (path, scope, wanted) in [("j.r", "Wide", "60kΩ"), ("c", "Child", "3uF")] {
        let patched = design.patched(&at(&design, path), "value").expect("a patch");
        let of = stated(&checked.program, patched).expect("a statement");
        assert_eq!(
            (of.scope.as_str(), text(&checked, of.value.unwrap())),
            (scope, wanted),
            "{path}"
        );
    }
}

/// The designs of the benchmark stay without findings, with each patch at work.
#[test]
fn the_generated_designs_use_their_patches() {
    let shape = zap_test::designs::Shape {
        blocks: 5,
        files: 2,
        channels: 2,
    };
    let design = zap_test::designs::blocks(&shape);
    let files: Vec<(&str, &str)> = design
        .files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let checked = checked_from(&files, design.root);
    let w = QueryWorld::new(&checked);
    let built = build(&w);
    let found = zap_lang::query::design::diagnostics(&w, built.as_ref());
    assert!(found.is_empty(), "{found:#?}");
    let built = built.expect("a design");
    // The root is an instance, too.
    assert_eq!(built.instances.len(), shape.instances() + 1);
    let kind = |path: &str, name: &str| built.patched(&at(&built, path), name).map(|p| p.kind.name());
    for (path, name, wanted) in [
        ("g4.c_dec", "v_rated", Some("override")),
        ("g3.c_dec", "v_rated", None),
        ("g3.c_dec", "esr", Some("transform")),
        ("g3.r_mx[0]", "v_rated", Some("default")),
        ("g3.lp", "c_val", Some("derived module")),
        ("g3.lp.c", "v_rated", Some("derived module")),
    ] {
        assert_eq!(kind(path, name), wanted, "{path}.{name}");
    }
    assert!(built.made(&at(&built, "g3.sensor#lambda.c")).is_some());
}
#[test]
fn every_patched_value_of_the_corpus_leads_to_its_statement() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let mut seen = 0;
    for file in discover(&corpus).0 {
        for case in &file.cases {
            let checked = checked(&case.all_files());
            let w = QueryWorld::new(&checked);
            let Some(design) = build(&w) else { continue };
            for instance in &design.instances {
                let fragment = &instance.fragment;
                let of_children = fragment.children.iter().flat_map(|c| &c.patched);
                for patched in of_children
                    .chain(&fragment.presets)
                    .chain(fragment.facts.iter().flat_map(|f| &f.patched))
                {
                    let name = format!("{}::{}: {patched:?}", file.stem(), case.name);
                    let of = stated(&checked.program, patched).unwrap_or_else(|| panic!("{name}"));
                    assert_eq!(of.kind, patched.kind, "{name}");
                    assert!(
                        !text(&checked, of.value.unwrap_or_else(|| panic!("{name}"))).is_empty(),
                        "{name}"
                    );
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 50, "only {seen} patched values");
}
