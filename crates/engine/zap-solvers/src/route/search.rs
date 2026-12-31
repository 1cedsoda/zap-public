//! Weighted A* (heuristic times 1.25) over `(cell, layer)` inside a window of the grid: 45° moves on a
//! layer, vias between layers. A state keeps the direction of its best arrival, so bends cost extra (more
//! for 90° than 45°; a 135° turn costs most, reversing is not allowed). The cost of entering a cell grows with the routes of
//! other nets a disc there would touch (times the present-congestion factor) and with its history; in
//! *hard* mode such cells are not entered at all. Ties are broken by the state index, so the search is
//! deterministic. The arrays are reused between searches (an epoch per search marks valid entries).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::route::raster::Raster;
use crate::route::related::Bars;

pub(crate) const STRAIGHT: u32 = 10;
pub(crate) const DIAGONAL: u32 = 14;
pub(crate) const DIRS: [(i64, i64); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];
/// The direction of a start state.
const NONE: usize = 8;
const NONE_U8: u8 = 8;

/// Where a request narrows to its neck width: within `reach` cells (Chebyshev) of the ends it cannot leave
/// at its own width.
pub(crate) struct Neck {
    pub class: usize,
    pub half_width: i64,
    pub width: zap_base::num::Nm,
    pub ends: Vec<(i64, i64)>,
    pub reach: i64,
}

impl Neck {
    pub fn covers(&self, p: (i64, i64)) -> bool {
        self.ends
            .iter()
            .any(|e| (e.0 - p.0).abs().max((e.1 - p.1).abs()) <= self.reach)
    }
}
/// The layers a route only leaves its ends on, by index, and where that is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Confined {
    pub layers: Vec<usize>,
    /// A layer, the end on it and how many cells (Chebyshev) from the end the route may still be there.
    pub ends: Vec<(usize, (i64, i64), i64)>,
}

impl Confined {
    pub fn allows(&self, l: usize, p: (i64, i64)) -> bool {
        let near = |e: (i64, i64)| (e.0 - p.0).abs().max((e.1 - p.1).abs());
        !self.layers.contains(&l)
            || self
                .ends
                .iter()
                .any(|(on, e, reach)| *on == l && near(*e) <= *reach)
    }
}
/// The via of a request between two layers, by indices into `Raster::layers`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ViaUse {
    /// Its radius class, and the radius without the clearance.
    pub class: usize,
    pub radius: i64,
    /// The layers it takes its room on, both ends included.
    pub low: usize,
    pub high: usize,
}

/// Where [`Query::via_uses`] has the via between two of `layers` layers.
pub(crate) fn via_index(layers: usize, a: usize, b: usize) -> usize {
    a.min(b) * layers + a.max(b)
}

/// What one search looks for.
pub(crate) struct Query<'a> {
    /// The radius class of the track.
    pub class: usize,
    /// By the number of the area ([`Raster::area`]), the via between two layers of the raster ([`via_index`]); empty for
    /// a route without vias.
    pub via_uses: &'a [Vec<Option<ViaUse>>],
    pub via_cost: u32,
    pub bend_cost: u32,
    /// The request's net ids, sorted.
    pub nets: &'a [u32],
    pub start: usize,
    pub goal: usize,
    /// Layer indices (into `Raster::layers`), sorted.
    pub start_layers: &'a [usize],
    pub goal_layers: &'a [usize],
    pub layers: &'a [usize],
    /// `[layer][cell]`: the net id + 1 of the pad covering the cell (0: none); the request's own pads
    /// carry no congestion cost right at its ends.
    pub pads: &'a [Vec<u32>],
    /// `[cell]`: vias a via there would be closer than their spacing to.
    pub vias: &'a [u16],
    /// Cells with a via of the request's own group, which it may share.
    pub shared: &'a [usize],
    /// Present-congestion factor; with `hard`, congested cells are blocked instead.
    pub pres: u32,
    pub hard: bool,
    pub priority: u32,
    /// `(i0, j0, i1, j1)`, inclusive grid coordinates.
    pub window: (i64, i64, i64, i64),
    /// The neck near the ends the track cannot leave at its own width.
    pub neck: Option<&'a Neck>,
    pub confined: &'a Confined,
    pub bars: &'a Bars,
}

#[derive(Default)]
pub(crate) struct Search {
    g: Vec<u32>,
    parent: Vec<u32>,
    epoch: Vec<u32>,
    /// The direction each state was entered in.
    dir: Vec<u8>,
    current: u32,
    /// The cells expanded since the caller last cleared it: a search reads the grid only there and at
    /// their eight neighbours (see [`crate::route::memo`]).
    pub touched: Vec<usize>,
}

