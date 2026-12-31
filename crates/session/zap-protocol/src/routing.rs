//! Routing by hand ([`crate::Query::RouteDrag`]): one question per position of the pointer, answered from the board as it
//! is, so nothing is carried from one to the next. The answer is what the drag would do; with `finish` also the
//! operations that write it. Nothing changes before those are applied.

use serde::{Deserialize, Serialize};

use crate::op::Operation;

/// What the pointer does, as [`crate::Query::RouteDrag`] names it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RouteTool {
    /// Draws a track from a pin or from copper.
    #[default]
    Route,
    /// Draws several side by side: a bus, or a pair.
    MultiRoute,
    /// Moves the corner, the segment or the via under the start of the drag.
    Drag,
    /// Gives tracks lobes until they are as long as asked.
    Tune,
    /// Smooths tracks.
    Gloss,
}

/// What a new or moved line does about the copper in its way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RouteMode {
    Walkaround,
    /// Pushes it aside; what cannot be pushed is gone around.
    #[default]
    Shove,
    /// Follows its contour.
    Hug,
    /// Goes through it and marks what it hits.
    Highlight,
}

impl RouteMode {
    pub const NAMES: [&'static str; 4] = ["walkaround", "shove", "hug", "highlight"];
    pub const ALL: [RouteMode; 4] = [
        RouteMode::Walkaround,
        RouteMode::Shove,
        RouteMode::Hug,
        RouteMode::Highlight,
    ];

    pub fn name(self) -> &'static str {
        match self {
            RouteMode::Walkaround => "walkaround",
            RouteMode::Shove => "shove",
            RouteMode::Hug => "hug",
            RouteMode::Highlight => "highlight",
        }
    }

    pub fn parse(name: &str) -> Option<RouteMode> {
        RouteMode::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// The form of the lobes of a tuned track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LobeShape {
    #[default]
    Accordion,
    Trombone,
    Sawtooth,
}

impl LobeShape {
    pub const NAMES: [&'static str; 3] = ["accordion", "trombone", "sawtooth"];
    pub const ALL: [LobeShape; 3] = [LobeShape::Accordion, LobeShape::Trombone, LobeShape::Sawtooth];

    pub fn parse(name: &str) -> Option<LobeShape> {
        LobeShape::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            LobeShape::Accordion => "accordion",
            LobeShape::Trombone => "trombone",
            LobeShape::Sawtooth => "sawtooth",
        }
    }
}

/// A corner that was put down before the pointer went on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RouteLeg {
    pub x_nm: i64,
    pub y_nm: i64,
    /// A via there, to this copper layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_to: Option<String>,
    /// Its kind (`through`, `blind`, `buried`, `micro`); a through one by default, where one leads there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_kind: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RouteStatus {
    /// The copper ends where the pointer is, or the lengths are met.
    Reached,
    /// It gets only near.
    Short,
    /// Nothing legal was found: nothing would change.
    Blocked,
}

/// A line of copper of a preview.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PreviewLine {
    /// The copper layer (`top`, `inner(1)`, `bottom`).
    pub layer: String,
    pub net: Option<String>,
    pub width_nm: i64,
    /// Empty where it is taken away.
    pub points: Vec<(i64, i64)>,
    /// Where it was; empty for a new one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<(i64, i64)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PreviewVia {
    pub net: Option<String>,
    pub at: (i64, i64),
    pub diameter_nm: i64,
    pub drill_nm: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<(i64, i64)>,
}

/// What a design rule says about the copper of a preview. Rules about whole nets speak after the drag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RouteMarker {
    pub code: String,
    pub message: String,
    pub is_error: bool,
    /// The lower left and the upper right corner.
    pub min: (i64, i64),
    pub max: (i64, i64),
}

/// How long a track is, and how long it has to be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RouteLength {
    /// The track, or the net of one that has no name yet.
    pub track: String,
    pub before_nm: i64,
    pub length_nm: i64,
    pub target_nm: Option<i64>,
    pub tolerance_nm: Option<i64>,
    pub met: bool,
}

/// A via the stackup and the fab allow from the layer of the line being drawn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LayerChange {
    pub to: String,
    /// The layers it joins; the board may be drilled further than the line needs.
    pub span: (String, String),
    /// `through`, `blind`, `buried` or `micro`.
    pub kind: String,
}

/// The answer to [`crate::Query::RouteDrag`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RoutePreview {
    pub status: RouteStatus,
    /// Nothing could be pushed: the line goes around instead.
    #[serde(default)]
    pub fell_back: bool,
    /// The copper being drawn and what it moves.
    pub lines: Vec<PreviewLine>,
    pub vias: Vec<PreviewVia>,
    pub markers: Vec<RouteMarker>,
    pub lengths: Vec<RouteLength>,
    /// The stated tracks that change.
    pub tracks: Vec<String>,
    /// The nets with automatic copper that this would write as tracks with nodes: from then on no router moves it.
    pub automatic: Vec<String>,
    pub net: Option<String>,
    /// The layer the line ends on.
    pub layer: Option<String>,
    pub width_nm: i64,
    pub clearance_nm: i64,
    /// Where the line can go on through a via at its end.
    pub changes: Vec<LayerChange>,
    /// With `finish`: what writes it, one transaction.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "schema", schemars(with = "Vec<serde_json::Value>"))]
    pub ops: Vec<Operation>,
    /// Why there is nothing to show, or why it cannot be written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl RoutePreview {
    /// Nothing, and why.
    pub fn refused(error: impl Into<String>) -> RoutePreview {
        RoutePreview {
            status: RouteStatus::Blocked,
            fell_back: false,
            lines: Vec::new(),
            vias: Vec::new(),
            markers: Vec::new(),
            lengths: Vec::new(),
            tracks: Vec::new(),
            automatic: Vec::new(),
            net: None,
            layer: None,
            width_nm: 0,
            clearance_nm: 0,
            changes: Vec::new(),
            ops: Vec::new(),
            error: Some(error.into()),
        }
    }
}
