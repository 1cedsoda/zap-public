//! Where the items of a scene come from: the statements of the program behind a [`zap_scene::SourceId`].

use serde::{Deserialize, Serialize};
use zap_base::diag::Location;

/// What made an item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Provenance {
    /// The design path (`bar.led[2]`, a track's `vbus`) or net name; empty for the board.
    pub path: String,
    /// The statement of the project that made it, or that asked for what made it: always one a person can
    /// edit.
    pub statement: Location,
    /// The statement in std, a dependency, a pattern or the function of a transform that `statement` led to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner: Option<Location>,
    /// The automatic tool that worked for `statement`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<Tool>,
    /// The other statements that shaped it, in the order they apply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
}

/// What laid something nobody drew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Tool {
    /// Joined the pins of a net.
    Router { net: String },
    /// Took a pin of a net to its pour.
    FanOut { net: String },
    /// Drew the outline around the parts.
    Outline,
    /// Widened tracks towards their pads and vias, by a `teardrops` statement.
    Teardrops,
    /// Set the vias of a fence.
    Fence { net: String },
    /// Set the vias of a stitching.
    Stitching { net: String },
}

/// A further statement behind an item.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Change {
    pub kind: ChangeKind,
    pub at: Location,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// Declares the net.
    Declare,
    /// Joins more pins to the net.
    Connect,
    /// Says where it goes, or how it is drawn.
    Place,
    /// The values a context or a derived module gives.
    Default,
    Preset,
    Transform,
    Override,
}

impl ChangeKind {
    /// For people: what the statement does.
    pub fn verb(self) -> &'static str {
        match self {
            ChangeKind::Declare => "declared",
            ChangeKind::Connect => "connected",
            ChangeKind::Place => "placed",
            ChangeKind::Default => "default",
            ChangeKind::Preset => "preset",
            ChangeKind::Transform => "transformed",
            ChangeKind::Override => "overridden",
        }
    }
}

/// `main.zap:41`: the file by its last name and the line, counted from one.
pub fn place(at: &Location) -> String {
    let name = at.file.rsplit('/').next().unwrap_or(&at.file);
    match at.start {
        Some(start) => format!("{name}:{}", start.line.saturating_add(1)),
        None => name.to_owned(),
    }
}

/// `src/main.zap:41:3`, for a file that leaves the editor.
pub fn src(at: &Location) -> String {
    match at.start {
        Some(start) => format!("{}:{start}", at.file),
        None => at.file.clone(),
    }
}

impl Provenance {
    /// For people: ``routed automatically for net `v3`, from `main.zap:41` ``.
    pub fn summary(&self) -> String {
        let from = place(&self.statement);
        let what = match &self.tool {
            Some(Tool::Router { net }) => format!("routed automatically for net `{net}`, from"),
            Some(Tool::FanOut { net }) => format!("fanned out automatically for net `{net}`, from"),
            Some(Tool::Outline) => "outlined automatically around the parts, from".to_owned(),
            Some(Tool::Teardrops) => "teardrop by rule, from".to_owned(),
            Some(Tool::Fence { net }) => format!("via of a fence for net `{net}`, by rule, from"),
            Some(Tool::Stitching { net }) => format!("via of a stitching for net `{net}`, by rule, from"),
            None if self.path.is_empty() => "from".to_owned(),
            None => format!("`{}` from", self.path),
        };
        format!("{what} `{from}`")
    }

    /// Every statement behind it, `statement` first.
    pub fn statements(&self) -> impl Iterator<Item = &Location> {
        std::iter::once(&self.statement)
            .chain(self.changes.iter().map(|c| &c.at))
            .chain(&self.inner)
    }

    /// The statement as `src/main.zap:41:3`, for a file that leaves the editor.
    pub fn src(&self) -> String {
        src(&self.statement)
    }
}
