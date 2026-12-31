//! Traits as data (`data/taxonomy/traits`): reusable blocks with parameters and roles, each on a level of the part.
//! A new kind of part is a new combination of them, so nothing here may name one.

use crate::Error;
use crate::axes::Basis;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use zs_schema::{Kind, Quantity, quantity};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Part,
    /// One ordering number.
    Variant,
    /// One function of several alike or different ones: a regulator, a coil, a contact set.
    Unit,
    /// Terminals that share limits.
    Group,
    Terminal,
    /// A feature of the body: a thread, a hole, a head.
    Feature,
}

/// What a role is bound to.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub level: Option<Level>,
    #[serde(default)]
    pub min: u32,
    pub max: Option<u32>,
    /// Electrical types a bound terminal should have, if it states one.
    #[serde(default)]
    pub types: Vec<String>,
    /// Electrical types it cannot have.
    #[serde(default)]
    pub not: Vec<String>,
    /// The trait a bound node must carry.
    #[serde(rename = "trait")]
    pub carries: Option<String>,
    /// The role of a more general trait this one gives a name to: the anode is end `end_a`.
    pub is: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub quantity: String,
    /// Name of the quantity with its use, in zs-schema and in the labels.
    pub property: Option<String>,
    /// What an extraction asks: `<basis>:<positions>`.
    #[serde(default)]
    pub ask: Vec<String>,
    /// The subject, if it is a role or a relation between two.
    pub from: Option<String>,
    pub to: Option<String>,
    /// Parameters without whose value two statements cannot be compared.
    #[serde(default)]
    pub conditions: Vec<String>,
    /// The name zs-schema gives this parameter when it is the condition of another.
    pub condition: Option<String>,
    /// Stated on the part or a group, it holds for each terminal below unless the terminal says otherwise.
    #[serde(default)]
    pub inherits: bool,
    /// How sources call it, for proposing mappings.
    #[serde(default)]
    pub words: Vec<String>,
    /// Pattern most allowed values of a source's list must have for the feature to be this parameter.
    pub like: Option<String>,
}

impl Param {
    pub fn kind(&self) -> Kind {
        self.def().kind
    }

    fn def(&self) -> &'static Quantity {
        quantity(&self.quantity).expect("checked when loaded")
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trait {
    pub title: String,
    pub level: Vec<Level>,
    /// Any part can have it, so a name alone is enough to propose it for a feature.
    #[serde(default)]
    pub common: bool,
    #[serde(default)]
    pub is_a: Vec<String>,
    /// Traits that cannot sit on the same node.
    #[serde(default)]
    pub excludes: Vec<String>,
    #[serde(default)]
    pub roles: BTreeMap<String, Role>,
    #[serde(default)]
    pub params: BTreeMap<String, Param>,
}

/// One question about one parameter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Ask {
    /// `<trait>.<parameter>`, by the trait that defines it.
    pub param: String,
    pub basis: Basis,
    pub positions: Vec<String>,
}

const POSITIONS: [&str; 7] = ["min", "typ", "max", "nominal", "tolerance", "span", "words"];

fn parse_ask(param: &str, ask: &str) -> Option<Ask> {
    let (basis, positions) = ask.split_once(':')?;
    let positions: Vec<String> = positions.split(',').map(str::to_owned).collect();
    positions
        .iter()
        .all(|p| POSITIONS.contains(&p.as_str()))
        .then_some(Ask {
            param: param.to_owned(),
            basis: Basis::parse(basis)?,
            positions,
        })
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    traits: BTreeMap<String, Trait>,
}

impl Library {
    /// Every `*.toml` of a directory.
    pub fn load(dir: &Path) -> Result<Library, Error> {
        let mut traits = BTreeMap::new();
        for path in crate::files(dir, "toml")? {
            let more: BTreeMap<String, Trait> = crate::read_toml(&path)?;
            for (name, t) in more {
                if traits.insert(name.clone(), t).is_some() {
                    return Err(Error::Data(format!("trait {name} is defined twice")));
                }
            }
        }
        Library::new(traits)
    }

