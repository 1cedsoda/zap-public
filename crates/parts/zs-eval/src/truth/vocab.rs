//! The words a label may use, from data: `quantities.toml`, `nodes.toml`, the registry of `zs-schema`. Compiled in, because
//! comparing two labels needs the units everywhere.

use super::format::Meaning;
use super::norm;
use super::targets::Category;
use super::validate::millimetres;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use zs_model::Unit;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    quantity: BTreeMap<String, Unit>,
    words: Names,
    code: Meanings,
    table: Keys,
    unit: BTreeMap<String, (f64, Unit)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Names {
    names: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Meanings {
    meanings: BTreeSet<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keys {
    keys: BTreeSet<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trait {
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub optional: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Nodes {
    r#trait: BTreeMap<String, Trait>,
}

fn file() -> &'static File {
    static FILE: OnceLock<File> = OnceLock::new();
    FILE.get_or_init(|| {
        let mut f: File = toml::from_str(include_str!("../../../../../parts/data/truth/quantities.toml"))
            .expect("quantities.toml");
        f.unit = f.unit.into_iter().map(|(k, v)| (norm::fold(&k), v)).collect();
        f
    })
}

pub fn traits() -> &'static BTreeMap<String, Trait> {
    static NODES: OnceLock<Nodes> = OnceLock::new();
    &NODES
        .get_or_init(|| {
            toml::from_str(include_str!("../../../../../parts/data/truth/nodes.toml")).expect("nodes.toml")
        })
        .r#trait
}

/// A category of taxonomy.toml, whatever its group.
pub fn category(name: &str) -> Option<&'static Category> {
    static ALL: OnceLock<BTreeMap<String, Category>> = OnceLock::new();
    ALL.get_or_init(|| {
        let groups: BTreeMap<String, BTreeMap<String, Category>> =
            toml::from_str(include_str!("../../../../../parts/data/truth/taxonomy.toml"))
                .expect("taxonomy.toml");
        groups.into_values().flatten().collect()
    })
    .get(name)
}
/// The factor to the base unit and the base unit. An empty unit is a count.
pub fn unit(text: &str) -> Option<(f64, Unit)> {
    if text.trim().is_empty() {
        return Some((1.0, Unit::One));
    }
    if let Some(k) = millimetres(text) {
        return Some((k / 1000.0, Unit::Metre));
    }
    let folded = norm::fold(text);
    file()
        .unit
        .get(&folded)
        .copied()
        .or_else(|| zs_extract::units::unit_text(&folded))
}

/// What a quantity is measured in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    In(Unit),
    /// In percent, or in the unit of what it is a tolerance of.
    Any,
    Words,
}

impl Kind {
    pub fn takes(self, u: Unit) -> bool {
        use Unit::{Celsius, Degree, Kelvin, Metre, One, Percent, VoltAmpere, Watt};
        match self {
            Kind::Any => true,
            Kind::Words => false,
            Kind::In(want) => {
                want == u
                    || matches!(
                        (want, u),
                        (One, Percent) | (Percent, One) | (VoltAmpere, Watt) | (Celsius, Kelvin) | (Kelvin, Celsius)
                    )
                    // An angle in a drawing is an `other` dimension.
                    || want == Metre && u == Degree
            }
        }
    }
}

/// Of `labels.mechanical`.
pub fn mechanical(quantity: &str) -> Option<Kind> {
    let f = file();
    if f.words.names.contains(quantity) {
        return Some(Kind::Words);
    }
    f.quantity.get(quantity).map(|u| Kind::In(*u))
}

/// Of a rating, by quantity: every basis has the same unit.
pub fn rating(quantity: &str) -> Option<Kind> {
    if quantity == "tolerance" {
        return Some(Kind::Any);
    }
    zs_schema::REGISTRY
        .iter()
        .find(|d| d.quantity == quantity)
        .map(|d| d.unit.map_or(Kind::Words, Kind::In))
}

/// Of a table column: any of the above, or the meaning of a dimension.
pub fn column(quantity: &str) -> Option<Kind> {
    let meaning = || {
        serde_json::from_value::<Meaning>(quantity.into())
            .ok()
            .map(|_| Kind::In(Unit::Metre))
    };
    mechanical(quantity).or_else(meaning).or_else(|| rating(quantity))
}

pub fn code_meanings() -> impl Iterator<Item = &'static str> {
    file().code.meanings.iter().map(String::as_str)
}

/// The traits that have roles, for a prompt: `coil (start, end)`.
pub fn trait_list() -> String {
    let all: Vec<String> = traits()
        .iter()
        .filter(|(_, t)| !t.roles.is_empty())
        .map(|(n, t)| {
            let roles: Vec<&str> = t.roles.iter().chain(&t.optional).map(String::as_str).collect();
            format!("{n} ({})", roles.join(", "))
        })
        .collect();
    all.join("; ")
}
pub fn code_meaning(name: &str) -> bool {
    file().code.meanings.contains(name)
}

pub fn table_key(name: &str) -> bool {
    file().table.keys.contains(name)
}
