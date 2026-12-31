use std::path::{Path, PathBuf};

use super::{Recent, files, open};

#[test]
fn recent_projects_are_unique_newest_first_and_bounded() {
    let mut recent = Recent::parse("/a\n\n/b\n/a\n");
    assert_eq!(recent.dirs, [PathBuf::from("/a"), PathBuf::from("/b")]);
    recent.touch(Path::new("/b"));
    assert_eq!(recent.dirs, [PathBuf::from("/b"), PathBuf::from("/a")]);
    for i in 0..20 {
        recent.touch(Path::new(&format!("/p{i}")));
    }
    assert_eq!(recent.dirs.len(), Recent::LIMIT);
    assert_eq!(recent.dirs[0], PathBuf::from("/p19"));
    assert_eq!(Recent::parse(&recent.to_text()), recent);
}

#[test]
fn the_example_project_is_found_from_a_file_and_a_directory() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/sensor-node");
    let project = open(&example.join("src")).expect("found from a subdirectory");
    assert!(project.dir.ends_with("sensor-node"));
    assert_eq!(project.main, "src/main.zap");
    let files = files(&project, None).expect("loads");
    assert!(files.files.iter().any(|(path, _)| path == "src/main.zap"));
    assert!(!files.std.is_empty());
    let from_file = open(&example.join("src/main.zap")).expect("found from a file");
    assert_eq!(from_file.main, "src/main.zap");
    assert!(open(Path::new("/")).is_err());
}
