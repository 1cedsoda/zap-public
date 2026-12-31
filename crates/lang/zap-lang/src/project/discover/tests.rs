use zap_base::diag::FileId;

use super::{StdSource, enters_dir, is_loaded, is_project_file, root_file, skips_dir, std_files};
use crate::project::Manifest;

#[test]
fn walking_rules() {
    for skipped in [".git", "target", "out", "build", "node_modules"] {
        assert!(skips_dir(skipped), "{skipped}");
    }
    assert!(!skips_dir("src"));
    assert!(enters_dir("src", || false));
    assert!(!enters_dir("src", || true), "a project of its own");
    assert!(!enters_dir("target", || false));
    assert!(is_project_file("zap.toml"));
    assert!(is_project_file("src/a.zap"));
    assert!(!is_project_file("src/zap.toml"));
    assert!(!is_project_file("notes.md"));
}

#[test]
fn a_snapshot_holds_what_a_build_reads() {
    for path in [
        "zap.toml",
        "src/a.zap",
        "zap.lock",
        "supply/x.json",
        "supply/jlcpcb/x.json",
        "supply/shelf/lab/x.json",
        "datasheets/parts/ldo/X.toml",
        "footprints/R_0603.kicad_mod",
    ] {
        assert!(is_loaded(path), "{path}");
    }
    for path in [
        "footprints/notes.md",
        "footprints/old/R.kicad_mod",
        "R.kicad_mod",
        "src/zap.lock",
    ] {
        assert!(!is_loaded(path), "{path}");
    }
}

#[test]
fn root_file_is_the_named_one_or_the_manifests() {
    let (manifest, _) = Manifest::parse(FileId(0), "[package]\nmain = \"src/top.zap\"\n");
    assert_eq!(root_file(&manifest, None), "src/top.zap");
    assert_eq!(root_file(&manifest, Some("src/ok.zap")), "src/ok.zap");
}

#[test]
fn std_source_order() {
    let (with, _) = Manifest::parse(FileId(0), "[std]\npath = \"../std\"\n");
    let without = Manifest::default();
    assert_eq!(
        StdSource::choose(&with, Some("/env")),
        StdSource::Manifest("../std".to_owned())
    );
    assert_eq!(
        StdSource::choose(&without, Some("/env")),
        StdSource::Environment("/env".to_owned())
    );
    assert_eq!(StdSource::choose(&without, Some("")), StdSource::Embedded);
    assert_eq!(StdSource::choose(&without, None), StdSource::Embedded);
    let files = std_files([
        ("b.zap".to_owned(), String::new()),
        ("README.md".to_owned(), String::new()),
        ("a.zap".to_owned(), String::new()),
    ]);
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["a.zap", "b.zap"]);
}
