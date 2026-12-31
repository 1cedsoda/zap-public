//! Selection (`docs/05-parts.typ` "Selection is one optimization over the whole design",
//! `docs/06-production.typ` "The sourcing solver is a port"): which manufacturer part each part instance is
//! built with, chosen for the whole design at once, and which verified drop-in alternates it has.
//!
//! ```text
//! demand    Demand::of(&design, ..)              per instance: the parts that satisfy its must layer,
//!                                                their preference scores, a lock to keep
//! port      Selector::select(&SelectInput)       plain data in (demand, supply, profile),
//!                                                plain data out (Assignment)
//! default   Greedy                               deterministic: greedy start, single and group moves
//! verify    resolve(.., &dyn Verifier)           phase 3: the chosen parts' fields narrow the instances,
//!                                                the checks run again; a choice that breaks one is
//!                                                excluded and selection runs again; alternates are kept
//!                                                only when the checks hold with them
//! change    classify(..)                         drop-in, compatible or breaking against the last lock
//! ```
//!
//! The objective is one number per assignment, in the currency of the offers: the price of what is bought
//! for the build, a penalty for thin stock, the preference scores lost (`prefer` in the fields), a cost per
//! distinct part (reels, feeders, BOM lines: what makes reuse pay), fees and preferences of the profile.
//! Instances that can share a part do so when the saved part outweighs the price difference.

use std::collections::{BTreeMap, BTreeSet};

use crate::parts::PartId;
use zap_model::field::{Score, ValueSet};

use crate::supply::layers::{Draw, OfferId, Supply, Taken};
use crate::supply::snapshot::Offer;

pub mod change;
pub mod demand;
mod greedy;
pub mod joint;
pub mod profile;
pub mod verify;

#[cfg(test)]
mod tests;

pub use change::{Change, ChangeClass, classify};
pub use demand::Demand;
pub use greedy::Greedy;
pub use joint::{Judged, Relation};
pub use profile::Profile;
pub use verify::{Narrowed, Resolved, Verifier, resolve, unmet_needs};

/// What a part instance needs.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The instance path.
    pub path: String,
    /// Its component (`std::passive::Resistor`).
    pub def: String,
    /// How many boards it is on: the pieces to buy for it.
    pub boards: u64,
    /// The parts that satisfy the instance's must layer: the named part of a curated instance, the family
    /// candidates otherwise, in the family's ranking.
    pub candidates: Vec<LineCandidate>,
    /// Who assembles the instance and which supply layers its part may come from; `None`: all there is.
    pub draw: Option<Draw>,
    /// The locked part that must be kept: the candidate and the orderable number the lock holds.
    pub pinned: Option<Pin>,
    /// The part it had before, where a group it belongs to may give it another one.
    pub earlier: Option<Pin>,
    /// The part that was chosen for it together with others.
    pub placed: Option<PlacedPart>,
    /// Candidates the selection must not take (they broke a check when their fields narrowed the
    /// instance).
    pub excluded: BTreeSet<usize>,
    /// Why there is no candidate, when there is none.
    pub note: String,
    /// How many family parts of the right kind were checked, and for each failed field how many it ruled
    /// out.
    pub considered: usize,
    pub ruled_out: BTreeMap<String, usize>,
}

impl Line {
    /// Whether it keeps its part whatever the others get.
    pub fn stays(&self) -> bool {
        self.pinned.is_some() && self.earlier.is_none()
    }

    /// The candidates that may be taken.
    pub fn open(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.candidates.len()).filter(|c| !self.excluded.contains(c))
    }
}

/// A part chosen for a line together with those of other lines ([`joint`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedPart {
    pub candidate: usize,
    pub mpn: String,
    /// The other lines.
    pub with: Vec<String>,
    pub how: Placing,
}

/// What a part that was chosen together with others is among those there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placing {
    Cheapest,
    /// The search was cut short: there may be cheaper ones.
    CheapestFound,
    /// Nothing fits, and this misses least.
    Nearest,
}