    pub fn new(traits: BTreeMap<String, Trait>) -> Result<Library, Error> {
        let lib = Library { traits };
        let wrong = lib.wrong();
        if wrong.is_empty() {
            Ok(lib)
        } else {
            Err(Error::Data(wrong.join("\n")))
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Trait)> {
        self.traits.iter()
    }

    pub fn len(&self) -> usize {
        self.traits.len()
    }

    pub fn is_empty(&self) -> bool {
        self.traits.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<&Trait> {
        self.traits.get(name)
    }

    /// The trait and everything it is a kind of, the most special first.
    pub fn line<'a>(&'a self, name: &'a str) -> Vec<&'a str> {
        let mut out: Vec<&str> = Vec::new();
        let mut next = vec![name];
        while !next.is_empty() {
            let mut above = Vec::new();
            for n in next {
                if !out.contains(&n) {
                    out.push(n);
                    if let Some(t) = self.get(n) {
                        above.extend(t.is_a.iter().map(String::as_str));
                    }
                }
            }
            next = above;
        }
        out
    }

    pub fn is_a(&self, name: &str, general: &str) -> bool {
        self.line(name).contains(&general)
    }

    /// The roles of a trait with those of the traits it specialises. A role that names an older one (`is`) stands
    /// in its place.
    pub fn roles<'a>(&'a self, name: &'a str) -> BTreeMap<&'a str, &'a Role> {
        let mut out: BTreeMap<&str, &Role> = BTreeMap::new();
        let mut renamed: BTreeSet<&str> = BTreeSet::new();
        for n in self.line(name) {
            let Some(t) = self.get(n) else { continue };
            for (r, role) in &t.roles {
                if !renamed.contains(r.as_str()) {
                    out.entry(r).or_insert(role);
                }
            }
            renamed.extend(t.roles.values().filter_map(|r| r.is.as_deref()));
        }
        out
    }

    /// The names under which a role of a general trait is bound in a special one: `end_a` of a diode is its `anode`.
    pub fn role_names<'a>(&'a self, name: &'a str, role: &'a str) -> Vec<&'a str> {
        let mut names = vec![role];
        for n in self.line(name) {
            if let Some(t) = self.get(n) {
                for (r, def) in &t.roles {
                    if def.is.as_deref() == Some(role) {
                        names.push(r);
                    }
                }
            }
        }
        names
    }

    /// Resolves `linear_regulator.output_current` to the trait that defines it: `regulator.output_current`.
    pub fn resolve(&self, path: &str) -> Option<(String, &Param)> {
        let (name, param) = path.split_once('.')?;
        self.line(name).into_iter().find_map(|n| {
            let p = self.get(n)?.params.get(param)?;
            Some((format!("{n}.{param}"), p))
        })
    }

    /// The condition of a parameter: another parameter of the same trait, a path, or a quantity (`frequency`).
    pub fn condition(&self, of: &str, name: &str) -> Option<String> {
        if name.contains('.') {
            return self.resolve(name).map(|(p, _)| p);
        }
        let (owner, _) = of.split_once('.')?;
        self.resolve(&format!("{owner}.{name}"))
            .map(|(p, _)| p)
            .or_else(|| quantity(name).map(|q| q.id.to_owned()))
    }

    /// Every parameter a trait has, by the trait that defines it.
    pub fn params<'a>(&'a self, name: &'a str) -> Vec<(String, &'a Param)> {
        self.line(name)
            .into_iter()
            .filter_map(|n| Some((n, self.get(n)?)))
            .flat_map(|(n, t)| t.params.iter().map(move |(p, d)| (format!("{n}.{p}"), d)))
            .collect()
    }

    pub fn asks(&self, name: &str) -> Vec<Ask> {
        self.params(name)
            .iter()
            .flat_map(|(path, p)| p.ask.iter().filter_map(|a| parse_ask(path, a)))
            .collect()
    }

    fn wrong(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (name, t) in &self.traits {
            for other in t.is_a.iter().chain(&t.excludes) {
                if !self.traits.contains_key(other) {
                    out.push(format!("{name}: no trait {other}"));
                }
            }
            if self
                .line(name)
                .iter()
                .skip(1)
                .any(|n| self.line(n).contains(&name.as_str()))
            {
                out.push(format!("{name}: is a kind of itself"));
            }
            let roles = self.roles(name);
            for (r, role) in &t.roles {
                if role.max.is_some_and(|m| m < role.min) {
                    out.push(format!("{name}.{r}: max below min"));
                }
                if let Some(c) = &role.carries
                    && !self.traits.contains_key(c)
                {
                    out.push(format!("{name}.{r}: no trait {c}"));
                }
                if let Some(is) = &role.is
                    && !self
                        .line(name)
                        .iter()
                        .skip(1)
                        .any(|n| self.traits[*n].roles.contains_key(is))
                {
                    out.push(format!("{name}.{r}: no role {is} above"));
                }
            }
            for (p, param) in &t.params {
                let path = format!("{name}.{p}");
                let Some(q) = quantity(&param.quantity) else {
                    out.push(format!("{path}: no quantity {}", param.quantity));
                    continue;
                };
                for role in param.from.iter().chain(&param.to) {
                    if !roles.contains_key(role.as_str()) {
                        out.push(format!("{path}: no role {role}"));
                    }
                }
                for c in &param.conditions {
                    // `passband` is a condition by the name of a parameter; a bare quantity is one too.
                    if self.condition(&path, c).is_none() {
                        out.push(format!("{path}: no condition {c}"));
                    }
                }
                for a in &param.ask {
                    match parse_ask(&path, a) {
                        None => out.push(format!("{path}: cannot read `{a}`")),
                        Some(a) => {
                            let words = a.positions.iter().any(|p| p == "words");
                            let wordy = matches!(q.kind, Kind::Word | Kind::Designation | Kind::Flag);
                            if words != wordy {
                                out.push(format!("{path}: asks {:?} of a {:?}", a.positions, q.kind));
                            }
                        }
                    }
                }
                // Two definitions under one name in one line would make a path ambiguous.
                for above in self.line(name).iter().skip(1) {
                    if self.traits.get(*above).is_some_and(|t| t.params.contains_key(p)) {
                        out.push(format!("{path}: hides {above}.{p}"));
                    }
                }
                // What a unit check of the registry would find later: a property of the same name in another unit.
                if let (Some(stem), Kind::Number(unit)) = (&param.property, q.kind) {
                    for d in zs_schema::REGISTRY.iter().filter(|d| d.quantity == stem.as_str()) {
                        if d.unit.is_some_and(|u| u != unit) {
                            out.push(format!("{path}: {} is in {:?}, not {unit:?}", d.id, d.unit));
                        }
                    }
                }
            }
        }
        out
    }
}
