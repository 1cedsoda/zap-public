use zap_base::diag::FileId;
use zap_base::world::{MemoryWorld, Root, VPath, World};

use crate::lint::{LintConfig, Linted, Scope, fixed_text, lint};
use crate::project::stdlib::embedded;
use crate::project::{ProjectLinks, ProjectWorld};
use crate::{Checked, check};

fn program(files: &[(&str, &str)]) -> (Checked, FileId) {
    let builder = files.iter().fold(MemoryWorld::builder(), |b, (p, t)| {
        b.file((*p).to_owned(), (*t).to_owned())
    });
    let world = ProjectWorld::new(builder.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(files[0].0).unwrap())
        .unwrap();
    (check(&world, root, &ProjectLinks::default()), root)
}

/// What the lints say about the files of the project, and the first of them with the fixes applied.
fn linted(files: &[(&str, &str)]) -> (Vec<String>, String) {
    let (checked, root) = program(files);
    let config = LintConfig::default().with_scope(Scope::Project {
        exclude: vec!["std".to_owned()],
    });
    let names = |file| super::names(&checked, file).into();
    let linted = Linted {
        checked: &checked,
        names: &names,
    };
    let found = lint(linted, root, &config);
    let fixed = fixed_text(files[0].1, root, &found);
    (found.iter().map(|d| d.message.clone()).collect(), fixed)
}

#[test]
fn an_import_that_nothing_uses_goes_with_its_line_or_its_comma() {
    let (found, fixed) = linted(&[(
        "main.zap",
        "use std::units::*\nuse std::electrical::{Net, Supply}\nuse std::passive::{Led, Resistor, Capacitor, Inductor}\n\
         use std::mech::*\n\nmodule Main() {\n  port a: Net\n  port b: Net\n  let r = Resistor(value: 1kΩ) { a: a, b: b }\n}\n",
    )]);
    assert_eq!(
        found,
        [
            "unused import `Supply`",
            "unused import `Led`",
            "unused import `Capacitor`",
            "unused import `Inductor`",
            "unused import `std::mech::*`"
        ]
    );
    assert!(
        fixed.starts_with(
            "use std::units::*\nuse std::electrical::{Net}\nuse std::passive::{Resistor}\n\nmodule Main()"
        ),
        "{fixed}"
    );
}

#[test]
fn a_unit_is_used_by_its_suffix_and_a_variant_by_its_name() {
    let (found, _) = linted(&[(
        "main.zap",
        "use std::units::*\nuse std::electrical::Net\nuse std::passive::{Led, LedColor}\n\n\
         module Main(size: Length = 3mm) {\n  port a: Net\n  let d = Led(color: LedColor::Red) { anode: a, cathode: nc }\n\
         assert size > 1mm\n}\n",
    )]);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_facet_file_uses_what_the_file_beside_it_imports() {
    let main = "use std::electrical::Net\nuse std::passive::TestPoint\nuse ./sizes::{WIDE, HIGH}\n\n\
                module Main() {\n  port a: Net\n  let t = TestPoint() { p: a }\n  let half = 2\n}\n";
    let files = [
        ("main.zap", main),
        (
            "main.pcb.zap",
            "use ./sizes::HIGH\n\nboard_outline(rect(WIDE, 10mm))\nplace(t, at: (1mm * half, 0mm))\n",
        ),
        (
            "sizes.zap",
            "use std::units::*\nlet WIDE = 20mm\nlet HIGH = 10mm\n",
        ),
    ];
    let (found, _) = linted(&files);
    // Its own import is the facet file's alone.
    assert_eq!(found, ["unused import `HIGH`", "unused import `HIGH`"]);
}

#[test]
fn a_file_with_checks_is_imported_to_be_there() {
    let files = [
        (
            "main.zap",
            "use std::electrical::Net\nuse ./rules::*\nuse ./sizes::*\n\nmodule Main() { port a: Net }\n",
        ),
        ("sizes.zap", "let WIDE = 20\n"),
        (
            "rules.zap",
            "use std::check::*\n\ncheck Any for electrical {\n  for n in nets where false { finding(error, \"own.rule\", at: n, message: \"no\") }\n}\n",
        ),
    ];
    let (found, _) = linted(&files);
    assert_eq!(found, ["unused import `sizes::*`"]);
}

#[test]
fn a_value_that_nobody_reads_is_told_and_an_instance_never() {
    let text = "use std::units::*\nuse std::electrical::Net\nuse std::passive::Resistor\n\nmodule Main() {\n  port a: Net\n  \
                port b: Net\n  let lost = 3V // gone\n  let _kept = 4V\n  let used = 1kΩ\n  let r = Resistor(value: used) { a: a, b: b }\n  \
                let read = 5V\n}\n";
    let (found, fixed) = linted(&[("main.zap", text)]);
    assert_eq!(found, ["`lost` is never used", "`read` is never used"]);
    assert!(
        !fixed.contains("let lost") && fixed.contains("let _kept"),
        "{fixed}"
    );
    // Another file reads a member.
    let other = "use ./main::Main\nuse std::electrical::Net\nmodule Top() {\n  port a: Net\n  port b: Net\n  \
                 let m = Main() { a: a, b: b }\n  assert m.read == 5V\n}\n";
    let (found, _) = linted(&[("top.zap", other), ("main.zap", text)]);
    assert_eq!(found, ["`lost` is never used"]);
}

#[test]
fn a_file_with_an_error_has_no_unused_names() {
    let (found, _) = linted(&[(
        "main.zap",
        "use std::units::*\nuse std::passive::Resistor\n\nmodule Main() { let r = Resisto(value: 1kΩ) }\n",
    )]);
    assert_eq!(found, Vec::<String>::new());
}
