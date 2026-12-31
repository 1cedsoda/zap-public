//! The rules over the design that need no board, run after an edit has been answered.
//!
//! They go over every net and part, which takes longer than an edit may. Until they are done the clients see what they
//! found for the text before, and are told that rules still run ([`zap_protocol::Snapshot::checking`]).

use std::sync::Arc;

use zap_build::{Build, RuleFindings};

/// The rules over one design state, to run anywhere ([`RulesJob::run`] is pure and `Send`).
#[derive(Clone, Debug)]
pub struct RulesJob {
    /// The analysis the job was made from: findings carry its spans.
    pub(crate) generation: u64,
    pub(crate) build: Arc<Build>,
    /// Builds nobody reads any more. Taking a large one apart takes as long as a small edit, so it is left to whoever
    /// drops the job.
    pub(crate) retired: Vec<Arc<Build>>,
}

impl RulesJob {
    pub fn run(self) -> RulesDone {
        drop(self.retired);
        RulesDone {
            generation: self.generation,
            found: self.build.design_rule_findings(),
        }
    }
}

/// A finished [`RulesJob`], for [`crate::editor::Input::Rules`].
#[derive(Clone, Debug, PartialEq)]
pub struct RulesDone {
    pub(crate) generation: u64,
    pub(crate) found: RuleFindings,
}

impl Eq for RulesDone {}
