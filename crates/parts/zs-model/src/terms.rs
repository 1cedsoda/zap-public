use crate::Time;
use serde::{Deserialize, Serialize};

/// How restrictive a licence is, ordered from free to most restricted. Propagation takes the maximum of the
/// inputs (`zs-terms`); `ShareAlike` additionally forces its licence onto what is derived.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LicenceClass {
    /// Public domain or CC0: no obligations.
    Open,
    /// Permissive with attribution (CC-BY, MIT).
    Attribution,
    /// Copyleft on data (CC-BY-SA): derived data keeps the licence.
    ShareAlike,
    /// May be used and shown, not redistributed in bulk (distributor terms).
    NoRedistribution,
    /// Only for the user who imported it; never served to anyone else.
    UserImportOnly,
    /// Unknown terms: treated as the most restrictive until checked.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Obligation {
    Attribute {
        text: String,
    },
    ShareAlike {
        spdx: String,
    },
    NoBulkExport,
    /// The terms forbid caching, recording or building a database: the data is shown and dropped, and
    /// must not reach the change log, a cache or a snapshot.
    NoStore,
    LinkBack {
        url: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Licence {
    pub spdx: Option<String>,
    pub class: LicenceClass,
    pub obligations: Vec<Obligation>,
}

impl Licence {
    /// Whether data under this licence may be kept at all.
    pub fn may_store(&self) -> bool {
        !self.obligations.contains(&Obligation::NoStore)
    }
}
/// The recorded terms of a connection at one version, with the hash of the fetched text so a change is
/// noticed. Every claim and artifact points at one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TermsRecord {
    pub id: String,
    pub connection: String,
    pub version: u32,
    pub url: String,
    pub fetched: Option<Time>,
    pub text_hash: Option<String>,
    pub licence: Licence,
    /// `verified` when the text was read and classified by a person or a check, else `unverified`.
    pub verified: bool,
    pub note: String,
}

impl TermsRecord {
    pub fn reference(&self) -> TermsRef {
        TermsRef {
            id: self.id.clone(),
            version: self.version,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TermsRef {
    pub id: String,
    pub version: u32,
}
