//! Boards laid out before, with the copper they have in common held once. From one edit to the next nearly all copper of
//! a board stays, but each layout makes its own.

use std::sync::Arc;

use zap_build::Layout;
use zap_geom::board::Placements;
use zap_geom::board::copper::{CopperGeometry, CopperItem};
use zap_model::fast::FastMap;

#[cfg(test)]
mod tests;

/// About how many pieces of copper a run has.
const RUN: u64 = 256;

type Run = Arc<[CopperItem]>;

/// A layout that is kept.
#[derive(Debug)]
pub(super) struct Board {
    /// Without its copper while that is in `runs`.
    layout: Arc<Layout>,
    /// Its copper, if it is packed.
    runs: Option<Vec<Run>>,
}

impl Board {
    pub fn new(layout: Arc<Layout>) -> Board {
        Board { layout, runs: None }
    }

    pub fn placements(&self) -> &Placements {
        &self.layout.board.placements
    }

    /// The layout, put together again if it was packed.
    pub fn whole(&mut self) -> Arc<Layout> {
        if let Some(runs) = self.runs.take() {
            let copper = runs.iter().flat_map(|run| run.iter()).cloned().collect();
            Arc::make_mut(&mut self.layout).board.copper = copper;
        }
        Arc::clone(&self.layout)
    }
}

/// Packs those of `boards` that nobody else holds: the copper of one that is in use would be there twice.
pub(super) fn pack(boards: &mut [&mut Board]) {
    let mut known: FastMap<u64, Vec<Run>> = FastMap::default();
    for run in boards.iter().filter_map(|board| board.runs.as_ref()).flatten() {
        known.entry(name_of(run)).or_default().push(Arc::clone(run));
    }
    for board in boards.iter_mut().filter(|board| board.runs.is_none()) {
        if let Some(layout) = Arc::get_mut(&mut board.layout) {
            board.runs = Some(runs_of(std::mem::take(&mut layout.board.copper), &mut known));
        }
    }
}

/// `copper` in runs, those of `known` where they are equal. A run ends where a piece of copper says so by itself, so that
/// one more or less before it moves no other end.
fn runs_of(copper: Vec<CopperItem>, known: &mut FastMap<u64, Vec<Run>>) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut open = Vec::new();
    let mut close = |open: &mut Vec<CopperItem>| {
        let same = known.entry(name_of(open)).or_default();
        let run = match same.iter().find(|run| ***run == **open) {
            Some(run) => {
                open.clear();
                Arc::clone(run)
            }
            None => {
                let run: Run = open.drain(..).collect();
                same.push(Arc::clone(&run));
                run
            }
        };
        runs.push(run);
    };
    for item in copper {
        let is_end = mark_of(&item).is_multiple_of(RUN);
        open.push(item);
        if is_end {
            close(&mut open);
        }
    }
    if !open.is_empty() {
        close(&mut open);
    }
    runs
}

fn name_of(run: &[CopperItem]) -> u64 {
    run.iter().fold(0, |name, item| mixed(name ^ mark_of(item)))
}

/// A number from where the piece of copper is: enough to tell most apart, and nothing to read a whole zone for.
fn mark_of(item: &CopperItem) -> u64 {
    let ends = match &item.geometry {
        CopperGeometry::Track { points, .. } => [points.first(), points.last()],
        CopperGeometry::Area(shape) => {
            let ring = shape.polygons().first().map(|p| p.outer().points());
            let ring = ring.unwrap_or_default();
            [ring.first(), ring.get(ring.len() / 2)]
        }
    };
    let numbers = ends.into_iter().flatten().flat_map(|p| [p.x.0, p.y.0]);
    numbers.fold(item.layer as u64, |mark, n| mixed(mark ^ n.cast_unsigned()))
}

/// The bits of `n` spread over all of them (the finalizer of splitmix64).
fn mixed(n: u64) -> u64 {
    let n = n.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let n = (n ^ (n >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let n = (n ^ (n >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    n ^ (n >> 31)
}
