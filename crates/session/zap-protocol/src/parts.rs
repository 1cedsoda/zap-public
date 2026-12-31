//! What can be placed and what can be bought, as [`crate::Query::Parts`] answers it: the components of the project, of its
//! packages and of std, the parts of the libraries on this machine that the project does not have yet, and the real parts
//! that a resistor or capacitor can be.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::op::{CatalogEntry, CatalogParam};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    Part,
    /// A land pattern alone.
    Package,
}

impl PartKind {
    pub const NAMES: [&'static str; 2] = ["part", "package"];
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartsAnswer {
    /// The best first, as many as were asked for. With `source` and `id` a hit is the same in every answer.
    pub hits: Vec<PartHit>,
    /// How many fit.
    pub total: u32,
    /// Libraries that this machine could have and has not: `zap library fetch` gets them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// What `fits` or `like` asks of a part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<PartAsked>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartAsked {
    /// Each with its name (`value 10kΩ ± 1%`, `package Chip(I0603)`).
    pub wants: Vec<String>,
    /// Those of them that no family has data for: compare them with the datasheet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unchecked: Vec<String>,
    /// Where no part has all of it: what alone to ask for differently, so that some do. Empty where that is not enough.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instead: Vec<PartWay>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartWay {
    /// `package`, or the name of the parameter.
    pub what: String,
    /// What is asked for now.
    pub asked: String,
    /// What there is with all the rest, the nearest first.
    pub instead: Vec<String>,
    /// How many parts fit then.
    pub parts: u32,
    /// The package that has to be another one with it, where this alone does not help.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartHit {
    /// `project`, `std`, a package of the project, a library outside (`kicad`), or the family of a real part (`Yageo RC`).
    pub source: String,
    pub kind: PartKind,
    /// The id in a library outside (`Regulator_Linear:AP2112K-3.3`, what `zap library add` takes), the number of a real part of
    /// a family, else the path of the component (`std::passive::Resistor`; for the project its file and name,
    /// `src/main.zap::Divider`).
    pub id: String,
    pub name: String,
    /// Whether the project can use it as it is. What is not has to be added first.
    pub available: bool,
    /// What `use` takes to have its component in a file beside the root file (`std::passive::Resistor`, `./cell::Cell`). None for
    /// what is in the root file or not `available`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<String>,
    /// For a real part of a family: the arguments of the component with which an instance is this one.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub arguments: BTreeMap<String, String>,
    /// The parameters of a component, as declared.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<CatalogParam>,
    /// The names of its ports.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<String>,
    /// Its value where it states one, as written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
    /// Its package: a land pattern of the library, or the default as written.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub package: String,
    /// How many pins it has: pads for what is from a library outside, ports for a component.
    pub pins: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keywords: String,
    /// The manufacturer and number of the part that is bought, where it is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manufacturer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mpn: Option<String>,
    /// What the newest supply data of the context has under this number: at most three, those in stock first, then the cheapest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offers: Vec<PartOffer>,
}

impl PartHit {
    /// It as something to insert; none for what an instance cannot be made of without more.
    pub fn component(&self) -> Option<CatalogEntry> {
        Some(CatalogEntry {
            path: self.import.clone().filter(|_| self.arguments.is_empty())?,
            name: self.name.clone(),
            doc: self.description.clone(),
            params: self.params.clone(),
            ports: self.ports.clone(),
        })
    }
}
/// The page of one part ([`crate::Query::Part`]): what a person looks at before they take it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartPage {
    /// The part as the search has it, with every offer.
    pub hit: PartHit,
    /// The statement that places it, with what it needs before it: `use` lines, then `let u1 = ..`. Empty for a land
    /// pattern alone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub statement: String,
    /// The component as an operation takes it (`std::passive::Resistor`), once the project has the part; what the root file
    /// declares by its name. None for a land pattern alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<String>,
    /// The symbol as SVG; none for a land pattern alone or where the part does not compile by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// The land pattern as SVG, seen from above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprint: Option<String>,
    /// The name of the land pattern.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub footprint_name: String,
    /// The body on the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<PartBody>,
    /// In the order of the part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<PartPin>,
    /// The pads that no pin is on: not connected inside, or only there to hold the part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub open_pads: Vec<String>,
    /// The parameters with the values it has as it is.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    /// Why something above is missing, for people.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// The size of a body, and the shapes to draw it from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartBody {
    pub width_nm: i64,
    pub depth_nm: i64,
    pub height_nm: i64,
    /// Whether it is a model made for the part (STEP), not the block that its package says.
    pub is_model: bool,
    /// It at an angle from above, as SVG.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawing: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartPin {
    pub name: String,
    /// The pads it is on (`1`, `EP`).
    pub pads: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct PartOffer {
    pub distributor: String,
    pub sku: String,
    pub manufacturer: String,
    pub mpn: String,
    pub stock: u64,
    /// The least one can order.
    pub moq: u64,
    /// The price of one piece at the `quantity` asked for, at least at `moq`, as the distributor states it.
    pub price: Option<String>,
    pub currency: String,
}
