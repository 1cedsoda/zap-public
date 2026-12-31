//! What we think a schema means: classes as combinations of traits, features as parameters. Lies beside the schema
//! and never changes it. The relation is part of the statement: a wrong `exact` is the expensive error, because it
//! puts two different values under one name.

use crate::Error;
use crate::axes::{Basis, Position};
use crate::schema::{Class, Form, Schema, Slot};
use crate::traits::Library;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use zs_model::Unit;
use zs_schema::Kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    /// The same quantity on the same subject; basis and position are known or cannot differ.
    Exact,
    /// The feature says less than the parameter: only for direct current, only for the housing.
    Narrower,
    /// The feature covers more than the parameter, or does not say who promises the value.
    Broader,
    /// Another form of the same fact; a [`Formula`] goes from ours to theirs.
    Derived,
    Unmapped,
}

/// How a feature follows from the description of a part.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Formula {
    /// How many nodes carry a trait, with these roles bound and those not.
    Count {
        of: String,
        bound: Vec<String>,
        free: Vec<String>,
    },
    /// Yes if the parameter says this word.
    Says(String),
}

impl Formula {
    /// `count contact +normally_open -normally_closed`, `says left`.
    pub fn parse(text: &str) -> Option<Formula> {
        let mut words = text.split_whitespace();
        match words.next()? {
            "count" => {
                let of = words.next()?.to_owned();
                let (mut bound, mut free) = (Vec::new(), Vec::new());
                for w in words {
                    if let Some(r) = w.strip_prefix('+') {
                        bound.push(r.to_owned());
                    } else {
                        free.push(w.strip_prefix('-')?.to_owned());
                    }
                }
                Some(Formula::Count { of, bound, free })
            }
            "says" => Some(Formula::Says(words.collect::<Vec<_>>().join(" "))),
            _ => None,
        }
    }
}

/// A class is a name for a combination of traits. `a|b` needs one of the two; `contact*` may be there several times,
/// which is how it reads and not a rule, since a part can always have more.
#[derive(Clone, Debug, PartialEq)]
pub struct Combination {
    pub needs: Vec<Vec<String>>,
    pub may: Vec<String>,
    pub relation: Relation,
}

impl Combination {
    pub fn all(&self) -> impl Iterator<Item = &String> {
        self.needs.iter().flatten().chain(&self.may)
    }

