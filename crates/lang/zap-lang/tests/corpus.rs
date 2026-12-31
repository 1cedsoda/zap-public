// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `spec/corpus` and `spec/std` through names and types, one test per case and std file.
//!
//! Compared are the codes the front end owns ([`zap_lang::codes::is_owned`]), in both directions. [`PENDING_CODES`],
//! [`PENDING_VALUES`] and [`PENDING_STAGES`] name who compares every other expectation and reference output, and each shows
//! up as one ignored test `pending <who>::<case>::<what>`. That is the test [`ON_THE_BOARD`] in `zap-build` for what needs a
//! finished board, or a package that has not landed; the test `what_is_pending_is_compared_or_still_ahead` holds the tables to
//! it. A code in no table fails the run.

use std::path::Path;

use libtest_mimic::{Arguments, Failed, Trial};
use zap_base::diag::{Diagnostic, FileId, SourceLookup, render};
use zap_base::world::{Date, MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::facts::{self, lower};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::outside::Outside;
use zap_lang::{Checked, check, codes, operating, query};
use zap_syntax::ast::{Expr, ExprKind, ModuleBody, Stmt, StmtKind};
use zap_test::{CASE_PATH, Case, Expectation, Outcome, check_outcome, discover};

/// The test that lays the boards of the corpus out and compares what the rules over them find.
const ON_THE_BOARD: &str = "zap-build/tests/rules.rs";

/// Who reports the codes the front end does not; a prefix ends in `.`, and the first match counts.
const PENDING_CODES: &[(&str, &str)] = &[
    ("drc.", ON_THE_BOARD),
    ("board.", ON_THE_BOARD),
    ("assembly.", ON_THE_BOARD),
    ("via.", ON_THE_BOARD),
    ("mech.collision", ON_THE_BOARD),
    ("mech.no_face", ON_THE_BOARD),
    ("fab.stiffener", ON_THE_BOARD),
    ("si.", ON_THE_BOARD),
    ("pdn.", ON_THE_BOARD),
    ("spacing.", ON_THE_BOARD),
];

/// Codes of the laid-out board and of the lock. This crate has neither: `zap-build`'s `board_corpus` compares them.
const BOARD_CODES: &[&str] = &[
    "route.",
    "moved.stale",
    "designator.",
    "layout.relation",
    "layout.room",
];

/// The reference outputs `<file>.<case>.<stage>.ref` that wait for a later package.
const PENDING_STAGES: &[(&str, &str)] = &[];

/// Expectations of an owned code that depend on values: the case, a part of the line, the code and who reports it.
const PENDING_VALUES: &[(&str, &str, &str, &str)] = &[
    // What no fab bends is found where the statement is read; the limits of a fab need the finished board.
    (
        "stackups::flex_limits",
        "radius: 0.5mm",
        "bend.radius",
        ON_THE_BOARD,
    ),
    (
        "stackups::flex_limits",
        "let r = Resistor",
        "bend.keepout",
        ON_THE_BOARD,
    ),
];

/// Findings of an owned code that only a later package takes away: the case, the code and the package. One that does
/// not appear any more fails its case, so that the table cannot outlive its reason.
const PENDING_REMOVALS: &[(&str, &str, &str)] = &[];

/// Who will report `e`, an expectation in the file `text` of the case `case`; `None` if the front end does.
fn later(case: &str, text: &str, e: &Expectation) -> Option<&'static str> {
    if !is_owned(&e.code) {
        return Some(package(&e.code).unwrap_or_else(|| panic!("{case}: no package owns `{}`", e.code)));
    }
    let line = text.lines().nth(e.line as usize - 1).unwrap_or("");
    PENDING_VALUES
        .iter()
        .find(|(c, part, code, _)| *c == case && *code == e.code && line.contains(part))
        .map(|(_, _, _, package)| *package)
}

/// Whether the front end or the query core reports `code`.
fn is_owned(code: &str) -> bool {
    codes::is_owned(code)
        // The checks of std and of the cases themselves.
        || ["erc.", "house."].iter().any(|area| code.starts_with(area))
        || BOARD_CODES.iter().any(|area| code.starts_with(area))
        || query::codes::ALL
            .iter()
            .chain(facts::codes::ALL)
            .any(|c| c.as_str() == code)
}

fn is_of_board(e: &Expectation) -> bool {
    BOARD_CODES.iter().any(|area| e.code.starts_with(area))
}

