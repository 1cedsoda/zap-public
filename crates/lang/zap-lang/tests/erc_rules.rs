// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The electrical rules of `std/electrical/erc.zap` beside what the corpus expects of them, which `corpus` compares
//! for every case, code, severity and line: that they find the same when they run on their own after the design is
//! lowered, what an obligation names, the fix of an implicit purpose, how the time grows.

use std::path::Path as FilePath;

use zap_base::diag::Diagnostic;
use zap_base::world::{Date, MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::check;
use zap_lang::facts::{Lowered, judge, lower, lower_design};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design::{Design, build};
use zap_lang::query::world::World as Queries;
use zap_test::{CASE_PATH, Case, discover};

/// Where a design whose rules run on their own, after it is lowered, ends with other findings than `whole`.
fn split(name: &str, w: &Queries<'_>, design: &Design, whole: &Lowered) -> Vec<String> {
    let target = zap_lang::facts::production::of(w, design).target;
    let today = Date::new(2026, 12, 1).ok();
    let mut early = lower_design(w, design, target.as_ref(), &Options::default(), today, None);
    let judged = judge(w, design, &early.waivers);
    let unused = |d: &Diagnostic| d.code.as_str() == "waive.unused" && judged.used.contains(&d.span);
    early.diagnostics.retain(|d| !unused(d));
    early.diagnostics.extend(judged.found.iter().cloned());
    let sorted = |all: &[Diagnostic]| {
        let mut all: Vec<String> = all.iter().map(|d| format!("{d:?}")).collect();
        all.sort();
        all
    };
    let (early, whole) = (sorted(&early.diagnostics), sorted(&whole.diagnostics));
    let missing = whole
        .iter()
        .filter(|d| !early.contains(d))
        .map(|d| format!("{name} late - {d}"));
    let extra = early
        .iter()
        .filter(|d| !whole.contains(d))
        .map(|d| format!("{name} late + {d}"));
    missing.chain(extra).collect()
}
/// [`split`] for one case; `None` without a design.
fn later(name: &str, case: &Case) -> Option<Vec<String>> {
    let files = case.all_files().into_iter();
    let files = files.fold(MemoryWorld::builder(), |b, (path, text)| {
        b.file(path.to_owned(), text.to_owned())
    });
    let world = ProjectWorld::new(files.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(CASE_PATH).unwrap())
        .unwrap();
    let checked = check(&world, root, &ProjectLinks::default());
    let w = Queries::new(&checked);
    let design = build(&w)?;
    let lowered = lower(&w, &design, &Options::default(), Date::new(2026, 12, 1).ok());
    Some(split(name, &w, &design, &lowered))
}

#[test]
fn rules_that_run_later_find_the_same() {
    let spec = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/corpus");
    let files = discover(&spec).0;
    let cases: Vec<(String, &Case)> = files
        .iter()
        .flat_map(|f| f.cases.iter().map(|c| (format!("{}::{}", f.stem(), c.name), c)))
        .collect();
    let found: Vec<Vec<String>> = std::thread::scope(|scope| {
        let parts = cases.chunks(cases.len().div_ceil(6));
        let runs: Vec<_> = parts
            .map(|part| scope.spawn(|| part.iter().filter_map(|(n, c)| later(n, c)).collect::<Vec<_>>()))
            .collect();
        runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
    });
    let (designs, wrong) = (found.len(), found.concat());
    assert!(designs > 150, "only {designs} cases have a design");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The findings of a project of one file, with that file's text.
fn judged(text: &str) -> (Lowered, zap_base::diag::FileId) {
    let world = MemoryWorld::builder().file(CASE_PATH.to_owned(), text.to_owned());
    let world = ProjectWorld::new(world.build().unwrap(), embedded());
    let root = world
        .resolve(&Root::Project, &VPath::new(CASE_PATH).unwrap())
        .unwrap();
    let checked = check(&world, root, &ProjectLinks::default());
    let w = Queries::new(&checked);
    let design = build(&w).unwrap();
    (lower(&w, &design, &Options::default(), None), root)
}

#[test]
fn an_obligation_names_its_net_and_the_meaning_that_asks() {
    let text = "use std::electrical::*\n\ncomponent Dev() { port d: Net is OpenDrain }\n\
        module Main() {\n  net line\n  net alone is OpenDrain\n  let a = Dev() { d: line }\n  let b = Dev() { d: line }\n}\n";
    let (lowered, file) = judged(text);
    // Both parts have it from the one statement in `Dev`.
    let [asked] = lowered.obligations.as_slice() else {
        panic!("{:?}", lowered.obligations);
    };
    let said = (asked.net.to_string(), &*asked.meaning, &*asked.requirement);
    assert_eq!(said, ("line".to_owned(), "OpenDrain", "PullUp"));
    assert_eq!(asked.span.file, file);
}

#[test]
fn a_part_that_only_looks_right_gets_its_purpose_by_a_fix() {
    let text = "use std::units::*\nuse std::electrical::*\nuse std::passive::Resistor\n\n\
        component Dev() { port d: Net is OpenDrain }\n\
        module Bus() {\n  port v: Net is Supply\n  net line\n  let a = Dev() { d: line }\n  let b = Dev() { d: line }\n  \
        let r = Resistor(value: 10kΩ) { a: v, b: line } // both sides\n}\n\
        module Main() {\n  net v is Supply\n  let bus = Bus() { v: v }\n}\n";
    let (lowered, file) = judged(text);
    let found = lowered.diagnostics;
    let implicit: Vec<_> = found
        .iter()
        .filter(|d| d.code.as_str() == "erc.obligation_implicit")
        .collect();
    let [finding] = implicit.as_slice() else {
        panic!("{found:?}");
    };
    let fixes: Vec<_> = finding.fixes.iter().collect();
    let fixed = zap_base::diag::apply_fixes(&fixes, &|of| (of == file).then_some(text));
    let fixed = &fixed.files[&file];
    assert!(fixed.starts_with("use std::design::purpose\n"), "{fixed}");
    assert!(
        fixed.contains("{ a: v, b: line } // both sides\n  purpose(r, PullUp(line))\n}"),
        "{fixed}"
    );
    let left = judged(fixed).0.diagnostics;
    assert!(
        !left
            .iter()
            .any(|d| d.is_error() || d.code.as_str().starts_with("erc.obligation")),
        "{left:?}"
    );
}

/// Two parts that share 700 signals and no rail are compared on every one of them: what the rules know of the two must
/// not be worked out each time. Two large FPGAs of KiCad's library took twelve million steps.
#[test]
fn many_signals_between_two_parts_stay_within_the_budget() {
    let (signals, rails) = (700, 8);
    let list = |n: usize, of: &dyn Fn(usize) -> String| (0..n).map(of).collect::<String>();
    let ports = list(signals, &|i| format!("  port s{i}: Net\n"))
        + &list(rails, &|i| format!("  port v{i}: Net is Supply\n"));
    let nets = list(signals, &|i| format!("  net s{i}\n"))
        + &list(rails, &|i| {
            format!(
                "  net a{i} is Supply {{ voltage: 1.{i}V }}\n  net b{i} is Supply {{ voltage: 2.{i}V }}\n"
            )
        });
    let part = |name: &str| {
        let wired =
            list(signals, &|i| format!("s{i}: s{i}, ")) + &list(rails, &|i| format!("v{i}: {name}{i}, "));
        format!("  let u{name} = Chip() {{ {wired}gnd: g }}\n")
    };
    let source = format!(
        "use std::units::*\nuse std::electrical::*\ncomponent Chip() {{\n{ports}  port gnd: Net is Return\n}}\n\
         module Main() {{\n  net g is Return\n{nets}{}{}}}\n",
        part("a"),
        part("b")
    );
    let world = MemoryWorld::builder().file("src/main.zap", source);
    let world = ProjectWorld::new(world.build().unwrap(), embedded());
    let root = VPath::new("src/main.zap").unwrap();
    let root = world.resolve(&Root::Project, &root).unwrap();
    let checked = check(&world, root, &ProjectLinks::default());
    let w = Queries::new(&checked);
    let design = build(&w).unwrap();
    let found = lower(&w, &design, &Options::default(), None).diagnostics;
    let count = |code: &str| found.iter().filter(|d| d.code.as_str() == code).count();
    assert_eq!((count("eval.budget"), count("erc.domain_crossing")), (0, signals));
}
/// A time only says something about an optimized build: `cargo nextest run --release -p zap-lang --run-ignored only`.
#[test]
#[ignore = "measures time; run it in a release build"]
#[allow(clippy::print_stdout, reason = "its result is what it prints")]
fn the_rules_grow_with_the_design() {
    for blocks in [5, 50, 500] {
        let shape = zap_test::designs::Shape {
            blocks,
            files: 5,
            channels: 4,
        };
        let design = zap_test::designs::blocks(&shape);
        let world = design
            .files
            .iter()
            .fold(MemoryWorld::builder(), |w, (p, t)| w.file(p.clone(), t.clone()));
        let world = ProjectWorld::new(world.build().unwrap(), embedded());
        let root = VPath::new(design.root).unwrap();
        let root = world.resolve(&Root::Project, &root).unwrap();
        let checked = check(&world, root, &ProjectLinks::default());
        let w = Queries::new(&checked);
        let design = build(&w).unwrap();
        let cpu = || {
            let stat = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
            stat.split(' ').next().unwrap().parse::<u64>().unwrap()
        };
        let start = cpu();
        let lowered = lower(&w, &design, &Options::default(), None);
        println!(
            "{} instances: lower with its rules {} ms, {} findings",
            design.instances.len(),
            (cpu() - start) / 1_000_000,
            lowered.diagnostics.len()
        );
        // A rule that runs out of steps judges nothing.
        assert!(
            !lowered
                .diagnostics
                .iter()
                .any(|d| d.code.as_str() == "eval.budget")
        );
    }
}
