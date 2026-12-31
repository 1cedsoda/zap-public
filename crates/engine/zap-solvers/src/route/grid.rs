//! [`GridRouter`]: negotiated-congestion routing (PathFinder) over a square grid with 45° moves and vias.
//!
//! The grid covers the outline's bounding box on multiples of the pitch, so routes land on round
//! coordinates. Every obstacle is rasterized once per radius class ([`crate::route::raster`]); a cell is blocked
//! for a request when a copper disc of radius `width / 2 + clearance` (plus a margin for the steps between
//! cell centres) at its centre would touch another net's copper or the board edge. The cells of both ends
//! are always free (a pad's own cell may sit inside a neighbour's clearance at fine pitch).
//!
//! Requests of the same nets form a *group* (they never obstruct each other). Groups are routed in a
//! canonical order: higher priority first, then shorter first, then by net and coordinates; so the result
//! depends on the set of requests, not on the order they come in. In the first round every group is routed
//! with the routes of the others as a soft cost; each later round raises that cost, adds history cost where
//! routes still overlap, and rips up and reroutes only the groups that overlap others. When rounds run out,
//! the groups still in conflict are rerouted once more with the others' routes as hard obstacles; what then
//! finds no way is [`Unrouted::NoPath`]. Each found path is pulled taut ([`crate::route::smooth`]) through cells
//! nobody else uses before it counts.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use zap_base::num::{Nm, Point2};
use zap_geom::board::distances::{Apart, Distances, Group};

use crate::route::geom::group_of;
use crate::route::memo::{Frame, Hasher, Memo};
use crate::route::raster;
use crate::route::raster::{Radius, Raster, ViaKeepout};
use crate::route::related::{Bars, direction};
use crate::route::search::{Confined, Neck, Query, STRAIGHT, Search, ViaUse, via_index};
use crate::route::smooth;
use crate::route::smooth::Ij;
use crate::route::{
    Obstacle, Piece, Problem, Request, Route, RouteVia, Router, Unrouted, ViaArea, ViaChoice, ViaRule,
    between,
};

mod stamp;
#[cfg(test)]
mod tests;

use stamp::{Stamp, rows};

/// The grid pitch of [`GridRouter::default`].
pub const DEFAULT_PITCH: Nm = Nm(100_000);
/// The most cells (per layer) [`GridRouter::default`] searches: 200 mm × 200 mm at the default pitch (about 40
/// bytes per cell for a board of one track width and one via).
pub const MAX_CELLS: u64 = 4_000_000;
/// How far from an end a request that cannot leave its pad at its own width keeps its neck width: past the
/// pad's own length and its neighbours' clearance at fine pitch, after which the full width fits.
pub const NECK_REACH: Nm = Nm(1_000_000);
/// How far a via's copper stays from any pad's copper (a web of solder mask between them).
const VIA_PAD_GAP: i64 = 100_000;
/// History cost added per round to a cell where routes still overlap.
const HISTORY_STEP: u32 = 3 * STRAIGHT;
/// The search window around the ends, in cells, at least.
const WINDOW: i64 = 40;
/// Boards up to this many cells per layer search the whole board when the windows find no way.
const FULL_SEARCH_CELLS: usize = 1_000_000;
/// The key of via spacing in a coverage entry (instead of a radius class).
const VIA_KEY: usize = 255;
/// How many orders the last, hard pass tries for the groups still in conflict.
const SETTLE_ATTEMPTS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridRouter {
    pub pitch: Nm,
    pub max_cells: u64,
    /// The extra cost of a 45° bend, in tenths of a pitch.
    pub bend_cost: u32,
    /// Rounds of negotiation before the remaining conflicts are settled with hard obstacles.
    pub rounds: u32,
}

impl Default for GridRouter {
    fn default() -> GridRouter {
        GridRouter {
            pitch: DEFAULT_PITCH,
            max_cells: MAX_CELLS,
            bend_cost: 4,
            rounds: 20,
        }
    }
}

/// A request as the grid sees it.
struct Info {
    index: usize,
    class: usize,
    /// By the number of the area, the via between each two layers ([`via_index`]); empty for a request without vias.
    via_uses: Vec<Vec<Option<ViaUse>>>,
    via_cost: u32,
    nets: Vec<u32>,
    start: usize,
    goal: usize,
    start_layers: Vec<usize>,
    goal_layers: Vec<usize>,
    layers: Vec<usize>,
    half_width: i64,
    width: Nm,
    clearance: i64,
    /// The least distance between this request's vias and any other via.
    via_spacing: i64,
    priority: u32,
    window: (i64, i64, i64, i64),
    /// The neck near the ends the track cannot leave at its own width.
    neck: Option<Neck>,
    confined: Confined,
    /// What voltages ask of its nets.
    group: Group,
    bars: Bars,
}

impl Info {
    fn necked(&self, p: Ij) -> bool {
        self.neck.as_ref().is_some_and(|n| n.covers(p))
    }

    /// The radius class of the track at `cell`.
    fn class_at(&self, raster: &Raster, cell: usize) -> usize {
        match &self.neck {
            Some(n) if n.covers(raster.ij(cell)) => n.class,
            _ => self.class,
        }
    }
}
/// A found path: runs of corners (grid coordinates) per layer index, joined by vias.
type Runs = Vec<(usize, Vec<Ij>)>;
/// A via of a path: its cell and what it takes there.
type ViaCell = (usize, ViaUse);

/// The extra radius that keeps the copper between two cell centres clear when both centres are: a disc
/// at a centre clear by `r + m` keeps the segment to a neighbour (at most `pitch * √2` away) clear by `r`
/// when `(r + m)² >= r² + pitch² / 2`.
pub(crate) fn margin(r: i64, pitch: i64) -> i64 {
    let p2 = i128::from(pitch) * i128::from(pitch);
    i64::try_from(p2 / (4 * i128::from(r.max(1)))).unwrap_or(pitch) + 1
}

