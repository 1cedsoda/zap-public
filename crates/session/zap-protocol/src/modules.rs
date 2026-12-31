//! The WebAssembly modules a program names, and the trust they need to run (docs 19, "Security of imported code").

use serde::{Deserialize, Serialize};

/// A WebAssembly module that the program names, used or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleInfo {
    /// From the project, with `/`.
    pub path: String,
    /// The project it comes with, as a path from this one; none for a module of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dependency: Option<String>,
    /// The SHA-256 of the file, none when there is no such file. It names the module in [`Request::Trust`].
    ///
    /// [`Request::Trust`]: crate::Request::Trust
    #[serde(default)]
    pub sha256: Option<String>,
    pub bytes: u64,
    pub standing: Standing,
    /// The project accepted another file at this path before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changed: bool,
    /// The declarations bound to it, without their bodies: all that it computes.
    #[serde(default)]
    pub declares: Vec<String>,
}

/// Whether a module may run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// The project accepted it: everybody builds with it.
    Trusted,
    /// Only the person at this machine accepted it: the design is a preview.
    Personal,
    /// Nobody did, so it does not run.
    Untrusted,
    /// The file is not there, or not the one its declaration states.
    Missing,
}

/// For whom a module is accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustScope {
    /// In `[trust]` of `zap.toml`, one undo step.
    Project,
    /// On this machine only, for a preview: nothing is exported from such a design.
    Personal,
}
