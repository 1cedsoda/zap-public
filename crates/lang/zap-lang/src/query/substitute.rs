//! Second sources (spec section 10.5): `component B(..) for A` is a part that can be bought where a design names `A`.
//!
//! It is a part of its own, with its own limits and results. What it shares with `A` is the place on the board: pins on
//! the same pads of the same land pattern. Which of them a design is built with is a choice of part selection, never of
//! elaboration: the pinned choice comes in as [`Chosen`](super::settle::Chosen) and puts the one in the place of the
//! other, so everything that reads the instance reads the part that is bought.

use std::collections::{BTreeMap, BTreeSet};

use super::super::program::{DefId, Space};
use super::codes;
use super::design::{self, Design};
use super::eval::{Args, parameter};
use super::fragment::{CellRole, Finding};
use super::library::{disagreement, name_of};
use super::path::{Key, Path};
use super::value::{CellRef, Value};
use super::world::World;
use zap_base::num::Bound;

/// The parameters that make the land pattern of a part, besides `pads`.
const LAND: [&str; 3] = ["package", "land", "density"];

/// A part that can be bought in the place of another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Substitute {
    pub def: DefId,
    /// The name of its component.
    pub name: String,
    pub manufacturer: String,
    pub mpn: String,
    pub datasheet: String,
    /// The variant of `std::parts::Source`.
    pub source: String,
    /// What the part it stands for states about itself and this one does not: limits, provisions, models and results.
    pub lacks: Vec<String>,
}

fn stands_for(w: &World<'_>, def: DefId) -> Option<DefId> {
    let of = w.signatures.modules.get(&def)?.stands_for?;
    // Anything else is `kind.subject` already.
    (of != def && w.is_component(of)).then_some(of)
}

/// The declarations with a `for` that are no part for the place they claim (`substitute.fit`).
pub(super) fn faults(w: &World<'_>) -> Vec<Finding> {
    let all = w.program.def_ids();
    let claims = all.filter_map(|def| Some((def, stands_for(w, def)?)));
    claims
        .filter_map(|(def, of)| {
            let why = misfit(w, def, of);
            if why.is_empty() {
                return None;
            }
            let message = format!(
                "`{}` cannot be bought for `{}`: {}",
                w.name(def),
                w.name(of),
                why.join("; ")
            );
            let finding = Finding::error(codes::SUBSTITUTE_FIT, name_of(w, def), message);
            Some(finding.with_label(name_of(w, of), "the part it stands for"))
        })
        .collect()
}

/// Why `def` does not fit where `of` stands.
fn misfit(w: &World<'_>, def: DefId, of: DefId) -> Vec<String> {
    let mut out = Vec::new();
    for (it, module) in [("it", def), ("the other", of)] {
        if part(w, module).is_none() {
            out.push(format!("{it} names no manufacturer's part (`part`)"));
        }
    }
    let (lacks, differs) = disagreement(w, of, def);
    if !lacks.is_empty() {
        out.push(format!("it lacks {}", lacks.join(", ")));
    }
    if !differs.is_empty() {
        out.push(format!("other pads: {}", differs.join(", ")));
    }
    let modules = &w.signatures.modules;
    if let (Some(new), Some(old)) = (modules.get(&def), modules.get(&of)) {
        let same = |o: &&super::super::sig::Member| !new.out(&o.name).is_some_and(|n| n.ty == o.ty);
        let outs: Vec<String> = old
            .outs
            .iter()
            .filter(same)
            .map(|o| format!("`{}`", o.name))
            .collect();
        if !outs.is_empty() {
            out.push(format!("it has no result {}", outs.join(", ")));
        }
    }
    let stated = |def, name| parameter(w, def, name).filter(|v| !matches!(v.plain(), Value::None));
    for name in LAND {
        if stated(def, name) != stated(of, name) {
            out.push(format!("another `{name}`, so another land pattern"));
        }
    }
    out
}

/// What a part says of its number and of where its values come from: `part` of a component.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub manufacturer: String,
    pub mpn: String,
    pub datasheet: String,
    /// The variant of `Source`; empty if none is said.
    pub source: String,
}

fn part(w: &World<'_>, def: DefId) -> Option<Part> {
    numbered(w, &parameter(w, def, "part")?)
}

/// The part that an instance of a design is.
pub fn part_of(w: &World<'_>, design: &Design, at: usize) -> Option<Part> {
    let members = &design.instances.get(at)?.fragment.members;
    let (_, value) = members.iter().find(|(name, _)| &**name == "part")?;
    numbered(w, value)
}

fn numbered(w: &World<'_>, value: &Value) -> Option<Part> {
    let Value::Struct(of) = value.plain() else {
        return None;
    };
    let text = |name: &str| match of.field(name).map(Value::plain) {
        Some(Value::Str(text)) => Some(text.trim().to_owned()),
        _ => None,
    };
    let source = match of.field("source").map(Value::plain) {
        Some(Value::Variant { def, index, .. }) => w.variant(*def, *index).unwrap_or_default(),
        _ => "",
    };
    Some(Part {
        manufacturer: text("manufacturer").filter(|t| !t.is_empty())?,
        mpn: text("mpn").filter(|t| !t.is_empty())?,
        datasheet: text("datasheet").unwrap_or_default(),
        source: source.to_owned(),
    })
}

