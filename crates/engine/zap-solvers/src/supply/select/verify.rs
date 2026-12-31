//! Phase 3: selection feeds back. The chosen parts' fields narrow their instances, the checks run again
//! (through the [`Verifier`] port: elaboration lives above this crate), a choice that breaks a check is
//! excluded and selection runs again; an alternate is verified when the checks hold with it in place of
//! the primary.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Code, Diagnostic, Span};
use zap_model::field::ValueSet;

use super::joint::{Relation, place};
use super::{Assignment, Demand, Line, LineCandidate, Profile, Ranked, SelectInput, Selector};
use crate::parts::Requirement;
use crate::parts::select::unmet;
use crate::supply::VIOLATED;
use crate::supply::layers::Supply;

/// Rounds of selection and exclusion at most; a choice still breaking a check after them is reported.
pub const MAX_ROUNDS: usize = 4;

/// What a part puts in the place of what its instance says: its own fields, or a component of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Narrowed {
    pub instance: String,
    /// The part, for the origin of the bounds and for messages: its number, of a second source with the maker.
    pub part: String,
    pub fields: BTreeMap<String, ValueSet>,
    /// The component the instance is built with instead of the one its source names; empty for that one.
    pub component: String,
}

/// The port to the checks: what no longer holds in the design when the given instances are as given, and holds without:
/// errors, and asserts that become undecided. Fields an instance does not have are skipped.
pub trait Verifier {
    fn verify(&self, narrowed: &[Narrowed]) -> Vec<Diagnostic>;

    /// The conditions that several instances decide together. Their parts are chosen to hold them.
    fn relations(&self) -> &[Box<dyn Relation>] {
        &[]
    }
    /// What the parts of families must satisfy once the second sources among `narrowed` stand in the design, by instance:
    /// their data can ask more of the parts around them than the named part does. Empty without a second source.
    fn needs(&self, _narrowed: &[Narrowed]) -> BTreeMap<String, Vec<Requirement>> {
        BTreeMap::new()
    }
}

/// `lock.violated` for the parts of families among `narrowed` that do not meet `needs`; the path is the instance as
/// `narrowed` names it.
pub fn unmet_needs(narrowed: &[Narrowed], needs: &BTreeMap<String, Vec<Requirement>>) -> Vec<Diagnostic> {
    let of = narrowed.iter().filter(|n| n.component.is_empty());
    of.filter_map(|n| {
        let why = lacking(needs.get(&n.instance)?, &n.fields)?;
        let message = format!(
            "with the second sources chosen around it, {} does not fit: {why}",
            n.part
        );
        Some(Diagnostic::error(VIOLATED, Span::DETACHED, message).with_path(n.instance.clone()))
    })
    .collect()
}

fn lacking(needs: &[Requirement], own: &BTreeMap<String, ValueSet>) -> Option<String> {
    let of = needs.iter().map(|req| unmet(req, own));
    of.filter(|why| !why.is_empty()).map(|why| why.join(", ")).next()
}

/// The outcome of [`resolve`].
#[derive(Clone, Debug, Default)]
pub struct Resolved {
    /// The demand with the candidates excluded on the way.
    pub demand: Demand,
    pub assignment: Assignment,
    /// Per instance: what its chosen part breaks. It was kept because it is locked, or because the rounds
    /// ran out.
    pub broken: BTreeMap<String, Vec<Diagnostic>>,
    /// What the choices break together that no single one breaks.
    pub together: Vec<Diagnostic>,
    /// Per instance: its alternates that passed the checks, best first. Without a verifier every alternate
    /// of the assignment.
    pub verified: BTreeMap<String, Vec<Ranked>>,
    /// Per instance: alternates that failed, with the first message.
    pub rejected: BTreeMap<String, Vec<(Ranked, String)>>,
    /// Candidates not taken: instance, part, and why, as `it breaks erc.range: ..`.
    pub excluded: Vec<(String, String, String)>,
}

/// What makes two findings one. Of `lock.violated` each is about one instance, and those of a collection share a place.
pub(crate) fn key(d: &Diagnostic) -> (Code, Span, Option<String>) {
    (d.code, d.span, d.path.clone().filter(|_| d.code == VIOLATED))
}

