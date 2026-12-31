// A program for measurements by hand: it may fail loudly.
#![allow(clippy::expect_used)]
//! Writes the board of the budgets (docs/11, "Performance"), about 5,000 parts and 50,000 track segments, as a project:
//! `cargo run -p zap-test --example design -- <directory>`.

use std::path::Path;

use zap_test::designs::{Shape, routed};

fn main() {
    let dir = std::env::args_os().nth(1).expect("a directory");
    let write = |path: &str, text: &str| {
        let path = Path::new(&dir).join(path);
        std::fs::create_dir_all(path.parent().expect("a file in the directory")).expect("a directory");
        std::fs::write(path, text).expect("a file");
    };
    let shape = Shape {
        blocks: 132,
        files: 16,
        channels: 8,
    };
    write("zap.toml", "[package]\nname = \"bench\"\n");
    for (path, text) in &routed(&shape).files {
        write(&format!("src/{path}"), text);
    }
}
