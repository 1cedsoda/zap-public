use crate::{Hash, Id, TermsRef, Time, Value};
use serde::{Deserialize, Serialize};

/// Where a claim came from: the connection and the record key inside it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceRef {
    pub connection: String,
    pub record: String,
}

/// How a value was obtained. Routes are the unit of reliability statistics (`zs-overlap`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    /// Copied from a source's structured data.
    Import,
    /// Read from a document by an extractor.
    Extract,
    /// Computed by a rule from other claims or artifacts.
    Derive,
    /// Implied by a series grammar.
    Grammar,
    /// Stated by a human reviewer.
    Review,
}

/// A place in a document that supports a value: page, optional box in PDF points, the text seen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub document: Hash,
    pub page: u32,
    pub bbox: Option<[f32; 4]>,
    pub text: String,
}

/// A condition under which a value holds (`temperature = 25 °C`, `vin = 5 V`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    pub name: String,
    pub value: Value,
}

/// Who may see a claim. Public data is served to everyone; a tenant's uploads stay in its scope.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "scope", content = "tenant", rename_all = "snake_case")]
pub enum Scope {
    Public,
    Tenant(String),
}

/// One statement about one property of one identity. Claims are never overwritten: a correction is a new
/// claim, a retraction an event. A reducer chooses what is shown (`zs-overlap`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    pub id: u64,
    pub subject: Id,
    pub property: String,
    pub value: Value,
    pub source: SourceRef,
    /// The original origin when the source copied the value from elsewhere (`jlcparts` copies JLCPCB, a
    /// datasheet's upstream is the manufacturer). Lineage roots come from this.
    pub upstream: Option<String>,
    pub route: Route,
    pub evidence: Vec<Anchor>,
    pub confidence: f32,
    pub conditions: Vec<Condition>,
    pub valid_from: Option<Time>,
    pub recorded: Time,
    pub change_set: u64,
    pub terms: TermsRef,
    pub scope: Scope,
    /// The rule and version that produced it, for derived and extracted claims.
    pub rule: Option<String>,
}

impl Claim {
    /// The origin a value can be traced back to: the upstream if known, the connection otherwise.
    pub fn root(&self) -> &str {
        self.upstream.as_deref().unwrap_or(&self.source.connection)
    }
}