/// The parts that can be bought where a design names `of`, by name. One that does not fit is a finding and not here.
pub fn substitutes(w: &World<'_>, of: DefId) -> Vec<Substitute> {
    let all = w.program.def_ids();
    let mut claims: Vec<DefId> = all
        .filter(|def| *def != of && stands_for(w, *def) == Some(of) && misfit(w, *def, of).is_empty())
        .collect();
    if claims.is_empty() {
        return Vec::new();
    }
    claims.sort_by_key(|def| (w.name(*def), *def));
    let known = stated(w, of);
    claims
        .into_iter()
        .filter_map(|def| {
            let own = stated(w, def);
            let part = part(w, def)?;
            Some(Substitute {
                def,
                name: w.name(def).to_owned(),
                manufacturer: part.manufacturer,
                mpn: part.mpn,
                datasheet: part.datasheet,
                source: part.source,
                lacks: known.beyond(&own),
            })
        })
        .collect()
}

/// What a part says about itself.
#[derive(Default)]
struct Stated {
    /// Limits, provisions and models, each in words.
    facts: BTreeSet<String>,
    /// Whether an `out` has a least and a greatest value. A typical value is neither.
    results: BTreeMap<String, [bool; 2]>,
}

impl Stated {
    /// What this says and `other` does not.
    fn beyond(&self, other: &Stated) -> Vec<String> {
        let mut out: BTreeSet<String> = self.facts.difference(&other.facts).cloned().collect();
        for (name, bounds) in &self.results {
            let there = other.results.get(name).copied().unwrap_or_default();
            if bounds.iter().zip(there).any(|(here, there)| *here && !there) {
                out.insert(name.clone());
            }
        }
        out.into_iter().collect()
    }
}

/// From the part on its own.
fn stated(w: &World<'_>, def: DefId) -> Stated {
    let Some(design) = design::build_root(w, def, Args::default()) else {
        return Stated::default();
    };
    let Some(root) = design.instances.first() else {
        return Stated::default();
    };
    let mut out = BTreeSet::new();
    let fragment = &root.fragment;
    let std = |name: &str| w.program.std_def("electrical", Space::Value, name);
    let (require, provide) = (std("Requirement"), std("Provision"));
    for fact in fragment.facts.iter() {
        let of = Some(fact.value.def);
        let is_model = w
            .program
            .is_std_module(w.program.def(fact.value.def).file, "model");
        if is_model {
            out.insert(format!("the model `{}`", w.name(fact.value.def)));
        }
        if of != require && of != provide {
            continue;
        }
        let level = match fact.value.field("level").map(Value::plain) {
            Some(Value::Variant { def, index, .. }) => w.variant(*def, *index),
            _ => None,
        };
        let what = match level {
            _ if of == provide => "it provides",
            Some("abs_max") => "it survives (`abs_max`)",
            _ => "it works with",
        };
        let points = fact
            .value
            .field("at")
            .map(super::eval::points_of)
            .unwrap_or_default();
        let bounds = fact
            .value
            .field("bounds")
            .and_then(Value::elements)
            .unwrap_or_default();
        for point in points {
            let Some((path, _)) = fragment.point(point) else {
                continue;
            };
            out.extend(bounds.iter().map(|(field, _)| match field {
                Key::Name(field) => format!("the {field} of `{path}` {what}"),
                field => format!("the {field} of `{path}` {what}"),
            }));
        }
    }
    Stated {
        facts: out,
        results: results(&design),
    }
}

fn results(design: &Design) -> BTreeMap<String, [bool; 2]> {
    let cells = design.instances.first().map_or(&[][..], |i| &i.fragment.cells);
    let outs = (0u32..).zip(cells).filter(|(_, cell)| cell.role == CellRole::Out);
    outs.map(|(i, cell)| {
        let hull = design.field(0, CellRef::Own(i)).hull();
        // No less than nothing says nothing.
        let least = hull.lower().is_some_and(|least| least != Bound::ZERO);
        (format!("`{}`", cell.path), [least, hull.upper().is_some()])
    })
    .collect()
}
/// An instance whose part can be bought from somebody else.
#[derive(Clone, Debug)]
pub struct Place {
    pub at: Path,
    pub substitutes: Vec<Substitute>,
}

/// The instances of a design that a substitute may take the place of, in the order of the design. None is in a `sealed`
/// block, and all of them have the number their component states: an argument that says another one means that.
pub fn of_design(w: &World<'_>, design: &Design) -> Vec<Place> {
    let claimed: BTreeSet<DefId> = w.program.def_ids().filter_map(|def| stands_for(w, def)).collect();
    if claimed.is_empty() {
        return Vec::new();
    }
    let mut sealed = vec![false; design.instances.len()];
    for (at, instance) in design.instances.iter().enumerate() {
        for (child, index) in instance.fragment.children.iter().zip(&instance.children) {
            sealed[*index] = sealed[at] || child.sealed;
        }
    }
    let mut known: BTreeMap<DefId, Vec<Substitute>> = BTreeMap::new();
    let mut out = Vec::new();
    for (instance, sealed) in design.instances.iter().zip(sealed) {
        let def = instance.fragment.module;
        if sealed || !claimed.contains(&def) {
            continue;
        }
        let given = instance
            .fragment
            .members
            .iter()
            .find(|(name, _)| &**name == "part");
        if given.map(|(_, value)| value.plain()) != parameter(w, def, "part").as_ref().map(Value::plain) {
            continue;
        }
        let substitutes = known.entry(def).or_insert_with(|| substitutes(w, def));
        if !substitutes.is_empty() {
            out.push(Place {
                at: instance.path.clone(),
                substitutes: substitutes.clone(),
            });
        }
    }
    out
}
