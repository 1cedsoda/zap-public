//! The direct current through the copper of the board, as [`crate::Query::Currents`] answers it.

use serde::{Deserialize, Serialize};

/// What the stated currents do in the copper of the laid-out board.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CurrentReport {
    /// How much warmer than its surroundings the context lets copper get (`copper_rise`), in millikelvin.
    pub allowed_mk: i64,
    /// The nets whose current is known, and the supplies whose current nobody states, by name.
    pub nets: Vec<NetCurrentInfo>,
    /// With `map`: the copper as it is drawn.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub map: Vec<CurrentPiece>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct NetCurrentInfo {
    pub net: String,
    /// The most that it carries; missing where nobody says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_ua: Option<i64>,
    /// It takes back what the supplies give.
    pub is_return: bool,
    /// The pins it is held by; drops are counted from there.
    pub sources: Vec<String>,
    /// The pins that say nothing, where that leaves the current unknown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unstated: Vec<String>,
    /// The largest drop first.
    pub loads: Vec<LoadInfo>,
    /// The warmest first, at most twenty.
    pub conductors: Vec<ConductorInfo>,
    /// Of all conductors, how many get warmer than allowed.
    pub too_warm: u32,
}

/// A pin that draws current from a net.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LoadInfo {
    pub pin: String,
    pub current_ua: i64,
    /// Lost between the source and its pad; missing where no copper leads there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_uv: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum CopperKind {
    #[default]
    Track,
    /// The narrowest place of an area on the way of the current, or the copper around a pad in it.
    Neck,
    Via,
}

/// A track, a neck or a via with the most current that goes through it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ConductorInfo {
    pub kind: CopperKind,
    /// The name of the layer in the stackup; missing for a via.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    /// Its middle.
    pub x_nm: i64,
    pub y_nm: i64,
    pub current_ua: i64,
    /// Of a via its finished hole.
    pub width_nm: i64,
    /// In milliamperes per square millimetre.
    pub density: i64,
    /// By the equation of IPC-2221.
    pub rise_mk: i64,
}

/// A piece of copper with what it loses against the source of its net.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CurrentPiece {
    pub net: String,
    /// The name of the layer in the stackup.
    pub layer: String,
    /// The ends of a piece of track, `[x, y]`, or two corners of a cell of an area.
    pub a_nm: [i64; 2],
    pub b_nm: [i64; 2],
    /// Of the track; missing for a cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_nm: Option<i64>,
    pub drop_uv: i64,
    /// In milliamperes per square millimetre.
    pub density: i64,
}
