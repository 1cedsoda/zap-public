use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::diag::{Code, Diagnostic, FileId, Severity, SourceLookup, Span};
use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::board::Placements;
use zap_geom::footprint::Options;

use crate::facts::codes::WAIVE_UNUSED;
use crate::lint::Linted;
use crate::outcome::Elaborated;
use crate::project::stdlib::embedded;
use crate::project::{Analysis, AnalyzeOptions, DesignRules, LintScope, ProjectWorld, analyze_with};
use crate::query::design;
use crate::query::world::World as Values;
use crate::{check, facts, unused};

const MANIFEST: &str = "[package]\nname = \"board\"\n\n[style]\nspelling = \"ascii\"\n";

const PARTS: &str = "\
use std::units::*
use std::electrical::Net
use std::passive::Resistor

/// Half of the input.
module Divider() {
  port input: Net
  port out: Net
  port gnd: Net
  let top = Resistor(value: 10kOhm +- 1%) { a: input, b: out }
  let bottom = Resistor(value: 10kΩ +- 1%) { a: out, b: gnd }
}
";

const MAIN: &str = "\
use std::units::*
use std::electrical::Net
use ./parts::Divider

/// The board.
module Main(scale: Int = 2) {
  net supply { voltage: 4V .. 6V }
  net out
  net gnd
  let unused = 3
  let d = Divider() { input: supply, out: out, gnd: gnd }
  assert scale > 1
}
";

fn analysis_of(manifest: &str, main: &str, lint_scope: LintScope) -> (ProjectWorld<MemoryWorld>, Analysis) {
    let base = MemoryWorld::builder()
        .file("zap.toml", manifest.to_owned())
        .file("src/main.zap", main.to_owned())
        .file("src/parts.zap", PARTS)
        .build()
        .unwrap();
    let world = ProjectWorld::new(base, embedded());
    let options = AnalyzeOptions {
        lint_scope,
        ..AnalyzeOptions::default()
    };
    let path = VPath::new("src/main.zap").unwrap();
    let root = world.resolve(&Root::Project, &path).unwrap();
    let checked = check(&world, root, &options.links);
    let values = Values::new(&checked);
    let mut elaborated = Elaborated {
        diagnostics: checked.diagnostics.iter().cloned().collect(),
        ..Elaborated::default()
    };
    if let Some(design) = design::build(&values) {
        let lowered = facts::lower(&values, &design, &Options::default(), None);
        elaborated.elaborated = true;
        elaborated.waivers = lowered.waivers;
        elaborated.diagnostics.extend_iter(lowered.diagnostics);
    }
    let names = |file| unused::names(&checked, file).into();
    let linted = Linted {
        checked: &checked,
        names: &names,
    };
    let rules = DesignRules::Judged(None);
    let analysis = analyze_with(&world, root, Arc::new(elaborated), linted, rules, &options);
    (world, analysis)
}

fn analysis(main: &str) -> (ProjectWorld<MemoryWorld>, Analysis) {
    analysis_of(MANIFEST, main, LintScope::Project)
}

fn with_lints(lints: &str, main: &str) -> Analysis {
    analysis_of(&format!("{MANIFEST}[lints]\n{lints}"), main, LintScope::Project).1
}

fn shown(a: &Analysis) -> String {
    zap_base::diag::render_all(&a.diagnostics, &a.sources)
}

fn with_code<'a>(a: &'a Analysis, code: &str) -> Vec<&'a Diagnostic> {
    a.diagnostics.iter().filter(|d| d.code.as_str() == code).collect()
}

#[test]
fn a_project_with_std_checks_elaborates_and_lints() {
    let (world, a) = analysis(MAIN);
    assert!(!a.has_errors(), "{}", shown(&a));
    assert!(a.elaborated.elaborated, "{}", shown(&a));
    assert_eq!(a.manifest.name.as_deref(), Some("board"));

    // The manifest's spelling policy reaches the lints; std is outside the project scope.
    let non_ascii: Vec<&str> = a
        .findings
        .iter()
        .filter(|d| d.code.as_str() == "style.non_ascii")
        .filter_map(|d| a.sources.name(d.span.file))
        .collect();
    assert_eq!(non_ascii, ["src/parts.zap"], "{}", shown(&a));
    assert!(a.findings.iter().any(|d| d.code.as_str() == "lint.unused_let"));
    let of_std = |file: FileId| world.is_std(file);
    assert!(
        a.diagnostics.iter().all(|d| !of_std(d.span.file)),
        "{}",
        shown(&a)
    );

    // Reports: the same diagnostics, resolved, in path order.
    assert_eq!(a.reports.len(), a.diagnostics.len());
    let files: Vec<String> = a
        .reports
        .iter()
        .map(|r| r.location.as_ref().map_or(String::new(), |l| l.file.clone()))
        .collect();
    assert!(files.is_sorted(), "{files:?}");
}

