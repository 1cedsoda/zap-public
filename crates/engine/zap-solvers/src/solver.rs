//! The one contract of every solver (docs 20, "Pinned results"): a search that chooses among acceptable results, and
//! whose choice must not flip when something else in the design changes. Its result is *pinned*: written to the lock
//! directory ([`pins`]), found again by its subject and the hash of its inputs, and solved again with least change.
//!
//! A solver implements [`Solver`]. [`run`] is the one way to ask it: it finds the pin, decides by the solver's
//! [`RunClass`] whether to reuse, solve again or call the result stale, verifies every item, and says what to pin.
//!
//! ```text
//! input ─ inputs() ─▶ hash ─▶ pinned under it?  yes ─▶ verify() ─▶ Reused
//!                                 │ no
//!                                 ├─ live, background, or asked ─▶ solve(previous) ─▶ verify() ─▶ Solved
//!                                 ├─ explicit, not asked        ─▶ follow(previous)            ─▶ Stale
//!                                 ├─ nothing pinned at all      ─▶ solve(None)                 ─▶ Provisional
//!                                 └─ the same, and only read    ─▶ nothing                     ─▶ Open
//! ```
//!
//! A result is a table of items by name (a part, a connection, a designator). An item is solved or says why not, so
//! one that fails leaves the others where they are.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::board::fingerprint::Fingerprint;

pub mod objective;
pub mod pins;
#[cfg(test)]
mod tests;

pub use objective::{Gap, Measure, Objective, Value};
pub use pins::{Claim, Pin, PinError, PinFile, Pins};

/// Which solver made a result: the directory of its pins and the version of its method. A method that gives other
/// results, reads other inputs or hashes them differently gets a new version; its old pins are then the previous result
/// ([`Pins::older`]), of which everything stays that still fits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SolverId {
    pub name: &'static str,
    pub version: u32,
}

/// When a solver runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunClass {
    /// On every edit, within the frame.
    Live,
    /// By itself once the edits settle.
    Background,
    /// Only when somebody asks.
    Explicit,
}

/// The hash of everything a solver reads, as the lock writes it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InputHash(pub(crate) String);

impl InputHash {
    /// Of what `read` covers, for `solver`.
    pub fn of(solver: SolverId, read: &Fingerprint) -> InputHash {
        let mut all = *read;
        all.part(solver.name.as_bytes())
            .write(&solver.version.to_le_bytes());
        InputHash(format!("{:032x}", all.finish()))
    }

    /// Of a result nobody knows the inputs of: equal to no other.
    pub fn unsettled() -> InputHash {
        InputHash(crate::supply::merge::UNSETTLED.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// What the solver may touch. The hard facts of the design (relations, requirements, rules) are part of its input,
/// because they enter its hash.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Bounds {
    /// Every item, those that need no change last.
    #[default]
    All,
    /// These items; every other one stays exactly as it was, even where that leaves one of these unsolved.
    Only(BTreeSet<String>),
}

impl Bounds {
    pub fn allows(&self, item: &str) -> bool {
        match self {
            Bounds::All => true,
            Bounds::Only(items) => items.contains(item),
        }
    }
}

/// How much work a solver may do, counted and never timed: the same budget gives the same result everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// How often a solver may widen the set of items it changes before it gives the rest up.
    pub rounds: u32,
}

impl Default for Budget {
    fn default() -> Budget {
        Budget { rounds: 8 }
    }
}

/// Items that cannot all be had: what is wanted, and what stands against it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub item: String,
    pub why: String,
}

/// What a solver found.
#[derive(Clone, Debug, PartialEq)]
pub struct Solved<T> {
    /// Every item it was asked for, those it could not solve with the reason.
    pub result: Pins<T>,
    /// How it got there, a line per decision, for people.
    pub derivation: Vec<String>,
}

/// A solver. Its numbers may be floating point inside; what it returns is exact (coordinates in nanometres, rounded to
/// nearest, ties to even), and [`Solver::verify`] judges the rounded result.
pub trait Solver {
    const ID: SolverId;
    const CLASS: RunClass;
    type Input<'a>;
    type Item: Clone + PartialEq + serde::Serialize + serde::de::DeserializeOwned;

