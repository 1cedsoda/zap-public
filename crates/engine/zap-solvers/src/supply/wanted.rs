//! What a project asks its suppliers for: the parts its locks hold, the parts its designs name, and candidates for
//! every passive. One request each, so the candidates are few and the likely ones come first.

use std::collections::{BTreeMap, BTreeSet};

use zap_model::{Design, Path};

use crate::parts::eseries::{Series, mantissa_of};
use crate::parts::{Candidate, Catalog, Kind, PartId, Requirement, select};
use crate::supply::lock::{Lock, LockedPart, PartOrigin, Substitute, family_candidate, part_instances};

#[cfg(test)]
mod tests;

/// How many candidates of a passive are asked for when nobody says. Measured on the sensor node: from there on the
/// parts chosen cost no more than those from the offers of every candidate.
pub const CANDIDATES: usize = 12;

/// A part that offers are asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct WantedPart {
    /// Its number may stand for several that can be ordered (`0402WGF1001T*`).
    pub part: PartId,
    /// The orderable numbers of it that a lock holds. Their offers must not go missing.
    pub held: BTreeSet<String>,
}

/// The parts of all contexts of a project, each number once.
#[derive(Clone, Debug, Default)]
pub struct WantedParts {
    by_number: BTreeMap<String, WantedPart>,
}

impl WantedParts {
    /// Adds what one context wants: the parts of its `lock`, the parts `design` names as written with their `substitutes`,
    /// and up to `candidates` family parts for every other instance.
    pub fn add(
        &mut self,
        design: &Design,
        lock: Option<&Lock>,
        substitutes: &dyn Fn(&Path) -> Vec<Substitute>,
        catalog: &Catalog,
        candidates: usize,
    ) {
        for locked in lock.iter().flat_map(|l| l.parts.values()) {
            if let Some(part) = asked_as(catalog, locked) {
                self.want(part).held.insert(locked.mpn.clone());
            }
        }
        for path in part_instances(design) {
            let instead = substitutes(path).into_iter().map(|s| s.part);
            for part in wanted_for(design, path, catalog, candidates)
                .into_iter()
                .chain(instead)
            {
                self.want(part);
            }
        }
    }

    fn want(&mut self, part: PartId) -> &mut WantedPart {
        self.by_number
            .entry(part.mpn.clone())
            .or_insert_with(|| WantedPart {
                part,
                held: BTreeSet::new(),
            })
    }

    /// In the order of their numbers.
    pub fn parts(&self) -> impl ExactSizeIterator<Item = &WantedPart> {
        self.by_number.values()
    }
}

/// The part under whose number selection looks for the offers of `locked`: of a family part the number of the family.
fn asked_as(catalog: &Catalog, locked: &LockedPart) -> Option<PartId> {
    let family = || {
        let kind = Kind::of_def(&locked.def).filter(|_| locked.origin == PartOrigin::Family)?;
        Some(family_candidate(catalog, &Requirement::new(kind), locked)?.part)
    };
    locked.part().map(|part| family().unwrap_or(part))
}

fn wanted_for(design: &Design, path: &Path, catalog: &Catalog, candidates: usize) -> Vec<PartId> {
    if let Some(part) = PartId::of(design, path) {
        return vec![part];
    }
    let matches = Requirement::of(design, path).map(|req| select(catalog, &req).matches);
    let likely = likely_first(matches.unwrap_or_default()).into_iter();
    likely.take(candidates).map(|c| c.part).collect()
}

/// `matches` in the order in which they are worth a request: the families and their tolerances in turn, as one of them is
/// often far cheaper than another, and in each the values of the coarser E series first, as those are made and stocked most.
fn likely_first(matches: Vec<Candidate>) -> Vec<Candidate> {
    let commonness = |c: &Candidate| {
        let digits = mantissa_of(c.nominal);
        let of = |s: &Series| digits.is_some_and(|d| s.mantissas().contains(&d));
        Series::ALL.iter().position(of).unwrap_or(Series::ALL.len())
    };
    let mut in_turn: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut ranked: Vec<(usize, Candidate)> = matches.into_iter().map(|c| (commonness(&c), c)).collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    for (rank, candidate) in &mut ranked {
        let group = (candidate.family.clone(), candidate.tolerance.to_string());
        let turn = in_turn.entry(group).or_default();
        *rank = *turn;
        *turn += 1;
    }
    ranked.sort_by_key(|(turn, _)| *turn);
    ranked.into_iter().map(|(_, c)| c).collect()
}
