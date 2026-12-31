//! Proposes where a schema's features belong, from their names, units, allowed values and the company they keep. Only
//! what is certain becomes a rule; the rest goes to review with the reason. No model is asked.

use crate::Error;
use crate::axes::{Basis, Position};
use crate::mapping::{FeatureRule, Mapping, Relation, Units, compatible};
use crate::name::{Parsed, split, tokens};
use crate::schema::{Form, Schema, Slot};
use crate::traits::{Library, Param};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use zs_model::Unit;
use zs_schema::Kind;

/// Words that narrow what a feature says without giving it another subject. Any other word left over names another
/// subject: the width of an opening is not the width of the part.
const QUALIFIERS: [&str; 6] = ["ac", "dc", "during", "operating", "metric", "similar"];

#[derive(Clone, Debug)]
pub struct Proposal {
    pub feature: String,
    pub name: String,
    pub unit: Option<String>,
    pub to: String,
    pub relation: Relation,
    /// The piece of the part the name speaks of.
    pub on: Option<String>,
    pub parsed: Parsed,
    pub classes: BTreeSet<String>,
    /// Empty when it may become a rule.
    pub doubts: BTreeSet<String>,
    pub why: String,
}

struct Phrase<'a> {
    param: String,
    def: &'a Param,
    words: BTreeSet<String>,
}

struct Hit<'a> {
    param: &'a str,
    def: &'a Param,
    score: f64,
    relation: Relation,
    /// Words of the feature the parameter has no place for.
    left: Vec<String>,
}

const CONTEXT: f64 = 0.3;

