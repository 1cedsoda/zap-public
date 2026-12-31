//! What must hold for the outputs of any project, and for the listing of the examples.

use std::collections::BTreeMap;

use super::listing;
use super::outputs::{Problem, hash_lines, outputs};

/// Every check by name, for the test runner.
pub const ALL: &[(&str, fn())] = &[
    (
        "missing_root_is_a_problem_not_a_panic",
        missing_root_is_a_problem_not_a_panic,
    ),
    ("same_files_same_outputs", same_files_same_outputs),
    (
        "invalid_utf8_and_garbage_do_not_panic",
        invalid_utf8_and_garbage_do_not_panic,
    ),
    (
        "examples_have_netlist_scenes_and_fab_files",
        examples_have_netlist_scenes_and_fab_files,
    ),
];

fn divider() -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert(
        "zap.toml".to_owned(),
        b"[package]\nname = \"tiny\"\nmain = \"main.zap\"\n".to_vec(),
    );
    files.insert("main.zap".to_owned(), b"module Main() {\n}\n".to_vec());
    files
}

fn missing_root_is_a_problem_not_a_panic() {
    let mut files = divider();
    files.remove("main.zap");
    assert_eq!(outputs(&files), Err(Problem::NoRoot("main.zap".to_owned())));
}

fn same_files_same_outputs() {
    let files = divider();
    let a = outputs(&files).unwrap();
    let b = outputs(&files).unwrap();
    assert_eq!(a, b);
    assert!(a.iter().any(|o| o.name == "diagnostics"));
    assert_eq!(hash_lines("p", &a), hash_lines("p", &b));
}

fn invalid_utf8_and_garbage_do_not_panic() {
    let mut files = divider();
    files.insert("main.zap".to_owned(), vec![0xff, 0xfe, 0x00, b'{', 0x80]);
    files.insert("zap.toml".to_owned(), vec![0xc3, 0x28]);
    let _ = outputs(&files);
}

/// Every example gives its full set of outputs natively; `tools/wasm_determinism.sh` compares them with
/// the wasm build.
fn examples_have_netlist_scenes_and_fab_files() {
    let text = listing(&super::examples().unwrap()).unwrap();
    for needle in [
        "sensor-node/netlist ",
        "sensor-node/scene/schematic ",
        "sensor-node/scene/board ",
        "sensor-node/drc ",
        "sensor-node/fab.zip ",
        "divider/netlist ",
        "hdi-flex/fab.zip ",
    ] {
        assert!(text.contains(needle), "no {needle:?} in\n{text}");
    }
}
