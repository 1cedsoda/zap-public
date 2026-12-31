//! The stores behind the part world (`docs/parts/17-model-v2.typ`, "Facts are stored, derivations are a cache").
//!
//! - [`FactStore`]: the append-only log of what sources, people and identity decisions said, with
//!   projections that change in the same transaction. SQLite for an installation, Postgres for the shared
//!   store, one contract suite (`contract.rs`).
//! - [`CacheStore`]: what rules computed, with the reads each of them made. Deleting it loses time only.
//! - [`Store`]: both, and the content-addressed files of each.

mod blob;
mod cache;
mod event;
mod index;
mod postgres;
mod sql;
mod sqlite;
mod store;

pub use cache::{
    CacheEntry, CacheStore, Computed, Fingerprint, Job, ReadKey, Stamp, claim_fingerprint, derived_claim_id,
    is_derived_id,
};
pub use event::{Candidate, ChangeSet, Entry, Event, Observation, Seen};
pub use index::{IndexPage, IndexQuery, PartDoc, Stale};
pub use store::{Store, Touched};

use std::path::Path;
use std::sync::Arc;
use zs_model::{
    Artifact, ArtifactKind, Claim, EntityKind, Hash, Id, Identity, Key, Route, TermsRecord, TermsRef, Time,
};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("database: {0}")]
    Database(String),
    #[error("corrupt: {0}")]
    Corrupt(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("the terms of {0} do not allow storing its data")]
    LiveOnly(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// For readers that have no error to return ([`Reads`]): a store that cannot be read ends the question.
pub fn must<T>(r: Result<T>) -> T {
    r.unwrap_or_else(|e| panic!("the store: {e}"))
}

/// Sizes of the facts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FactCounts {
    /// (connection, live claims, subjects)
    pub claims: Vec<(String, usize, usize)>,
    /// (kind, distinct files)
    pub artifacts: Vec<(String, usize)>,
}

/// The log and its projections. Every process holds its own handle; writers take turns, readers never wait.
///
/// Reads about an identity cover the identities merged into it.
pub trait FactStore: Send {
    /// Appends a batch and its effects in one transaction. Sequence numbers and ids are assigned under the
    /// writers' lock. Inside a batch, identities created earlier are `Id("$0")`, `Id("$1")`, ... in creation
    /// order, claims use id `0`, and change set `0` means the one of the batch; the returned entries carry
    /// the real values.
    fn append_at(&self, events: Vec<(Time, Event)>) -> Result<Vec<Entry>>;
    /// Between `true` and `false` all appends are one transaction: other writers wait and other readers see
    /// nothing of it before the end. An append that fails is undone alone. Use [`Store::together`].
    fn group(&self, on: bool) -> Result<()>;
    /// The last sequence number.
    fn head(&self) -> Result<u64>;
    fn since(&self, seq: u64) -> Result<Vec<Entry>>;
    /// Empties the projections and fills them from the log alone.
    fn rebuild(&self) -> Result<()>;

