//! The id target holds 32-bit indices; scene pick ids are 64-bit. This table maps between them.

use std::collections::{BTreeMap, BTreeSet};

use crate::{PickId, SourceId};

/// What a pixel of the id target shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hit {
    pub pick: PickId,
    /// What made the body that was hit; `None` for an item of a layer, whose source its scene knows by the
    /// point.
    pub source: Option<SourceId>,
}

impl From<PickId> for Hit {
    fn from(pick: PickId) -> Hit {
        Hit { pick, source: None }
    }
}

impl Hit {
    /// What a body is picked as.
    pub fn of(body: &crate::Body) -> Option<Hit> {
        body.pick.map(|pick| Hit {
            pick,
            source: body.source,
        })
    }
}

/// Index 0 means "nothing". An id keeps its index for as long as it stays in the scene, so geometry
/// tessellated earlier and cached stays valid when other ids come and go. Freed indices are reused smallest
/// first, which keeps the assignment deterministic for a given sequence of scenes.
#[derive(Clone, Debug, Default)]
pub(crate) struct PickTable {
    by_id: BTreeMap<Hit, u32>,
    by_index: BTreeMap<u32, Hit>,
    free: BTreeSet<u32>,
    next: u32,
}

impl PickTable {
    /// Makes the table hold exactly `live`: drops ids no longer present, gives new ids an index in id order.
    /// When the 32-bit space is exhausted, further ids get none and are not pickable.
    pub fn sync(&mut self, live: &BTreeSet<Hit>) {
        let dead: Vec<Hit> = self
            .by_id
            .keys()
            .filter(|id| !live.contains(id))
            .copied()
            .collect();
        for id in dead {
            if let Some(index) = self.by_id.remove(&id) {
                self.by_index.remove(&index);
                self.free.insert(index);
            }
        }
        for id in live {
            if self.by_id.contains_key(id) {
                continue;
            }
            let Some(index) = self.allocate() else {
                return;
            };
            self.by_id.insert(*id, index);
            self.by_index.insert(index, *id);
        }
    }

    fn allocate(&mut self) -> Option<u32> {
        if let Some(index) = self.free.pop_first() {
            return Some(index);
        }
        let index = self.next.checked_add(1)?;
        self.next = index;
        Some(index)
    }

    pub fn has(&self, id: Hit) -> bool {
        self.by_id.contains_key(&id)
    }
    /// The index to write for `id`; 0 if it has none.
    pub fn index(&self, id: Hit) -> u32 {
        self.by_id.get(&id).copied().unwrap_or(0)
    }

    pub fn id(&self, index: u32) -> Option<Hit> {
        self.by_index.get(&index).copied()
    }
}

#[cfg(test)]
mod tests;
