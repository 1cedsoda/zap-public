// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Robustness behind the parser: random and mutated sources (from the corpus, std and the examples)
//! through parse, format, check, design, lowering and lints. Nothing may panic, the formatter is idempotent and keeps a
//! parse without errors, two runs say the same. And the fixes of the lints change nothing about a design.
//!
//! The case budget is fixed so that the test runs in normal test time; `PROPTEST_CASES` raises it and
//! `PROPTEST_RNG_SEED` picks another seed for a longer search. A failure prints the shrunk source.

#![cfg(feature = "comemo")]
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use proptest::prelude::*;
use proptest::test_runner::{Config, FileFailurePersistence, RngSeed};
use zap_base::diag::{Diagnostic, FileId, apply_findings};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::footprint::Options;
use zap_lang::facts::lower;
use zap_lang::lint::{LintConfig, Linted, Scope, lint};
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::design;
use zap_lang::query::outside::Outside;
use zap_lang::query::world::World as Values;
use zap_lang::{Checked, check, incr, unused};
use zap_test::{CASE_PATH, discover};

type Files = Vec<(String, String)>;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn zap_files(dir: &Path, prefix: &str, out: &mut Files) {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = format!("{prefix}{}", path.file_name().unwrap().to_string_lossy());
        if path.is_dir() {
            zap_files(&path, &format!("{name}/"), out);
        } else if path.extension().is_some_and(|e| e == "zap") {
            out.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

/// Every case of the corpus and every example, each a project whose root file comes first.
fn projects() -> &'static [(String, Files)] {
    static ALL: OnceLock<Vec<(String, Files)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let (files, failures) = discover(&repo().join("spec/corpus"));
        assert!(failures.is_empty());
        let mut out = Vec::new();
        for file in &files {
            for case in &file.cases {
                let texts = case.all_files().into_iter();
                let texts: Files = texts.map(|(p, t)| (p.to_owned(), t.to_owned())).collect();
                out.push((format!("{}::{}", file.stem(), case.name), texts));
            }
        }
        assert!(out.len() > 300 && out.iter().all(|(_, f)| f[0].0 == CASE_PATH));
        for example in ["divider", "sensor-node", "hdi-flex"] {
            let mut texts = Files::new();
            zap_files(
                &repo().join("examples").join(example).join("src"),
                "src/",
                &mut texts,
            );
            texts.sort_by_key(|(p, _)| p != "src/main.zap");
            out.push((example.to_owned(), texts));
        }
        out
    })
}

/// The texts that mutations start from: every project, and every file of std as one of its own.
fn seeds() -> &'static [Files] {
    static SEEDS: OnceLock<Vec<Files>> = OnceLock::new();
    SEEDS.get_or_init(|| {
        let mut std = Files::new();
        zap_files(&repo().join("spec/std"), "", &mut std);
        let std = std
            .into_iter()
            .map(|(_, text)| vec![(CASE_PATH.to_owned(), text)]);
        projects().iter().map(|(_, f)| f.clone()).chain(std).collect()
    })
}

/// Tokens a mutation inserts: structure, sugar, keywords and literals of the language.
const TOKENS: &[&str] = &[
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    ",",
    ".",
    "..",
    ":",
    "::",
    ";",
    "=",
    "±",
    "+-",
    "%",
    "-",
    "+",
    "*",
    "/",
    "^",
    ">=",
    "<=",
    "==",
    "!=",
    "=>",
    "->",
    "#",
    "@",
    "\n",
    " ",
    "\"",
    "//",
    "///",
    "let ",
    "net ",
    "port ",
    "out ",
    "when ",
    "for ",
    "in ",
    "if ",
    "else ",
    "match ",
    "with ",
    "gen ",
    "fn ",
    "use ",
    "module ",
    "component ",
    "package ",
    "symbol ",
    "check ",
    "test ",
    "context ",
    "interface ",
    "connection ",
    "enum ",
    "struct ",
    "meaning ",
    "kind ",
    "unit ",
    "extends ",
    "connect ",
    "assert ",
    "override ",
    "transform ",
    "default ",
    "moved ",
    "where ",
    "prefer ",
    "all ",
    "of ",
    "is ",
    "can ",
    "not ",
    "and ",
    "nc",
    "_",
    "index",
    "self",
    "0",
    "1",
    "3.3V",
    "10kΩ",
    "100nF",
    "1e-9",
    "-5V",
    "2027-03-01",
    "x",
    "a.b",
    "Net",
    "Main",
    "Resistor",
    "true",
    "place(",
    "require(",
    "waive(",
    "use std::units::*\n",
];

