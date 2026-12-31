//! Where a part is used, as [`crate::Query::WhereUsed`] answers it.

use serde::{Deserialize, Serialize};

/// The designs that have a part, across the project and what it depends on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WhereUsed {
    pub designs: Vec<UsingDesign>,
    /// Designs that could not be looked into, because they have errors: `../shared (Proto)`.
    pub unread: Vec<String>,
}

/// A design that has the part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct UsingDesign {
    /// The dependency the design belongs to (`../shared`); nothing for the project itself.
    pub project: Option<String>,
    /// Nothing for the unnamed context.
    pub context: Option<String>,
    /// The module at its root.
    pub root: String,
    pub uses: Vec<PartUse>,
}

/// One instance of the part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartUse {
    /// The design path (`charger.u1`).
    pub path: String,
    /// The component the design is built with there.
    pub component: String,
    /// The manufacturer's part it is bought as.
    pub part: Option<String>,
    pub fitted: bool,
}