fn package(code: &str) -> Option<&'static str> {
    PENDING_CODES
        .iter()
        .find(|(p, _)| {
            if p.ends_with('.') {
                code.starts_with(p)
            } else {
                code == *p
            }
        })
        .map(|(_, package)| *package)
}

struct Texts(Vec<(FileId, String, String)>);

impl SourceLookup for Texts {
    fn name(&self, file: FileId) -> Option<&str> {
        self.0.iter().find(|f| f.0 == file).map(|f| f.1.as_str())
    }
    fn text(&self, file: FileId) -> Option<&str> {
        self.0.iter().find(|f| f.0 == file).map(|f| f.2.as_str())
    }
}

/// The checked program, the ids of its files, and the files.
fn checked(
    files: &[(&str, &str)],
    root: &str,
) -> (Checked, Vec<(String, FileId)>, ProjectWorld<MemoryWorld>) {
    let mut builder = MemoryWorld::builder();
    for (path, text) in files {
        builder = builder.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(builder.build().expect("a world"), embedded());
    let id = |path: &str| {
        let path = VPath::new(path).expect("a path");
        world.resolve(&Root::Project, &path).expect("a file")
    };
    let ids = files.iter().map(|(p, _)| ((*p).to_owned(), id(p))).collect();
    let program = check(&world, id(root), &ProjectLinks::default());
    (program, ids, world)
}

fn outside(world: &dyn World) -> Outside<'_> {
    Outside {
        world: Some(world),
        ..Outside::default()
    }
}
fn run(mut case: Case, name: &str, label: &str) -> Result<(), Failed> {
    let (result, ids, world) = checked(&case.all_files(), CASE_PATH);
    typed(&result)?;
    if let Some(d) = result
        .diagnostics
        .iter()
        .find(|d| !codes::is_owned(d.code.as_str()))
    {
        return Err(format!("{label}: `{}` is not a code of the front end", d.code.as_str()).into());
    }
    let mut found = judged(&result, &world);
    // Whether a waiver of a rule over the board covers something, the test with a board knows.
    let of_board = |d: &Diagnostic| ["`drc.", "`board."].iter().any(|area| d.message.contains(area));
    found.retain(|d| d.code != facts::codes::WAIVE_UNUSED || !of_board(d));
    for (_, code, package) in PENDING_REMOVALS.iter().filter(|(c, ..)| *c == name) {
        let before = found.len();
        found.retain(|d| d.code.as_str() != *code);
        if found.len() == before {
            return Err(format!("{label}: `{code}` no longer waits for {package}").into());
        }
    }
    case.expectations
        .retain(|e| later(name, &case.source, e).is_none() && !is_of_board(e));
    for file in &mut case.files {
        file.expectations
            .retain(|e| later(name, &file.text, e).is_none() && !is_of_board(e));
    }
    let found = result.diagnostics.into_iter().chain(found);
    let mut outcome = Outcome::new(
        found
            .filter(|d| !BOARD_CODES.iter().any(|area| d.code.as_str().starts_with(area)))
            .collect::<Vec<_>>(),
    );
    for (path, id) in ids {
        outcome = outcome.with_file(path, id);
    }
    // Text cut off anywhere, as while typing, must not bring the checker down.
    let mut cut = case.source.len() * (case.first_line as usize % 7 + 1) / 8;
    while !case.source.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut files = case.all_files();
    files[0].1 = &case.source[..cut];
    let (cut, _, world) = checked(&files, CASE_PATH);
    judged(&cut, &world);
    let messages = check_outcome(&case, label, &outcome);
    if messages.is_empty() {
        Ok(())
    } else {
        Err(messages.join("\n").into())
    }
}

/// The findings of a checked program: those of the query core and of its facts, on the day the corpus is written for.
fn judged(result: &Checked, world: &dyn World) -> Vec<Diagnostic> {
    let w = query::world::World::new(result).with_outside(outside(world));
    let Some(design) = query::design::build(&w) else {
        return facts::without_design(&w, &Options::default());
    };
    lower(&w, &design, &Options::default(), Date::new(2026, 12, 1).ok()).diagnostics
}

