//! How much work boolean operations, offsets and strokes did on this thread. A test of what something costs compares
//! these numbers: they are the same on every run and every machine, which a time is not.

use std::cell::Cell;

thread_local! {
    static CORNERS: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn did(corners: usize) {
    CORNERS.with(|all| {
        all.set(
            all.get()
                .saturating_add(u64::try_from(corners).unwrap_or(u64::MAX)),
        )
    });
}

/// The corners that the engine was given on this thread so far.
pub fn corners() -> u64 {
    CORNERS.with(Cell::get)
}
