//! The world model of ZapSourcing. Identities are complete and known ahead of time; every other fact is a
//! [`Claim`] with provenance, and every file-like thing is an [`Artifact`] addressed by its content hash.
//! Licences ride on both ([`terms`]).

pub mod artifact;
pub mod claim;
pub mod id;
pub mod terms;
pub mod value;

pub use artifact::{Artifact, ArtifactKind, Hash};
pub use claim::{Anchor, Claim, Condition, Route, Scope, SourceRef};
pub use id::{EntityKind, Id, Identity, IdentityStatus, Key};
pub use terms::{Licence, LicenceClass, Obligation, TermsRecord, TermsRef};
pub use value::{Unit, Value};

pub type Time = chrono::DateTime<chrono::Utc>;

pub fn now() -> Time {
    chrono::Utc::now()
}
