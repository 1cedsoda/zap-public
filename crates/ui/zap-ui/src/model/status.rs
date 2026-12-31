//! The status bar's model: revision, participants (people and agents alike are participants), counts.

use gpui::SharedString;
use zap_base::color::Rgba;
use zap_client::Replica;
use zap_protocol::{Level, ParticipantKind, Role, SessionInfo, ViewKey};

use super::findings::{Counts, counts};
use super::overlay::Mark;
use super::vcs::{GitStatus, git_status};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParticipantRow {
    pub name: String,
    /// What becomes of its changes.
    pub level: Level,
    pub color: Rgba,
    pub you: bool,
    /// An agent rather than a person.
    pub agent: bool,
    /// What the participant has selected.
    pub selection: Vec<String>,
    /// The view it looks at, or the file whose text it has in front.
    pub view: Option<ViewKey>,
    pub file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub project: String,
    pub revision: u64,
    pub participants: Vec<ParticipantRow>,
    pub counts: Counts,
    /// Rules still run, so `counts` may change.
    pub checking: bool,
    /// Proposals that wait for a decision.
    pub proposals: usize,
    /// The Git repository, if the project is in one.
    pub git: Option<GitStatus>,
    pub you: Option<(String, Role)>,
}

pub fn status(replica: &Replica, info: Option<&SessionInfo>) -> Status {
    let you = info.map(|i| i.you.name.clone());
    Status {
        project: info.map(|i| i.project.clone()).unwrap_or_default(),
        revision: replica.revision.0,
        participants: replica
            .participants
            .iter()
            .map(|p| ParticipantRow {
                name: p.name.clone(),
                level: p.rights.level,
                color: p.color,
                you: you.as_deref() == Some(p.name.as_str()),
                agent: p.kind == ParticipantKind::Agent,
                selection: p.presence.selection.clone(),
                view: p.presence.view.clone(),
                file: p.presence.file.clone(),
            })
            .collect(),
        counts: counts(&replica.findings),
        checking: replica.checking,
        proposals: replica.proposals.len(),
        git: git_status(replica.vcs.as_ref()),
        you: info.map(|i| (i.you.name.clone(), i.you.role)),
    }
}

/// Selected objects named in a label; the rest is counted.
const NAMED: usize = 3;

/// Where a participant is and what it has selected: "Board: r1, r2"; `None` when it said neither.
pub fn place_label(p: &ParticipantRow) -> Option<SharedString> {
    let place = match (&p.view, &p.file) {
        (Some(ViewKey::Board), _) => Some(t!("board")),
        (Some(ViewKey::Schematic { sheet }), _) if sheet.is_empty() => Some(t!("schematic")),
        (Some(ViewKey::Schematic { sheet }), _) => Some(t!("participant-sheet", sheet = sheet)),
        (Some(ViewKey::Diff { .. }), _) => Some(t!("participant-compares")),
        (Some(ViewKey::File { path }), _) | (None, Some(path)) => Some(path.clone().into()),
        (None, None) => None,
    };
    let mut names = p
        .selection
        .iter()
        .take(NAMED)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(more) = p.selection.len().checked_sub(NAMED).filter(|n| *n > 0) {
        names = t!("participant-more", names = names, count = more).to_string();
    }
    match (place, names.is_empty()) {
        (place, true) => place,
        (None, false) => Some(names.into()),
        (Some(place), false) => Some(t!("participant-place", place = place, names = names)),
    }
}
/// The selections of the other participants, as highlight marks in their colours. A selection names design
/// objects, so it shows in every view that draws them, whichever view the participant looks at.
pub fn presence_marks(replica: &Replica, info: Option<&SessionInfo>) -> Vec<Mark> {
    let you = info.map(|i| i.you.name.as_str());
    replica
        .participants
        .iter()
        .filter(|p| Some(p.name.as_str()) != you && !p.presence.selection.is_empty())
        .map(|p| Mark {
            names: p.presence.selection.clone(),
            color: Rgba { a: 200, ..p.color },
            on_copper: true,
            except: Default::default(),
            sources: Default::default(),
        })
        .collect()
}
