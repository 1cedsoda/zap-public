//! What the tests of a project found (docs 10, spec section 11.3): the answer to [`crate::Query::Tests`].

use serde::{Deserialize, Serialize};
use zap_base::diag::{Location, Report};

/// How a test, a run or an assertion ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TestOutcome {
    Passed,
    /// It holds for some values only.
    Undecided,
    /// It could not be asked, for one because there is no simulator; never a pass.
    NotRun,
    Failed,
}

/// How many tests ended how.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TestSummary {
    pub passed: usize,
    pub failed: usize,
    pub undecided: usize,
    pub not_run: usize,
}

impl TestSummary {
    pub fn of(tests: &[TestInfo]) -> TestSummary {
        let count = |outcome| tests.iter().filter(|t| t.outcome == outcome).count();
        TestSummary {
            passed: count(TestOutcome::Passed),
            failed: count(TestOutcome::Failed),
            undecided: count(TestOutcome::Undecided),
            not_run: count(TestOutcome::NotRun),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TestReport {
    pub summary: TestSummary,
    pub tests: Vec<TestInfo>,
    /// Failed assertions and tests that could not run; the errors of a program that runs none.
    pub findings: Vec<Report>,
}

impl TestReport {
    /// Whether every test passed and nothing is wrong.
    pub fn is_good(&self) -> bool {
        let errors = |f: &Report| f.severity == zap_base::diag::Severity::Error;
        self.summary.passed == self.tests.len() && !self.findings.iter().any(errors)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TestInfo {
    pub name: String,
    /// The module it is about.
    pub subject: String,
    pub location: Option<Location>,
    /// That of its worst run.
    pub outcome: TestOutcome,
    /// One for each combination of its parameters.
    pub runs: Vec<TestRun>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TestRun {
    /// The parameters that differ between the runs, name and value as written.
    pub arguments: Vec<(String, String)>,
    pub outcome: TestOutcome,
    pub assertions: Vec<AssertionInfo>,
    /// What the simulation takes for granted.
    pub notes: Vec<String>,
    /// The courses of the nets that the assertions read, and of the probed ones.
    pub waves: Vec<WaveInfo>,
    /// Why a probed net has no wave.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unseen: Vec<String>,
    /// The seeded samples besides the nominal run.
    pub samples: usize,
    /// How many different circuits were simulated, or found in the cache.
    pub simulations: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct AssertionInfo {
    /// The statement as written.
    pub text: String,
    pub location: Option<Location>,
    pub outcome: TestOutcome,
    /// What was measured, for people.
    pub measured: Vec<String>,
    /// What stands behind a failure, or why there is no answer.
    pub causes: Vec<String>,
    /// Where it is seen on the waves of its run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<MarkInfo>,
}

/// Where an assertion is seen on the course of a net: from `from_ps` until `until_ps` it has to stay between two
/// voltages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct MarkInfo {
    /// The simulated run, as in [`WaveInfo::run`].
    pub run: usize,
    pub net: String,
    pub from_ps: i64,
    /// The same as `from_ps` for the value at one time.
    pub until_ps: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_uv: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_uv: Option<i64>,
    /// It is about the corners of all tolerances: the waves [`WaveKind::Highest`] and [`WaveKind::Lowest`], not the
    /// nominal one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub corners: bool,
}

/// Which numbers a wave was simulated with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum WaveKind {
    /// Every number at its nominal.
    #[default]
    Nominal,
    /// The corner of the tolerances in which what a `worst_case` asks for is greatest.
    Highest,
    /// The corner in which it is least.
    Lowest,
    /// The least voltage of all samples at each time; no single sample has this course.
    SamplesLow,
    /// The greatest voltage of all samples at each time.
    SamplesHigh,
    /// The first sample in which an assertion does not hold.
    Sample,
}

impl WaveKind {
    pub fn is_nominal(&self) -> bool {
        *self == WaveKind::Nominal
    }
}

/// The course of a net from 0 s to `stop_ps`: straight lines between the points that carry its form, within 1/2000 of
/// its range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaveInfo {
    #[serde(default, skip_serializing_if = "WaveKind::is_nominal")]
    pub kind: WaveKind,
    /// Which of the simulated runs of the test, where it has several.
    pub run: usize,
    pub net: String,
    /// Its name on the sheets and in the netlist, where that is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<String>,
    pub stop_ps: i64,
    pub times_ps: Vec<i64>,
    pub microvolts: Vec<i64>,
}