impl Query<'_> {
    /// The radius class of the track at `cell`: the neck's near a necked end, else the request's.
    pub fn class_at(&self, raster: &Raster, cell: usize) -> usize {
        match self.neck {
            Some(n) if n.covers(raster.ij(cell)) => n.class,
            _ => self.class,
        }
    }
    fn forced(&self, cell: usize, l: usize) -> bool {
        (cell == self.start && self.start_layers.contains(&l))
            || (cell == self.goal && self.goal_layers.contains(&l))
    }

    /// The extra cost of a disc of class `k` at `cell` on layer `l`, or `None` when it may not go there.
    fn enter(
        &self,
        raster: &Raster,
        hist: &[Vec<u32>],
        k: usize,
        l: usize,
        cell: usize,
        base: u32,
    ) -> Option<u32> {
        let forced = self.forced(cell, l);
        if !forced && !raster.passable(k, l, cell, self.nets) {
            return None;
        }
        let own = self.pads[l][cell]
            .checked_sub(1)
            .is_some_and(|n| self.nets.binary_search(&n).is_ok())
            && (raster.by_end(cell, self.start) || raster.by_end(cell, self.goal));
        let occ = if forced || own {
            0
        } else {
            u32::from(raster.classes[k].occ[l][cell])
        };
        if occ > 0 && self.hard {
            return None;
        }
        let pres = self.pres / (1 + self.priority).max(1);
        Some(
            base.saturating_mul(occ)
                .saturating_mul(pres)
                .saturating_add(hist[l][cell]),
        )
    }
}

fn octile(a: (i64, i64), b: (i64, i64)) -> u32 {
    let dx = u32::try_from(a.0.abs_diff(b.0)).unwrap_or(u32::MAX / 32);
    let dy = u32::try_from(a.1.abs_diff(b.1)).unwrap_or(u32::MAX / 32);
    let (lo, hi) = (dx.min(dy), dx.max(dy));
    (STRAIGHT * (hi - lo)).saturating_add(DIAGONAL * lo)
}

