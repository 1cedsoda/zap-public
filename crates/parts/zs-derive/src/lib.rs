//! Goal-driven derivation (`docs/parts/06-derivation.typ`, `docs/parts/17-model-v2.typ`). Nothing is computed until
//! something asks for it: [`Planner::need`] takes a [`Goal`] (an artifact kind for an identity), tries every
//! [`Rule`] that can produce it in order of preference and answers one of four ways ([`Answer`]).
//!
//! A rule sees the part world only through its [`View`], which records every read with a fingerprint. What a
//! rule made, why it failed and which route answered a goal are entries of the cache, valid while their reads
//! still have those fingerprints. So nothing has to be told that something changed, and a rule that computes
//! the same bytes again stops the change there.

mod ctx;
mod planner;
mod view;

pub use planner::{Done, Fetch, Planner};
pub use view::{Reader, View};

use serde::{Deserialize, Serialize};
use zs_model::{ArtifactKind, Claim, Hash, Id, Scope, TermsRef};

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Goal {
    pub subject: Id,
    pub kind: ArtifactKind,
}

impl Goal {
    pub fn new(subject: Id, kind: ArtifactKind) -> Goal {
        Goal { subject, kind }
    }
    pub fn key(&self) -> String {
        format!("{}/{}", self.subject, self.kind.name())
    }
}

/// Why a rule gives nothing: a code for programs and the words for people.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Why {
    /// Stable, in snake case. The rules name theirs; `other` is everything nobody tells apart.
    pub code: String,
    pub detail: String,
}

pub const OTHER: &str = "other";

impl Why {
    pub fn new(code: &str, detail: impl Into<String>) -> Why {
        Why {
            code: code.to_owned(),
            detail: detail.into(),
        }
    }
}

impl From<String> for Why {
    fn from(detail: String) -> Why {
        Why::new(OTHER, detail)
    }
}

impl From<&str> for Why {
    fn from(detail: &str) -> Why {
        Why::new(OTHER, detail)
    }
}

/// Why one route could not answer a goal. A route that needed another goal has the first code of that goal
/// that is not `other`, so the code names the cause and not the last step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    /// `rule@version`; empty when no rule was tried.
    pub route: String,
    pub code: String,
    pub detail: String,
}

impl Reason {
    pub fn new(route: impl Into<String>, why: impl Into<Why>) -> Reason {
        let Why { code, detail } = why.into();
        Reason {
            route: route.into(),
            code,
            detail,
        }
    }
}

impl std::fmt::Display for Reason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.route.is_empty() {
            write!(f, "{}: ", self.route)?;
        }
        f.write_str(&self.detail)
    }
}

/// All reasons in one line, for logs and reports.
pub fn joined(reasons: &[Reason]) -> String {
    let all: Vec<String> = reasons.iter().map(Reason::to_string).collect();
    all.join("; ")
}

/// The four answers to `need`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum Answer {
    Ready {
        artifact: Hash,
        route: String,
    },
    /// A job is queued or running; ask again later.
    Pending {
        job: String,
        route: String,
    },
    /// No route can produce it, with the reason of every route tried.
    Impossible {
        reasons: Vec<Reason>,
    },
    /// Produced, but by a route that loses something (a box instead of a 3D model).
    Degraded {
        artifact: Hash,
        route: String,
        losses: Vec<String>,
    },
}

