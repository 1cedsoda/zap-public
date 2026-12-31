//! Every source is a connection (`docs/parts/05-connections.typ`): a [`Provider`] that declares what it can do
//! ([`Capability`]), how much it is trusted, how fresh its data is and under which terms it is used. The
//! core never knows a source by name; a new source is a provider and a terms record.

pub mod contract;
pub mod http;
pub mod packages;
pub mod providers;
pub mod record;
pub mod replay;
pub mod units;

#[cfg(test)]
mod distributor_tests;

pub use record::{
    Fact, FileRef, Lifecycle, Link, ListScope, Offer, Packaging, PriceBreak, Record, Target, Tax, Warehouse,
};

use serde::{Deserialize, Serialize};
use zs_model::TermsRecord;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Enumerate records in a scope (a bulk export, a library checkout, a keyword search).
    List,
    /// One record by key, live.
    Fetch,
    /// Prices and stock for an orderable, live.
    Offers,
    /// Documents (datasheets) and model files on request.
    Documents,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Latency {
    /// Local files.
    Offline,
    /// A network call per request.
    Online,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Descriptor {
    pub id: String,
    pub name: String,
    pub capabilities: Vec<Capability>,
    /// Prior trust in [0, 1], before reliability statistics exist.
    pub trust: f32,
    pub latency: Latency,
    /// How long fetched values stay fresh, in seconds.
    pub freshness_secs: u64,
    pub terms: TermsRecord,
    /// The connection this one copies from, if it is a mirror or aggregator (`jlcparts` → `jlcpcb`).
    pub upstream_of_all: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("{connection}: not supported: {what}")]
    Unsupported { connection: String, what: String },
    #[error("{connection}: {detail}")]
    Source { connection: String, detail: String },
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, ConnectError>;

pub trait Provider {
    fn descriptor(&self) -> Descriptor;

    fn list(&mut self, scope: &ListScope) -> Result<Vec<Record>>;

    fn fetch(&mut self, key: &str) -> Result<Option<Record>> {
        Err(ConnectError::Unsupported {
            connection: self.descriptor().id,
            what: format!("fetch {key}"),
        })
    }

    fn offers(&mut self, key: &str) -> Result<Vec<Offer>> {
        Err(ConnectError::Unsupported {
            connection: self.descriptor().id,
            what: format!("offers {key}"),
        })
    }

    /// Offers for a manufacturer part number, from every maker that uses it. [`Provider::offers`] takes
    /// the source's own SKU instead.
    fn offers_for(&mut self, number: &str) -> Result<Vec<Offer>> {
        Err(ConnectError::Unsupported {
            connection: self.descriptor().id,
            what: format!("offers for {number}"),
        })
    }

    /// A record to show, not to keep. Sources whose terms forbid storing answer here and refuse
    /// `list` and `fetch`, whose results the engine writes to its log.
    fn view(&mut self, key: &str) -> Result<Option<Record>> {
        self.fetch(key)
    }
    /// Bytes of a document or model the provider can reach (a URL it listed, a file in its checkout).
    fn document(&mut self, locator: &str) -> Result<Vec<u8>> {
        Err(ConnectError::Unsupported {
            connection: self.descriptor().id,
            what: format!("document {locator}"),
        })
    }

    fn supports(&self, c: Capability) -> bool {
        self.descriptor().capabilities.contains(&c)
    }
}
