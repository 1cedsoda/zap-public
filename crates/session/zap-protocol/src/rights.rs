//! What a participant may do in a session (docs 12, "Security"): a level, and optionally limits on where and what it
//! changes and until when. The session core checks them on every request (`zap_session::rights`); here they are data.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// How far a participant's changes go. Each level includes the ones before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Sees everything and changes nothing.
    #[default]
    Read,
    /// Its changes wait as proposals for a person.
    Propose,
    /// Its changes are committed.
    Write,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Propose => "propose",
            Level::Write => "write",
        }
    }
}

/// The groups of operations a right can be limited to (docs 12, "Transactions and the journal").
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpGroup {
    /// Instances, parameters, connections, names.
    Circuit,
    /// Placement, tracks, zones, drawing, requirements, waivers.
    Facts,
    /// The manifest, the lock and the supply data.
    Project,
    /// Notes and todos.
    Annotation,
    /// Free text of the sources. Text can say everything the other groups can, so this includes them within the paths
    /// of the right, except [`OpGroup::Project`].
    Text,
}

impl OpGroup {
    pub const ALL: [OpGroup; 5] = [
        OpGroup::Circuit,
        OpGroup::Facts,
        OpGroup::Project,
        OpGroup::Annotation,
        OpGroup::Text,
    ];

    pub fn name(self) -> &'static str {
        match self {
            OpGroup::Circuit => "circuit",
            OpGroup::Facts => "facts",
            OpGroup::Project => "project",
            OpGroup::Annotation => "annotation",
            OpGroup::Text => "text",
        }
    }
}

/// The rights of a participant.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rights {
    pub level: Level,
    /// The files and directories it may change, project-relative (`src/power`); `None` for all. They limit changes, not
    /// reading: findings and scenes show the whole design anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<BTreeSet<String>>,
    /// The groups of operations it may use; `None` for all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<BTreeSet<OpGroup>>,
    /// When they end, in seconds since 1970; `None` for never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
}

impl Rights {
    /// `level` everywhere, for everything, without an end.
    pub fn of(level: Level) -> Rights {
        Rights {
            level,
            ..Rights::default()
        }
    }

    /// The same rights with no more than `level`.
    pub fn at_most(mut self, level: Level) -> Rights {
        self.level = self.level.min(level);
        self
    }

    /// Whether the file `path` is within the paths.
    pub fn covers(&self, path: &str) -> bool {
        self.paths.as_ref().is_none_or(|paths| {
            paths.iter().any(|scope| {
                path.strip_prefix(scope.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
        })
    }

    pub fn allows(&self, group: OpGroup) -> bool {
        self.groups.as_ref().is_none_or(|groups| groups.contains(&group))
    }

    pub fn is_expired(&self, now: u64) -> bool {
        self.expires.is_some_and(|end| end <= now)
    }
}
