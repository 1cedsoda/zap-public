//! The result of a corpus run: every mismatch, not only the first.

use std::fmt;
use std::path::PathBuf;

/// One mismatch or problem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The corpus file, or the directory for problems outside any file.
    pub file: PathBuf,
    /// The case, unless the failure concerns the whole file.
    pub case: Option<String>,
    /// What differs; may span several lines.
    pub message: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub cases_run: usize,
    pub failures: Vec<Failure>,
    /// Reference files written or deleted in bless mode.
    pub blessed: Vec<PathBuf>,
}

impl Report {
    pub fn is_ok(&self) -> bool {
        self.failures.is_empty()
    }

    /// Fails the calling test with the whole report when there is any failure.
    #[allow(clippy::panic, reason = "a test harness reports failures by failing the test")]
    pub fn assert_ok(&self) {
        if !self.is_ok() {
            panic!("{self}");
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} corpus failure(s) in {} case(s) run",
            self.failures.len(),
            self.cases_run
        )?;
        if !self.blessed.is_empty() {
            writeln!(f, "blessed {} reference file(s):", self.blessed.len())?;
            for path in &self.blessed {
                writeln!(f, "  {}", path.display())?;
            }
        }
        let mut group: Option<(&PathBuf, &Option<String>)> = None;
        for failure in &self.failures {
            if group != Some((&failure.file, &failure.case)) {
                group = Some((&failure.file, &failure.case));
                match &failure.case {
                    Some(case) => writeln!(f, "\n--- {} [case {case}]", failure.file.display())?,
                    None => writeln!(f, "\n--- {}", failure.file.display())?,
                }
            }
            for line in failure.message.lines() {
                writeln!(f, "  {line}")?;
            }
        }
        Ok(())
    }
}