    /// Whether a part with these traits (specialisations included) can be called by the class.
    pub fn holds(&self, traits: &[&str]) -> bool {
        self.needs
            .iter()
            .all(|any| any.iter().any(|t| traits.contains(&t.as_str())))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassRule {
    #[serde(default)]
    id: Vec<String>,
    #[serde(default)]
    group: Vec<String>,
    /// Regular expression on the name.
    name: Option<String>,
    #[serde(default)]
    needs: Vec<String>,
    #[serde(default)]
    may: Vec<String>,
    relation: Option<Relation>,
}

/// One statement about a feature. Without `class` it holds wherever the feature is used.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureRule {
    pub feature: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub class: Vec<String>,
    /// Only in classes that cannot do without this trait: the rated current of a relay is that of its contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    pub to: Option<String>,
    pub relation: Relation,
    /// The piece of the part it is about: `Material inlay` is the material of the inlay.
    pub on: Option<String>,
    pub basis: Option<Basis>,
    pub position: Option<Position>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub when: BTreeMap<String, String>,
    pub formula: Option<String>,
    /// Their value id to our word, where the texts differ.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    /// Who says so and why.
    pub why: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    schema: String,
    version: String,
    #[serde(default)]
    class: Vec<ClassRule>,
    #[serde(default)]
    feature: Vec<FeatureRule>,
}

pub struct Mapping {
    pub schema: String,
    pub version: String,
    classes: BTreeMap<String, Combination>,
    pub features: Vec<FeatureRule>,
}

impl Mapping {
    /// Reads a mapping for exactly this version of a schema.
    pub fn load(lib: &Library, schema: &Schema, path: &Path) -> Result<Mapping, Error> {
        let f: File = crate::read_toml(path)?;
        if (f.schema.as_str(), f.version.as_str()) != (schema.id.as_str(), schema.version.as_str()) {
            return Err(Error::Data(format!(
                "{} is for {} {}, not {} {}",
                path.display(),
                f.schema,
                f.version,
                schema.id,
                schema.version
            )));
        }
        let mut wrong = Vec::new();
        let mut classes = BTreeMap::new();
        for rule in &f.class {
            let name = rule
                .name
                .as_deref()
                .map(|n| Regex::new(&format!("(?i){n}")))
                .transpose()
                .map_err(|e| Error::Data(format!("{}: {e}", path.display())))?;
            let combination = Combination {
                needs: rule
                    .needs
                    .iter()
                    .map(|n| n.split('|').map(|t| t.trim_end_matches('*').to_owned()).collect())
                    .collect(),
                may: rule.may.clone(),
                relation: rule.relation.unwrap_or(Relation::Exact),
            };
            for t in combination.all().filter(|t| lib.get(t).is_none()) {
                wrong.push(format!("class rule {:?}{:?}: no trait {t}", rule.id, rule.name));
            }
            let hits = schema.classes.iter().filter(|(id, c)| {
                if !rule.id.is_empty() {
                    return rule.id.contains(id);
                }
                (rule.group.is_empty() || rule.group.contains(&c.group))
                    && name.as_ref().is_none_or(|n| n.is_match(&c.name))
                    && (!rule.group.is_empty() || name.is_some())
            });
            // The first rule that names a class wins, so exceptions stand before the general ones.
            for (id, _) in hits {
                classes.entry(id.clone()).or_insert_with(|| combination.clone());
            }
        }
        for r in &f.feature {
            if let Some(why) = r.wrong(lib) {
                wrong.push(format!("{}: {why}", r.feature));
            }
        }
        if !wrong.is_empty() {
            return Err(Error::Data(format!("{}:\n{}", path.display(), wrong.join("\n"))));
        }
        Ok(Mapping {
            schema: f.schema,
            version: f.version,
            classes,
            features: f.feature,
        })
    }

    /// Adds the rules of another file for the same schema behind these, so these win.
    pub fn extend(&mut self, more: Mapping) {
        for (id, c) in more.classes {
            self.classes.entry(id).or_insert(c);
        }
        self.features.extend(more.features);
    }
    pub fn class(&self, id: &str) -> Option<&Combination> {
        self.classes.get(id)
    }

    pub fn classes(&self) -> impl Iterator<Item = (&String, &Combination)> {
        self.classes.iter()
    }

    /// The rule for a feature in a class: one that names the class, then one for a trait of it, then one for all.
    pub fn feature(&self, class: &str, feature: &str) -> Option<&FeatureRule> {
        let needs = |t: &String| {
            self.classes
                .get(class)
                .is_some_and(|c| c.needs.iter().flatten().any(|n| n == t))
        };
        let rank = |r: &FeatureRule| match (&r.with, r.class.is_empty()) {
            (_, false) => r.class.iter().any(|c| c == class).then_some(0),
            (Some(t), true) => needs(t).then_some(1),
            (None, true) => Some(2),
        };
        self.features
            .iter()
            .filter(|r| r.feature == feature)
            .filter_map(|r| Some((rank(r)?, r)))
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, r)| r)
    }

    /// The rule for a slot of a class. A rule made for ampere-hours does not hold where the feature is in watt-hours.
    pub fn slot(&self, lib: &Library, units: &Units, class: &str, slot: &Slot) -> Option<&FeatureRule> {
        self.feature(class, &slot.feature).filter(|r| {
            let Some((_, p)) = r.to.as_deref().and_then(|t| lib.resolve(t)) else {
                return true;
            };
            let unit = slot.unit.as_ref().map(|u| units.get(u).map(|d| d.unit));
            r.relation == Relation::Derived || compatible(slot.form, unit, p.kind())
        })
    }

    /// The traits a class has: those of its rule, and those its features lead to.
    pub fn traits<'a>(&'a self, lib: &'a Library, schema: &'a Schema, class: &'a str) -> BTreeSet<&'a str> {
        let mut out: BTreeSet<&str> = BTreeSet::new();
        if let Some(c) = self.classes.get(class) {
            out.extend(c.all().flat_map(|t| lib.line(t)));
        }
        let slots: &[_] = schema.classes.get(class).map_or(&[], |c: &Class| &c.slots);
        for s in slots {
            if let Some(t) = self
                .feature(class, &s.feature)
                .and_then(|r| r.to.as_deref())
                .and_then(|t| t.split_once('.'))
            {
                out.insert(t.0);
            }
        }
        out
    }

    /// The classes a part with these traits can be called by. Of two whose traits both hold the one that needs more
    /// stands first.
    pub fn fitting(&self, traits: &[&str]) -> Vec<&str> {
        let mut out: Vec<(&str, usize)> = self
            .classes
            .iter()
            .filter(|(_, c)| !c.needs.is_empty() && c.holds(traits))
            .map(|(id, c)| (id.as_str(), c.needs.len()))
            .collect();
        out.sort_by_key(|(id, n)| (std::cmp::Reverse(*n), *id));
        out.into_iter().map(|(id, _)| id).collect()
    }
}