pub fn propose(
    lib: &Library,
    pieces: &[Vec<String>],
    schema: &Schema,
    known: &Mapping,
    units: &Units,
    classes: &BTreeSet<String>,
) -> Vec<Proposal> {
    let phrases: Vec<Phrase> = lib
        .iter()
        .flat_map(|(name, t)| {
            t.params.iter().flat_map(move |(p, def)| {
                def.words.iter().map(move |w| Phrase {
                    param: format!("{name}.{p}"),
                    def,
                    words: split(w).stem.into_iter().collect(),
                })
            })
        })
        .collect();
    let mut parsed: BTreeMap<&str, Parsed> = BTreeMap::new();
    // Certain and doubtful uses of one feature are kept apart, so that one odd class does not spoil the others.
    type Key = (String, Option<String>, String, Relation, Option<String>, bool);
    let mut found: BTreeMap<Key, Proposal> = BTreeMap::new();

    for (id, class) in schema.classes.iter().filter(|(id, _)| classes.contains(*id)) {
        for slot in &class.slots {
            parsed
                .entry(&slot.feature)
                .or_insert_with(|| split(schema.feature(&slot.feature)));
        }
        // The company a feature keeps: the traits of the class, and those a neighbour names beyond doubt. A feature
        // does not vouch for itself.
        let of_class: BTreeSet<&str> = known.traits(lib, schema, id);
        let mut votes: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for slot in &class.slots {
            let hits = hits(
                &phrases,
                &parsed[slot.feature.as_str()],
                slot,
                units,
                &BTreeSet::new(),
            );
            if let [one] = hits.as_slice()
                && one.relation == Relation::Exact
                && let Some((t, _)) = one.param.split_once('.')
            {
                for t in lib.line(t) {
                    votes.entry(t).or_default().insert(&slot.feature);
                }
            }
        }
        for slot in &class.slots {
            // What a person said stands.
            if known.feature(id, &slot.feature).is_some() {
                continue;
            }
            let mut p = parsed[slot.feature.as_str()].clone();
            let mut context = of_class.clone();
            context.extend(
                votes
                    .iter()
                    .filter(|(_, by)| by.iter().any(|f| *f != slot.feature))
                    .map(|(t, _)| *t),
            );
            context.extend(lib.iter().filter(|(_, t)| t.common).map(|(n, _)| n.as_str()));
            let mut found_here = hits(&phrases, &p, slot, units, &context);
            let mut on = None;
            if found_here.first().is_none_or(|h| h.relation != Relation::Exact) {
                for piece in pieces {
                    let Some(rest) = without(&p.stem, piece) else {
                        continue;
                    };
                    let whole = Parsed {
                        stem: rest,
                        ..p.clone()
                    };
                    let h = hits(&phrases, &whole, slot, units, &context);
                    if h.first().is_some_and(|h| {
                        h.relation == Relation::Exact && OF_A_PIECE.contains(&owner(h.param))
                    }) {
                        found_here = h;
                        p = whole;
                        on = (!is_the_part(&class.name, piece)).then(|| piece.join(" "));
                        break;
                    }
                }
            }
            let hits = found_here;
            let p = &p;
            let Some(best) = hits.first() else { continue };
            let mut doubts = BTreeSet::new();
            if let Some(other) = hits.get(1).filter(|h| best.score - h.score < 0.05) {
                doubts.insert(format!("could be {} too", other.param));
            }
            let far: Vec<&String> = best
                .left
                .iter()
                .filter(|w| !QUALIFIERS.contains(&w.as_str()))
                .collect();
            if !far.is_empty() {
                doubts.insert(format!("the name also says {far:?}"));
            }
            // A name of two words that names the trait itself (`Head form`) needs no company.
            let there = context.contains(owner(best.param))
                || (hits.len() == 1
                    && best.relation == Relation::Exact
                    && p.stem.len() > 1
                    && names_trait(lib, owner(best.param), &p.stem));
            if !there {
                doubts.insert("nothing else in the class speaks for the trait".to_owned());
            }
            if best.relation == Relation::Broader {
                doubts.insert("the name says too little".to_owned());
            }
            if best.relation == Relation::Derived && !p.conditions.contains_key("standard") {
                doubts.insert("a yes for which word?".to_owned());
            }
            if let Some(like) = &best.def.like
                && !slot.values.is_empty()
                && let Ok(like) = Regex::new(like)
            {
                let fit = slot
                    .values
                    .iter()
                    .filter(|v| schema.values.get(*v).is_some_and(|t| like.is_match(t)))
                    .count();
                if fit * 2 < slot.values.len() {
                    doubts.insert(format!(
                        "{fit} of {} allowed values look like it",
                        slot.values.len()
                    ));
                }
            }
            let relation = relation(best, p, slot, units);
            let key = (
                slot.feature.clone(),
                slot.unit.clone(),
                best.param.to_owned(),
                relation,
                on.clone(),
                doubts.is_empty(),
            );
            let entry = found.entry(key).or_insert_with(|| Proposal {
                feature: slot.feature.clone(),
                name: schema.feature(&slot.feature).to_owned(),
                unit: slot.unit.clone(),
                to: best.param.to_owned(),
                relation,
                on,
                parsed: p.clone(),
                classes: BTreeSet::new(),
                doubts: BTreeSet::new(),
                why: format!("name and unit ({:.2})", best.score),
            });
            entry.classes.insert(id.clone());
            entry.doubts.extend(doubts);
        }
    }
    found.into_values().collect()
}

fn names_trait(lib: &Library, name: &str, stem: &[String]) -> bool {
    let title = lib.get(name).map_or("", |t| t.title.as_str());
    let own = tokens(&format!("{} {title}", name.replace('_', " ")));
    stem.iter().any(|w| own.contains(w))
}

/// In the class of cables the cable is no piece: the last word before a comma, a bracket or `for` says what it is.
fn is_the_part(class: &str, piece: &[String]) -> bool {
    let head = class.split([',', '(']).next().unwrap_or(class);
    let head = head.split(" for ").next().unwrap_or(head);
    tokens(head).last() == piece.last()
}
/// Traits a piece of a part has like the whole.
const OF_A_PIECE: [&str; 3] = ["material", "outline", "ingress_protection"];

