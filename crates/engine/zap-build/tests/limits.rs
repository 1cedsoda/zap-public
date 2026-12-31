// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `steps` in `[limits]` of the manifest is the budget of a build and of each check over it (spec 8.7).

use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions, Checks};
use zap_lang::project::{ProjectWorld, stdlib};

/// The errors of a build: code, message and hints.
fn found(manifest: &str, main: &str) -> Vec<(String, String, Vec<String>)> {
    let world = MemoryWorld::builder()
        .file("zap.toml", format!("[package]\nname = \"case\"\n{manifest}"))
        .file("src/main.zap", main);
    let world = ProjectWorld::new(world.build().unwrap(), stdlib::embedded());
    let root = VPath::new("src/main.zap").unwrap();
    let root = world.resolve(&Root::Project, &root).unwrap();
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    let analysis = build.analysis(Checks::Design);
    let errors = analysis.diagnostics.iter().filter(|d| d.is_error());
    errors
        .map(|d| (d.code.as_str().to_owned(), d.message.clone(), d.hints.clone()))
        .collect()
}

/// A design of about `design` steps under a check of about `check`.
fn source(design: u32, check: u32) -> String {
    format!(
        "use std::electrical::Net\nuse std::check::*\n\
         check Slow for electrical {{ for i in 0..{check} {{ let x = i }} }}\n\
         module Main() {{\n  net a\n  gen {{ for i in 0..{design} {{ let x = i }} }}\n}}\n"
    )
}

fn over(of: &str, budget: u64) -> Vec<(String, String, Vec<String>)> {
    vec![(
        "eval.budget".to_owned(),
        format!("the {of} takes more than {budget} steps; it stops here"),
        vec!["`steps` in `[limits]` of `zap.toml` sets the limit".to_owned()],
    )]
}

#[test]
fn a_project_lowers_and_raises_the_budget_of_steps() {
    let large = source(1_100_000, 1);
    assert_eq!(found("", &large), over("build", 1_000_000));
    assert_eq!(found("[limits]\nsteps = 3_000_000\n", &large), []);
    let small = source(3000, 1);
    assert_eq!(found("", &small), []);
    assert_eq!(found("[limits]\nsteps = 2000\n", &small), over("build", 2000));
}

#[test]
fn each_check_has_a_budget_of_its_own() {
    let limits = "[limits]\nsteps = 5000\n";
    assert_eq!(found(limits, &source(4000, 4000)), []);
    assert_eq!(found(limits, &source(4000, 6000)), over("check", 5000));
}
