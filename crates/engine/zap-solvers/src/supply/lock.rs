//! `zap.lock`: per part instance, the manufacturer part it is built with, the values and package it was
//! resolved to, its footprint, and the offer it was priced at, together with the supply snapshot the
//! choice was based on (`docs/05-parts.typ`, "From requirement to reel"; `docs/06-production.typ`,
//! stages). The source holds intent, the lock holds results.
//!
//! [`crate::supply::pinned`] makes it: an entry whose part still fits the instance is kept (a rebuild does not reshuffle
//! the BOM) unless its path is being updated; any other is chosen again by selection ([`crate::supply::select`]: the
//! whole design at once, through the `Selector` port, verified through the `Verifier` port), with its
//! verified drop-in alternates. [`check`] reports a design that no longer fits its lock.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::parts::{Candidate, Catalog, PartId, Requirement, package_key};
use serde::{Deserialize, Serialize};
use zap_base::diag::{Code, Diagnostic, Fix, Span};
use zap_base::num::Decimal;
use zap_model::field::ValueSet;
use zap_model::{Design, Moves, Path, Value};

use crate::supply::select::change::Change;
use crate::supply::select::{Assigned, Line, Ranked, Resolved, demand};

use crate::supply::error::SupplyError;
use crate::supply::layers::{OfferId, Supply};
use crate::supply::merge::UNSETTLED;
use crate::supply::snapshot::{Offer, Snapshot, decimal_text, mpn_matches};

#[cfg(test)]
mod tests;

/// The lock format version this build writes and reads.
pub const LOCK_VERSION: u32 = 1;

/// The design no longer fits the lock: an instance changed, appeared or went away, or the snapshot the
/// lock was based on changed. `zap lock` brings the lock up to date.
pub const STALE: Code = Code("lock.stale");
/// A chosen second source does not state all that the part it stands for does (warning; at the instance).
pub const UNRATED: Code = Code("lock.unrated");
/// A locked part does not satisfy its instance any more (a field, the package, the part named).
pub const VIOLATED: Code = Code("lock.violated");

/// The parameter of a part that holds its package.
const PACKAGE_PARAM: &str = "package";

/// The contents of `zap.lock`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    pub version: u32,
    /// How many boards the offers were chosen for; none in a file without parts.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub boards: u64,
    /// The sourcing profile the parts were selected with.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub profile: String,
    /// The snapshot the choices were based on; absent if there was none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supply: Option<LockSupply>,
    /// The snapshot of each supply layer the choices were based on, by layer (`shelf/lab-berlin`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub layers: BTreeMap<String, LockSupply>,
    /// The SHA-256 of every WebAssembly module the design may run, by path. Which ones may is the project's `[trust]`;
    /// this says which ones the locked design was made with.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub modules: BTreeMap<String, String>,
    /// By instance path.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, LockedPart>,
    /// By instance path, the pieces of its part that several contexts buy together, without those from shelves: what its
    /// price is for.
    #[serde(skip)]
    pub pooled: BTreeMap<String, u64>,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde calls it with a reference
fn is_zero(n: &u64) -> bool {
    *n == 0
}
/// Which snapshot a lock was resolved against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockSupply {
    /// The project-relative file (`supply/2026-12-16.json`).
    pub snapshot: String,
    pub date: String,
    /// [`Snapshot::checksum`] when the lock was written.
    pub checksum: String,
}

/// Where a locked part comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartOrigin {
    /// The instance names its part (`part: PartId`, std::parts).
    Curated,
    /// Chosen from a part family within the instance's fields.
    Family,
    /// No part could be chosen; the entry records the values and footprint only.
    Open,
}