fn owner(param: &str) -> &str {
    param.split_once('.').map_or(param, |(t, _)| t)
}

/// The words without those of a piece, if it is named and something is left. The piece has to stand in one place:
/// `Outer diameter of ring` does not speak of an outer ring.
fn without(stem: &[String], piece: &[String]) -> Option<Vec<String>> {
    let at = stem.windows(piece.len()).rposition(|w| w == piece)?;
    let rest = [&stem[..at], &stem[at + piece.len()..]].concat();
    (!rest.is_empty()).then_some(rest)
}
/// The pieces of `pieces.toml` as words, the longest first.
pub fn pieces() -> Result<Vec<Vec<String>>, Error> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct File {
        pieces: Vec<String>,
    }
    let f: File = crate::read_toml(&crate::data_dir().join("pieces.toml"))?;
    let mut out: Vec<Vec<String>> = f.pieces.iter().map(|p| tokens(p)).collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.len()));
    Ok(out)
}
fn unit_of(slot: &Slot, units: &Units) -> Option<Option<Unit>> {
    slot.unit.as_ref().map(|u| units.get(u).map(|d| d.unit))
}

/// Parameters whose words cover the name or are covered by it, best first, each once.
fn hits<'a>(
    phrases: &'a [Phrase<'a>],
    p: &Parsed,
    slot: &Slot,
    units: &Units,
    context: &BTreeSet<&str>,
) -> Vec<Hit<'a>> {
    let stem: BTreeSet<String> = p.stem.iter().cloned().collect();
    if stem.is_empty() {
        return Vec::new();
    }
    let unit = unit_of(slot, units);
    let mut best: BTreeMap<&str, Hit> = BTreeMap::new();
    for ph in phrases {
        let kind = ph.def.kind();
        let says = slot.form == Form::Flag && kind == Kind::Word;
        if !says && !compatible(slot.form, unit, kind) {
            continue;
        }
        let (score, relation) = if ph.words == stem {
            (1.0, if says { Relation::Derived } else { Relation::Exact })
        } else if says {
            continue;
        } else if ph.words.is_subset(&stem) {
            (ph.words.len() as f64 / stem.len() as f64, Relation::Narrower)
        } else if stem.is_subset(&ph.words) {
            (0.9 * stem.len() as f64 / ph.words.len() as f64, Relation::Broader)
        } else {
            continue;
        };
        let there = ph.param.split_once('.').is_some_and(|(t, _)| context.contains(t));
        let score = score + if there { CONTEXT } else { 0.0 };
        if score < 0.6 || best.get(ph.param.as_str()).is_some_and(|h| h.score >= score) {
            continue;
        }
        best.insert(
            &ph.param,
            Hit {
                param: &ph.param,
                def: ph.def,
                score,
                relation,
                left: stem.difference(&ph.words).cloned().collect(),
            },
        );
    }
    let mut out: Vec<Hit> = best.into_values().collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.param.cmp(b.param)));
    out
}

/// Quantities a maker states several times with different promises. For them a name without a basis says less than
/// it seems to; the width of a housing has only one.
fn needs_basis(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Number(
            Unit::Volt
                | Unit::Ampere
                | Unit::Watt
                | Unit::Celsius
                | Unit::Hertz
                | Unit::Pascal
                | Unit::Newton
        )
    )
}

fn relation(hit: &Hit, p: &Parsed, slot: &Slot, units: &Units) -> Relation {
    let conditions = p.conditions.keys().any(|k| *k != "standard");
    match hit.relation {
        Relation::Exact if conditions => Relation::Narrower,
        Relation::Exact
            if matches!(slot.form, Form::Number | Form::Range)
                && p.basis.is_none()
                && unit_of(slot, units)
                    .flatten()
                    .is_some_and(|u| needs_basis(Kind::Number(u))) =>
        {
            Relation::Broader
        }
        r => r,
    }
}