/// Takes away the parts of families that do not meet `needs`; where none is left for an instance, the second sources that
/// ask for so much. Whether there was anything to take away: a pinned part stays, only the others beside it go.
fn restrict(
    demand: &mut Demand,
    assignment: &Assignment,
    needs: &BTreeMap<String, Vec<Requirement>>,
    verifier: &dyn Verifier,
    excluded: &mut Vec<(String, String, String)>,
) -> bool {
    let unfit = |line: &Line, needs: &BTreeMap<String, Vec<Requirement>>| -> Vec<(usize, String)> {
        let Some(needs) = needs.get(&line.path) else {
            return Vec::new();
        };
        let left = line
            .candidates
            .iter()
            .enumerate()
            .filter(|(c, _)| !line.excluded.contains(c));
        let pinned = line.pinned.as_ref().map(|p| p.candidate);
        left.filter(|(c, _)| pinned != Some(*c))
            .filter_map(|(c, candidate)| Some((c, lacking(needs, &candidate.fields)?)))
            .collect()
    };
    let starved = |demand: &Demand, needs: &BTreeMap<String, Vec<Requirement>>| -> Option<String> {
        let mut lines = demand.lines.iter();
        let line = lines.find(|line| {
            let unfit = unfit(line, needs).len();
            unfit > 0 && unfit + line.excluded.len() == line.candidates.len()
        })?;
        Some(line.path.clone())
    };
    if let Some(path) = starved(demand, needs) {
        let mut free = Vec::new();
        for (l, n) in primaries(demand, assignment) {
            if !n.component.is_empty() && !demand.lines[l].stays() {
                let alone = starved(demand, &verifier.needs(std::slice::from_ref(&n)));
                free.push((l, n, alone));
            }
        }
        let some_alone = free.iter().any(|(_, _, alone)| alone.is_some());
        for (l, n, alone) in free.iter().filter(|(_, _, alone)| alone.is_some() || !some_alone) {
            let Some(choice) = &assignment.lines[*l].choice else {
                continue;
            };
            demand.lines[*l].excluded.insert(choice.candidate);
            let starved = alone.as_ref().unwrap_or(&path);
            excluded.push((
                n.instance.clone(),
                n.part.clone(),
                format!("with it no part fits `{starved}`"),
            ));
        }
        if !free.is_empty() {
            return true;
        }
    }
    let mut is_less = false;
    for (line, assigned) in demand.lines.iter_mut().zip(&assignment.lines) {
        let unfit = unfit(line, needs);
        let chosen = assigned.choice.as_ref().map(|c| c.candidate);
        // Nothing would be left, and what asks for so much is pinned: the part is reported.
        if unfit.len() + line.excluded.len() == line.candidates.len() {
            continue;
        }
        for (c, why) in unfit {
            line.excluded.insert(c);
            // Of the others nobody asks why.
            if chosen == Some(c) {
                excluded.push((line.path.clone(), line.candidates[c].part.mpn.clone(), why));
            }
            is_less = true;
        }
    }
    is_less
}

fn first_message(diags: &[Diagnostic]) -> String {
    diags
        .first()
        .map(|d| format!("{}: {}", d.code.0, d.message))
        .unwrap_or_default()
}

fn narrowed(path: &str, candidate: &LineCandidate, mpn: &str) -> Narrowed {
    Narrowed {
        instance: path.to_owned(),
        part: named(&candidate.component, &candidate.part.manufacturer, mpn),
        fields: candidate.fields.clone(),
        component: candidate.component.clone(),
    }
}

/// A part in messages. A second source often has the very number of the part it stands for.
pub(crate) fn named(component: &str, manufacturer: &str, mpn: &str) -> String {
    match component {
        "" => mpn.to_owned(),
        _ => format!("{manufacturer} {mpn}"),
    }
}
/// The narrowing of each assigned instance by its chosen part (instances without part fields, such as
/// curated parts whose specs are already in the design, are left out), with line indices.
fn primaries(demand: &Demand, assignment: &Assignment) -> Vec<(usize, Narrowed)> {
    let mut out = Vec::new();
    for (l, (line, assigned)) in demand.lines.iter().zip(&assignment.lines).enumerate() {
        let Some(choice) = &assigned.choice else { continue };
        let candidate = &line.candidates[choice.candidate];
        if !candidate.fields.is_empty() || !candidate.component.is_empty() {
            out.push((l, narrowed(&line.path, candidate, &choice.mpn)));
        }
    }
    out
}