/// One instance's entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedPart {
    /// The instance's component (`std::passive::Resistor`).
    pub def: String,
    /// `fnv1a64:<hex>` of what the choice depended on; a different value means the
    /// instance changed since it was locked. In a pin file the item says it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub inputs: String,
    pub origin: PartOrigin,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manufacturer: String,
    /// The orderable number when an offer was found, else the part's (or family's) number.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mpn: String,
    /// The family a family part was generated by (`Yageo RC`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    /// The component of a second source, whose data the instance is built with (spec section 10.5); empty for the part the
    /// source names.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub component: String,
    /// The package as written in Zap (`Chip(I0402)`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub package: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub footprint: String,
    /// Why this part, in words.
    pub reason: String,
    /// The instance's resolved fields as text, by name; of a second source its component says them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<LockedOffer>,
    /// The pieces this instance gets from layers that have some on hand, for all boards the offers were chosen for.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub shelves: BTreeMap<String, u64>,
    /// Verified drop-in alternates, best first: same footprint and pin map, every field of the instance
    /// met, and the checks hold with each one in place of the part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternates: Vec<LockedAlternate>,
    /// Checks the part breaks, when it had to be kept anyway (a locked part, or no other candidate).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breaks: Vec<String>,
}

impl LockedPart {
    /// The pieces from shelves for `boards` boards after the first `skip`: what one of several contexts gets that are
    /// ordered together.
    pub fn shelves_of(&self, skip: u64, boards: u64) -> BTreeMap<String, u64> {
        let (mut skip, mut open) = (skip, boards);
        let mut out = BTreeMap::new();
        for (layer, &pieces) in &self.shelves {
            let passed = pieces.min(skip);
            skip -= passed;
            let own = (pieces - passed).min(open);
            open -= own;
            if own > 0 {
                out.insert(layer.clone(), own);
            }
        }
        out
    }

    /// The locked manufacturer part, if one was chosen.
    pub fn part(&self) -> Option<PartId> {
        if self.mpn.is_empty() {
            return None;
        }
        Some(PartId {
            manufacturer: self.manufacturer.clone(),
            mpn: self.mpn.clone(),
            datasheet: String::new(),
            source: crate::parts::Source::Unverified,
        })
    }
}

/// A verified drop-in alternate of a locked part.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedAlternate {
    pub manufacturer: String,
    pub mpn: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub component: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<LockedOffer>,
}

/// The offer a part was priced at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockedOffer {
    /// The supply layer that has it; empty in a build without layers.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layer: String,
    pub distributor: String,
    pub sku: String,
    pub currency: String,
    /// At the lock's board count.
    #[serde(with = "decimal_text")]
    pub unit_price: Decimal,
}

impl Lock {
    pub fn new(boards: u64) -> Lock {
        Lock {
            version: LOCK_VERSION,
            boards,
            profile: String::new(),
            supply: None,
            layers: BTreeMap::new(),
            modules: BTreeMap::new(),
            parts: BTreeMap::new(),
            pooled: BTreeMap::new(),
        }
    }

    /// The lock with its keys followed through `moves`: an entry recorded under an
    /// old path counts for the path the object has now. An entry already under the current path wins.
    pub fn moved(&self, moves: &Moves) -> Lock {
        if moves.is_empty() {
            return self.clone();
        }
        let mut out = self.clone();
        out.parts = follow_keys(&self.parts, moves);
        out
    }

    /// Every path the lock names, as recorded.
    pub fn paths(&self) -> Vec<Path> {
        self.parts.keys().filter_map(|k| Path::parse(k)).collect()
    }
    /// The TOML text of `zap.lock`, with a header comment.
    pub fn to_toml(&self) -> Result<String, SupplyError> {
        let body = toml::to_string(self).map_err(|e| SupplyError::lock_write(e))?;
        Ok(format!(
            "# zap.lock: the parts this design is built with. Written by `zap lock`; commit it.\n{body}"
        ))
    }

    pub fn from_toml(text: &str) -> Result<Lock, SupplyError> {
        let lock: Lock = toml::from_str(text).map_err(|e| SupplyError::lock_syntax(e))?;
        if lock.version != LOCK_VERSION {
            return Err(SupplyError::lock_version(lock.version));
        }
        if lock.boards == 0 && !lock.parts.is_empty() {
            let missing = <toml::de::Error as serde::de::Error>::missing_field("boards");
            return Err(SupplyError::lock_syntax(missing));
        }
        Ok(lock)
    }
}