#[test]
fn root_scope_lints_only_the_root_module() {
    let (_, a) = analysis_of(MANIFEST, MAIN, LintScope::Root);
    let files: BTreeSet<Option<&str>> = a.findings.iter().map(|d| a.sources.name(d.span.file)).collect();
    assert_eq!(files, BTreeSet::from([Some("src/main.zap")]), "{}", shown(&a));
}

#[test]
fn manifest_problems_and_errors_are_reported() {
    let broken = MAIN.replace("  let unused = 3\n", "  let unused = 3V + 1A\n");
    let (_, a) = analysis_of("[lints]\nbogus = \"warn\"\n", &broken, LintScope::Project);
    assert!(a.has_errors());
    let report = a.reports.iter().find(|r| r.code == "lint.config").unwrap();
    assert_eq!(report.location.as_ref().unwrap().file, "zap.toml");
    assert_eq!(
        a.reports.first().unwrap().location.as_ref().unwrap().file,
        "src/main.zap"
    );
    let lint = a.lint_diagnostics();
    assert!(lint.iter().any(|d| d.code.as_str() == "units.mismatch"));
    assert!(lint.iter().any(|d| d.code.as_str() == "lint.config"));
}

#[test]
fn manifest_levels_apply_to_elaboration_findings() {
    let undecided = MAIN.replace("  assert scale > 1\n", "  assert supply.voltage >= 5V\n");
    let plain = with_lints("", &undecided);
    let found = with_code(&plain, "assert.undecided");
    assert_eq!(found.len(), 1, "{}", shown(&plain));
    assert_eq!(found[0].severity, Severity::Warning);

    let allowed = with_lints(
        "\"assert.undecided\" = { level = \"allow\", reason = \"the supply is checked on the bench\" }\n",
        &undecided,
    );
    assert!(
        with_code(&allowed, "assert.undecided").is_empty(),
        "{}",
        shown(&allowed)
    );
    assert!(with_code(&allowed, "allow.unused").is_empty());
    assert!(
        allowed.manifest_problems.is_empty(),
        "{:?}",
        allowed.manifest_problems
    );

    let denied = with_lints("assert.undecided = \"deny\"\n", &undecided);
    let found = with_code(&denied, "assert.undecided");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].severity, Severity::Error);
    assert!(denied.has_errors());

    let unused = with_lints(
        "\"assert.undecided\" = { level = \"allow\", reason = \"nothing open\" }\n",
        MAIN,
    );
    let found = with_code(&unused, "allow.unused");
    assert_eq!(found.len(), 1, "{}", shown(&unused));
    assert_eq!(unused.sources.name(found[0].span.file), Some("zap.toml"));

    let no_reason = with_lints("\"assert.undecided\" = \"allow\"\n", &undecided);
    assert_eq!(with_code(&no_reason, "assert.undecided").len(), 1);
    assert_eq!(with_code(&no_reason, "lint.config").len(), 1);
}

/// What a check of the design might say: one finding per resistor of the divider.
fn resistors() -> Vec<Diagnostic> {
    ["d.top", "d.bottom"]
        .into_iter()
        .map(|p| Diagnostic::warning(Code("test.resistor"), Span::DETACHED, "a resistor").with_path(p))
        .collect()
}

#[test]
fn design_checks_report_through_the_analysis_and_the_waivers() {
    let (world, a) = analysis(MAIN);
    let a = a.judged(&world, resistors(), &Placements::new());
    let paths: Vec<Option<&str>> = a.design_findings.iter().map(|d| d.path.as_deref()).collect();
    assert_eq!(paths, [Some("d.top"), Some("d.bottom")]);
    assert_eq!(with_code(&a, "test.resistor").len(), 2);

    let waived = MAIN
        .replace("use ./parts", "use std::design::waive\nuse ./parts")
        .replace(
            "  assert scale > 1\n",
            "  waive(\"test.resistor\", at: d.top, because: \"checked by hand\")\n",
        );
    let (world, a) = analysis(&waived);
    assert_eq!(with_code(&a, WAIVE_UNUSED.as_str()).len(), 1, "{}", shown(&a));
    let a = a.judged(&world, resistors(), &Placements::new());
    let paths: Vec<Option<&str>> = a.design_findings.iter().map(|d| d.path.as_deref()).collect();
    assert_eq!(paths, [Some("d.bottom")], "{}", shown(&a));
    assert!(
        with_code(&a, WAIVE_UNUSED.as_str()).is_empty(),
        "the waiver is used: {}",
        shown(&a)
    );
}
