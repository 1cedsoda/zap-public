//! How much work the measures did on this thread. A test of what the rules cost compares these numbers: they are the same
//! on every run, every machine and in every build, which a time is not.
//!
//! Each kind is counted by itself, as one corner of a boolean operation takes as long as a hundred entries of a matrix:
//! in one sum the growth of the one would drown in the other.

use std::cell::Cell;
use std::ops::Sub;

use zap_geom::poly;

/// What was counted from the start of the thread on. The work of something is the difference of two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Corners given to boolean operations, offsets and strokes.
    pub corners: u64,
    /// Boxes compared because they lie in the same cell of a grid.
    pub pairs: u64,
    /// Pixels painted and looked at in the sheets of the currents.
    pub pixels: u64,
    /// Entries of matrices used while the currents are solved.
    pub entries: u64,
}

impl Sub for Work {
    type Output = Work;

    fn sub(self, before: Work) -> Work {
        Work {
            corners: self.corners.saturating_sub(before.corners),
            pairs: self.pairs.saturating_sub(before.pairs),
            pixels: self.pixels.saturating_sub(before.pixels),
            entries: self.entries.saturating_sub(before.entries),
        }
    }
}

thread_local! {
    static DONE: Cell<Work> = const { Cell::new(Work { corners: 0, pairs: 0, pixels: 0, entries: 0 }) };
}

fn add(count: usize, to: impl Fn(&mut Work) -> &mut u64) {
    DONE.with(|done| {
        let mut all = done.get();
        let sum = to(&mut all);
        *sum = sum.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        done.set(all);
    });
}

pub(super) fn pairs(count: usize) {
    add(count, |w| &mut w.pairs);
}

pub(super) fn pixels(count: usize) {
    add(count, |w| &mut w.pixels);
}

pub(super) fn entries(count: usize) {
    add(count, |w| &mut w.entries);
}

/// The work of this thread so far.
pub fn done() -> Work {
    Work {
        corners: poly::work::corners(),
        ..DONE.with(Cell::get)
    }
}
