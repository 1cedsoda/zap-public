// Test helpers outside #[test] functions may fail loudly; the workspace denies these lints for production.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! The footprints of the sensor node (`spec/corpus/sensor_node.zap`) and the pins on their pads against
//! `recorded/footprints.sensor_node.txt`.

use std::path::{Path, PathBuf};

use zap_base::world::{MemoryWorld, Root, VPath, World};
use zap_geom::board::Footprint;
use zap_geom::footprint::Solid;
use zap_geom::layers::fab::JLCPCB_STANDARD_2L;
use zap_lang::project::stdlib::embedded;
use zap_lang::project::{ProjectLinks, ProjectWorld};
use zap_lang::query::{design, world};
use zap_lang::{check, packages, symbols};
use zap_test::{CASE_PATH, Recorded, discover};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn world_of(files: Vec<(String, String)>) -> MemoryWorld {
    let builder = files
        .into_iter()
        .fold(MemoryWorld::builder(), |b, (p, t)| b.file(p, t));
    builder.build().expect("a world")
}

fn root(world: &dyn World, path: &str) -> zap_base::diag::FileId {
    let path = VPath::new(path).expect("a path");
    world.resolve(&Root::Project, &path).expect("a file")
}

/// Where a ring starts and which way it runs says nothing about a prism.
fn normal(mut footprint: Footprint) -> Footprint {
    for part in &mut footprint.body.parts {
        if let Solid::Prism { profile, .. } = &mut part.solid {
            let next = |i: usize| profile[(i + 1) % profile.len()];
            let twice = |i: usize| {
                let (a, b) = (profile[i], next(i));
                i128::from(a.x.0) * i128::from(b.y.0) - i128::from(b.x.0) * i128::from(a.y.0)
            };
            if (0..profile.len()).map(twice).sum::<i128>() < 0 {
                profile.reverse();
            }
            let least = (0..profile.len()).min_by_key(|i| profile[*i]).unwrap_or(0);
            profile.rotate_left(least);
        }
    }
    footprint
}

#[test]
fn the_sensor_node_has_the_recorded_footprints() {
    let footprints = zap_build::target::footprints(Some(&JLCPCB_STANDARD_2L));

    let (corpus, _) = discover(&repo().join("spec/corpus"));
    let file = corpus
        .iter()
        .find(|f| f.stem() == "sensor_node")
        .expect("the sensor node");
    let files = file.cases[0].all_files();
    let new = world_of(
        files
            .iter()
            .map(|(p, t)| ((*p).to_owned(), (*t).to_owned()))
            .collect(),
    );
    let new = ProjectWorld::new(new, embedded());
    let checked = check(&new, root(&new, CASE_PATH), &ProjectLinks::default());
    let w = world::World::new(&checked);
    let design = design::build(&w).expect("a design");
    let made = packages::build(&w, &design, &footprints.options);
    assert!(made.findings.is_empty(), "{:?}", made.findings);
    let drawn = symbols::build(&w, &design);
    assert!(drawn.findings.is_empty(), "{:?}", drawn.findings);

    assert!(made.parts.len() > 30, "{} parts", made.parts.len());
    let recorded = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/recorded/footprints.sensor_node.txt"
    );
    let mut out = Recorded::new(recorded);
    for (path, part) in &made.parts {
        let about = format!("{} pads", part.footprint.pads.len());
        let made = format!("{:?} {:?}", normal((*part.footprint).clone()), part.pins);
        out.add_hash(&path.to_string(), &about, &made);
    }
    out.assert();
}