/// Selects, verifies and selects again without the choices that break a check, then verifies the
/// alternates. Deterministic when the selector and verifier are.
pub fn resolve(
    mut demand: Demand,
    selector: &dyn Selector,
    supply: &Supply,
    profile: &Profile,
    verifier: Option<&dyn Verifier>,
) -> Resolved {
    let mut broken = BTreeMap::new();
    let mut together = Vec::new();
    let mut excluded = Vec::new();
    let mut round = 0;
    let relations = verifier.map(Verifier::relations).unwrap_or_default();
    let (assignment, placed) = loop {
        let placed = (!relations.is_empty()).then(|| place(&demand, selector, supply, profile, relations));
        let current = placed.as_ref().map_or(&demand, |p| &p.demand);
        let assignment = selector.select(&SelectInput {
            demand: current,
            supply,
            profile,
        });
        broken.clear();
        together.clear();
        let Some(verifier) = verifier else {
            break (assignment, placed);
        };
        let narrowed = primaries(current, &assignment);
        let missed: Vec<_> = placed.iter().flat_map(|p| p.missed.clone()).collect();
        for (items, fault) in &missed {
            for item in items {
                broken
                    .entry(item.clone())
                    .or_insert_with(Vec::new)
                    .push(fault.clone());
            }
        }
        let all: Vec<Narrowed> = narrowed.iter().map(|(_, n)| n.clone()).collect();
        let needs = verifier.needs(&all);
        if restrict(&mut demand, &assignment, &needs, verifier, &mut excluded) {
            continue;
        }
        let errors = verifier.verify(&all);
        if errors.is_empty() {
            break (assignment, placed);
        }
        let last = round + 1 >= MAX_ROUNDS;
        let mut explained: BTreeSet<_> = missed.iter().map(|(_, fault)| key(fault)).collect();
        let mut excluded_now = false;
        for (l, n) in &narrowed {
            let own = verifier.verify(std::slice::from_ref(n));
            if own.is_empty() {
                continue;
            }
            explained.extend(own.iter().map(key));
            let line = &mut demand.lines[*l];
            let candidate = assignment.lines[*l].choice.as_ref().map(|c| c.candidate);
            match candidate {
                Some(c) if !line.stays() && !last => {
                    line.excluded.insert(c);
                    excluded.push((
                        line.path.clone(),
                        n.part.clone(),
                        format!("it breaks {}", first_message(&own)),
                    ));
                    excluded_now = true;
                }
                _ => {
                    broken
                        .entry(line.path.clone())
                        .or_insert_with(Vec::new)
                        .extend(own);
                }
            }
        }
        if excluded_now {
            round += 1;
            continue;
        }
        together = errors
            .into_iter()
            .filter(|d| !explained.contains(&key(d)))
            .collect();
        break (assignment, placed);
    };
    let demand = placed.map_or(demand, |p| p.demand);
    let (verified, rejected) = alternates(&demand, &assignment, profile, verifier);
    Resolved {
        demand,
        assignment,
        broken,
        together,
        verified,
        rejected,
        excluded,
    }
}

type Alternates = (
    BTreeMap<String, Vec<Ranked>>,
    BTreeMap<String, Vec<(Ranked, String)>>,
);

/// Verifies the alternates rank by rank: all instances' k-th alternates at once in place of their
/// primaries, and only when that fails each one alone. One that is another component than its primary
/// changes what the parts around it have to be, so it always stands alone.
fn alternates(
    demand: &Demand,
    assignment: &Assignment,
    profile: &Profile,
    verifier: Option<&dyn Verifier>,
) -> Alternates {
    let mut verified: BTreeMap<String, Vec<Ranked>> = BTreeMap::new();
    let mut rejected: BTreeMap<String, Vec<(Ranked, String)>> = BTreeMap::new();
    let Some(verifier) = verifier else {
        for a in &assignment.lines {
            if !a.alternates.is_empty() {
                verified.insert(a.path.clone(), a.alternates.clone());
            }
        }
        return (verified, rejected);
    };
    let primaries = primaries(demand, assignment);
    let base: Vec<Narrowed> = primaries.iter().map(|(_, n)| n.clone()).collect();
    let known: BTreeSet<_> = verifier.verify(&base).iter().map(key).collect();
    let new_errors = |set: &[Narrowed]| -> Vec<Diagnostic> {
        verifier
            .verify(set)
            .into_iter()
            .filter(|d| !known.contains(&key(d)))
            .collect()
    };
    // `with(l, alt)`: the primaries with line `l` narrowed by its alternate instead.
    let narrowed_alt = |l: usize, alt: &Ranked| {
        let line = &demand.lines[l];
        narrowed(&line.path, &line.candidates[alt.candidate], &alt.mpn)
    };
    let replace =
        |set: &mut Vec<Narrowed>, n: Narrowed| match set.iter_mut().find(|x| x.instance == n.instance) {
            Some(x) => *x = n,
            None => set.push(n),
        };
    let ranks = assignment
        .lines
        .iter()
        .map(|a| a.alternates.len())
        .max()
        .unwrap_or(0)
        .min(profile.alternates);
    for k in 0..ranks {
        let at: Vec<usize> = (0..assignment.lines.len())
            .filter(|&l| assignment.lines[l].alternates.len() > k)
            .collect();
        let is_other = |l: usize| {
            let component = |c: usize| &demand.lines[l].candidates[c].component;
            let alt = component(assignment.lines[l].alternates[k].candidate);
            let choice = assignment.lines[l].choice.as_ref();
            choice.is_some_and(|c| component(c.candidate) != alt)
        };
        let mut joint = base.clone();
        for &l in at.iter().filter(|l| !is_other(**l)) {
            replace(&mut joint, narrowed_alt(l, &assignment.lines[l].alternates[k]));
        }
        let joint_ok = new_errors(&joint).is_empty();
        for &l in &at {
            let alt = &assignment.lines[l].alternates[k];
            let path = assignment.lines[l].path.clone();
            let errors = if joint_ok && !is_other(l) {
                Vec::new()
            } else {
                let mut alone = base.clone();
                replace(&mut alone, narrowed_alt(l, alt));
                new_errors(&alone)
            };
            if errors.is_empty() {
                verified.entry(path).or_default().push(alt.clone());
            } else {
                rejected
                    .entry(path)
                    .or_default()
                    .push((alt.clone(), first_message(&errors)));
            }
        }
    }
    (verified, rejected)
}
