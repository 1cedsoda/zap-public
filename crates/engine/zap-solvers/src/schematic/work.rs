//! How much work layouts did on this thread. A test of how the cost grows with the sheet compares these numbers: they are
//! the same on every run and every machine, which a time is not.
//!
//! What can grow faster than the sheet counts: the cells of the grid router and the states it looks at, the pins that the
//! columns are ordered by, and the pairs and searches of the tracks between the columns.

use std::cell::Cell;

thread_local! {
    static STEPS: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn did(steps: usize) {
    STEPS.with(|all| all.set(all.get().saturating_add(u64::try_from(steps).unwrap_or(u64::MAX))));
}

/// The steps of every layout of this thread so far.
pub fn steps() -> u64 {
    STEPS.with(Cell::get)
}
