//! [`Memo`]: search results of earlier batches, reused when everything the search would read is the same.
//!
//! A search ([`crate::route::grid`]'s `find`, A* in up to three windows, then pulling the path taut) is a
//! deterministic function of its inputs and of the grid values it reads. The A* reads the grid only at the
//! cells it expands and at their eight neighbours (the obstacle raster of its radius classes, the routes'
//! occupancy, the history cost, the pad and via maps); the pulling reads the cells it asks about. An entry
//! keeps the search's inputs (its key, with the grid of its batch), the cells read, a 128-bit hash of
//! their content and the result. A later search with the same key whose cells hash the same reads the same
//! values at every step (by induction over the steps), so it would run the same steps and is answered from
//! the entry. So a batch gives the same routes with or without a memo, whatever the memo holds (up to a
//! collision of the 128-bit content hash).

use std::collections::BTreeMap;

use crate::route::raster::Radius;
use crate::route::smooth::Ij;

/// The grid every entry of a memo refers to: an entry is only valid for the same frame, layers, radius
/// classes and net numbering. Entries of several grids (the batches of one board) live side by side, keyed
/// with a hash of their grid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    pub origin: (i64, i64),
    pub size: (usize, usize),
    pub pitch: i64,
    pub layers: Vec<usize>,
    pub radii: Vec<Radius>,
    pub nets: Vec<String>,
}

impl Frame {
    fn hash(&self) -> u128 {
        let mut h = Hasher::default();
        for v in [self.origin.0, self.origin.1, self.pitch] {
            h.int(v);
        }
        h.word(self.size.0 as u64);
        h.word(self.size.1 as u64);
        h.word(self.layers.len() as u64);
        self.layers.iter().for_each(|l| h.word(*l as u64));
        h.word(self.radii.len() as u64);
        for r in &self.radii {
            h.int(r.copper);
            h.int(r.edge);
            h.int(r.clearance);
        }
        h.word(self.nets.len() as u64);
        for n in &self.nets {
            h.word(n.len() as u64);
            n.bytes().for_each(|b| h.word(u64::from(b)));
        }
        h.finish()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub cells: Vec<u32>,
    pub content: u128,
    pub result: Option<Vec<(usize, Vec<Ij>)>>,
    used: u64,
}

/// Search results kept between routing batches of one board (see the module documentation). A memo can
/// be dropped or shared between batches at will; it only saves time.
#[derive(Clone, Debug, Default)]
pub struct Memo {
    frame: u128,
    entries: BTreeMap<u128, Entry>,
    /// The cells an obstacle covers at a radius ([`crate::route::raster`]), by shape, radius and frame.
    cells: BTreeMap<u128, (Vec<usize>, u64)>,
    generation: u64,
    /// Searches answered from the memo, and searches run, since it was made.
    pub hits: u64,
    pub misses: u64,
}

impl Memo {
    /// Selects the grid of the following lookups.
    pub(crate) fn use_frame(&mut self, frame: Frame) {
        self.frame = frame.hash();
    }

    fn full(&self, key: u128) -> u128 {
        let mut h = Hasher::default();
        h.word(self.frame as u64);
        h.word((self.frame >> 64) as u64);
        h.word(key as u64);
        h.word((key >> 64) as u64);
        h.finish()
    }

    pub(crate) fn get(&mut self, key: u128) -> Option<&mut Entry> {
        let generation = self.generation;
        let key = self.full(key);
        let entry = self.entries.get_mut(&key)?;
        entry.used = generation;
        Some(entry)
    }

    pub(crate) fn put(
        &mut self,
        key: u128,
        cells: Vec<u32>,
        content: u128,
        result: Option<Vec<(usize, Vec<Ij>)>>,
    ) {
        let key = self.full(key);
        self.entries.insert(
            key,
            Entry {
                cells,
                content,
                result,
                used: self.generation,
            },
        );
    }

    /// Ends a build: forgets the entries neither this build nor the one before used.
    pub fn sweep(&mut self) {
        let keep = self.generation.saturating_sub(1);
        self.entries.retain(|_, e| e.used >= keep);
        self.cells.retain(|_, (_, used)| *used >= keep);
        self.generation += 1;
    }

    pub(crate) fn cells(&mut self, key: u128) -> Option<&[usize]> {
        let generation = self.generation;
        let (cells, used) = self.cells.get_mut(&key)?;
        *used = generation;
        Some(cells)
    }

    pub(crate) fn put_cells(&mut self, key: u128, cells: Vec<usize>) {
        self.cells.insert(key, (cells, self.generation));
    }
    /// How many results the memo holds.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The 128-bit hash of a hashable value ([`Hasher`] fed through [`std::hash::Hasher`]).
pub(crate) fn key_of<T: std::hash::Hash + ?Sized>(value: &T) -> u128 {
    struct Feed(Hasher);
    impl std::hash::Hasher for Feed {
        fn finish(&self) -> u64 {
            self.0.finish() as u64
        }
        fn write(&mut self, bytes: &[u8]) {
            self.0.word(bytes.len() as u64);
            for chunk in bytes.chunks(8) {
                let mut word = [0u8; 8];
                word[..chunk.len()].copy_from_slice(chunk);
                self.0.word(u64::from_le_bytes(word));
            }
        }
    }
    let mut feed = Feed(Hasher::default());
    value.hash(&mut feed);
    feed.0.finish()
}
/// A 128-bit hash of a stream of words: two independent multiply-rotate lanes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hasher(u64, u64);

impl Default for Hasher {
    fn default() -> Hasher {
        Hasher(0x9e37_79b9_7f4a_7c15, 0xc2b2_ae3d_27d4_eb4f)
    }
}

impl Hasher {
    pub fn word(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
        self.1 = (self.1.rotate_left(23) ^ v.wrapping_add(0x1656_67b1_9e37_79f9))
            .wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }

    pub fn int(&mut self, v: i64) {
        self.word(u64::from_ne_bytes(v.to_ne_bytes()));
    }

    pub fn finish(self) -> u128 {
        (u128::from(self.0) << 64) | u128::from(self.1 ^ self.0.rotate_left(32))
    }
}
