//! The open proposals as the session panel lists them: whose, why it was not committed, what it changes.

use gpui::SharedString;
use zap_client::Replica;
use zap_protocol::{ParticipantId, PropertyChange, Proposal, ProposalId, ProposalReason};

/// Changes a row spells out; the rest is a count.
const SHOWN: usize = 4;

/// Longer texts are cut: a row says what is at stake, the canvas and the code show it whole.
const LONGEST: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProposalRow {
    pub id: ProposalId,
    /// "claude: add decoupling cap".
    pub title: String,
    pub reason: SharedString,
    /// "r1 value: 10kΩ → 22kΩ".
    pub changes: Vec<String>,
}

pub fn proposals(replica: &Replica) -> Vec<ProposalRow> {
    replica.proposals.iter().map(row).collect()
}

fn row(proposal: &Proposal) -> ProposalRow {
    let author = match proposal.transaction.author.0.as_str() {
        ParticipantId::DISK => t!("proposal-disk"),
        name => name.to_owned().into(),
    };
    let title = match &proposal.transaction.intent {
        Some(intent) => format!("{author}: {}", crate::i18n::said(intent)),
        None => author.to_string(),
    };
    let mut changes: Vec<String> = proposal.changes.iter().take(SHOWN).map(change).collect();
    if let Some(more) = proposal.changes.len().checked_sub(SHOWN).filter(|n| *n > 0) {
        changes.push(t!("proposal-more", count = more).into());
    }
    ProposalRow {
        id: proposal.id,
        title,
        reason: match proposal.reason {
            ProposalReason::Requested | ProposalReason::Rights => t!("proposal-asks"),
            ProposalReason::Conflict => t!("proposal-conflict"),
            ProposalReason::Undo => t!("proposal-undo"),
            ProposalReason::Unparseable => t!("proposal-unparseable"),
        },
        changes,
    }
}

fn change(change: &PropertyChange) -> String {
    let property = change.property.rsplit('.').next().unwrap_or_default();
    let what = match (change.path.as_str(), change.property.as_str()) {
        ("", "") => change.file.clone(),
        ("", property) => format!("{} {property}", change.file),
        (path, "") => path.to_owned(),
        (path, _) => format!("{path} {property}"),
    };
    // The text of an argument or a field starts with its name, which `what` says already.
    let value = |text: &str| {
        let named = text.strip_prefix(property).filter(|_| !property.is_empty());
        short(
            named
                .and_then(|t| t.trim_start().strip_prefix(':'))
                .unwrap_or(text),
        )
    };
    match (&change.before, &change.after) {
        (Some(before), Some(after)) => format!("{what}: {} → {}", value(before), value(after)),
        (None, Some(after)) => t!("proposal-new", what = what, value = value(after)).into(),
        (Some(_), None) => t!("proposal-removed", what = what).into(),
        (None, None) => what,
    }
}

fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", line.get(..end).unwrap_or_default()),
        None => line,
    }
}