/// One part for some lines, and what the objective grows by when they are built with it.
#[derive(Clone, Debug, PartialEq)]
pub struct Adding {
    /// The candidate of each line.
    pub candidates: Vec<usize>,
    pub mpn: String,
    pub cost: f64,
}
/// A locked choice to keep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub candidate: usize,
    pub mpn: String,
    /// The locked offer, bought from again while the supply has it.
    pub offer: Option<OfferId>,
    /// The pieces the lock gave this instance, by layer. It keeps them before anything else is divided.
    pub own: BTreeMap<String, u64>,
}

/// One part that satisfies an instance.
#[derive(Clone, Debug, PartialEq)]
pub struct LineCandidate {
    /// The part; a family number may have open codes (`GRM155R60J105K*`) that offers make orderable.
    pub part: PartId,
    /// The family that generated it; empty for a curated part.
    pub family: String,
    /// The package as written in Zap (`Chip(I0402)`), empty if unknown.
    pub package: String,
    /// The part's own fields by the instance's field names, which narrow the instance when it is chosen
    /// (`value`, `power_rated`, `v_rated`, `bias_loss`).
    pub fields: BTreeMap<String, ValueSet>,
    /// The score of the part against each field of the instance that states a preference.
    pub scores: BTreeMap<String, Score>,
    /// The component of a second source, whose data the instance takes on when it is chosen; empty for the part the source
    /// names and for one of a family.
    pub component: String,
}

impl LineCandidate {
    /// Whether both are made for the same `value`, whatever their tolerances; so are parts without one.
    pub fn has_value_of(&self, other: &LineCandidate) -> bool {
        let middle = |c: &LineCandidate| {
            let hull = c.fields.get("value")?.hull()?;
            let (lo, hi) = (hull.lower()?.to_f64(), hull.upper()?.to_f64());
            Some(lo + (hi - lo) / 2.0)
        };
        match (middle(self), middle(other)) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-6 * a.abs().max(b.abs()),
            (a, b) => a.is_none() && b.is_none(),
        }
    }

    /// The preference points lost: the sum of `1 - score` over the preferring fields.
    pub fn lost(&self) -> f64 {
        self.scores.values().map(|s| 1.0 - s.value()).sum()
    }
}

/// What a selector works from.
#[derive(Clone, Copy, Debug)]
pub struct SelectInput<'a> {
    pub demand: &'a Demand,
    pub supply: &'a Supply,
    pub profile: &'a Profile,
}

/// The sourcing solver port: plain data in, plain data out. Must be deterministic for a given input.
/// Lines with another `draw` are bought apart, but all purchases together take no more from a shelf than it has, and a
/// pinned line keeps the pieces it had.
pub trait Selector {
    /// What the pinned result says it was chosen by; another method or another result for the same input is another name.
    fn name(&self) -> &'static str;
    fn select(&self, input: &SelectInput<'_>) -> Assignment;
    /// For each of `sets` the parts that all its lines can take, with what the build of the lines beside `left_out` costs
    /// more with them. Every set is a part of `left_out`.
    fn adding(&self, input: &SelectInput<'_>, left_out: &[usize], sets: &[Vec<usize>]) -> Vec<Vec<Adding>>;
}

/// A selector's result.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Assignment {
    /// In the order of the demand's lines.
    pub lines: Vec<Assigned>,
    /// What is bought (or taken from stock), one entry per distinct part, by manufacturer and number.
    pub purchases: Vec<Purchase>,
    /// The objective of the whole assignment, by term.
    pub total: Breakdown,
}

impl Assignment {
    pub fn line(&self, path: &str) -> Option<&Assigned> {
        self.lines.iter().find(|l| l.path == path)
    }
}

/// One instance's result.
#[derive(Clone, Debug, PartialEq)]
pub struct Assigned {
    pub path: String,
    /// `None` when the instance has no candidate (or every one is excluded).
    pub choice: Option<Choice>,
    /// Why this part, in words.
    pub reason: String,
    /// The instance's share of the objective: its preference loss, and an equal share of its part's
    /// price, stock, distinct-part and policy terms.
    pub breakdown: Breakdown,
    /// Every other option, cheapest first: what the objective would be if only this instance moved to it.
    pub others: Vec<Ranked>,
    /// The drop-in alternates among `others` (same package, so the same footprint and pin map), best
    /// first, at most the profile's number: those of another maker, then those of the same value, then the cheaper. Not yet verified against the checks: [`resolve`] does that.
    pub alternates: Vec<Ranked>,
}

/// A chosen part.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Index into the line's candidates.
    pub candidate: usize,
    pub manufacturer: String,
    /// The orderable number of the offer bought from, else the candidate's number.
    pub mpn: String,
    /// The offer the part is bought from; `None` when there is none or shelves cover the build.
    pub offer: Option<Offer>,
    /// Pieces of this part (for all instances that share it) taken from shelves.
    pub from_stock: u64,
    /// The same by layer.
    pub taken: Vec<Taken>,
    /// The pieces of `taken` that are for this instance, on all its boards.
    pub own: Vec<Taken>,
    /// Pieces of it for the whole build.
    pub needed: u64,
    /// The instances that share the part, this one included, in path order.
    pub shared_with: Vec<String>,
}