/// The stages of spec 16.2, 16.3 and 16.5 to 16.7: what the design is connected, placed and wired like, its operating
/// point, and what the contexts of the project make of it.
const STAGES: [&str; 8] = [
    "netlist",
    "placements",
    "boards",
    "systems",
    "wiring",
    "cables",
    "operating",
    "contexts",
];

/// A stage of a case against its reference.
fn compared(case: &Case, stage: &str, path: &Path) -> Result<(), Failed> {
    let (result, _, world) = checked(&case.all_files(), CASE_PATH);
    let w = query::world::World::new(&result).with_outside(outside(&world));
    let design = query::design::build(&w).ok_or("the case has no root")?;
    let got = match stage {
        "boards" => design.board_netlists(&w),
        "systems" => design.system_list(&w),
        "wiring" => design.wiring_list(&w),
        "cables" => design.cable_list(&w),
        "placements" => lower(&w, &design, &Options::default(), None).placements_text(),
        "operating" => operating::solve(&w, &design, &[]).list(&w, &design),
        "contexts" => facts::production::context_list(&w),
        _ => design.netlist(&w, None),
    };
    let want = std::fs::read_to_string(path)?;
    if got == want {
        return Ok(());
    }
    let only = |a: &str, b: &str, sign: &str| -> String {
        let missing = a.lines().filter(|l| !b.lines().any(|m| m == *l));
        missing.map(|l| format!("{sign} {l}\n")).collect()
    };
    Err(format!("{}{}", only(&want, &got, "-"), only(&got, &want, "+")).into())
}

/// Elaboration reads the type of every value of a program without errors.
fn typed(result: &Checked) -> Result<(), Failed> {
    if result.diagnostics.iter().any(|d| d.is_error()) {
        return Ok(());
    }
    for (file, types) in result.program.files.iter().zip(&result.types) {
        let mut all = Vec::new();
        file.ast.stmts.iter().for_each(|s| values_of(s, &mut all));
        for e in all {
            if types.ty(e.id).is_none() {
                let text = &file.text[e.span.start as usize..e.span.end as usize];
                return Err(format!("{}: `{text}` has no type", file.path).into());
            }
        }
    }
    Ok(())
}

fn values_of<'a>(stmt: &'a Stmt, out: &mut Vec<&'a Expr>) {
    let mut block = |stmts: &'a [Stmt]| stmts.iter().for_each(|s| values_of(s, out));
    match &stmt.kind {
        StmtKind::Module(m) => {
            if let ModuleBody::Block(stmts) = &m.body {
                block(stmts);
            }
        }
        StmtKind::Fn(f) => block(f.body.as_deref().unwrap_or(&[])),
        StmtKind::Gen(stmts) | StmtKind::For { body: stmts, .. } => block(stmts),
        StmtKind::When { condition, body } => {
            block(body);
            value(condition, out);
        }
        StmtKind::If {
            condition,
            then,
            otherwise,
        } => {
            block(then);
            block(otherwise);
            value(condition, out);
        }
        StmtKind::Let(l) => value(&l.value, out),
        StmtKind::Out(o) => o.value.iter().for_each(|e| value(e, out)),
        StmtKind::Assert(e) | StmtKind::Expr(e) | StmtKind::Entry { value: e, .. } => value(e, out),
        _ => {}
    }
}

/// `e` and the values in it; what is called, selected or named by a key is no value of its own.
fn value<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
    out.push(e);
    match &e.kind {
        ExprKind::Call { args, .. } => args.iter().for_each(|a| value(&a.value, out)),
        ExprKind::List(items) | ExprKind::Tuple(items) => items.iter().for_each(|e| value(e, out)),
        ExprKind::Unary { operand, .. } => value(operand, out),
        ExprKind::Binary { left, right, .. } => {
            value(left, out);
            value(right, out);
        }
        ExprKind::Because { value: e, .. } | ExprKind::Prefer { value: e, .. } => value(e, out),
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => [condition, then, otherwise]
            .into_iter()
            .for_each(|e| value(e, out)),
        _ => {}
    }
}
fn run_std(name: &str) -> Result<(), Failed> {
    let (result, ..) = checked(&[], &format!("std/{name}"));
    if result.diagnostics.is_empty() {
        return typed(&result);
    }
    let texts = Texts(
        result
            .program
            .files
            .iter()
            .map(|f| (f.id, f.path.to_string(), f.text.to_string()))
            .collect(),
    );
    let messages: Vec<String> = result
        .diagnostics
        .iter()
        .map(|d| render(d, &texts).to_string())
        .collect();
    Err(messages.join("\n").into())
}

