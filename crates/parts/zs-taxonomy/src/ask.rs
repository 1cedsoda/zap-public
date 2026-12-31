//! What to ask of a datasheet, from the traits: the parameters with basis and position, and which terminals fill the
//! roles. For a sheet of an unknown category the traits seen so far are enough to go on.

use crate::mapping::Combination;
use crate::traits::{Ask, Level, Library};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct RoleAsk {
    /// `<trait>.<role>`.
    pub role: String,
    /// Whether a part without an answer is incomplete.
    pub needed: bool,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Questions {
    /// Which of these it is, where a class leaves it open.
    pub which: Vec<Vec<String>>,
    pub params: BTreeSet<Ask>,
    pub roles: BTreeSet<RoleAsk>,
}

/// The sections of a label (`asks` in data/truth/taxonomy.toml) the questions fall into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    Pins,
    Ratings,
    Table,
    Mechanical,
}

pub fn questions<'a>(lib: &Library, traits: impl IntoIterator<Item = &'a str>) -> Questions {
    let mut q = Questions::default();
    for t in traits {
        q.params.extend(lib.asks(t));
        for (name, role) in lib.roles(t) {
            if role.level == Some(Level::Terminal) {
                q.roles.insert(RoleAsk {
                    role: format!("{t}.{name}"),
                    needed: role.min > 0,
                });
            }
        }
    }
    q
}

pub fn questions_of_class(lib: &Library, class: &Combination) -> Questions {
    let mut q = questions(lib, class.all().map(String::as_str));
    q.which = class.needs.iter().filter(|n| n.len() > 1).cloned().collect();
    q
}

/// Traits that describe a body and not what the part does with electricity.
const MECHANICAL: [&str; 22] = [
    "thread",
    "bore",
    "head",
    "drive",
    "shaft",
    "tip",
    "eye",
    "flange",
    "teeth",
    "seal",
    "spring",
    "bearing_function",
    "anchorage",
    "load_bearing",
    "clip",
    "contact",
    "connector_positions",
    "life",
    "wire_connection",
    "holder",
    "material",
    "mounting",
];

impl Questions {
    pub fn sections(&self, lib: &Library) -> BTreeSet<Section> {
        let mut out = BTreeSet::new();
        // Two ends that are alike need no pin table.
        if self
            .roles
            .iter()
            .any(|r| !matches!(r.role.rsplit('.').next(), Some("end_a" | "end_b")))
        {
            out.insert(Section::Pins);
        }
        for a in &self.params {
            let (owner, _) = a.param.split_once('.').unwrap_or_default();
            let electrical = lib.resolve(&a.param).is_some_and(|(_, p)| {
                matches!(
                    p.quantity.as_str(),
                    "voltage" | "current" | "power" | "temperature" | "resistance" | "thermal_resistance"
                )
            });
            if electrical {
                out.insert(Section::Ratings);
            }
            if a.positions.iter().any(|p| p == "span") {
                out.insert(Section::Table);
            }
            if MECHANICAL.contains(&owner) {
                out.insert(Section::Mechanical);
            }
        }
        out
    }
}