    /// Follows aliases and redirects. An id the store has no identity for resolves to itself; `None` is a
    /// loop of redirects.
    fn resolve(&self, id: &Id) -> Result<Option<Id>>;
    /// The identity itself, redirected or not.
    fn identity_raw(&self, id: &Id) -> Result<Option<Identity>>;
    fn lookup(&self, key: &Key) -> Result<Option<Id>>;
    /// Keys of active identities whose value starts with `prefix`, in order.
    fn keys(&self, namespace: &str, prefix: &str) -> Result<Vec<(Key, Id)>>;
    /// Every other id that leads to an identity: merged ones and aliases.
    fn names_of(&self, id: &Id) -> Result<Vec<Id>>;
    fn identities(&self, kind: EntityKind) -> Result<Vec<Identity>>;
    /// Ids of active identities behind `after`, in order: a walk that does not hold all of them.
    fn ids(&self, kind: EntityKind, after: &str, limit: usize) -> Result<Vec<Id>>;
    /// Keys of active identities whose name starts with `prefix`; the name of `diodes/AP2112K` is `AP2112K`.
    fn named(&self, namespace: &str, prefix: &str) -> Result<Vec<(Key, Id)>>;
    fn children(&self, parent: &Id) -> Result<Vec<Identity>>;
    /// Claims that were not retracted, oldest first.
    fn claims(&self, subject: &Id) -> Result<Vec<Claim>>;
    /// A claim by id, retracted or not.
    fn claim(&self, id: u64) -> Result<Option<Claim>>;
    fn claims_by_route(&self, route: Route) -> Result<Vec<Claim>>;
    fn is_retracted(&self, claim: u64) -> Result<bool>;
    /// The first record of these bytes, one for everybody before one in a tenant's scope.
    fn artifact(&self, hash: &Hash) -> Result<Option<Artifact>>;
    /// Every record of these bytes: the same file may belong to everybody and to a tenant.
    fn records_of(&self, hash: &Hash) -> Result<Vec<Artifact>>;
    fn artifacts_of(&self, subject: &Id, kind: Option<ArtifactKind>) -> Result<Vec<Artifact>>;
    fn all_artifacts(&self) -> Result<Vec<Artifact>>;
    /// The last thing a connection answered for a locator.
    fn observation(&self, connection: &str, locator: &str) -> Result<Option<Observation>>;
    fn observed_as(&self, hash: &Hash) -> Result<Option<Observation>>;
    fn failed_observations(&self) -> Result<Vec<Observation>>;
    fn terms(&self, r: &TermsRef) -> Result<Option<TermsRecord>>;
    fn latest_terms(&self, id: &str) -> Result<Option<TermsRecord>>;
    fn candidates(&self) -> Result<Vec<Candidate>>;
    /// Those about one identity or one merged into it, oldest first.
    fn candidates_of(&self, id: &Id) -> Result<Vec<Candidate>>;
    fn state(&self, ns: &str, key: &str) -> Result<Option<serde_json::Value>>;
    fn state_ns(&self, ns: &str) -> Result<Vec<(String, serde_json::Value)>>;
    /// Every value a state key ever had, oldest first.
    fn history(&self, ns: &str, key: &str) -> Result<Vec<(Time, serde_json::Value)>>;
    fn change_set(&self, id: u64) -> Result<Option<ChangeSet>>;
    fn last_activity(&self, connection: &str, kind: &str) -> Result<Option<serde_json::Value>>;
    fn counts(&self) -> Result<FactCounts>;
}

/// What code that interprets the part world may read, whether it runs inside a rule (where every read is
/// recorded, `zs_derive::View`) or outside.
///
/// The methods do not return errors: a store that cannot be read has no answer to give, and an empty one
/// would be taken for a fact, so a failing read panics.
pub trait Reads {
    fn resolve(&self, id: &Id) -> Option<Id>;
    fn identity_raw(&self, id: &Id) -> Option<Arc<Identity>>;
    fn lookup(&self, key: &Key) -> Option<Id>;
    fn keys(&self, namespace: &str, prefix: &str) -> Vec<(Key, Id)>;
    fn identities(&self, kind: EntityKind) -> Vec<Arc<Identity>>;
    fn children(&self, parent: &Id) -> Vec<Arc<Identity>>;
    /// Every claim about a subject. A rule that needs a few properties asks [`Reads::claims_of`], or any
    /// new claim about the subject re-runs it.
    fn claims(&self, subject: &Id) -> Vec<Arc<Claim>>;
    fn claims_of(&self, subject: &Id, properties: &[&str]) -> Vec<Arc<Claim>>;
    fn candidates_of(&self, id: &Id) -> Vec<Arc<Candidate>>;
    fn artifact(&self, hash: &Hash) -> Option<Arc<Artifact>>;
    /// Files that sources gave about an identity, oldest first.
    fn files_of(&self, subject: &Id, kind: Option<ArtifactKind>) -> Vec<Arc<Artifact>>;
    fn latest_terms(&self, id: &str) -> Option<Arc<TermsRecord>>;

    /// The active identity behind an id.
    fn identity(&self, id: &Id) -> Option<Arc<Identity>> {
        self.identity_raw(&self.resolve(id)?)
    }
}

/// The facts of one installation.
pub fn open_sqlite(path: &Path) -> Result<Box<dyn FactStore>> {
    Ok(Box::new(sql::SqlFacts::new(sqlite::Sqlite::open(
        path,
        sqlite::Durability::Full,
    )?)?))
}

/// Facts in memory, for tests.
pub fn memory_facts() -> Result<Box<dyn FactStore>> {
    Ok(Box::new(sql::SqlFacts::new(sqlite::Sqlite::memory()?)?))
}

/// The shared facts: a connection string and the schema that holds the store.
pub fn open_postgres(url: &str, schema: &str) -> Result<Box<dyn FactStore>> {
    Ok(Box::new(sql::SqlFacts::new(postgres::Postgres::connect(
        url, schema,
    )?)?))
}

#[cfg(test)]
mod contract;
#[cfg(test)]
mod tests;
