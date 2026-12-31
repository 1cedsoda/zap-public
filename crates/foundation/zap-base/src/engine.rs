//! What the ports of out-of-process engines share (docs 11, "Out-of-process engines").

/// Which program computed a result: part of every result, cache key and recording.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EngineId {
    pub name: String,
    pub version: String,
    /// Raised by the adapter when its translation changes results, so cached ones are not reused.
    pub adapter: u32,
}
