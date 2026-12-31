use crate::{Id, Scope, TermsRef, Time};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

/// A content hash (`sha256:<hex>`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Hash(pub String);

impl Hash {
    pub fn of(bytes: &[u8]) -> Hash {
        Hash(format!("sha256:{}", hex::encode(Sha256::digest(bytes))))
    }
    pub fn hex(&self) -> &str {
        self.0.strip_prefix("sha256:").unwrap_or(&self.0)
    }
    pub fn short(&self) -> &str {
        &self.hex()[..12.min(self.hex().len())]
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    /// A datasheet PDF.
    Document,
    /// What a datasheet says about itself: language, revision, date (`zs_extract::facts`).
    DocumentFacts,
    /// Extracted page text with word boxes (`zs-extract`).
    PageText,
    /// A source file as imported: `.kicad_mod`, `.kicad_sym`, LibrePCB `.lp`.
    SourceFile,
    /// The neutral package description (`zs-ir::Package`).
    Package,
    /// `zs-ir::Footprint`.
    Footprint,
    /// `zs-ir::Symbol`.
    Symbol,
    /// `zs-ir::Body`.
    Body,
    /// A 3D model file (STEP, VRML, GLB).
    Model3d,
    /// `zs-ir::PinMap`.
    PinMap,
    /// A pin table extracted from a datasheet.
    PinTable,
    /// The output of a target (`zs-target`).
    Emission,
    /// Check results.
    Report,
}

impl ArtifactKind {
    pub fn name(self) -> &'static str {
        match self {
            ArtifactKind::Document => "document",
            ArtifactKind::DocumentFacts => "document_facts",
            ArtifactKind::PageText => "page_text",
            ArtifactKind::SourceFile => "source_file",
            ArtifactKind::Package => "package",
            ArtifactKind::Footprint => "footprint",
            ArtifactKind::Symbol => "symbol",
            ArtifactKind::Body => "body",
            ArtifactKind::Model3d => "model3d",
            ArtifactKind::PinMap => "pin_map",
            ArtifactKind::PinTable => "pin_table",
            ArtifactKind::Emission => "emission",
            ArtifactKind::Report => "report",
        }
    }
    pub const ALL: [ArtifactKind; 13] = [
        ArtifactKind::DocumentFacts,
        ArtifactKind::Document,
        ArtifactKind::PageText,
        ArtifactKind::SourceFile,
        ArtifactKind::Package,
        ArtifactKind::Footprint,
        ArtifactKind::Symbol,
        ArtifactKind::Body,
        ArtifactKind::Model3d,
        ArtifactKind::PinMap,
        ArtifactKind::PinTable,
        ArtifactKind::Emission,
        ArtifactKind::Report,
    ];
    pub fn parse(s: &str) -> Option<ArtifactKind> {
        ArtifactKind::ALL.into_iter().find(|k| k.name() == s)
    }
}

/// Metadata of a stored blob. The bytes live in the artifact store under `hash`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    pub hash: Hash,
    pub kind: ArtifactKind,
    pub media_type: String,
    /// The identity it describes, if any (a footprint of a package, a datasheet of a part).
    pub subject: Option<Id>,
    /// `connection` for imports, `rule@version` for derived artifacts.
    pub origin: String,
    pub inputs: Vec<Hash>,
    /// The terms of every input that reached this artifact; the effective licence is computed from them.
    pub terms: Vec<TermsRef>,
    pub scope: Scope,
    pub created: Time,
    pub size: u64,
    /// Free-form labels, such as `degraded` or the source file name.
    pub labels: Vec<String>,
}