    /// No item can be asked for by `input`: the result is empty, whatever solves it.
    fn is_idle(&self, input: &Self::Input<'_>) -> bool {
        let _ = input;
        false
    }
    /// Everything [`Solver::solve`] reads of `input`. What is left out here is an edit nobody notices.
    fn inputs(&self, input: &Self::Input<'_>) -> Fingerprint;

    /// What the soft facts in scope want.
    fn objective(&self, input: &Self::Input<'_>) -> Objective {
        let _ = input;
        Objective::default()
    }

    /// A result for `input`. With `previous` it changes as few of its items as it can: one that was asked for in the
    /// same way ([`Pin::asked`]) and still fits stays exactly as it is, and an item the bounds do not allow always does.
    /// So does one of another version ([`Pins::older`]) that fits, where that version may have hashed it differently.
    /// Without, the same input gives the same result, whatever was solved before.
    fn solve(
        &self,
        input: &Self::Input<'_>,
        previous: Option<&Pins<Self::Item>>,
        objective: &Objective,
        bounds: &Bounds,
        budget: Budget,
    ) -> Solved<Self::Item>;

    /// The items of `result` that break a hard bound of `input`, whoever made it, without those that say themselves that
    /// they are unsolved.
    fn verify(&self, input: &Self::Input<'_>, result: &Pins<Self::Item>) -> Vec<Conflict>;

    /// What is left of `previous` where `input` has moved on and nothing is solved: items that no longer belong to
    /// anything are left out, no item is changed.
    fn follow(&self, input: &Self::Input<'_>, previous: &Pins<Self::Item>) -> Pins<Self::Item> {
        let _ = input;
        previous.clone()
    }

    /// How good `result` is, in the terms of [`Solver::objective`].
    fn measure(&self, input: &Self::Input<'_>, result: &Pins<Self::Item>) -> Measure {
        let _ = (input, result);
        Measure::default()
    }
}

/// Who asks for a result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Ask {
    /// A build: the run class decides.
    #[default]
    Build,
    /// A build that shows what there is: a solver somebody has to ask is not run where nothing is pinned either.
    Read,
    /// Somebody wants it solved now, with least change.
    Solve(Bounds),
    /// Somebody wants these items solved as if they had never been; without bounds the previous result is not read.
    Fresh(Bounds),
}

/// One request to [`run`].
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// Who will use the result ([`pins::user`]).
    pub user: &'a str,
    pub ask: &'a Ask,
    /// The change class is `Frozen`: only what is pinned for exactly these inputs counts.
    pub frozen: bool,
    pub budget: Budget,
}

/// How a result came about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Pinned for these inputs.
    Reused,
    /// Solved now, to be pinned.
    Solved,
    /// Pinned for other inputs, and not solved again: by its run class, or because the context is frozen.
    Stale,
    /// Nothing is pinned for the subject, and nobody asked for it: the result is empty, and what is missing is in the
    /// conflicts.
    Open,
    /// Nothing is pinned for the subject; this is what solving gives, not pinned because nobody asked for it.
    Provisional,
}

/// The answer of [`run`].
#[derive(Clone, Debug)]
pub struct Answer<T> {
    pub result: Pins<T>,
    pub state: State,
    /// `None` where nothing is to be solved and nothing was: nobody asks for the hash of that.
    pub inputs: Option<InputHash>,
    /// What the result breaks. Of a stale result nothing is said here: its state says it.
    pub conflicts: Vec<Conflict>,
    pub derivation: Vec<String>,
    /// The items that differ from what was pinned before, new and gone ones included.
    pub changed: BTreeSet<String>,
}

impl<T: Clone + PartialEq + serde::Serialize> Answer<T> {
    /// `file` with this result for `user`; `None` where nothing is to be written.
    pub fn pinned(&self, file: Option<&PinFile>, solver: SolverId, user: &str) -> Option<PinFile> {
        if !matches!(self.state, State::Solved | State::Reused) {
            return None;
        }
        let inputs = self.inputs.as_ref()?;
        let mut next = file.cloned().unwrap_or_else(|| PinFile::new(solver));
        next.pin(solver, user, inputs, &self.result);
        (file != Some(&next)).then_some(next)
    }
}

