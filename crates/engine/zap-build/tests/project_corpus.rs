// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! `spec/projects`: projects next to and inside each other. The files of a case are a Git repository on a disk
//! in memory; its project `board/` is found, linked and analyzed as every front end does it.

use std::path::Path;
use std::sync::Arc;

use zap_base::world::{Inputs, MemoryDisk, Root, VPath, World};
use zap_build::project::Project;
use zap_build::{Build, BuildOptions, Checks};
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;
use zap_test::{Case, Outcome};

fn run(case: &Case) -> Outcome {
    let mut disk = MemoryDisk::new().file("/repo/.git/HEAD", "");
    for file in &case.files {
        disk = disk.file(Path::new("/repo").join(&file.path), file.text.clone());
    }
    let project = Project::discover(&disk, Path::new("/repo/board/src")).expect("a project");
    assert_eq!(project.dir, Path::new("/repo/board"));
    let linked = project.link(&disk, None).expect("a readable project");

    let base = project.world(&disk, &linked, Inputs::new()).expect("a world");
    let world = ProjectWorld::new(base, embedded());
    let id_of = |path: &str| {
        let full = Path::new("/repo").join(path);
        let roots = linked
            .dirs
            .iter()
            .map(|(id, dir)| (Root::Dependency(id.clone()), dir.clone()));
        // Dependencies first: one inside the project is below its directory too.
        roots
            .chain([(Root::Project, project.dir.clone())])
            .find_map(|(root, dir)| {
                let rest = full.strip_prefix(&dir).ok()?.to_str()?;
                world.resolve(&root, &VPath::new(rest).ok()?).ok()
            })
    };

    let root = world
        .resolve(&Root::Project, &VPath::new(&project.main).unwrap())
        .expect("the root file");
    let options = BuildOptions::linked(linked.links.clone());
    let build = Build::new(Arc::new(world.clone()), root, options);
    let analysis = build.analysis(Checks::Program);
    // The lints are another corpus's.
    let mut diagnostics = analysis.manifest_problems.clone();
    diagnostics.extend(analysis.program_diagnostics.iter().cloned());

    let mut outcome = Outcome::new(diagnostics);
    for file in &case.files {
        match id_of(&file.path) {
            Some(id) => outcome = outcome.with_file(file.path.as_str(), id),
            None => assert!(
                file.expectations.is_empty(),
                "`{}` belongs to no project of the case",
                file.path
            ),
        }
    }
    outcome
}

fn main() {
    zap_test::main(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../../spec/projects"),
        run,
    );
}
