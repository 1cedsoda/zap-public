use std::path::{Path, PathBuf};

use super::{Outcome, ref_path};

#[test]
fn reference_path_sits_next_to_the_corpus_file() {
    assert_eq!(
        ref_path(Path::new("spec/corpus/nets.zap"), "main", "tree"),
        PathBuf::from("spec/corpus/nets.main.tree.ref")
    );
}

#[test]
fn outcome_builder() {
    let outcome = Outcome::new(Vec::new())
        .with_stage("tree", "x\n")
        .with_stage("ir", "y\n");
    let stages: Vec<&str> = outcome.stages.keys().map(String::as_str).collect();
    assert_eq!(stages, ["ir", "tree"]);
    assert!(outcome.diagnostics.is_empty());
}
