// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The pours and wires of the examples, as they are laid out from their locks, against the copper beside them as it is made.

use std::path::Path;
use std::sync::Arc;

use zap_base::world::{Inputs, MemoryDisk, Root, VPath, World};
use zap_build::project::Project;
use zap_build::{Build, BuildOptions};
use zap_geom::board::copper::LaidBy;
use zap_geom::board::zones::TOLERANCE;
use zap_geom::board::zones::closest::{beside_tracks, closest};
use zap_lang::project::ProjectWorld;
use zap_lang::project::stdlib::embedded;

const EXAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../examples");

/// Puts the files below `dir` on `disk` and the projects among its directories in `projects`.
fn read(dir: &Path, to: &Path, mut disk: MemoryDisk, projects: &mut Vec<std::path::PathBuf>) -> MemoryDisk {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap();
        let there = to.join(name);
        if path.is_dir() {
            if name != "out" && !name.to_string_lossy().starts_with('.') {
                disk = read(&path, &there, disk, projects);
            }
        } else if let Ok(text) = std::fs::read_to_string(&path) {
            if name == "zap.toml" {
                projects.push(to.to_path_buf());
            }
            disk = disk.file(there, text);
        }
    }
    disk
}

/// What the rules let pass of a width, too: corners are rounded to whole nanometers more than once.
const PASSES: f64 = 10.0;

#[test]
fn the_pours_and_wires_of_the_examples_keep_their_clearance() {
    let mut projects = Vec::new();
    let disk = MemoryDisk::new().file("/repo/.git/HEAD", "");
    let disk = read(Path::new(EXAMPLES), Path::new("/repo"), disk, &mut projects);
    let (mut measured, mut wires) = (0, 0);
    for dir in projects {
        let project = Project::discover(&disk, &dir).expect("a project");
        let linked = project.link(&disk, None).expect("a readable project");
        let base = project.world(&disk, &linked, Inputs::new()).expect("a world");
        let world = ProjectWorld::new(base, embedded());
        let Ok(root) = world.resolve(&Root::Project, &VPath::new(&project.main).unwrap()) else {
            continue;
        };
        let build = Build::new(Arc::new(world), root, BuildOptions::linked(linked.links.clone()));
        let (e, board) = (build.elaborated(), &build.layout().board);

        let setup = build.setup();
        for near in beside_tracks(&e.design, board, &setup.footprints) {
            let item = &board.copper[near.item];
            let LaidBy::Router { route, .. } = &item.by else {
                continue;
            };
            wires += 1;
            let stated = route.and_then(|r| e.layout.autoroutes[r].clearance);
            let short = stated.unwrap_or(setup.rules.clearance).0 as f64 - near.gap;
            // The router takes chords for the arcs of pads and holes.
            let passes = TOLERANCE.0 as f64 + PASSES;
            assert!(short < passes, "{}: {near:?}, {short} nm too near", dir.display());
        }
        for near in closest(&e.layout.zones, &e.design, board, &build.setup().footprints) {
            for near in near.into_iter().flatten() {
                measured += 1;
                assert!(near.short() < PASSES, "{}: {near:?}", dir.display());
            }
        }
    }
    assert!(measured > 10 && wires > 100, "{measured} pours, {wires} wires");
}