/// The first of the groups of which the same is asked as of `group`, beyond the clearance a route keeps anyway: routes that
/// need the same share their cells.
fn alike(distances: Option<&Distances>, group: Group, clearance: Nm) -> Group {
    let Some(d) = distances else { return 0 };
    let beyond = |of: Group| -> Vec<Apart> {
        let others = (0..d.groups()).flat_map(|other| {
            [(false, false), (false, true), (true, false)]
                .map(|(inside, pad)| d.from_track(of, other, inside, pad))
        });
        let beyond = |a: Apart| {
            if a.widest() > clearance {
                a
            } else {
                Apart::default()
            }
        };
        others.map(beyond).collect()
    };
    let own = beyond(group);
    (0..group).find(|g| beyond(*g) == own).unwrap_or(group)
}
fn pack(k: usize, l: usize, cell: usize) -> u64 {
    ((k as u64) << 56) | ((l as u64) << 48) | cell as u64
}

fn unpack(v: u64) -> (usize, usize, usize) {
    (
        usize::try_from(v >> 56).unwrap_or(0),
        usize::try_from((v >> 48) & 0xff).unwrap_or(0),
        usize::try_from(v & 0xffff_ffff_ffff).unwrap_or(0),
    )
}

struct Session<'a> {
    router: &'a GridRouter,
    distances: Option<&'a Distances>,
    raster: Raster,
    /// Where the copper of the group being routed is added up ([`Session::coverage`]).
    stamp: Stamp,
    infos: Vec<Info>,
    /// `[layer][cell]`: the net id + 1 of the pad covering the cell, 0 for none.
    pads: Vec<Vec<u32>>,
    /// `[cell]`: how many vias are closer than their spacing to a via there.
    vias: Vec<u16>,
    /// The cells of the vias the group being routed has put down so far (sorted): a via there is shared.
    shared: Vec<usize>,
    hist: Vec<Vec<u32>>,
    found: Vec<Option<Runs>>,
    dead: Vec<bool>,
    search: Search,
    /// Search results of earlier batches.
    memo: Option<&'a mut Memo>,
    /// [`fixed_words`], when there is a memo.
    fixed: Vec<u64>,
}

