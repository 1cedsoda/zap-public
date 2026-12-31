//! The designs of the repository, elaborated: the cases of a corpus and the examples.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_build::{Build, BuildOptions};
use zap_lang::outcome::Elaborated;
use zap_lang::project::{ProjectWorld, stdlib};
use zap_test::{CASE_PATH, discover};

pub fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// A project of `files` with the std of the repository; its root file is `main.zap`.
pub fn project(files: &[(&str, &str)]) -> zap_session::ops::Project {
    let std = stdlib::embedded().into_iter();
    let std: Vec<(String, String)> = std.map(|(path, text)| (format!("std/{path}"), text)).collect();
    let mut all: Vec<(&str, &str)> = std.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    if !files.iter().any(|(path, _)| *path == "zap.toml") {
        all.push(("zap.toml", "[package]\n"));
    }
    all.extend(files);
    zap_session::ops::Project::from_files(&all, "main.zap").unwrap()
}

/// The design of a project, whatever is wrong with it.
pub fn built(project: &zap_session::ops::Project) -> Elaborated {
    let root = project.world().resolve(&Root::Project, project.root()).unwrap();
    let build = Build::new(Arc::new(project.world().clone()), root, BuildOptions::default());
    (**build.elaborated()).clone()
}

/// The design of a project between two operations: without errors, but for ports that wait for their connection.
pub fn elaborated(project: &zap_session::ops::Project) -> Elaborated {
    let e = built(project);
    let is_open = |d: &&zap_base::diag::Diagnostic| d.code.as_str() == "connect.unmatched";
    let wrong = e.diagnostics.errors().find(|d| !is_open(d)).cloned();
    assert!(wrong.is_none(), "{wrong:?}");
    assert!(e.elaborated);
    e
}

/// The sources below `src` of an example and its manifest, by their path in the project.
pub fn example(name: &str) -> Vec<(String, String)> {
    let dir = repository().join("examples").join(name);
    let mut files = vec![(
        "zap.toml".to_owned(),
        std::fs::read_to_string(dir.join("zap.toml")).unwrap(),
    )];
    for entry in std::fs::read_dir(dir.join("src")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "zap") {
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            files.push((format!("src/{file}"), std::fs::read_to_string(&path).unwrap()));
        }
    }
    files.sort();
    files
}

/// The design of `files` with the root file `src/main.zap`, which has no errors.
pub fn clean(files: &[(String, String)]) -> Elaborated {
    let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let e = design(&files, "src/main.zap").expect("a design");
    assert!(!e.diagnostics.has_errors(), "{:?}", e.diagnostics);
    e
}

/// The design of `files` with the root module `main`; `None` when there is none.
pub fn design(files: &[(&str, &str)], main: &str) -> Option<Elaborated> {
    let mut world = MemoryWorld::builder();
    if !files.iter().any(|(path, _)| *path == "zap.toml") {
        world = world.file("zap.toml", "[package]\n");
    }
    for (path, text) in files {
        world = world.file((*path).to_owned(), (*text).to_owned());
    }
    let world = ProjectWorld::new(world.build().unwrap(), stdlib::embedded());
    let root = world.resolve(&Root::Project, &VPath::new(main).unwrap()).unwrap();
    let build = Build::new(Arc::new(world), root, BuildOptions::default());
    let e = build.elaborated();
    e.elaborated.then(|| (**e).clone())
}
/// `n` blocks on one rail and one bus: a sheet with more pins on the bus than wires can lead to it.
pub fn on_one_bus(n: usize) -> (String, Elaborated) {
    let shape = zap_test::designs::Shape {
        blocks: n,
        files: 1,
        channels: 1,
    };
    let design = zap_test::designs::blocks(&shape);
    let files: Vec<(&str, &str)> = design
        .files
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    (format!("{n} blocks"), elaborated(&project(&files)))
}

/// Every case of the corpus that has a design.
pub fn corpus() -> impl Iterator<Item = (String, Elaborated)> {
    let files = discover(&repository().join("spec/corpus")).0;
    files.into_iter().flat_map(move |file| {
        let stem = file.stem().to_owned();
        let cases = file.cases.into_iter();
        cases.filter_map(move |case| {
            let e = design(&case.all_files(), CASE_PATH)?;
            Some((format!("{stem}::{}", case.name), e))
        })
    })
}