fn follow_keys<V: Clone>(map: &BTreeMap<String, V>, moves: &Moves) -> BTreeMap<String, V> {
    let mut out = BTreeMap::new();
    for (key, value) in map {
        let now = moves.follow_text(key);
        if now != *key && !map.contains_key(&now) {
            out.entry(now).or_insert_with(|| value.clone());
        }
    }
    for (key, value) in map {
        if moves.follow_text(key) == *key {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

/// `moved.stale` (a hint, with the fix that deletes the statement) for each move of `design` no source
/// was matched through and no path of `pinned` (as recorded, before following) lies at or below: once
/// the pinned results are written under the new path, the statement has done its work.
pub fn moved_stale(design: &Design, pinned: &BTreeSet<Path>) -> Vec<Diagnostic> {
    let keys: Vec<Path> = pinned.iter().cloned().collect();
    let moves = design.moves();
    let stale: BTreeSet<&Path> = moves.stale(&keys).map(|m| &m.old).collect();
    // A statement of a module that stands in several places is done when it is done in all of them.
    let needed: BTreeSet<Span> = moves
        .iter()
        .filter(|m| !stale.contains(&m.old))
        .map(|m| m.span)
        .collect();
    let mut told = BTreeSet::new();
    moves
        .iter()
        .filter(|m| !needed.contains(&m.span) && told.insert(m.span))
        .map(|m| {
            Diagnostic::hint(
                zap_model::codes::MOVED_STALE,
                m.span,
                format!("nothing names `{}` any more; this `moved` can be deleted", m.old),
            )
            .with_path(m.new.to_string())
            .with_fix(Fix::replace("delete the statement", m.lines, ""))
        })
        .collect()
}

/// A second source of a curated part: a component of its own that stands on the same pads (spec section 10.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Substitute {
    /// The name of its component.
    pub component: String,
    pub part: PartId,
    /// What the curated part states about itself and this one does not, each in words.
    pub lacks: Vec<String>,
    /// The context allows it by name although it lacks something.
    pub allowed: bool,
}

impl Substitute {
    /// Why it may not be chosen, whatever the design asks of it.
    pub(crate) fn barred(&self) -> Option<String> {
        (!self.lacks.is_empty() && !self.allowed)
            .then(|| format!("`{}` does not state {}", self.component, self.lacks.join(", ")))
    }

    fn is(&self, locked: &LockedPart) -> bool {
        self.component == locked.component && is_part(&self.part, locked)
    }
}

fn is_part(part: &PartId, locked: &LockedPart) -> bool {
    part.mpn == locked.mpn && part.manufacturer == locked.manufacturer
}
/// What an instance's choice depends on.
#[derive(Clone, Debug)]
pub(crate) struct Facts {
    pub(crate) def: String,
    pub(crate) curated: Option<PartId>,
    /// What can be bought in the place of the curated part.
    pub(crate) substitutes: Vec<Substitute>,
    pub(crate) requirement: Option<Requirement>,
    pub(crate) package: Option<String>,
    pub(crate) footprint: String,
    pub(crate) values: BTreeMap<String, String>,
    pub(crate) inputs: String,
}

pub(crate) fn facts(
    design: &Design,
    path: &Path,
    footprint: &dyn Fn(&Path) -> Option<String>,
) -> Option<Facts> {
    let instance = design.instance(path)?;
    let mut values = BTreeMap::new();
    for (field_path, field) in design.fields().range(path.clone()..) {
        if !field_path.starts_with(path) {
            break;
        }
        if field_path.parent().as_ref() != Some(path) {
            continue;
        }
        if let Some(name) = field_path.last()
            && stated(field.value())
        {
            values.insert(name.to_string(), field.value().to_string());
        }
    }
    let curated = PartId::of(design, path);
    let requirement = if curated.is_some() {
        None
    } else {
        Requirement::of(design, path)
    };
    let package = instance.params.get(PACKAGE_PARAM).and_then(package_key);
    let footprint = footprint(path).unwrap_or_default();
    let mut text = String::new();
    let _ = writeln!(text, "def {}", instance.type_name());
    if let Some(part) = &curated {
        let _ = writeln!(text, "part {} {}", part.manufacturer, part.mpn);
    }
    let _ = writeln!(text, "package {}", package.as_deref().unwrap_or(""));
    let _ = writeln!(text, "footprint {footprint}");
    for (name, value) in &values {
        let _ = writeln!(text, "field {name} {value}");
    }
    for (name, value) in &instance.params {
        if name == PACKAGE_PARAM {
            continue;
        }
        if let Value::Variant { .. } = value {
            let _ = writeln!(text, "param {name} {value}");
        }
    }
    let inputs = format!("fnv1a64:{:016x}", zap_base::num::hash::fnv1a64(text.as_bytes()));
    Some(Facts {
        def: instance.type_name().to_owned(),
        curated,
        substitutes: Vec::new(),
        requirement,
        package,
        footprint,
        values,
        inputs,
    })
}

/// Whether a field says anything: not `Any` and not the whole dimension.
fn stated(set: &ValueSet) -> bool {
    match set {
        ValueSet::Any => false,
        ValueSet::Quantity(q) => !q.hull().is_entire(),
        _ => true,
    }
}

/// The parts that are bought: those that are fitted.
pub(crate) fn part_instances(design: &Design) -> impl Iterator<Item = &Path> {
    design
        .instances()
        .iter()
        .filter(|(path, i)| design.component(&i.def).is_some_and(|d| d.part) && design.is_fitted(path))
        .map(|(path, _)| path)
}

fn locked_offer(offer: &Offer, needed: u64) -> Option<LockedOffer> {
    Some(LockedOffer {
        layer: offer.layer.clone(),
        distributor: offer.distributor.clone(),
        sku: offer.sku.clone(),
        currency: offer.currency.clone(),
        unit_price: offer.unit_price(needed)?,
    })
}

/// Why the locked part no longer fits the instance, or `None` if it does.
pub(crate) fn misfit(facts: &Facts, locked: &LockedPart, catalog: &Catalog) -> Option<String> {
    if locked.def != facts.def {
        return Some(format!(
            "the instance is a `{}` now, locked as a `{}`",
            facts.def, locked.def
        ));
    }
    match (&facts.curated, locked.origin) {
        (Some(part), PartOrigin::Curated) => {
            if locked.component.is_empty() && is_part(part, locked) {
                return None;
            }
            match facts.substitutes.iter().find(|s| s.is(locked)) {
                Some(substitute) => substitute.barred(),
                None => Some(format!(
                    "the instance names {part}, which {} {} does not stand for",
                    locked.manufacturer, locked.mpn
                )),
            }
        }
        (Some(part), _) => Some(format!("the instance names {part}, locked is a chosen part")),
        (None, PartOrigin::Curated) => Some(format!("the instance no longer names {}", locked.mpn)),
        (None, PartOrigin::Family) => {
            let req = facts.requirement.as_ref()?;
            let candidate = family_candidate(catalog, req, locked)?;
            let check = candidate.check(req);
            if check.satisfies() {
                None
            } else {
                Some(format!(
                    "{} does not satisfy {}",
                    locked.mpn,
                    check.failed.join(", ")
                ))
            }
        }
        (None, PartOrigin::Open) => None,
    }
}

/// The family candidate a locked family part is, regenerated from its family's data.
pub(crate) fn family_candidate(
    catalog: &Catalog,
    req: &Requirement,
    locked: &LockedPart,
) -> Option<Candidate> {
    let mut any = Requirement::new(req.kind);
    if !locked.package.is_empty() {
        any = any.package(&locked.package);
    }
    catalog
        .families
        .iter()
        .filter(|f| f.name() == locked.family)
        .flat_map(|f| f.candidates(&any))
        .find(|c| mpn_matches(&c.part.mpn, &locked.mpn))
}

/// The lock of `design` and what selection found on the way.
#[derive(Clone, Debug)]
pub struct Locked {
    pub lock: Lock,
    /// The selection: assignment, explanations, verified and rejected alternates, broken checks.
    pub resolved: Resolved,
    /// Against the parts before: every instance whose part or offer changed, with its class.
    pub changes: Vec<Change>,
}

/// The entry of a line: a part that was kept keeps its offer and its reason; its values, inputs, footprint, price and
/// alternates are those of now.
pub(crate) fn entry(
    facts: &Facts,
    line: &Line,
    assigned: &Assigned,
    previous: Option<&LockedPart>,
    resolved: &Resolved,
    supply: &Supply,
) -> LockedPart {
    let needed = assigned
        .choice
        .as_ref()
        .map_or(line.boards, |c| c.needed.saturating_sub(c.from_stock))
        .max(1);
    let mut entry = match (line.pinned.as_ref(), previous) {
        (Some(_), Some(previous)) => {
            let mut entry = previous.clone();
            entry.inputs = facts.inputs.clone();
            entry.values = facts.values.clone();
            entry.footprint = facts.footprint.clone();
            if supply.is_layered() {
                // The part is kept; where it comes from follows its stage and what the layers have now.
                let again = entry_of(facts, line, assigned, needed);
                if (&again.offer, &again.shelves) != (&entry.offer, &entry.shelves) {
                    (entry.offer, entry.shelves) = (again.offer, again.shelves);
                    entry.reason = again.reason;
                }
            } else if let Some(offer) = &mut entry.offer {
                let current = supply.find(&OfferId::from(&*offer));
                if let Some(price) = current.and_then(|o| o.unit_price(needed)) {
                    offer.unit_price = price;
                }
            }
            entry
        }
        _ => entry_of(facts, line, assigned, needed),
    };
    entry.alternates = resolved
        .verified
        .get(&line.path)
        .map(|alts| alternates_of(line, alts, needed))
        .unwrap_or_default();
    entry.breaks = resolved
        .broken
        .get(&line.path)
        .map(|d| d.iter().map(|d| format!("{}: {}", d.code.0, d.message)).collect())
        .unwrap_or_default();
    entry
}
/// A new entry from the selection.
fn entry_of(facts: &Facts, line: &Line, assigned: &Assigned, needed: u64) -> LockedPart {
    let mut entry = LockedPart {
        def: facts.def.clone(),
        inputs: facts.inputs.clone(),
        origin: PartOrigin::Open,
        manufacturer: String::new(),
        mpn: String::new(),
        family: String::new(),
        component: String::new(),
        package: facts.package.clone().unwrap_or_default(),
        footprint: facts.footprint.clone(),
        reason: assigned.reason.clone(),
        values: facts.values.clone(),
        offer: None,
        shelves: BTreeMap::new(),
        alternates: Vec::new(),
        breaks: Vec::new(),
    };
    let Some(choice) = &assigned.choice else {
        return entry;
    };
    let candidate = &line.candidates[choice.candidate];
    entry.manufacturer = candidate.part.manufacturer.clone();
    if facts.curated.is_some() {
        entry.origin = PartOrigin::Curated;
        entry.mpn = candidate.part.mpn.clone();
        entry.component = candidate.component.clone();
        if !entry.component.is_empty() {
            // The instance has its fields from the part the source names.
            entry.values.clear();
        }
    } else {
        entry.origin = PartOrigin::Family;
        entry.mpn = choice.mpn.clone();
        entry.family = candidate.family.clone();
        entry.package = candidate.package.clone();
    }
    entry.offer = choice.offer.as_ref().and_then(|o| locked_offer(o, needed));
    let named = choice.own.iter().filter(|t| !t.layer.is_empty());
    entry.shelves = named.map(|t| (t.layer.clone(), t.quantity)).collect();
    entry
}

fn alternates_of(line: &Line, alternates: &[Ranked], needed: u64) -> Vec<LockedAlternate> {
    alternates
        .iter()
        .map(|a| LockedAlternate {
            manufacturer: a.manufacturer.clone(),
            mpn: a.mpn.clone(),
            family: line.candidates[a.candidate].family.clone(),
            component: line.candidates[a.candidate].component.clone(),
            offer: a.offer.as_ref().and_then(|o| locked_offer(o, needed)),
        })
        .collect()
}

/// The own fields of a locked family part, regenerated from its family.
pub(crate) fn locked_fields(catalog: &Catalog, locked: &LockedPart) -> Option<BTreeMap<String, ValueSet>> {
    if locked.origin != PartOrigin::Family {
        return None;
    }
    let kind = crate::parts::Kind::of_def(&locked.def)?;
    let candidate = family_candidate(catalog, &Requirement::new(kind), locked)?;
    Some(demand::own_fields(&candidate))
}
/// How `design` fits `lock`: `lock.violated` (error) for a locked part that no longer satisfies its
/// instance, `lock.stale` (warning) for an instance that changed, is new or went away, and for a snapshot
/// that changed or is missing. `supply` has the snapshots the lock names, as read now, without those that are gone.
/// Keys the lock recorded under an old path count for the new one (`moved`). `substitutes` are the second sources of an
/// instance.
pub fn check(
    design: &Design,
    lock: &Lock,
    supply: &Supply,
    catalog: &Catalog,
    footprint: &dyn Fn(&Path) -> Option<String>,
    substitutes: &dyn Fn(&Path) -> Vec<Substitute>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let lock = &lock.moved(design.moves());
    let mut seen = std::collections::BTreeSet::new();
    for path in part_instances(design) {
        let Some(mut facts) = facts(design, path, footprint) else {
            continue;
        };
        facts.substitutes = substitutes(path);
        let key = path.to_string();
        seen.insert(key.clone());
        let span = design.instance(path).map_or(Span::DETACHED, |i| i.span);
        let Some(locked) = lock.parts.get(&key) else {
            out.push(
                Diagnostic::warning(STALE, span, format!("`{key}` is not in zap.lock"))
                    .with_path(key)
                    .with_hint("run `zap lock` to choose its part"),
            );
            continue;
        };
        if let Some(why) = misfit(&facts, locked, catalog) {
            out.push(
                Diagnostic::error(
                    VIOLATED,
                    span,
                    format!("the part locked for `{key}` no longer fits: {why}"),
                )
                .with_path(key.clone())
                .with_hint(format!("run `zap lock --update {key}` to choose again")),
            );
        } else if !locked.breaks.is_empty() {
            out.push(
                Diagnostic::error(
                    VIOLATED,
                    span,
                    format!(
                        "the part locked for `{key}` breaks a check: {}",
                        locked.breaks.join("; ")
                    ),
                )
                .with_path(key.clone())
                .with_hint(format!(
                    "relax the check or the instance, then run `zap lock --update {key}`"
                )),
            );
        } else if locked.inputs == UNSETTLED {
            out.push(
                Diagnostic::warning(
                    STALE,
                    span,
                    format!("a merge left the part of `{key}` open: its branches do not agree on it"),
                )
                .with_path(key)
                .with_hint("run `zap lock` to choose it again"),
            );
        } else if locked.inputs != facts.inputs {
            out.push(
                Diagnostic::warning(STALE, span, format!("`{key}` changed since it was locked"))
                    .with_path(key)
                    .with_hint("run `zap lock` to record it; the locked part still fits and is kept"),
            );
        }
    }
    for key in lock.parts.keys().filter(|k| !seen.contains(*k)) {
        out.push(
            Diagnostic::warning(
                STALE,
                Span::DETACHED,
                format!("zap.lock has `{key}`, which the design no longer has"),
            )
            .with_path(key.clone())
            .with_hint("run `zap lock` to drop it"),
        );
    }
    let flat = lock.supply.iter().map(|record| ("", record));
    let layered = lock.layers.iter().map(|(name, record)| (name.as_str(), record));
    for (name, record) in flat.chain(layered) {
        out.extend(outdated(record, supply.snapshot(name)));
    }
    for (key, why) in supply.overclaimed(lock.parts.iter().map(|(k, p)| (k.as_str(), p))) {
        let span = Path::parse(&key).and_then(|p| design.instance(&p).map(|i| i.span));
        out.push(
            Diagnostic::warning(STALE, span.unwrap_or(Span::DETACHED), why)
                .with_path(key)
                .with_hint("run `zap lock` to divide the pieces again"),
        );
    }
    out
}

/// `lock.stale` where the snapshot a lock was made with is not what it was.
fn outdated(record: &LockSupply, snapshot: Option<&Snapshot>) -> Option<Diagnostic> {
    let (message, hint) = match snapshot {
        None => (
            format!("zap.lock is based on {}, which is missing", record.snapshot),
            "restore the snapshot or run `zap lock` against another",
        ),
        Some(s) if s.checksum() != record.checksum => (
            format!("{} changed since zap.lock was written", record.snapshot),
            "run `zap lock` to price against it; locked parts are kept",
        ),
        Some(_) => return None,
    };
    Some(Diagnostic::warning(STALE, Span::DETACHED, message).with_hint(hint))
}