impl FeatureRule {
    pub fn formula(&self) -> Option<Formula> {
        self.formula.as_deref().and_then(Formula::parse)
    }

    fn wrong(&self, lib: &Library) -> Option<String> {
        if let Some(t) = self.with.as_ref().filter(|t| lib.get(t).is_none()) {
            return Some(format!("no trait {t}"));
        }
        if self.relation == Relation::Unmapped {
            return self
                .to
                .is_some()
                .then(|| "unmapped, but leads somewhere".to_owned());
        }
        match self.formula() {
            Some(Formula::Count { of, bound, free }) => {
                let Some(_) = lib.get(&of) else {
                    return Some(format!("no trait {of}"));
                };
                let roles = lib.roles(&of);
                if let Some(r) = bound
                    .iter()
                    .chain(&free)
                    .find(|r| !roles.contains_key(r.as_str()))
                {
                    return Some(format!("{of} has no role {r}"));
                }
            }
            Some(Formula::Says(_)) => {}
            None if self.formula.is_some() => return Some("cannot read the formula".into()),
            None if self.relation == Relation::Derived => {
                return Some("derived without a formula".into());
            }
            None => {}
        }
        match self.to.as_deref() {
            None if matches!(self.formula(), Some(Formula::Count { .. })) => None,
            None => Some("leads nowhere".into()),
            Some(t) => lib.resolve(t).is_none().then(|| format!("no parameter {t}")),
        }
    }
}

/// A unit as a schema writes it: which of ours, and the factor to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitDef {
    pub unit: Unit,
    pub times: f64,
}

pub struct Units(BTreeMap<String, UnitDef>);

impl Units {
    pub fn load() -> Result<Units, Error> {
        crate::read_toml(&crate::data_dir().join("units.toml")).map(Units)
    }

    pub fn get(&self, text: &str) -> Option<&UnitDef> {
        self.0.get(text)
    }
}

/// Whether a feature of this form and unit can carry a parameter of this kind.
pub fn compatible(form: Form, unit: Option<Option<Unit>>, kind: Kind) -> bool {
    match (form, kind) {
        // A unit nobody declared fits nothing; no unit at all is a bare number.
        (Form::Number | Form::Range, _) if unit == Some(None) => false,
        (Form::Number | Form::Range, Kind::Any) => true,
        (Form::Number | Form::Range, Kind::Number(u)) => unit.flatten().unwrap_or(Unit::One) == u,
        // `M8` is the number 8 in ETIM.
        (Form::Number, Kind::Count | Kind::Designation) => unit.is_none(),
        (Form::Range, Kind::Count) => unit.is_none(),
        (Form::Word, Kind::Word | Kind::Designation) => true,
        (Form::Flag, Kind::Flag) => true,
        _ => false,
    }
}
