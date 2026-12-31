//! Two states of the project compared ([`crate::Query::Diff`]): which ones, and what is different. The same comparison as
//! drawings is [`crate::ViewKey::Diff`].

use serde::{Deserialize, Serialize};
use zap_base::color::Rgba;

/// One state of the project.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Side {
    /// A revision of the repository (`HEAD`, a tag, `main~2`, the start of an id); without one the texts as they are now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    /// The context to build; without one that which the session shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

/// The two states to compare.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Sides {
    pub from: Side,
    pub to: Side,
}

impl Sides {
    /// The sides as people name them. Whoever names no older one means the last commit, or, where only the contexts are
    /// told apart, the texts as they are now.
    pub fn of(
        from: Option<&str>,
        to: Option<&str>,
        from_context: Option<&str>,
        to_context: Option<&str>,
    ) -> Sides {
        let given = |text: Option<&str>| text.map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned);
        let (from, to) = (given(from), given(to));
        let (from_context, to_context) = (given(from_context), given(to_context));
        let only_contexts = to.is_none() && from_context != to_context;
        Sides {
            from: Side {
                revision: from.or_else(|| (!only_contexts).then(|| "HEAD".to_owned())),
                context: from_context,
            },
            to: Side {
                revision: to,
                context: to_context,
            },
        }
    }
}

/// How the two states are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// The new state with what is gone in it.
    #[default]
    Overlay,
    /// The old state alone, with what will be different marked.
    Before,
    /// The new state alone, with what became different marked.
    After,
}

/// The colours of a comparison: the same in the pictures, their legend and the lists beside them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marks {
    pub added: Rgba,
    pub removed: Rgba,
    pub changed: Rgba,
    /// What only a tool did anew.
    pub solved: Rgba,
}

impl Marks {
    /// On a sheet, in the light palette.
    pub const SHEET: Marks = Marks {
        added: Rgba::opaque(14, 138, 62),
        removed: Rgba::opaque(208, 36, 36),
        changed: Rgba::opaque(196, 112, 0),
        solved: Rgba::opaque(58, 104, 196),
    };
    /// On a board.
    pub const BOARD: Marks = Marks {
        added: Rgba::opaque(64, 214, 112),
        removed: Rgba::opaque(255, 84, 84),
        changed: Rgba::opaque(255, 178, 46),
        solved: Rgba::opaque(104, 160, 255),
    };
}
/// The answer to [`crate::Query::Diff`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DiffReport {
    pub from: SideInfo,
    pub to: SideInfo,
    /// The sheets that show a change, by the path of their instance (empty for the root's).
    pub sheets: Vec<String>,
    /// Whether one of the two says anything about its board; else there is no change of places and copper.
    pub has_board: bool,
    /// By subject, then by weight: what makes another circuit comes first and what only a tool did anew last.
    pub changes: Vec<ChangeInfo>,
}

/// What a side turned out to be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SideInfo {
    /// The revision as it was asked for; none for the texts as they are now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<RevisionInfo>,
    /// The context it was built in; none in a project without contexts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
}

/// A commit; [`crate::Query::Revisions`] lists those that changed the project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RevisionInfo {
    pub id: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    /// The first line of its message.
    pub summary: String,
}

/// What a change is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChangeSubject {
    /// A part, or a module that came or went with all it holds.
    Part,
    Net,
    /// A line of the bill of materials.
    Bom,
    /// The board itself: outline and layers.
    Board,
    /// Where a part lies on the board.
    Placement,
    /// The tracks, vias and areas of a net.
    Copper,
    /// Where a symbol stands on its sheet.
    Symbol,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Added,
    Removed,
    Moved,
    Changed,
}

/// What a change means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChangeNature {
    /// Another circuit: parts, values, connections.
    Electrical,
    /// The same circuit from other parts of the shelf.
    Supply,
    /// Somebody stated another place, track, zone or outline.
    Layout,
    /// Only a name: a net, a designator.
    Naming,
    /// Only a tool arranged, placed or routed it differently; nobody changed a statement about it.
    Solved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChangeInfo {
    pub subject: ChangeSubject,
    pub kind: DiffKind,
    pub nature: ChangeNature,
    /// The design path, net name or designators in the old state; none for what is new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// The same in the new state; none for what is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub designator: Option<String>,
    /// The copper layers it is on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<String>,
    /// What is different about it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<ChangeDetail>,
    /// Where to see it: the sheets, and the board.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<ChangePlace>,
}

impl ChangeInfo {
    /// Its name now, else the one it had.
    pub fn name(&self) -> &str {
        self.is.as_deref().or(self.was.as_deref()).unwrap_or_default()
    }
}

/// One property on both sides.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChangeDetail {
    /// `component`, `part`, `position`, `pins_joined`, …, or the name of a parameter.
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is: Option<String>,
}

/// The box around both states of a change in one view, in nanometers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ChangePlace {
    /// The sheet by the path of its instance; none for the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub min_nm: (i64, i64),
    pub max_nm: (i64, i64),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_names_no_older_side_means_the_last_commit_or_another_context() {
        let head = Sides::of(None, None, None, None);
        assert_eq!(head.from.revision.as_deref(), Some("HEAD"));
        assert_eq!(head.to, Side::default());
        let contexts = Sides::of(None, None, Some("Main"), Some("Series"));
        assert_eq!((contexts.from.revision, contexts.to.revision), (None, None));
        let same = Sides::of(None, None, Some("Main"), Some("Main"));
        assert_eq!(same.from.revision.as_deref(), Some("HEAD"));
        let both = Sides::of(Some("v1"), Some(" v2 "), None, Some("Series"));
        assert_eq!(both.from.revision.as_deref(), Some("v1"));
        assert_eq!(both.to.revision.as_deref(), Some("v2"));
    }
}
