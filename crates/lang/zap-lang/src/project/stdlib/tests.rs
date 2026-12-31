use std::fs;
use std::path::Path;

use super::embedded;

#[test]
fn the_embedded_std_is_the_directory_of_the_specification() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../spec/std");
    let mut on_disk = Vec::new();
    let mut open = vec![root.clone()];
    while let Some(dir) = open.pop() {
        for path in fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()) {
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|e| e == "zap") {
                let name = path.strip_prefix(&root).unwrap().to_str().unwrap().to_owned();
                on_disk.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    on_disk.sort();
    assert!(!on_disk.is_empty());
    assert_eq!(embedded(), on_disk);
}
