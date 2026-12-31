//! Results that a test compares with what they were when somebody read them: a file of lines `name: value`, for many
//! small results that no corpus case has. `ZAP_BLESS=1` writes the file; the lines that change are then read in the diff.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::{Mode, fnv1a64};

/// The results of one test so far.
#[derive(Debug)]
pub struct Recorded {
    path: PathBuf,
    results: BTreeMap<String, String>,
}

impl Recorded {
    /// `path` belongs to one test alone: tests run at the same time.
    pub fn new(path: impl Into<PathBuf>) -> Recorded {
        Recorded {
            path: path.into(),
            results: BTreeMap::new(),
        }
    }

    /// Adds a result of one line. The second one of a name is `name #2`.
    pub fn add(&mut self, name: &str, value: impl std::fmt::Display) {
        let mut key = name.to_owned();
        let mut n = 1;
        while self.results.contains_key(&key) {
            n += 1;
            key = format!("{name} #{n}");
        }
        self.results.insert(key, value.to_string());
    }

    /// Adds the hash of a result that is too long to read, after `about`, which says in words what it is.
    pub fn add_hash(&mut self, name: &str, about: &str, result: &str) {
        let hash = fnv1a64(result.as_bytes());
        self.add(name, format_args!("{about}, {hash:016x}"));
    }

    fn text(&self) -> String {
        let lines = self
            .results
            .iter()
            .map(|(name, value)| format!("{name}: {value}\n"));
        lines.collect()
    }

    /// What is not as recorded, a line each: `-` for what the file has, `+` for what there is now. Writes the file instead
    /// when `mode` says so.
    fn differences(&self, mode: Mode) -> std::io::Result<Vec<String>> {
        let now = self.text();
        if mode != Mode::Check {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&self.path, now)?;
            return Ok(Vec::new());
        }
        let known = std::fs::read_to_string(&self.path)?;
        let gone = known.lines().filter(|l| !now.lines().any(|n| n == *l));
        let new = now.lines().filter(|l| !known.lines().any(|k| k == *l));
        let gone = gone.map(|l| format!("- {l}"));
        Ok(gone.chain(new.map(|l| format!("+ {l}"))).collect())
    }

    /// Fails the test unless every result is as recorded, and nothing is missing.
    #[allow(clippy::panic, reason = "a test harness reports failures by failing the test")]
    pub fn assert(&self) {
        assert!(!self.results.is_empty(), "nothing to compare");
        let path = self.path.display();
        match self.differences(Mode::from_env()) {
            Ok(differ) if differ.is_empty() => {}
            Ok(differ) => panic!("{path}: {} lines differ\n{}", differ.len(), differ.join("\n")),
            Err(e) => panic!("{path}: {e}; `ZAP_BLESS=1` writes it"),
        }
    }
}

#[cfg(test)]
mod tests;
