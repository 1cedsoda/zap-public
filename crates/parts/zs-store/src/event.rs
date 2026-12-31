use serde::{Deserialize, Serialize};
use zs_model::{Artifact, Claim, Hash, Id, Identity, Key, TermsRecord, Time};

/// Who changed what and why. Every claim names its change set.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub id: u64,
    pub author: String,
    pub reason: String,
    pub time: Time,
}

/// Two identities that might be the same thing. Never merged automatically when the advice is `review`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub a: Id,
    pub b: Id,
    pub score: f32,
    pub reason: String,
    /// `merge`, `distinct` or `review`.
    pub advice: String,
    pub resolved: Option<String>,
}

/// What a connection answered when asked for a document or model. The bytes are a fact of that moment, so
/// they are kept with the log and nothing that is only derived can cause a second download.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub connection: String,
    pub locator: String,
    pub time: Time,
    /// Where the document came from before the connection, such as its manufacturer.
    pub upstream: Option<String>,
    pub seen: Seen,
}

impl Observation {
    pub fn artifact(&self) -> Option<&Artifact> {
        match &self.seen {
            Seen::Fetched { artifact } => Some(artifact),
            Seen::Failed { .. } | Seen::Asked { .. } => None,
        }
    }
    pub fn hash(&self) -> Option<&Hash> {
        self.artifact().map(|a| &a.hash)
    }

    /// Whether the connection has answered, one way or the other.
    pub fn is_settled(&self) -> bool {
        !matches!(self.seen, Seen::Asked { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "seen", rename_all = "snake_case")]
pub enum Seen {
    Fetched {
        artifact: Artifact,
    },
    Failed {
        reason: String,
    },
    /// A person wants the connection asked again after a failure.
    Asked {
        by: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    ChangeSet(ChangeSet),
    /// The id inside is a placeholder (`Id("")`) on append; the log mints the real one from the keys. An id
    /// that exists already is the same identity seen again (by another process or installation): its keys
    /// and parents are added.
    IdentityCreated {
        identity: Identity,
    },
    /// Another id under which the identity keeps resolving, such as the one of the first store.
    AliasAdded {
        alias: Id,
        id: Id,
    },
    KeyAdded {
        id: Id,
        key: Key,
    },
    ParentAdded {
        id: Id,
        parent: Id,
    },
    Merged {
        from: Id,
        into: Id,
        reason: String,
    },
    /// Undoes a merge: `from` is active again with the keys it had.
    Unmerged {
        from: Id,
    },
    Split {
        from: Id,
        into: Vec<Id>,
        reason: String,
    },
    /// The claim's `id` is assigned by the log.
    ClaimAdded {
        claim: Claim,
    },
    /// Names a recorded claim or a derived one: derived claims have stable ids, so the retraction holds
    /// when the rule states the same thing again.
    ClaimRetracted {
        claim: u64,
        reason: String,
    },
    Observed {
        observation: Observation,
    },
    ArtifactAdded {
        artifact: Artifact,
    },
    TermsRecorded {
        terms: TermsRecord,
    },
    CandidateFound {
        candidate: Candidate,
    },
    CandidateResolved {
        a: Id,
        b: Id,
        resolution: String,
    },
    /// State a source or person caused, under a namespace (sync fingerprints, offers): last write wins, the
    /// log keeps the history.
    State {
        ns: String,
        key: String,
        value: serde_json::Value,
    },
    StateDeleted {
        ns: String,
        key: String,
    },
    /// What a connection or pipeline did, for statistics.
    Activity {
        connection: String,
        kind: String,
        detail: serde_json::Value,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub seq: u64,
    pub time: Time,
    pub event: Event,
}
