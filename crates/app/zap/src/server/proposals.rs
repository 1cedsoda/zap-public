//! The open proposals over a restart of the server, in the project's [`state`]: a session that is stopped while nobody uses it (`zap-control`) must not lose what waits for a decision.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use zap_protocol::{ParticipantKind, PropertyConflict, ProposalId, ProposalReason, Transaction};
use zap_session::editor::KeptProposal;

use crate::server::state;

#[derive(Serialize, Deserialize)]
struct Stored {
    id: ProposalId,
    kind: ParticipantKind,
    transaction: Transaction,
    reason: ProposalReason,
    conflicts: Vec<PropertyConflict>,
    base: BTreeMap<String, String>,
    target: BTreeMap<String, String>,
}

const FILE: &str = "proposals.json";

pub(super) fn save(dir: &Path, all: Vec<KeptProposal>) -> std::io::Result<()> {
    if all.is_empty() && !state::file(dir, FILE)?.exists() {
        return Ok(());
    }
    let texts =
        |files: BTreeMap<String, Arc<str>>| files.into_iter().map(|(p, t)| (p, t.to_string())).collect();
    let stored: Vec<Stored> = all
        .into_iter()
        .map(|p| Stored {
            id: p.id,
            kind: p.kind,
            transaction: p.transaction,
            reason: p.reason,
            conflicts: p.conflicts,
            base: texts(p.base),
            target: texts(p.target),
        })
        .collect();
    state::write(dir, FILE, &serde_json::to_string(&stored)?).map(drop)
}

/// None when there is no file or not one of this version.
pub(super) fn load(dir: &Path) -> Vec<KeptProposal> {
    let text = state::read(dir, FILE).unwrap_or_default();
    let stored: Vec<Stored> = serde_json::from_str(&text).unwrap_or_default();
    let files = |texts: BTreeMap<String, String>| texts.into_iter().map(|(p, t)| (p, Arc::from(t))).collect();
    stored
        .into_iter()
        .map(|p| KeptProposal {
            id: p.id,
            kind: p.kind,
            transaction: p.transaction,
            reason: p.reason,
            conflicts: p.conflicts,
            base: files(p.base),
            target: files(p.target),
        })
        .collect()
}