/// An option not taken.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub candidate: usize,
    pub manufacturer: String,
    pub mpn: String,
    pub offer: Option<Offer>,
    /// How much the objective grows if this instance alone took it (negative never: the assignment is a
    /// local optimum for single moves).
    pub delta: f64,
}

/// The terms of the objective, in currency units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Breakdown {
    /// What is paid for the parts bought (weighted by the profile's `price`).
    pub price: f64,
    /// Thin stock: high when the stock barely covers the build.
    pub stock: f64,
    /// Preference points lost, times the profile's `prefer`, per instance and board.
    pub prefer: f64,
    /// The cost of each distinct part, and the fees of its offer.
    pub parts: f64,
    /// Not a preferred manufacturer or distributor.
    pub policy: f64,
    /// Parts that cannot be bought for the build.
    pub unavailable: f64,
}

impl Breakdown {
    pub fn total(&self) -> f64 {
        self.price + self.stock + self.prefer + self.parts + self.policy + self.unavailable
    }

    pub fn add(&mut self, other: &Breakdown) {
        self.price += other.price;
        self.stock += other.stock;
        self.prefer += other.prefer;
        self.parts += other.parts;
        self.policy += other.policy;
        self.unavailable += other.unavailable;
    }

    pub fn scaled(&self, k: f64) -> Breakdown {
        Breakdown {
            price: self.price * k,
            stock: self.stock * k,
            prefer: self.prefer * k,
            parts: self.parts * k,
            policy: self.policy * k,
            unavailable: self.unavailable * k,
        }
    }

    /// `price 0.0190, stock 0.0000, prefer 0.0000, parts 0.5000, policy 0.0000`: the nonzero terms
    /// (all when every one is zero is `0`).
    pub fn text(&self) -> String {
        let terms = [
            ("price", self.price),
            ("stock", self.stock),
            ("prefer", self.prefer),
            ("parts", self.parts),
            ("policy", self.policy),
            ("unavailable", self.unavailable),
        ];
        let shown: Vec<String> = terms
            .iter()
            .filter(|(_, v)| v.abs() > 0.0)
            .map(|(n, v)| format!("{n} {v:.4}"))
            .collect();
        if shown.is_empty() {
            "0".to_owned()
        } else {
            shown.join(", ")
        }
    }
}

/// One distinct part of the assignment.
#[derive(Clone, Debug, PartialEq)]
pub struct Purchase {
    pub manufacturer: String,
    pub mpn: String,
    /// The instances built with it, in path order.
    pub references: Vec<String>,
    /// Pieces for the build: every instance once per board it is on.
    pub needed: u64,
    pub from_stock: u64,
    /// The same by layer.
    pub taken: Vec<Taken>,
    pub offer: Option<Offer>,
    /// Pieces ordered from the offer (the rest after stock, at least its minimum order).
    pub ordered: u64,
    pub cost: Breakdown,
}

/// [`Greedy`] with `input`: the default selector.
pub fn select(input: &SelectInput<'_>) -> Assignment {
    Greedy::default().select(input)
}