impl Search {
    /// The cheapest path as `(cell, layer index)` from the start to the goal, vias as two consecutive
    /// entries on the same cell; `None` when the window holds none.
    pub fn run(&mut self, raster: &Raster, hist: &[Vec<u32>], q: &Query<'_>) -> Option<Vec<(usize, usize)>> {
        let (i0, j0, i1, j1) = q.window;
        let wnx = usize::try_from(i1 - i0 + 1).ok()?;
        let wny = usize::try_from(j1 - j0 + 1).ok()?;
        let wcells = wnx * wny;
        let nl = raster.layers.len();
        let states = wcells * nl;
        if self.g.len() < states {
            self.g.resize(states, u32::MAX);
            self.parent.resize(states, u32::MAX);
            self.epoch.resize(states, 0);
            self.dir.resize(states, NONE_U8);
        }
        self.current = self.current.wrapping_add(1);
        if self.current == 0 {
            self.epoch.iter_mut().for_each(|e| *e = 0);
            self.current = 1;
        }
        let epoch = self.current;
        let local = |cell: usize| -> Option<usize> {
            let (i, j) = raster.ij(cell);
            if i < i0 || i > i1 || j < j0 || j > j1 {
                return None;
            }
            usize::try_from((j - j0) * (i1 - i0 + 1) + (i - i0)).ok()
        };
        let global = |w: usize| -> Option<usize> {
            let (i, j) = (
                i64::try_from(w % wnx).ok()? + i0,
                i64::try_from(w / wnx).ok()? + j0,
            );
            raster.cell(i, j)
        };
        let state = |w: usize, l: usize| l * wcells + w;
        let to_u32 = |s: usize| u32::try_from(s).unwrap_or(u32::MAX);
        let goal_ij = raster.ij(q.goal);
        let h = |cell: usize, l: usize| -> u32 {
            let via = if q.goal_layers.contains(&l) { 0 } else { q.via_cost };
            let h = octile(raster.ij(cell), goal_ij).saturating_add(via);
            h.saturating_add(h / 4)
        };
        let (Some(ws), Some(_)) = (local(q.start), local(q.goal)) else {
            return None;
        };
        let mut heap = BinaryHeap::new();
        for &l in q.start_layers {
            let s = state(ws, l);
            self.g[s] = 0;
            self.parent[s] = u32::MAX;
            self.epoch[s] = epoch;
            self.dir[s] = NONE_U8;
            heap.push(Reverse((h(q.start, l), 0u32, to_u32(s))));
        }
        let mut found = None;
        while let Some(Reverse((_, gs, s))) = heap.pop() {
            let s = usize::try_from(s).unwrap_or(usize::MAX);
            if self.epoch[s] != epoch || gs > self.g[s] {
                continue;
            }
            let dir = usize::from(self.dir[s]);
            let (l, w) = (s / wcells, s % wcells);
            let Some(cell) = global(w) else { continue };
            self.touched.push(cell);
            if cell == q.goal && q.goal_layers.contains(&l) {
                found = Some(s);
                break;
            }
            let mut relax =
                |ns: usize, nd: usize, ng: u32, ncell: usize, nl: usize, heap: &mut BinaryHeap<_>| {
                    if self.epoch[ns] != epoch || ng < self.g[ns] {
                        self.epoch[ns] = epoch;
                        self.g[ns] = ng;
                        self.parent[ns] = to_u32(s);
                        self.dir[ns] = u8::try_from(nd).unwrap_or(NONE_U8);
                        heap.push(Reverse((ng.saturating_add(h(ncell, nl)), ng, to_u32(ns))));
                    }
                };
            let (ci, cj) = raster.ij(cell);
            for (d, (dx, dy)) in DIRS.iter().enumerate() {
                let (ni, nj) = (ci + dx, cj + dy);
                if ni < i0 || ni > i1 || nj < j0 || nj > j1 || !q.confined.allows(l, (ni, nj)) {
                    continue;
                }
                let base = if dx * dy == 0 { STRAIGHT } else { DIAGONAL };
                let mut cost = base;
                if dir != NONE {
                    let turn = (d + 8 - dir) % 8;
                    cost += match turn.min(8 - turn) {
                        0 => 0,
                        1 => q.bend_cost,
                        2 => 3 * q.bend_cost,
                        3 => 10 * q.bend_cost,
                        _ => continue,
                    };
                }
                let Some(ncell) = raster.cell(ni, nj) else {
                    continue;
                };
                let ends = [q.start, q.goal];
                if q.bars.stops(raster, l, ncell, d, ends) || q.bars.stops(raster, l, cell, d, ends) {
                    continue;
                }
                let Some(extra) = q.enter(raster, hist, q.class_at(raster, ncell), l, ncell, base) else {
                    continue;
                };
                let Some(nw) = local(ncell) else { continue };
                relax(
                    state(nw, l),
                    d,
                    gs.saturating_add(cost).saturating_add(extra),
                    ncell,
                    l,
                    &mut heap,
                );
            }
            if !q.via_uses.is_empty() {
                if raster.no_via.get(cell).copied().unwrap_or(true) {
                    continue;
                }
                let here = raster
                    .area
                    .get(cell)
                    .and_then(|a| q.via_uses.get(usize::from(*a)));
                for &l2 in q.layers {
                    if l2 == l || !q.confined.allows(l2, (ci, cj)) {
                        continue;
                    }
                    let Some(via) = here.and_then(|uses| uses.get(via_index(nl, l, l2)).copied().flatten())
                    else {
                        continue;
                    };
                    let own = u32::from(q.shared.binary_search(&cell).is_ok());
                    let crowd = u32::from(q.vias[cell]).saturating_sub(own);
                    if crowd > 0 && q.hard {
                        continue;
                    }
                    let mut cost = q
                        .via_cost
                        .saturating_add(crowd.saturating_mul(q.pres).saturating_mul(STRAIGHT));
                    let mut ok = true;
                    for span in via.low..=via.high {
                        match q.enter(raster, hist, via.class, span, cell, STRAIGHT) {
                            Some(extra) => cost = cost.saturating_add(extra),
                            None => {
                                ok = false;
                                break;
                            }
                        }
                    }
                    // The track goes on from here at its own width, which may be more than the via's.
                    let track = q.class_at(raster, cell);
                    if ok && raster.classes[track].radius > raster.classes[via.class].radius {
                        match q.enter(raster, hist, track, l2, cell, STRAIGHT) {
                            Some(extra) => cost = cost.saturating_add(extra),
                            None => ok = false,
                        }
                    }
                    if ok {
                        relax(state(w, l2), dir, gs.saturating_add(cost), cell, l2, &mut heap);
                    }
                }
            }
        }
        let mut s = found?;
        let mut path = Vec::new();
        loop {
            let (l, w) = (s / wcells, s % wcells);
            path.push((global(w)?, l));
            let p = self.parent[s];
            if p == u32::MAX {
                break;
            }
            s = usize::try_from(p).ok()?;
        }
        path.reverse();
        Some(path)
    }
}
