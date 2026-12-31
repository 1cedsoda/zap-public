//! The outputs that must be bit-identical on every platform ([`outputs`]): a test of their set, and with
//! `--listing [PROJECT_DIR...]` the hash of every output of each project, one line each, on stdout (without
//! directories: every project under `examples/`). Built natively and for `wasm32-wasip1` (run under wasmtime
//! with the repository as a preopened directory), the two listings must be identical
//! (`tools/wasm_determinism.sh`).

// A command-line tool reports on stderr; the checks may fail loudly.
#![allow(clippy::print_stderr, clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use libtest_mimic::{Arguments, Trial};

mod checks;
mod outputs;

/// Project files: every file below `dir` except generated folders (`out`, `target`) and hidden entries.
fn read_project(dir: &Path) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![(dir.to_path_buf(), String::new())];
    while let Some((path, prefix)) = stack.pop() {
        for entry in std::fs::read_dir(&path)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || (prefix.is_empty() && (name == "out" || name == "target")) {
                continue;
            }
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if entry.file_type()?.is_dir() {
                stack.push((entry.path(), relative));
            } else {
                files.insert(relative, std::fs::read(entry.path())?);
            }
        }
    }
    Ok(files)
}

fn examples() -> io::Result<Vec<PathBuf>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("zap.toml").is_file())
        .collect();
    dirs.sort();
    Ok(dirs)
}

/// The hash lines of the projects in `dirs`; the problems of those that give none.
fn listing(dirs: &[PathBuf]) -> Result<String, String> {
    let mut text = String::new();
    let mut problems = String::new();
    for dir in dirs {
        let name = dir
            .file_name()
            .map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
        let result = read_project(dir)
            .map_err(|e| e.to_string())
            .and_then(|files| outputs::outputs(&files).map_err(|p| format!("{p:?}")));
        match result {
            Ok(outputs) => text.push_str(&outputs::hash_lines(&name, &outputs)),
            Err(problem) => problems.push_str(&format!("{}: {problem}\n", dir.display())),
        }
    }
    if problems.is_empty() {
        Ok(text)
    } else {
        Err(problems)
    }
}

fn print_listing(dirs: Vec<PathBuf>) -> ExitCode {
    let dirs = if dirs.is_empty() { examples() } else { Ok(dirs) };
    let text = dirs
        .map_err(|e| format!("cannot list the examples: {e}"))
        .and_then(|dirs| listing(&dirs));
    match text {
        Ok(text) if io::stdout().write_all(text.as_bytes()).is_ok() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(problem) => {
            eprintln!("golden: {problem}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some("--listing") {
        return print_listing(args.map(PathBuf::from).collect());
    }
    let trials = checks::ALL
        .iter()
        .map(|&(name, check)| {
            Trial::test(name, move || {
                check();
                Ok(())
            })
        })
        .collect();
    libtest_mimic::run(&Arguments::from_args(), trials).exit_code()
}