/// Whoever a table names compares the code, or is a package that is still to come.
fn is_compared_or_ahead() -> Result<(), Failed> {
    let on_the_board = include_str!("../../../engine/zap-build/tests/rules.rs");
    let codes = PENDING_CODES.iter().map(|(code, by)| (*code, *by));
    let values = PENDING_VALUES.iter().map(|(_, _, code, by)| (*code, *by));
    let stages = PENDING_STAGES.iter().map(|(stage, by)| (*stage, *by));
    let removals = PENDING_REMOVALS.iter().map(|(_, code, by)| (*code, *by));
    for (what, by) in codes.chain(values).chain(stages).chain(removals) {
        assert_eq!(by, ON_THE_BOARD, "{what}");
        let area = what.split_once('.').map_or(what, |(area, _)| area);
        let is_there = [what.to_owned(), format!("{area}.")]
            .iter()
            .any(|area| on_the_board.contains(&format!("    \"{area}\",\n")));
        if !is_there {
            return Err(format!("{by} does not compare `{what}`").into());
        }
    }
    Ok(())
}

/// The ignored test that stands for an expectation of a later package.
fn pending(package: &str, what: &str) -> Trial {
    let message = format!("{what} waits for {package}");
    Trial::test(format!("pending {package}::{what}"), move || Err(message.into())).with_ignored_flag(true)
}

fn main() {
    let args = Arguments::from_args();
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec");
    let (files, failures) = discover(&spec.join("corpus"));
    // A corpus that is not found must not pass as an empty one.
    assert!(!files.is_empty(), "no corpus files under {}", spec.display());
    assert!(failures.is_empty(), "{} unreadable corpus files", failures.len());
    let mut trials = Vec::new();
    trials.push(Trial::test(
        "what_is_pending_is_compared_or_still_ahead",
        is_compared_or_ahead,
    ));
    for (name, _) in embedded() {
        trials.push(Trial::test(format!("std::{name}"), move || run_std(&name)));
    }
    let mut cases = Vec::new();
    for file in files {
        let stem = file.stem();
        assert!(file.problems.is_empty(), "{stem}: {:?}", file.problems);
        for case in file.cases {
            let name = format!("{stem}::{}", case.name);
            cases.push((format!("{stem}.{}", case.name), case.clone()));
            let mut files = vec![(CASE_PATH, case.first_line, &case.source, &case.expectations)];
            files.extend(
                case.files
                    .iter()
                    .map(|f| (f.path.as_str(), f.first_line, &f.text, &f.expectations)),
            );
            for (path, first, text, expectations) in files {
                for e in expectations {
                    if let Some(package) = later(&name, text, e) {
                        let line = first + e.line - 1;
                        trials.push(pending(package, &format!("{name}::{path}:{line} {}", e.code)));
                    }
                }
            }
            for (_, code, package) in PENDING_REMOVALS.iter().filter(|(c, ..)| *c == name) {
                trials.push(pending(package, &format!("{name}::without {code}")));
            }
            let label = format!("{stem}.zap[{}]", case.name);
            trials.push(Trial::test(name.clone(), move || run(case, &name, &label)));
        }
    }
    let mut references: Vec<String> = std::fs::read_dir(spec.join("corpus"))
        .expect("the corpus")
        .map(|e| e.expect("an entry").file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".ref"))
        .collect();
    references.sort();
    for name in references {
        let (case, stage) = name.trim_end_matches(".ref").rsplit_once('.').expect("a stage");
        let found = cases.iter().find(|(c, _)| c == case);
        let (_, case) = found.unwrap_or_else(|| panic!("{name} belongs to no case"));
        let waits = PENDING_STAGES
            .iter()
            .find(|(s, _)| name.trim_end_matches(".ref") == *s);
        if let Some((_, package)) = waits {
            trials.push(pending(package, &name));
            continue;
        }
        let stage = STAGES.into_iter().find(|s| *s == stage);
        let stage = stage.unwrap_or_else(|| panic!("{name}: no package produces this stage"));
        let (case, path) = (case.clone(), spec.join("corpus").join(&name));
        trials.push(Trial::test(name, move || compared(&case, stage, &path)));
    }
    libtest_mimic::run(&args, trials).exit();
}