/// Asks `solver` for the result of `input`, whose pins are in `file`.
pub fn run<S: Solver>(
    solver: &S,
    input: &S::Input<'_>,
    file: Option<&PinFile>,
    request: Request<'_>,
) -> Answer<S::Item> {
    let wanted = match S::CLASS {
        RunClass::Live | RunClass::Background => true,
        RunClass::Explicit => !matches!(request.ask, Ask::Build | Ask::Read),
    };
    if file.is_none() && solver.is_idle(input) {
        return Answer {
            result: Pins::default(),
            state: match (wanted, request.ask) {
                (false, Ask::Read) => State::Open,
                (true, _) if !request.frozen => State::Solved,
                _ => State::Provisional,
            },
            inputs: None,
            conflicts: Vec::new(),
            derivation: Vec::new(),
            changed: BTreeSet::new(),
        };
    }
    let inputs = InputHash::of(S::ID, &solver.inputs(input));
    let answer = |result: Pins<S::Item>, state, before: Option<&Pins<S::Item>>, derivation| Answer {
        conflicts: match state {
            State::Stale => Vec::new(),
            _ => solver.verify(input, &result),
        },
        changed: before.map_or_else(|| result.items.keys().cloned().collect(), |b| changed(b, &result)),
        inputs: Some(inputs.clone()),
        result,
        state,
        derivation,
    };
    let fits = file
        .and_then(|f| f.for_inputs(&inputs))
        .and_then(|claim| claim.read::<S::Item>());
    let of_user = || {
        let claim = file.and_then(|f| f.for_user(request.user))?;
        Some(Pins {
            older: claim.version != S::ID.version,
            ..claim.read::<S::Item>()?
        })
    };
    if let (Some(pinned), Ask::Build | Ask::Read | Ask::Solve(_)) = (&fits, request.ask) {
        let reused = answer(pinned.clone(), State::Reused, Some(pinned), Vec::new());
        // Text somebody changed by hand can break what the solver kept.
        if reused.conflicts.is_empty() || request.frozen {
            return reused;
        }
    }
    let previous = fits.or_else(of_user);
    if let (Some(previous), true) = (&previous, request.frozen || !wanted) {
        let left = solver.follow(input, previous);
        return answer(left, State::Stale, Some(previous), Vec::new());
    }
    if *request.ask == Ask::Read && !wanted {
        return answer(Pins::default(), State::Open, None, Vec::new());
    }
    let objective = solver.objective(input);
    let solve = |previous: Option<&Pins<S::Item>>, bounds: &Bounds| {
        solver.solve(input, previous, &objective, bounds, request.budget)
    };
    let Solved { result, derivation } = match request.ask {
        Ask::Build | Ask::Read => solve(previous.as_ref(), &Bounds::All),
        Ask::Solve(bounds) => solve(previous.as_ref(), bounds),
        Ask::Fresh(Bounds::All) => solve(None, &Bounds::All),
        Ask::Fresh(bounds) => {
            let kept = previous.clone().map(|mut p| {
                p.items.retain(|item, _| !bounds.allows(item));
                p
            });
            solve(kept.as_ref(), bounds)
        }
    };
    let state = match (request.frozen || !wanted, &previous) {
        (true, _) => State::Provisional,
        (false, _) => State::Solved,
    };
    answer(result, state, previous.as_ref(), derivation)
}

/// The cost of what is pinned over what solving from nothing gives (docs 20: least change keeps bad solutions, and the
/// gap shows it).
pub fn gap<S: Solver>(solver: &S, input: &S::Input<'_>, pinned: &Pins<S::Item>, budget: Budget) -> Gap {
    let objective = solver.objective(input);
    let fresh = solver.solve(input, None, &objective, &Bounds::All, budget).result;
    let value = |of: &Pins<S::Item>| objective.value(&solver.measure(input, of));
    Gap {
        pinned: value(pinned),
        fresh: value(&fresh),
    }
}

fn changed<T: PartialEq>(before: &Pins<T>, after: &Pins<T>) -> BTreeSet<String> {
    let names: BTreeSet<&String> = before.items.keys().chain(after.items.keys()).collect();
    names
        .into_iter()
        .filter(|name| {
            let (a, b) = (before.items.get(*name), after.items.get(*name));
            a.map(|p| &p.result) != b.map(|p| &p.result)
        })
        .cloned()
        .collect()
}

/// The users of `file` whose results for the subject differ although `related` says they build the same thing
/// (`pin.diverged`), as pairs in name order.
pub fn diverged(file: &PinFile, related: impl Fn(&str, &str) -> bool) -> Vec<(String, String)> {
    let by_user: BTreeMap<&str, &Claim> = file
        .claims()
        .iter()
        .flat_map(|c| c.used_by.iter().map(move |name| (name.as_str(), c)))
        .collect();
    let mut out = Vec::new();
    for (i, (a, of_a)) in by_user.iter().enumerate() {
        for (b, of_b) in by_user.iter().skip(i + 1) {
            if of_a.items != of_b.items && related(a, b) {
                out.push(((*a).to_owned(), (*b).to_owned()));
            }
        }
    }
    out
}