impl Answer {
    pub fn artifact(&self) -> Option<&Hash> {
        match self {
            Answer::Ready { artifact, .. } | Answer::Degraded { artifact, .. } => Some(artifact),
            _ => None,
        }
    }
    pub fn name(&self) -> &'static str {
        match self {
            Answer::Ready { .. } => "ready",
            Answer::Pending { .. } => "pending",
            Answer::Impossible { .. } => "impossible",
            Answer::Degraded { .. } => "degraded",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cost {
    /// Runs inline while answering.
    Cheap,
    /// Runs in a worker: extraction, model calls, downloads.
    Job,
}

/// How a rule goes on after looking at its subject.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Run with these artifacts, in this order.
    Inputs(Vec<Hash>),
    /// Run with the document or model behind a locator. The planner takes it from the facts and queues a
    /// download only if no connection was ever asked for it.
    Fetch(Request),
    /// Another goal has to be answered first; [`View::need`] returns this.
    Waits(Wait),
    /// The rule does not apply here, and why.
    NotApplicable(Why),
}

/// The job a plan waits for.
#[derive(Clone, Debug, PartialEq)]
pub struct Wait {
    pub(crate) job: String,
    pub(crate) route: String,
    pub(crate) queued: bool,
}

/// A document or model to have.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub connection: String,
    pub locator: String,
    /// The terms the file comes under.
    pub terms: TermsRef,
    /// Who made the file, when it is not the connection.
    pub upstream: Option<String>,
}

/// What a rule makes of the bytes a connection returned.
pub enum Received {
    /// The file asked for.
    Keep {
        media_type: String,
    },
    /// A page that links the file.
    Follow {
        locator: String,
    },
    Reject {
        reason: String,
    },
}

pub enum Content {
    Bytes(Vec<u8>),
    /// A file the facts already hold, such as the document that was fetched.
    Recorded(Hash),
}

/// The output of a rule run.
pub struct Output {
    pub content: Content,
    pub media_type: String,
    pub labels: Vec<String>,
    /// Extra terms that entered besides the inputs' (a generator's own terms).
    pub terms: Vec<TermsRef>,
    /// Losses, for degraded routes.
    pub losses: Vec<String>,
    /// What the rule states about its subject (an extractor's values). They count while the entry is valid.
    /// An anchor may name the derived file it was read from; readers see the recorded document behind it.
    pub claims: Vec<Claim>,
    /// Whose the result is. An input that belongs to a tenant makes the result that tenant's as well.
    pub scope: Scope,
}

impl Output {
    pub fn new(bytes: Vec<u8>, media_type: &str) -> Output {
        Output {
            content: Content::Bytes(bytes),
            media_type: media_type.into(),
            labels: vec![],
            terms: vec![],
            losses: vec![],
            claims: vec![],
            scope: Scope::Public,
        }
    }

    pub fn recorded(hash: Hash) -> Output {
        Output {
            content: Content::Recorded(hash),
            ..Output::new(vec![], "")
        }
    }
}

/// Why a rule made no artifact, with what it could state nevertheless (the ratings of a datasheet whose pin
/// table is missing).
pub struct Failure {
    pub why: Why,
    pub claims: Vec<Claim>,
}

impl<T: Into<Why>> From<T> for Failure {
    fn from(why: T) -> Failure {
        Failure {
            why: why.into(),
            claims: vec![],
        }
    }
}

/// A rule is a function of what it reads through its view and of its version; it must not keep state or look
/// at the clock, the environment or the network.
pub trait Rule: Send + Sync {
    /// Stable name such as `generate.footprint`.
    fn id(&self) -> &str;
    /// Bump when the output for the same reads changes.
    fn version(&self) -> u32;
    fn output(&self) -> ArtifactKind;
    fn cost(&self) -> Cost {
        Cost::Cheap
    }
    /// Degraded routes are tried last and answer `Degraded`.
    fn degraded(&self) -> bool {
        false
    }
    /// Lower runs first among routes of the same degradation and cost.
    fn priority(&self) -> i32 {
        0
    }
    /// Whether the rule returns claims. Its view then shows recorded claims only: a statement that rests on
    /// derived statements could rest on itself.
    fn states_claims(&self) -> bool {
        false
    }
    fn plan(&self, view: &View, subject: &Id) -> Plan;
    fn run(&self, view: &View, subject: &Id, inputs: &[Hash]) -> Result<Output, Failure>;
    /// Judges what a connection returned for the [`Plan::Fetch`] of this rule.
    fn receive(&self, _locator: &str, _bytes: &[u8]) -> Received {
        Received::Keep {
            media_type: "application/octet-stream".into(),
        }
    }

    fn name(&self) -> String {
        format!("{}@{}", self.id(), self.version())
    }
}

#[cfg(test)]
mod tests;
