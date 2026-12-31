//! The contexts of a project and what the session builds ([`crate::ServerMessage::Contexts`],
//! [`crate::Request::Show`]).

use serde::{Deserialize, Serialize};

/// What can be built, and what the session builds. Everybody in a session sees the same build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ContextList {
    /// The names of the contexts, those of the main file first.
    pub contexts: Vec<String>,
    /// The context in force; `None` for the unnamed one, whose root is `Main`.
    pub context: Option<String>,
    /// Somebody chose what is built; else it is the default of the project.
    #[serde(default)]
    pub chosen: bool,
    /// The module built as its own root in the unnamed context, instead of a context.
    #[serde(default)]
    pub module: Option<ModuleName>,
    pub campaigns: Vec<CampaignInfo>,
    /// Whose designators the views show, for everybody.
    #[serde(default)]
    pub designators: DesignatorChoice,
    /// Where the context of `designators` has what is built, in path order; empty for the context in force.
    #[serde(default)]
    pub designator_places: Vec<String>,
    /// The context in force numbers the parts otherwise for its assembler than on the board.
    #[serde(default)]
    pub renumbers: bool,
    /// The modules of the project that hold others, with where they occur in the build.
    pub modules: Vec<ModuleInfo>,
    /// What the context in force says of an order.
    #[serde(default)]
    pub order: crate::order::OrderInfo,
}

/// Which designators to show: of a role, in the context in force or in another one, such as a production run on a panel.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct DesignatorChoice {
    pub role: DesignatorRole,
    /// `None` for the context in force.
    #[serde(default)]
    pub context: Option<String>,
    /// The instance there that what is built is looked at as (`board[(0, 1)]`); the first by default.
    #[serde(default)]
    pub place: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DesignatorRole {
    /// What is printed on the board.
    #[default]
    Print,
    /// What the parts list and the placement file say.
    Assembly,
}

/// Contexts ordered together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CampaignInfo {
    pub name: String,
    pub contexts: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModuleName {
    /// The file that declares it (`src/led_bar.zap`).
    pub file: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct ModuleInfo {
    pub module: ModuleName,
    /// The design paths of its instances in path order, `""` for the root.
    pub instances: Vec<String>,
}

/// What a session is asked to build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    /// What `zap build` builds.
    #[default]
    Default,
    /// The context of this name.
    Context(String),
    /// A module as its own root in the unnamed context, for one that no context uses.
    Module(ModuleName),
}
