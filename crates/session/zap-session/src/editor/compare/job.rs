//! The comparisons an editor was asked for: each is made in a job off the editor's thread and kept while somebody looks
//! at it, and made again when the texts it is about changed.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use zap_build::Build;
use zap_protocol::RequestId;
use zap_protocol::compare::Sides;

use super::Comparison;
use crate::editor::query::NoAnswer;
use crate::editor::{ClientId, codes};

/// How many comparisons that nobody looks at are kept for who comes back to them.
const KEPT: usize = 2;

type Made = Result<Arc<Comparison>, NoAnswer>;

/// A comparison to make, anywhere.
#[derive(Clone, Debug)]
pub struct CompareJob {
    generation: u64,
    now: Arc<Build>,
    sides: Sides,
}

impl CompareJob {
    /// Makes it (slow: up to two builds with their boards).
    pub fn run(&self) -> CompareDone {
        CompareDone {
            generation: self.generation,
            sides: self.sides.clone(),
            made: Comparison::new(&self.now, &self.sides).map(Arc::new),
        }
    }
}

/// A finished [`CompareJob`], for [`crate::editor::Input::Compared`].
#[derive(Clone, Debug)]
pub struct CompareDone {
    generation: u64,
    sides: Sides,
    made: Made,
}

// A job is made once for a state of the texts.
impl PartialEq for CompareDone {
    fn eq(&self, other: &CompareDone) -> bool {
        (self.generation, &self.sides) == (other.generation, &other.sides)
    }
}

impl Eq for CompareDone {}

#[derive(Debug)]
struct Known {
    generation: u64,
    made: Made,
}

/// The comparisons by their sides, as far as they are made.
#[derive(Debug, Default)]
pub(in crate::editor) struct Comparisons {
    known: BTreeMap<Sides, Known>,
    /// Those of `known` by when they were asked for, the latest last.
    used: VecDeque<Sides>,
    waiting: Vec<(ClientId, RequestId, Sides)>,
    running: Option<(u64, Sides)>,
}

impl Comparisons {
    pub fn ask(&mut self, client: ClientId, id: RequestId, sides: Sides) {
        self.waiting.push((client, id, sides));
    }

    /// The comparison as last made, which may be of an older text.
    pub fn last(&self, sides: &Sides) -> Option<&Arc<Comparison>> {
        self.known.get(sides)?.made.as_ref().ok()
    }

    /// The answer for this state of the texts, if it is there. A revision may name another commit by now, so only what
    /// is looked at counts as known: see [`Comparisons::forget`].
    pub fn known(&self, sides: &Sides, generation: u64) -> Option<&Made> {
        let known = self.known.get(sides).filter(|k| k.generation == generation);
        known.map(|k| &k.made)
    }

    /// The next one to make: what somebody waits for, else what `viewed` shows. One at a time.
    pub fn take_job(
        &mut self,
        now: &Arc<Build>,
        generation: u64,
        viewed: &BTreeSet<Sides>,
    ) -> Option<CompareJob> {
        if self.running.is_some() {
            return None;
        }
        let asked = self.waiting.iter().map(|(_, _, sides)| sides);
        let sides = asked
            .chain(viewed)
            .find(|sides| self.known(sides, generation).is_none())?
            .clone();
        self.running = Some((generation, sides.clone()));
        Some(CompareJob {
            generation,
            now: Arc::clone(now),
            sides,
        })
    }

    /// Takes a result in. Returns whom it answers.
    pub fn finish(
        &mut self,
        done: CompareDone,
        generation: u64,
    ) -> (Sides, Vec<(ClientId, RequestId, Made)>) {
        self.running = None;
        let CompareDone {
            generation: of,
            sides,
            made,
        } = done;
        let mut answered = Vec::new();
        if of == generation {
            self.waiting.retain(|(client, id, wanted)| {
                let is_it = *wanted == sides;
                if is_it {
                    answered.push((*client, *id, made.clone()));
                }
                !is_it
            });
        }
        self.used.retain(|s| *s != sides);
        self.used.push_back(sides.clone());
        self.known.insert(sides.clone(), Known { generation: of, made });
        (sides, answered)
    }

    /// The job ended without a result, `why` says what went wrong: it is not tried again for this state of the texts.
    pub fn give_up(&self, why: &str) -> Option<CompareDone> {
        Some(CompareDone {
            generation: self.running.as_ref()?.0,
            sides: self.running.as_ref()?.1.clone(),
            made: Err(NoAnswer::new(
                codes::COMPARE,
                format!("the comparison ended without a result: {why}"),
            )),
        })
    }

    /// Drops what neither `viewed` shows nor was asked for lately.
    pub fn tidy(&mut self, viewed: &BTreeSet<Sides>) {
        let idle: Vec<Sides> = self
            .used
            .iter()
            .filter(|s| !viewed.contains(s))
            .cloned()
            .collect();
        for sides in idle.iter().take(idle.len().saturating_sub(KEPT)) {
            self.known.remove(sides);
            self.used.retain(|s| s != sides);
        }
    }

    /// The repository changed: what a revision names has to be looked up again.
    pub fn forget(&mut self) {
        for known in self.known.values_mut() {
            known.generation = u64::MAX;
        }
    }
}