impl Proposal {
    /// The rule, for all classes or only for these.
    pub fn rule(&self, everywhere: bool) -> FeatureRule {
        let when = self
            .parsed
            .conditions
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .chain(
                self.parsed
                    .stem
                    .iter()
                    .filter(|w| matches!(w.as_str(), "ac" | "dc"))
                    .map(|w| ("supply".to_owned(), w.to_uppercase())),
            )
            .collect();
        FeatureRule {
            feature: self.feature.clone(),
            class: if everywhere {
                Vec::new()
            } else {
                self.classes.iter().cloned().collect()
            },
            with: None,
            to: Some(self.to.clone()),
            relation: self.relation,
            on: self.on.clone(),
            basis: self.parsed.basis,
            position: self.parsed.position,
            when,
            formula: (self.relation == Relation::Derived)
                .then(|| self.parsed.conditions.get("standard"))
                .flatten()
                .map(|s| format!("says {s}")),
            values: BTreeMap::new(),
            why: format!("proposed: {}, {}", self.name, self.why),
        }
    }
}

/// The certain proposals as rules. A feature that leads to one parameter in most classes gets one rule for all, and
/// one more for the classes where it means something else.
pub fn rules(proposals: &[Proposal]) -> Vec<FeatureRule> {
    let mut by_feature: BTreeMap<&str, Vec<&Proposal>> = BTreeMap::new();
    for p in proposals.iter().filter(|p| p.doubts.is_empty()) {
        by_feature.entry(&p.feature).or_default().push(p);
    }
    let mut out = Vec::new();
    for mut ps in by_feature.into_values() {
        ps.sort_by_key(|p| std::cmp::Reverse(p.classes.len()));
        // A feature some class leaves in doubt is not given a rule for all.
        let only = ps.len() == 1
            && !proposals
                .iter()
                .any(|o| o.feature == ps[0].feature && !o.doubts.is_empty());
        out.extend(ps.iter().map(|p| p.rule(only)));
    }
    out
}

/// How many different features a schema has once names are compared without their axes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Distinct {
    pub features: usize,
    /// Same words, same form and dimension.
    pub names: usize,
    /// Without position and basis.
    pub split: usize,
    /// Without conditions, standards and symbols too.
    pub bare: usize,
}

pub fn distinct(schema: &Schema, units: &Units, classes: &BTreeSet<String>, numeric: bool) -> Distinct {
    let mut sets: [BTreeSet<(String, String)>; 4] = Default::default();
    for slot in schema
        .classes
        .iter()
        .filter(|(id, _)| classes.contains(*id))
        .flat_map(|(_, c)| &c.slots)
        .filter(|s| !numeric || matches!(s.form, Form::Number | Form::Range))
    {
        let name = schema.feature(&slot.feature);
        // A number and a range of one quantity are one quantity; a word and a yes are not.
        let form = match (slot.form, &slot.unit) {
            (Form::Number | Form::Range, Some(u)) => units
                .get(u)
                .map_or_else(|| u.clone(), |d| format!("{:?}", d.unit)),
            (Form::Number | Form::Range, None) => "number".to_owned(),
            (f, _) => format!("{f:?}"),
        };
        sets[0].insert((slot.feature.clone(), String::new()));
        sets[1].insert((tokens(name).join(" "), form.clone()));
        sets[2].insert((crate::name::split_axes(name).stem.join(" "), form.clone()));
        sets[3].insert((split(name).stem.join(" "), form));
    }
    Distinct {
        features: sets[0].len(),
        names: sets[1].len(),
        split: sets[2].len(),
        bare: sets[3].len(),
    }
}

/// The position a feature takes from a statement when its name does not say.
pub fn default_position(basis: Option<Basis>) -> [Position; 3] {
    match basis {
        Some(Basis::Typical) => [Position::Typ, Position::Nominal, Position::Unspecified],
        _ => [Position::Nominal, Position::Typ, Position::Unspecified],
    }
}