impl Session<'_> {
    /// The cell is an end, or on the request's own pad right at one: routes of others there are no conflict of its own.
    fn exempt(&self, info: &Info, l: usize, cell: usize) -> bool {
        (cell == info.start && info.start_layers.contains(&l))
            || (cell == info.goal && info.goal_layers.contains(&l))
            || (self.pads[l][cell]
                .checked_sub(1)
                .is_some_and(|n| info.nets.binary_search(&n).is_ok())
                && (self.raster.by_end(cell, info.start) || self.raster.by_end(cell, info.goal)))
    }

    #[allow(clippy::too_many_arguments)]
    fn query<'q>(
        bend_cost: u32,
        pads: &'q [Vec<u32>],
        vias: &'q [u16],
        shared: &'q [usize],
        info: &'q Info,
        pres: u32,
        hard: bool,
        window: (i64, i64, i64, i64),
    ) -> Query<'q> {
        Query {
            class: info.class,
            via_uses: &info.via_uses,
            via_cost: info.via_cost,
            bend_cost,
            nets: &info.nets,
            start: info.start,
            goal: info.goal,
            start_layers: &info.start_layers,
            goal_layers: &info.goal_layers,
            layers: &info.layers,
            pads,
            vias,
            shared,
            pres,
            hard,
            priority: info.priority,
            window,
            neck: info.neck.as_ref(),
            confined: &info.confined,
            bars: &info.bars,
        }
    }

    /// Routes request `i` against the current congestion, smoothed; `None` when no way exists.
    fn find(&mut self, i: usize, pres: u32, hard: bool) -> Option<Runs> {
        let info = &self.infos[i];
        let full = (
            0,
            0,
            i64::try_from(self.raster.nx).unwrap_or(1) - 1,
            i64::try_from(self.raster.ny).unwrap_or(1) - 1,
        );
        // The window around the ends, then three times as wide; the whole board only while it is not
        // large (on a large board a link that needs a wider detour than that counts as blocked).
        let (i0, j0, i1, j1) = info.window;
        let (wx, wy) = (i1 - i0, j1 - j0);
        let wide = (
            (i0 - wx).max(full.0),
            (j0 - wy).max(full.1),
            (i1 + wx).min(full.2),
            (j1 + wy).min(full.3),
        );
        let last = if self.raster.cells() <= FULL_SEARCH_CELLS {
            full
        } else {
            wide
        };
        let key = self.memo.is_some().then(|| self.key(info, pres, hard));
        let kept = key
            .zip(self.memo.as_deref_mut())
            .and_then(|(key, memo)| memo.get(key).map(|e| (std::mem::take(&mut e.cells), e.content)));
        if let (Some(key), Some((cells, content))) = (key, kept) {
            let same = self.cells_content(info, &cells) == content;
            if let Some(memo) = self.memo.as_deref_mut()
                && let Some(entry) = memo.get(key)
            {
                entry.cells = cells;
                if same {
                    let result = entry.result.clone();
                    memo.hits += 1;
                    return result;
                }
            }
        }
        let found = self.search_and_pull(i, pres, hard, [wide, last]);
        if let Some(key) = key {
            let cells = found.1;
            let content = self.cells_content(&self.infos[i], &cells);
            let Some(memo) = self.memo.as_deref_mut() else {
                return found.0;
            };
            memo.misses += 1;
            memo.put(key, cells, content, found.0.clone());
        }
        found.0
    }

    /// The search of [`Session::find`] and the smoothing of its path, with the cells whose content they read.
    fn search_and_pull(
        &mut self,
        i: usize,
        pres: u32,
        hard: bool,
        [wide, last]: [(i64, i64, i64, i64); 2],
    ) -> (Option<Runs>, Vec<u32>) {
        let info = &self.infos[i];
        self.search.touched.clear();
        let mut path = None;
        let mut tried = Vec::new();
        for window in [info.window, wide, last] {
            if tried.contains(&window) {
                continue;
            }
            tried.push(window);
            let q = Session::query(
                self.router.bend_cost,
                &self.pads,
                &self.vias,
                &self.shared,
                info,
                pres,
                hard,
                window,
            );
            path = self.search.run(&self.raster, &self.hist, &q);
            if path.is_some() {
                break;
            }
        }
        let raster = &self.raster;
        let mut read: Vec<u32> = Vec::new();
        for &cell in &self.search.touched {
            let (ci, cj) = raster.ij(cell);
            for dj in -1..=1 {
                for di in -1..=1 {
                    if let Some(c) = raster.cell(ci + di, cj + dj) {
                        read.push(u32::try_from(c).unwrap_or(u32::MAX));
                    }
                }
            }
        }
        let Some(path) = path else {
            read.sort_unstable();
            read.dedup();
            return (None, read);
        };
        // Split at the vias, then pull each run taut through cells nobody else uses.
        let mut runs: Vec<(usize, Vec<Ij>)> = Vec::new();
        for (cell, l) in path {
            let ij = self.raster.ij(cell);
            match runs.last_mut() {
                Some((rl, cells)) if *rl == l => cells.push(ij),
                _ => runs.push((l, vec![ij])),
            }
        }
        let pulled = std::cell::RefCell::new(Vec::new());
        let runs = Some(
            runs.into_iter()
                .map(|(l, cells)| {
                    let free = |p: Ij, step: Ij| {
                        raster.cell(p.0, p.1).is_some_and(|c| {
                            pulled.borrow_mut().push(u32::try_from(c).unwrap_or(u32::MAX));
                            let end = (c == info.start && info.start_layers.contains(&l))
                                || (c == info.goal && info.goal_layers.contains(&l));
                            info.confined.allows(l, p)
                                && !info
                                    .bars
                                    .stops(raster, l, c, direction(step), [info.start, info.goal])
                                && (end || raster.passable(info.class_at(raster, c), l, c, &info.nets))
                                && (self.exempt(info, l, c)
                                    || raster.classes[info.class_at(raster, c)].occ[l][c] == 0)
                        })
                    };
                    (l, smooth::pull(&cells, &free))
                })
                .collect(),
        );
        read.extend(pulled.into_inner());
        read.sort_unstable();
        read.dedup();
        (runs, read)
    }

    /// The memo key of a search: everything it depends on besides the grid inside its window.
    fn key(&self, info: &Info, pres: u32, hard: bool) -> u128 {
        let mut h = Hasher::default();
        let usizes = |h: &mut Hasher, v: &[usize]| {
            h.word(v.len() as u64);
            v.iter().for_each(|x| h.word(*x as u64));
        };
        h.word(info.class as u64);
        h.word(info.via_uses.len() as u64);
        for via in info.via_uses.iter().flatten() {
            h.word(via.map_or(0, |v| v.class as u64 + 1));
            h.word(via.map_or(0, |v| ((v.low as u64) << 32) | v.high as u64));
        }
        h.word(u64::from(info.via_cost));
        h.word(u64::from(self.router.bend_cost));
        h.word(info.nets.len() as u64);
        info.nets.iter().for_each(|n| h.word(u64::from(*n)));
        h.word(info.start as u64);
        h.word(info.goal as u64);
        usizes(&mut h, &info.start_layers);
        usizes(&mut h, &info.goal_layers);
        usizes(&mut h, &info.layers);
        h.word(u64::from(info.priority));
        for v in [info.window.0, info.window.1, info.window.2, info.window.3] {
            h.int(v);
        }
        usizes(&mut h, &info.confined.layers);
        for (l, end, reach) in &info.confined.ends {
            h.word(*l as u64);
            [end.0, end.1, *reach].into_iter().for_each(|v| h.int(v));
        }
        if let Some(n) = &info.neck {
            h.word(n.class as u64 + 1);
            h.int(n.half_width);
            h.int(n.reach);
            for e in &n.ends {
                h.int(e.0);
                h.int(e.1);
            }
        } else {
            h.word(0);
        }
        h.word(info.bars.key as u64);
        h.word((info.bars.key >> 64) as u64);
        h.word(u64::from(pres));
        h.word(u64::from(hard));
        usizes(&mut h, &self.shared);
        h.finish()
    }

    /// The vias of the request at `cell`.
    fn uses_at<'i>(&self, info: &'i Info, cell: usize) -> Option<&'i Vec<Option<ViaUse>>> {
        info.via_uses.get(usize::from(*self.raster.area.get(cell)?))
    }

    /// The cells (with layer) of the runs and the via cells.
    fn cells_of(&self, runs: &Runs, info: &Info) -> (Vec<(usize, usize)>, Vec<ViaCell>) {
        let mut cells = Vec::new();
        let mut vias = Vec::new();
        for (n, (l, corners)) in runs.iter().enumerate() {
            for w in corners.windows(2) {
                smooth::walk(w[0], w[1], |p| {
                    if let Some(c) = self.raster.cell(p.0, p.1) {
                        cells.push((*l, c));
                    }
                    true
                });
            }
            if corners.len() == 1
                && let Some(c) = self.raster.cell(corners[0].0, corners[0].1)
            {
                cells.push((*l, c));
            }
            if n > 0
                && let (Some(first), Some((pl, _))) = (corners.first(), runs.get(n - 1))
                && let Some(c) = self.raster.cell(first.0, first.1)
                && let Some(Some(via)) = self
                    .uses_at(info, c)
                    .and_then(|uses| uses.get(via_index(self.raster.layers.len(), *pl, *l)))
            {
                vias.push((c, *via));
            }
        }
        (cells, vias)
    }

    /// The cells closer than the via spacing to a via of request `i` (keyed [`VIA_KEY`]).
    fn via_cover(&mut self, i: usize) -> Vec<u64> {
        let Some(runs) = &self.found[i] else {
            return Vec::new();
        };
        let (_, vias) = self.cells_of(runs, &self.infos[i]);
        let disc = self.raster.disc(self.infos[i].via_spacing).to_vec();
        let mut out = Vec::new();
        for (c, _) in vias {
            if self.shared.binary_search(&c).is_ok() {
                continue;
            }
            let (ci, cj) = self.raster.ij(c);
            for &(di, dj) in &disc {
                if let Some(n) = self.raster.cell(ci + i64::from(di), cj + i64::from(dj)) {
                    out.push(pack(VIA_KEY, 0, n));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
    /// By the index of a layer.
    fn is_inside(&self, layer: usize) -> bool {
        let layer = self.raster.layers.get(layer);
        self.distances.zip(layer).is_some_and(|(d, l)| d.is_inside(*l))
    }

    /// The radius of the class beside a route, on outer and on inner layers: the larger of the two clearances counts, as
    /// for the copper that was there before. Between two routes the distance along the surface is kept straight: a slot
    /// between them does not count here.
    fn radii_beside(&self, class: usize, route: &Info) -> [i64; 2] {
        let radius = self.raster.classes[class].radius;
        [false, true].map(|inside| {
            let asked = self.distances.map_or(Nm::ZERO, |d| {
                d.from_track(radius.group, route.group, inside, false).widest()
            });
            radius.copper + (asked.0.max(route.clearance) - radius.clearance).max(0)
        })
    }

    /// Every (class, layer, cell) a disc of that class would touch the group's copper on, sorted.
    fn coverage(&mut self, group: &[usize]) -> Vec<u64> {
        let pitch = self.raster.pitch;
        let laid: Vec<_> = group
            .iter()
            .filter_map(|&i| Some((i, self.cells_of(self.found[i].as_ref()?, &self.infos[i]))))
            .collect();
        let mut out = Vec::new();
        for k in 0..self.raster.classes.len() {
            // Of each route and each of its vias, by where the layer is; of a route by its width as well.
            let mut discs = Vec::new();
            for (i, (_, vias)) in &laid {
                let info = &self.infos[*i];
                let radii = self.radii_beside(k, info);
                let necked = info.neck.as_ref().map_or(info.half_width, |n| n.half_width);
                let widths = [info.half_width, necked];
                let tracks = radii.map(|radius| {
                    widths.map(|half| {
                        let rho = radius + half;
                        rows(self.raster.disc(rho + margin(rho, pitch)))
                    })
                });
                let pads = vias
                    .iter()
                    .map(|(_, via)| radii.map(|radius| rows(self.raster.disc(radius + via.radius))));
                discs.push((tracks, pads.collect::<Vec<_>>()));
            }
            for l in 0..self.raster.layers.len() {
                let inside = usize::from(self.is_inside(l));
                for ((i, (cells, vias)), (tracks, pads)) in laid.iter().zip(&discs) {
                    for (_, c) in cells.iter().filter(|(on, _)| *on == l) {
                        let at = self.raster.ij(*c);
                        let necked = usize::from(self.infos[*i].necked(at));
                        self.stamp.disc(at, &tracks[inside][necked]);
                    }
                    for ((c, via), pad) in vias.iter().zip(pads) {
                        if (via.low..=via.high).contains(&l) {
                            self.stamp.disc(self.raster.ij(*c), &pad[inside]);
                        }
                    }
                }
                self.stamp.take(|cell| out.push(pack(k, l, cell)));
            }
        }
        out
    }

    fn add(&mut self, cover: &[u64], up: bool) {
        for v in cover {
            let (k, l, c) = unpack(*v);
            let o = if k == VIA_KEY {
                &mut self.vias[c]
            } else {
                &mut self.raster.classes[k].occ[l][c]
            };
            *o = if up {
                o.saturating_add(1)
            } else {
                o.saturating_sub(1)
            };
        }
    }

    /// The cells where a route of the group overlaps another group's copper.
    /// The cells where a route of the group overlaps another group's copper, as `(class, layer, cell)`.
    fn conflicts(&self, group: &[usize]) -> Vec<(usize, usize, usize)> {
        let mut out = Vec::new();
        for &i in group {
            let Some(runs) = &self.found[i] else { continue };
            let info = &self.infos[i];
            let (cells, vias) = self.cells_of(runs, info);
            for (l, c) in cells {
                let k = info.class_at(&self.raster, c);
                if !self.exempt(info, l, c) && self.raster.classes[k].occ[l][c] > 1 {
                    out.push((k, l, c));
                }
            }
            for (c, via) in vias {
                if self.vias[c] > 1 {
                    out.push((VIA_KEY, 0, c));
                }
                let occ = &self.raster.classes[via.class].occ;
                for (l, layer) in occ.iter().enumerate().take(via.high + 1).skip(via.low) {
                    if layer[c] > 1 {
                        out.push((via.class, l, c));
                    }
                }
            }
        }
        out
    }

    fn route_group(&mut self, group: &[usize], cover: &mut Vec<u64>, pres: u32, hard: bool) {
        let old = std::mem::take(cover);
        self.add(&old, false);
        let mut via_cover = Vec::new();
        self.shared.clear();
        for &i in group {
            if self.dead[i] {
                continue;
            }
            self.found[i] = self.find(i, pres, hard);
            if self.found[i].is_none() && !hard {
                // No way even through the others' routes: blocked for good.
                self.dead[i] = true;
            }
            // Vias keep their spacing within the group too, so they count at once; a via of the group
            // on the same cell is shared (counted once).
            let spaced = self.via_cover(i);
            self.add(&spaced, true);
            via_cover.extend(spaced);
            if let Some(runs) = &self.found[i] {
                let (_, vias) = self.cells_of(runs, &self.infos[i]);
                self.shared.extend(vias.into_iter().map(|v| v.0));
                self.shared.sort_unstable();
                self.shared.dedup();
            }
        }
        *cover = self.coverage(group);
        self.add(cover, true);
        cover.extend(via_cover);
        // Sorted but for the few cells of the vias.
        cover.sort();
    }
}

/// The per-cell words of everything a search reads that a batch does not change: the obstacle raster of
/// every radius class (with the nets of shared cells), the pad map on every layer, the via keep-out and the area.
fn fixed_words(raster: &Raster, pads: &[Vec<u32>]) -> Vec<u64> {
    let mut words = vec![0u64; raster.cells()];
    for (c, w) in words.iter_mut().enumerate() {
        let mut h = Hasher::default();
        for l in 0..raster.layers.len() {
            for class in &raster.classes {
                let owner = class.owner[l][c];
                h.word(u64::from(owner));
                if owner == raster::MULTI {
                    class
                        .multi
                        .get(&(l, c))
                        .into_iter()
                        .flatten()
                        .for_each(|n| h.word(u64::from(*n)));
                }
            }
            h.word(u64::from(pads[l][c]));
        }
        h.word(u64::from(raster.no_via.get(c).copied().unwrap_or(false)));
        h.word(u64::from(raster.area.get(c).copied().unwrap_or(0)));
        *w = h.finish() as u64;
    }
    words
}
impl Session<'_> {
    /// A hash of everything a search of `info` reads at `cells`: the fixed words ([`fixed_words`]), the
    /// occupancy of its radius classes and the history cost on every layer, and the via counts.
    fn cells_content(&self, info: &Info, cells: &[u32]) -> u128 {
        let raster = &self.raster;
        let mut h = Hasher::default();
        let mut classes = vec![info.class];
        classes.extend(info.via_uses.iter().flatten().flatten().map(|v| v.class));
        classes.extend(info.neck.as_ref().map(|n| n.class));
        classes.sort_unstable();
        classes.dedup();
        h.word(cells.len() as u64);
        for &c in cells {
            let c = c as usize;
            h.word(c as u64);
            h.word(self.fixed.get(c).copied().unwrap_or(u64::MAX));
            for l in 0..raster.layers.len() {
                for &k in &classes {
                    h.word(u64::from(raster.classes[k].occ[l][c]));
                }
                h.word(u64::from(self.hist[l][c]));
            }
            h.word(u64::from(self.vias.get(c).copied().unwrap_or(u16::MAX)));
        }
        h.finish()
    }
}
/// The groups in conflict: those whose routes overlap another group's copper, and the groups whose copper
/// they overlap (an end inside its own pad does not see the overlap that the other side sees).
fn in_conflict(session: &Session<'_>, groups: &[Vec<usize>], cover: &[Vec<u64>]) -> Vec<bool> {
    let mut flags = vec![false; groups.len()];
    for (g, members) in groups.iter().enumerate() {
        let hits = session.conflicts(members);
        if hits.is_empty() {
            continue;
        }
        flags[g] = true;
        for (k, l, c) in hits {
            let key = pack(k, l, c);
            for (h, other) in cover.iter().enumerate() {
                if h != g && other.binary_search(&key).is_ok() {
                    flags[h] = true;
                }
            }
        }
    }
    flags
}
/// The cell an end starts from: the nearest cell to `p` if a track may sit there, else the nearest cell
/// within two pitches that lies on the end's own pad and is free (a pad centre off the grid next to a
/// fine-pitch neighbour). `None` when the end is on a pad of its own and no such cell exists: the track is
/// too wide for the pad's neighbourhood. Else the nearest cell anyway (it is always let through).
fn end_cell(
    raster: &Raster,
    pads: &[Vec<u32>],
    k: usize,
    nets: &[u32],
    layers: &[usize],
    p: Point2,
    nearest: usize,
) -> Option<usize> {
    let free = |c: usize| layers.iter().any(|&l| raster.passable(k, l, c, nets));
    if free(nearest) {
        return Some(nearest);
    }
    let own = |c: usize| {
        layers.iter().any(|&l| {
            pads[l][c]
                .checked_sub(1)
                .is_some_and(|n| nets.binary_search(&n).is_ok())
        })
    };
    let (ci, cj) = raster.ij(nearest);
    let d2 = |c: usize| {
        let q = raster.center(c);
        let (dx, dy) = (i128::from(q.x.0 - p.x.0), i128::from(q.y.0 - p.y.0));
        dx * dx + dy * dy
    };
    let mut best: Option<(i128, usize)> = None;
    let mut on_pad = false;
    for dj in -2..=2 {
        for di in -2..=2 {
            let cell = raster.cell(ci + di, cj + dj);
            on_pad |= cell.is_some_and(own);
            if let Some(c) = cell
                && own(c)
                && free(c)
                && best.is_none_or(|b| (d2(c), c) < b)
            {
                best = Some((d2(c), c));
            }
        }
    }
    match best {
        Some(b) => Some(b.1),
        None if on_pad => None,
        None => Some(nearest),
    }
}
/// Drops vertices that lie on the line through their neighbours.
fn simplify(points: Vec<Point2>, widths: Vec<Nm>) -> (Vec<Point2>, Vec<Nm>) {
    let mut out: Vec<Point2> = Vec::with_capacity(points.len());
    let mut ws: Vec<Nm> = Vec::with_capacity(widths.len());
    for (k, p) in points.into_iter().enumerate() {
        // The width of the segment that ends at `p`.
        let w = k.checked_sub(1).and_then(|s| widths.get(s)).copied();
        if out.last() == Some(&p) {
            continue;
        }
        if out.len() >= 2 && ws.last().copied() == w {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let cross = (i128::from(b.x.0) - i128::from(a.x.0)) * (i128::from(p.y.0) - i128::from(a.y.0))
                - (i128::from(b.y.0) - i128::from(a.y.0)) * (i128::from(p.x.0) - i128::from(a.x.0));
            let forward = (i128::from(b.x.0) - i128::from(a.x.0)) * (i128::from(p.x.0) - i128::from(b.x.0))
                + (i128::from(b.y.0) - i128::from(a.y.0)) * (i128::from(p.y.0) - i128::from(b.y.0));
            if cross == 0 && forward >= 0 {
                out.pop();
                ws.pop();
            }
        }
        if let (Some(w), false) = (w, out.is_empty()) {
            ws.push(w);
        }
        out.push(p);
    }
    (out, ws)
}

/// The route of `runs`. An end that starts on a cell of its own pad stops there (the cell's copper is on
/// the pad); otherwise a last link joins the exact end (a node off the grid). A link to a pad centre off
/// the grid would put a track wider than the pad next to its neighbours. Segments in the request's neck
/// zone take the neck width; a run is split where it leaves the zone.
fn to_route(raster: &Raster, request: &Request, runs: &Runs, (from, to): (bool, bool), info: &Info) -> Route {
    let ij_point = |p: Ij| {
        Point2::new(
            Nm(raster.x0 + p.0 * raster.pitch),
            Nm(raster.y0 + p.1 * raster.pitch),
        )
    };
    let neck_width = info.neck.as_ref().map_or(info.width, |n| n.width);
    let width_of = |necked: bool| if necked { neck_width } else { info.width };
    let mut pieces = Vec::new();
    let mut vias = Vec::new();
    let last = runs.len().saturating_sub(1);
    for (n, (l, corners)) in runs.iter().enumerate() {
        // Every cell of the run, and which of them are vertices: the corners and the cells where the
        // neck zone starts or ends.
        let mut cells: Vec<Ij> = Vec::new();
        let mut corner: Vec<bool> = Vec::new();
        for w in corners.windows(2) {
            smooth::walk(w[0], w[1], |p| {
                if cells.last() != Some(&p) {
                    cells.push(p);
                    corner.push(p == w[0] || p == w[1]);
                }
                true
            });
        }
        if cells.is_empty() {
            cells.extend(corners.iter().copied());
            corner.extend(corners.iter().map(|_| true));
        }
        if let Some(c) = corner.first_mut() {
            *c = true;
        }
        let necked: Vec<bool> = cells.iter().map(|p| info.necked(*p)).collect();
        let keep: Vec<usize> = (0..cells.len())
            .filter(|&t| {
                corner[t]
                    || (t > 0 && necked[t] != necked[t - 1])
                    || (t + 1 < cells.len() && necked[t] != necked[t + 1])
            })
            .collect();
        let mut points: Vec<Point2> = keep.iter().map(|&t| ij_point(cells[t])).collect();
        let mut widths: Vec<Nm> = keep
            .windows(2)
            .map(|w| width_of((w[0]..=w[1]).any(|t| necked[t])))
            .collect();
        if n == 0 && from {
            points.insert(0, request.from);
            widths.insert(0, width_of(necked.first().copied().unwrap_or(false)));
        }
        if n == last && to {
            points.push(request.to);
            widths.push(width_of(necked.last().copied().unwrap_or(false)));
        }
        let layer = raster.layers[*l];
        if n > 0
            && let Some(first) = corners.first()
        {
            vias.push(RouteVia {
                at: ij_point(*first),
                from: raster.layers[runs[n - 1].0],
                to: layer,
            });
        }
        let (points, widths) = simplify(points, widths);
        pieces.push(Piece {
            layer,
            points,
            widths,
        });
    }
    Route {
        pieces,
        vias,
        width: info.width,
    }
}

impl Router for GridRouter {
    fn route_all(&self, problem: &Problem<'_>, requests: &[Request]) -> Vec<Result<Route, Unrouted>> {
        self.route_batch(problem, requests, None)
    }

    fn route_all_memo(
        &self,
        problem: &Problem<'_>,
        requests: &[Request],
        memo: &mut Memo,
    ) -> Vec<Result<Route, Unrouted>> {
        self.route_batch(problem, requests, Some(memo))
    }
}

impl GridRouter {
    /// The batch, with search results kept in `memo` when there is one.
    fn route_batch(
        &self,
        problem: &Problem<'_>,
        requests: &[Request],
        mut memo: Option<&mut Memo>,
    ) -> Vec<Result<Route, Unrouted>> {
        let mut results: Vec<Result<Route, Unrouted>> = vec![Err(Unrouted::NoPath); requests.len()];
        if requests.is_empty() {
            return results;
        }
        let pitch = self.pitch.0.max(1);
        let Some((x0, y0, nx, ny)) = raster::frame(problem.edge.outline, pitch) else {
            return vec![Err(Unrouted::OutsideOutline); requests.len()];
        };
        let cells = nx.saturating_mul(ny);
        if cells > self.max_cells {
            return vec![Err(Unrouted::TooLarge { cells }); requests.len()];
        }
        let (nx, ny) = (usize::try_from(nx).unwrap_or(0), usize::try_from(ny).unwrap_or(0));
        let mut layers: Vec<usize> = requests.iter().flat_map(Request::all_layers).collect();
        layers.sort_unstable();
        layers.dedup();
        let mut nets: Vec<&str> = problem
            .obstacles
            .iter()
            .filter_map(|o| o.net.as_deref())
            .chain(requests.iter().flat_map(|r| r.nets.iter().map(String::as_str)))
            .collect();
        nets.sort_unstable();
        nets.dedup();
        let net_id = |n: &str| nets.binary_search(&n).ok().and_then(|i| u32::try_from(i).ok());
        let radius = |half: i64, r: &Request, margin: &dyn Fn(i64) -> i64| {
            let to = |gap: Nm| half + gap.0.max(0);
            let (copper, edge) = (to(r.clearance), to(problem.edge.clearance));
            Radius {
                copper: copper + margin(copper),
                edge: edge + margin(edge),
                clearance: r.clearance.0.max(0),
                group: alike(
                    problem.distances,
                    group_of(problem.distances, &r.nets),
                    r.clearance,
                ),
            }
        };
        let track_radius = |w: Nm, r: &Request| radius(w.0.max(0) / 2, r, &|base| margin(base, pitch));
        let via_radius = |half: i64, r: &Request| radius(half, r, &|_| 0);
        // The copper radii of the vias a request may put down.
        let via_radii = |r: &Request| -> Vec<i64> {
            let rule = r.via.as_ref().filter(|_| r.all_layers().len() > 1);
            let choices = rule.into_iter().flat_map(ViaRule::all);
            choices.map(|c| c.diameter.0.max(0) / 2).collect()
        };
        let mut areas: Vec<&ViaArea> = Vec::new();
        for area in requests
            .iter()
            .filter_map(|r| r.via.as_ref())
            .flat_map(|v| &v.elsewhere)
        {
            if !areas.iter().any(|a| a.pieces == area.pieces) {
                areas.push(area);
            }
        }
        let mut radii: Vec<Radius> = requests
            .iter()
            .flat_map(|r| {
                let tracks = [Some(track_radius(r.width, r)), r.neck.map(|n| track_radius(n, r))];
                let vias = via_radii(r).into_iter().map(|v| via_radius(v, r));
                tracks.into_iter().flatten().chain(vias).collect::<Vec<_>>()
            })
            .collect();
        radii.sort_unstable();
        radii.dedup();
        let via_keepout = requests.iter().flat_map(via_radii).max().map(|areas| ViaKeepout {
            pads: areas + VIA_PAD_GAP,
            areas,
        });
        let raster = Raster::build(
            &problem.edge,
            problem.obstacles,
            &areas,
            (x0, y0, nx, ny),
            pitch,
            layers.clone(),
            &radii,
            &net_id,
            via_keepout,
            problem.distances,
            memo.as_deref_mut(),
        );
        let mut pads = vec![vec![0u32; raster.cells()]; layers.len()];
        for o in problem.obstacles.iter().filter(|o| o.pad) {
            let (Ok(l), Some(n)) = (layers.binary_search(&o.layer), o.net.as_deref().and_then(net_id)) else {
                continue;
            };
            let Some((lo, hi)) = o.shape.bounds(Nm::ZERO) else {
                continue;
            };
            let (Some(a), Some(b)) = (raster.cell_of(lo), raster.cell_of(hi)) else {
                continue;
            };
            let ((i0, j0), (i1, j1)) = (raster.ij(a), raster.ij(b));
            for j in j0..=j1 {
                for i in i0..=i1 {
                    if let Some(c) = raster.cell(i, j)
                        && pads[l][c] == 0
                        && o.shape.within(raster.center(c), Nm::ZERO)
                    {
                        pads[l][c] = n + 1;
                    }
                }
            }
        }
        let index_of = |ls: &[usize]| -> Vec<usize> {
            let mut v: Vec<usize> = ls.iter().filter_map(|l| layers.binary_search(l).ok()).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        // How far from an end its own pad reaches, in cells.
        let pad_reach = |r: &Request, layer: usize, p: Point2| -> i64 {
            let own = |o: &&Obstacle| {
                o.pad && o.layer == layer && o.net.as_ref().is_some_and(|n| r.nets.contains(n))
            };
            let reach = problem.obstacles.iter().filter(own).filter_map(|o| {
                let (lo, hi) = o.shape.bounds(Nm::ZERO)?;
                let inside = lo.x <= p.x && p.x <= hi.x && lo.y <= p.y && p.y <= hi.y;
                let sides = [p.x.0 - lo.x.0, hi.x.0 - p.x.0, p.y.0 - lo.y.0, hi.y.0 - p.y.0];
                inside.then(|| sides.into_iter().max()).flatten()
            });
            reach.max().unwrap_or(0) / pitch
        };
        let mut infos = Vec::new();
        for (index, r) in requests.iter().enumerate() {
            if !problem.edge.contains(r.from) || !problem.edge.contains(r.to) {
                results[index] = Err(Unrouted::OutsideOutline);
                continue;
            }
            let (Some(start), Some(goal)) = (raster.cell_of(r.from), raster.cell_of(r.to)) else {
                results[index] = Err(Unrouted::OutsideOutline);
                continue;
            };
            let (start_layers, goal_layers) = (index_of(&r.from_layers), index_of(&r.to_layers));
            if start_layers.is_empty() || goal_layers.is_empty() {
                continue;
            }
            let mut via_uses = Vec::new();
            if let Some(rule) = r.via.as_ref().filter(|_| !via_radii(r).is_empty()) {
                let table = |choices: &[ViaChoice]| {
                    let mut uses = vec![None; layers.len() * layers.len()];
                    for a in 0..layers.len() {
                        for b in a + 1..layers.len() {
                            let Some(via) = between(choices, layers[a], layers[b]) else {
                                continue;
                            };
                            let half = via.diameter.0.max(0) / 2;
                            let Ok(class) = radii.binary_search(&via_radius(half, r)) else {
                                continue;
                            };
                            uses[via_index(layers.len(), a, b)] = Some(ViaUse {
                                class,
                                radius: half,
                                low: layers.partition_point(|l| *l < via.from),
                                high: layers.partition_point(|l| *l <= via.to).saturating_sub(1),
                            });
                        }
                    }
                    uses
                };
                via_uses.push(table(&rule.choices));
                via_uses.extend(areas.iter().map(|area| {
                    let own = rule.elsewhere.iter().find(|a| a.pieces == area.pieces);
                    table(own.map_or(&rule.choices, |a| &a.choices))
                }));
            }
            let mut nets: Vec<u32> = r.nets.iter().filter_map(|n| net_id(n)).collect();
            nets.sort_unstable();
            nets.dedup();
            // The request's width; near an end it cannot leave at that width, its neck.
            let Ok(class) = radii.binary_search(&track_radius(r.width, r)) else {
                continue;
            };
            let full = (
                end_cell(&raster, &pads, class, &nets, &start_layers, r.from, start),
                end_cell(&raster, &pads, class, &nets, &goal_layers, r.to, goal),
            );
            let (start, goal, neck) = match full {
                (Some(s), Some(g)) => (s, g, None),
                _ => {
                    let Some(nw) = r.neck else {
                        // Too wide to leave its pad: no route.
                        continue;
                    };
                    let Ok(nclass) = radii.binary_search(&track_radius(nw, r)) else {
                        continue;
                    };
                    let s = full
                        .0
                        .or_else(|| end_cell(&raster, &pads, nclass, &nets, &start_layers, r.from, start));
                    let g = full
                        .1
                        .or_else(|| end_cell(&raster, &pads, nclass, &nets, &goal_layers, r.to, goal));
                    let (Some(s), Some(g)) = (s, g) else {
                        continue;
                    };
                    let mut ends = Vec::new();
                    if full.0.is_none() {
                        ends.push(raster.ij(s));
                    }
                    if full.1.is_none() {
                        ends.push(raster.ij(g));
                    }
                    let neck = Neck {
                        class: nclass,
                        half_width: nw.0.max(0) / 2,
                        width: nw,
                        ends,
                        reach: NECK_REACH.0 / pitch,
                    };
                    (s, g, Some(neck))
                }
            };
            let width = r.width;
            let ((si, sj), (gi, gj)) = (raster.ij(start), raster.ij(goal));
            let reach = WINDOW.max((si - gi).abs().max((sj - gj).abs()) / 2);
            let window = (
                (si.min(gi) - reach).max(0),
                (sj.min(gj) - reach).max(0),
                (si.max(gi) + reach).min(i64::try_from(nx).unwrap_or(1) - 1),
                (sj.max(gj) + reach).min(i64::try_from(ny).unwrap_or(1) - 1),
            );
            let mut confined = Confined {
                layers: index_of(&r.confined),
                ends: Vec::new(),
            };
            let ends = [(&start_layers, start, r.from), (&goal_layers, goal, r.to)];
            for (on, cell, p) in ends {
                for &l in on.iter().filter(|l| confined.layers.contains(l)) {
                    let reach = pad_reach(r, layers[l], p) + NECK_REACH.0 / pitch;
                    confined.ends.push((l, raster.ij(cell), reach));
                }
            }
            infos.push(Info {
                confined,
                index,
                class,
                via_cost: r.via.as_ref().map_or(0, |v| v.cost),
                nets,
                start,
                goal,
                layers: if via_uses.is_empty() {
                    Vec::new()
                } else {
                    index_of(&r.all_layers())
                },
                via_uses,
                start_layers,
                goal_layers,
                half_width: width.0.max(0) / 2,
                clearance: r.clearance.0.max(0),
                width,
                via_spacing: r.via.as_ref().map_or(0, |v| v.spacing.0.max(0)),
                priority: r.priority,
                window,
                neck,
                bars: Bars::of(&raster, problem, r),
                group: group_of(problem.distances, &r.nets),
            });
        }
        // Groups by nets, in the canonical order.
        let key = |info: &Info| {
            let r = &requests[info.index];
            let len = (r.from.x.0 - r.to.x.0).abs() + (r.from.y.0 - r.to.y.0).abs();
            (
                Reverse(r.priority),
                len,
                (r.from.x.0, r.from.y.0, r.to.x.0, r.to.y.0),
                (
                    r.width.0,
                    r.clearance.0,
                    info.start_layers.clone(),
                    info.goal_layers.clone(),
                ),
            )
        };
        let mut by_nets: BTreeMap<Vec<u32>, Vec<usize>> = BTreeMap::new();
        for (i, info) in infos.iter().enumerate() {
            by_nets.entry(info.nets.clone()).or_default().push(i);
        }
        let mut groups: Vec<(Vec<u32>, Vec<usize>)> = by_nets.into_iter().collect();
        for (_, members) in &mut groups {
            members.sort_by_key(|i| key(&infos[*i]));
        }
        groups.sort_by(|(na, a), (nb, b)| {
            let first = |m: &Vec<usize>| m.first().map(|i| (key(&infos[*i]).0, key(&infos[*i]).1));
            first(a).cmp(&first(b)).then(na.cmp(nb))
        });
        let groups: Vec<Vec<usize>> = groups.into_iter().map(|(_, m)| m).collect();
        let n = infos.len();
        let nl = layers.len();
        let cells_n = raster.cells();
        if let Some(m) = memo.as_deref_mut() {
            m.use_frame(Frame {
                origin: (raster.x0, raster.y0),
                size: (raster.nx, raster.ny),
                pitch: raster.pitch,
                layers: layers.clone(),
                radii: radii.clone(),
                nets: nets.iter().map(|n| (*n).to_owned()).collect(),
            });
        }
        let fixed = if memo.is_some() {
            fixed_words(&raster, &pads)
        } else {
            Vec::new()
        };
        let mut session = Session {
            router: self,
            distances: problem.distances,
            hist: vec![vec![0; raster.cells()]; nl],
            stamp: Stamp::new(raster.nx, raster.ny),
            raster,
            infos,
            pads,
            vias: vec![0; cells_n],
            shared: Vec::new(),
            found: vec![None; n],
            dead: vec![false; n],
            search: Search::default(),
            fixed,
            memo,
        };
        let mut cover: Vec<Vec<u64>> = vec![Vec::new(); groups.len()];
        let mut todo = vec![true; groups.len()];
        for round in 0..self.rounds.max(1) {
            let pres = 1u32 << round.min(12);
            for (g, members) in groups.iter().enumerate() {
                if todo[g] {
                    session.route_group(members, &mut cover[g], pres, false);
                }
            }
            let todo_next = in_conflict(&session, &groups, &cover);
            for members in &groups {
                for (_, l, c) in session.conflicts(members) {
                    let h = &mut session.hist[l][c];
                    *h = h.saturating_add(HISTORY_STEP);
                }
            }
            todo = todo_next;
            let any = todo.iter().any(|t| *t);
            if !any {
                break;
            }
        }
        // Settle what still overlaps: rip up every group in conflict, then reroute them one by one in the
        // canonical order with everything routed as walls.
        let flags = in_conflict(&session, &groups, &cover);
        let stuck: Vec<usize> = (0..groups.len()).filter(|g| flags[*g]).collect();
        // If a group then finds no way, the walls of the groups settled before it were in the way: try
        // again with the groups that failed first (a few times; the attempt with fewest failures stays).
        let mut order = stuck;
        let mut best: Option<(usize, Vec<Option<Runs>>)> = None;
        for attempt in 0..SETTLE_ATTEMPTS {
            for &g in &order {
                let old = std::mem::take(&mut cover[g]);
                session.add(&old, false);
                for &i in &groups[g] {
                    session.found[i] = None;
                }
            }
            for &g in &order {
                session.route_group(&groups[g], &mut cover[g], 0, true);
            }
            let failed: Vec<usize> = order
                .iter()
                .copied()
                .filter(|g| {
                    groups[*g]
                        .iter()
                        .any(|i| !session.dead[*i] && session.found[*i].is_none())
                })
                .collect();
            if best.as_ref().is_none_or(|b| failed.len() < b.0) {
                best = Some((failed.len(), session.found.clone()));
            }
            if failed.is_empty() || attempt + 1 == SETTLE_ATTEMPTS {
                break;
            }
            let rest: Vec<usize> = order.iter().copied().filter(|g| !failed.contains(g)).collect();
            order = failed;
            order.extend(rest);
        }
        if let Some((_, found)) = best {
            session.found = found;
        }
        for (i, info) in session.infos.iter().enumerate() {
            if let Some(runs) = &session.found[i] {
                let on_pad = |c: usize, ls: &[usize]| {
                    ls.iter().any(|&l| {
                        session.pads[l][c]
                            .checked_sub(1)
                            .is_some_and(|n| info.nets.binary_search(&n).is_ok())
                    })
                };
                let exact = (
                    !on_pad(info.start, &info.start_layers),
                    !on_pad(info.goal, &info.goal_layers),
                );
                results[info.index] = Ok(to_route(
                    &session.raster,
                    &requests[info.index],
                    runs,
                    exact,
                    info,
                ));
            }
        }
        results
    }
}