/// One edit of a text, applied at char boundaries.
#[derive(Clone, Debug)]
enum Mutation {
    Delete { at: usize, len: usize },
    Insert { at: usize, token: usize },
    Duplicate { at: usize, len: usize },
    SwapLines { a: usize, b: usize },
}

fn mutation() -> impl Strategy<Value = Mutation> {
    prop_oneof![
        (any::<usize>(), 1usize..40).prop_map(|(at, len)| Mutation::Delete { at, len }),
        (any::<usize>(), 0..TOKENS.len()).prop_map(|(at, token)| Mutation::Insert { at, token }),
        (any::<usize>(), 1usize..60).prop_map(|(at, len)| Mutation::Duplicate { at, len }),
        (any::<usize>(), any::<usize>()).prop_map(|(a, b)| Mutation::SwapLines { a, b }),
    ]
}

fn boundary(text: &str, at: usize) -> usize {
    let mut at = at % (text.len() + 1);
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn apply(text: &mut String, m: &Mutation) {
    match *m {
        Mutation::Delete { at, len } => {
            let a = boundary(text, at);
            let b = boundary(text, a.saturating_add(len).min(text.len()));
            text.replace_range(a..b.max(a), "");
        }
        Mutation::Insert { at, token } => {
            let a = boundary(text, at);
            text.insert_str(a, TOKENS[token]);
        }
        Mutation::Duplicate { at, len } => {
            let a = boundary(text, at);
            let b = boundary(text, a.saturating_add(len).min(text.len()));
            let piece = text[a..b.max(a)].to_owned();
            text.insert_str(b.max(a), &piece);
        }
        Mutation::SwapLines { a, b } => {
            let mut lines: Vec<&str> = text.split('\n').collect();
            let n = lines.len();
            lines.swap(a % n, b % n);
            *text = lines.join("\n");
        }
    }
}

/// A project: a seed with a few mutations in one of its files, or a string of tokens.
fn project() -> impl Strategy<Value = Files> {
    let index = any::<prop::sample::Index>;
    prop_oneof![
        4 => (index(), index(), prop::collection::vec(mutation(), 0..6)).prop_map(|(seed, file, ms)| {
            let mut files = seed.get(seeds()).clone();
            let at = file.index(files.len());
            ms.iter().for_each(|m| apply(&mut files[at].1, m));
            files
        }),
        1 => prop::collection::vec(0..TOKENS.len(), 0..80)
            .prop_map(|ts| vec![(CASE_PATH.to_owned(), ts.into_iter().map(|t| TOKENS[t]).collect())]),
    ]
}

struct Run {
    checked: Checked,
    /// Everything that is found, and the nets.
    said: Vec<Diagnostic>,
    nets: String,
    lints: Vec<Diagnostic>,
}

/// How a program is checked: from scratch, or from what earlier runs left.
type Check = fn(&dyn World, FileId, &ProjectLinks) -> Checked;

fn anew(world: &dyn World, root: FileId, links: &ProjectLinks) -> Checked {
    check(world, root, links)
}

fn warm(world: &dyn World, root: FileId, links: &ProjectLinks) -> Checked {
    incr::check(world, root, links).checked
}
fn run(files: &Files, check: Check) -> Run {
    let world = files
        .iter()
        .fold(MemoryWorld::builder(), |w, (p, t)| w.file(p.clone(), t.clone()));
    let world = ProjectWorld::new(world.build().unwrap(), embedded());
    let root = VPath::new(&files[0].0).unwrap();
    let root = world.resolve(&Root::Project, &root).unwrap();
    let checked = check(&world, root, &ProjectLinks::default());
    let outside = Outside {
        world: Some(&world),
        ..Outside::default()
    };
    let (design, found) = design::check_with(&checked, outside);
    let mut said = checked.diagnostics.clone();
    said.extend(found);
    let mut nets = String::new();
    if let Some(design) = &design {
        let w = Values::new(&checked).with_outside(outside);
        let lowered = lower(&w, design, &Options::default(), None);
        said.extend(lowered.diagnostics);
        nets = format!("{:?}", lowered.design.netlist().nets());
    }
    let names = |file| unused::names(&checked, file).into();
    let config = LintConfig::default().with_scope(Scope::Project {
        exclude: vec!["std".to_owned()],
    });
    let linted = Linted {
        checked: &checked,
        names: &names,
    };
    let lints = lint(linted, root, &config);
    Run {
        checked,
        said,
        nets,
        lints,
    }
}

fn check_pipeline(files: &Files, first: Check) {
    // A stack overflow aborts the process before proptest can report; `ZAP_ROBUST_DUMP=file` keeps the source being
    // checked so that it can be read afterwards.
    if let Ok(dump) = std::env::var("ZAP_ROBUST_DUMP") {
        let texts: Vec<String> = files
            .iter()
            .map(|(p, t)| format!("// --- file: {p}\n{t}"))
            .collect();
        std::fs::write(dump, texts.join("\n")).unwrap();
    }
    for (_, text) in files {
        let parsed = zap_syntax::parse(FileId(0), text);
        assert_eq!(parsed.text(), *text, "the tree is lossless");
        if let Some(formatted) = zap_syntax::format::format(text) {
            assert!(
                !zap_syntax::parse(FileId(0), &formatted).has_errors(),
                "formatted text has syntax errors:\n{formatted}"
            );
            assert_eq!(
                zap_syntax::format::format(&formatted).as_deref(),
                Some(formatted.as_str()),
                "the formatter is not idempotent on:\n{formatted}"
            );
        }
    }
    let (first, second) = (run(files, first), run(files, warm));
    assert_eq!(first.said, second.said, "two runs say something else");
    assert_eq!(
        (first.nets, first.lints),
        (second.nets, second.lints),
        "two runs differ"
    );
}

fn config(cases: u32) -> Config {
    let number = |name: &str| std::env::var(name).ok();
    Config {
        cases: number("PROPTEST_CASES")
            .and_then(|c| c.parse().ok())
            .unwrap_or(cases),
        // Deterministic in CI: a fixed seed, no persisted ones, shrinking bounded.
        rng_seed: number("PROPTEST_RNG_SEED")
            .and_then(|s| s.parse().ok())
            .map_or(RngSeed::Fixed(0x5a9_d351), RngSeed::Fixed),
        failure_persistence: Some(Box::new(FileFailurePersistence::Off)),
        max_shrink_iters: 256,
        ..Config::default()
    }
}

#[test]
fn every_seed_passes_the_pipeline() {
    seeds().iter().for_each(|files| check_pipeline(files, warm));
}

proptest! {
    #![proptest_config(config(128))]

    #[test]
    fn mutated_sources_pass_the_pipeline(files in project()) {
        check_pipeline(&files, anew);
    }
}

/// What a run says, without the places, which a fix moves.
fn meant(run: &Run) -> (Vec<String>, &str) {
    let all = run.said.iter();
    let mut said: Vec<String> = all
        .map(|d| format!("{} {}", d.code.as_str(), d.message))
        .collect();
    said.sort();
    (said, &run.nets)
}

/// An unused name is one that can go: without it every project says and connects what it did.
#[test]
fn the_fixes_of_the_lints_change_no_design() {
    let mut wrong = Vec::new();
    let mut fixed = 0;
    for (name, files) in projects() {
        let before = run(files, warm);
        if before.lints.is_empty() {
            continue;
        }
        let sources = &before.checked.program.files;
        let text = |id: FileId| sources.iter().find(|f| f.id == id).map(|f| &*f.text);
        let applied = apply_findings(&before.lints, &text);
        let mut after = files.clone();
        for (id, new) in applied.files {
            let path = sources.iter().find(|f| f.id == id).unwrap().path.path.to_string();
            fixed += 1;
            after.iter_mut().find(|(p, _)| *p == path).unwrap().1 = new;
        }
        let again = run(&after, warm);
        let lints: Vec<&str> = before.lints.iter().map(|d| d.message.as_str()).collect();
        // What was found inside of a name that went is gone with it.
        let ((old, nets), (new, after)) = (meant(&before), meant(&again));
        let more: Vec<&String> = new.iter().filter(|d| !old.contains(d)).collect();
        if nets != after || !more.is_empty() {
            wrong.push(format!("{name}: {lints:?} went, and there is {more:?}"));
        }
        let left: Vec<&str> = again.lints.iter().map(|d| d.message.as_str()).collect();
        // Without a `let` what only it read is the next to go.
        if !left.is_empty() && lints.iter().all(|m| m.starts_with("unused import")) {
            wrong.push(format!("{name}: still {left:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(fixed > 0, "no project has an unused name");
}
