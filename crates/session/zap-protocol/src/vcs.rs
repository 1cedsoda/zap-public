//! What Git says of the project's files, and a merge it left open. The session follows Git and settles conflicts; it
//! is no client of it: commits, branches and pushes are made elsewhere.

use serde::{Deserialize, Serialize};

/// The project's files against the last commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VcsState {
    /// The branch, none when a commit is checked out by itself.
    #[serde(default)]
    pub branch: Option<String>,
    /// The first digits of the commit `HEAD` names, none before the first.
    #[serde(default)]
    pub commit: Option<String>,
    /// The files that are not as in that commit, in path order. Ignored files are not among them.
    #[serde(default)]
    pub files: Vec<FileMark>,
    /// While files are in conflict.
    #[serde(default)]
    pub merge: Option<OpenMerge>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileMark {
    /// Project-relative.
    pub path: String,
    #[serde(flatten)]
    pub state: MarkState,
}

/// How a file differs from the last commit, staged or not.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum MarkState {
    Added,
    Modified,
    /// It was at `from`, project-relative (`../other/a.zap` when it came from outside).
    Moved {
        from: String,
    },
    Deleted,
    Conflicted,
}

/// Names one state of the conflicts: choices are about exactly the texts the person saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MergeId(pub u64);

/// A merge Git could not finish, merged again by statement and property.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenMerge {
    pub id: MergeId,
    /// What is left to decide. It can be nothing: Git merges by line and stops where the statements are independent.
    pub conflicts: Vec<MergeConflict>,
    /// The files that are written and staged once everything is decided.
    pub files: Vec<String>,
    /// Files in conflict that can only be settled elsewhere: no text, or no file the session shows.
    #[serde(default)]
    pub others: Vec<String>,
}

/// One decision: a property, a statement, a run of lines or a whole file both sides changed in different ways.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeConflict {
    /// Empty for a name, which holds in all files.
    pub file: String,
    /// The statement by the names around it (`Main.r1`); empty for lines and whole files.
    pub path: String,
    /// The property of the statement (`value.arguments.package`, `at`, `name`), or `line 12`; empty for all of it.
    pub property: String,
    /// The text in each version, absent where the part does not exist. `ours` is the version of `HEAD`.
    pub base: Option<String>,
    pub ours: Option<String>,
    pub theirs: Option<String>,
    /// Whether [`MergeChoice::Both`] is possible.
    pub both: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MergeChoice {
    Ours,
    Theirs,
    /// Ours, then theirs.
    Both,
    /// This text instead; an empty one removes the part.
    Text {
        text: String,
    },
}
