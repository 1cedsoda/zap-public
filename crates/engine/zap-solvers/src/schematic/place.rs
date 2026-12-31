//! Automatic arrangement: units, columns and the order within columns (steps 2 and 3 of the design in
//! `rules.rs`), every tie broken by path order.
//!
//! *Units.* Symbols joined by non-rail nets form a unit, arranged on its own and packed with the others
//! later; rails do not join (they are drawn as symbols). A symbol on rails alone is a unit of its own, unless it
//! stands by another one: those are arranged as one symbol (`hosts.rs`, `cluster.rs`).
//!
//! *Columns.* Each connection between two pins on a non-rail net asks for a relative position of the two
//! symbols from the sides of the pins: a right pin wired to a left pin puts the second symbol one column
//! to the right, a right pin wired to a top pin one column to the right and lower, and so on. A
//! breadth-first walk fixes each symbol's column and row hint from the first request that reaches it. It
//! starts at the unit's biggest box, so the sides of the pins of the central part decide where its
//! neighbours go (helpers end up in the column next to the pin they serve); without boxes it starts at
//! the sheet's input ports, then passives, then output ports. A passive from an output of a box back to an
//! input of it (the feedback of an amplifier) goes above the box. Two barycenter sweeps order each column.
//!
//! Stability: a column depends only on the connectivity of the symbol's unit, and the walk visits in path
//! order, so adding or removing a part moves only the symbols reached through it; the barycenter pass may
//! reorder a column it joins. Positions written by the user override all of this.

use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

use crate::schematic::flow;
use crate::schematic::rules::LOOK;
use crate::schematic::work;
use zap_geom::schematic::symbol::{Shape, Sym};
use zap_geom::schematic::{Evidence, NetInfo, Term};
use zap_model::schematic::{Side, SymbolKind};

/// The columns of one unit, in the unit's own symbol indices.
#[derive(Clone, Debug)]
pub(crate) struct Placement {
    /// Column of each symbol.
    pub column: Vec<usize>,
    /// Symbols of each column, top to bottom.
    pub columns: Vec<Vec<usize>>,
    /// Hangs from a line in a lane of its own beside the box that drives the line (see [`Hang`]): its
    /// height follows the line, two squares off it, and the line does not follow it. `Some(true)`: it
    /// stands above its line (its bottom pin on it), `Some(false)`: it hangs below.
    pub lane: Vec<Option<bool>>,
}

/// Symbols arranged together and packed as one block.
#[derive(Clone, Debug)]
pub(crate) struct Unit {
    /// Its symbols, ascending.
    pub members: Vec<usize>,
    /// Its columns, left to right, each top to bottom.
    pub columns: Vec<Vec<usize>>,
}

impl Unit {
    /// The unit's columns in its own indices (positions in `members`).
    pub fn local(&self, lane: &[Option<bool>]) -> Placement {
        let mut column = vec![0usize; self.members.len()];
        let mut columns = Vec::with_capacity(self.columns.len());
        for (c, col) in self.columns.iter().enumerate() {
            let mut local = Vec::with_capacity(col.len());
            for &s in col {
                let i = self.members.binary_search(&s).unwrap_or(0);
                column[i] = c;
                local.push(i);
            }
            columns.push(local);
        }
        Placement {
            column,
            columns,
            lane: self.members.iter().map(|&s| lane[s]).collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Arrangement {
    /// In packing order: as the supply flows (`flow.rs`), then bigger before smaller, then as stated.
    pub units: Vec<Unit>,
    /// The column of each symbol within its unit.
    pub column: Vec<usize>,
    /// Whether each symbol hangs in a lane (see [`Placement::lane`]).
    pub lane: Vec<Option<bool>>,
}

/// Where a symbol whose pin on side `b` is wired to a pin on side `a` of this symbol should go.
fn shift(a: Side, b: Side) -> (i64, i64) {
    use Side::{Bottom, Left, Right, Top};
    match (a, b) {
        (Right, Left) => (1, 0),
        (Left, Right) => (-1, 0),
        (Right, Right) | (Left, Left) | (Bottom, Top) => (0, 1),
        (Top, Bottom) => (0, -1),
        (Right, Top) | (Bottom, Left) => (1, 1),
        (Right, Bottom) | (Top, Left) => (1, -1),
        (Left, Top) | (Bottom, Right) => (-1, 1),
        (Left, Bottom) | (Top, Right) => (-1, -1),
        (Top, Top) | (Bottom, Bottom) => (1, 0),
    }
}

/// An upright passive the walk reached at its top or bottom pin from a side pin of `source`: it hangs from
/// that line (`up`: it stands above it, as a pull-up does).
#[derive(Clone, Copy, Debug)]
struct Hang {
    source: usize,
    /// +1 when it lies right of `source`, -1 left.
    dir: i64,
    up: bool,
    /// The height of the line's pin on `source`, in its own frame.
    line: i64,
}

/// The pins of a symbol on nets that pull: net, pin.
type PinsOnNets = Vec<(usize, usize)>;
/// Whether the passive on `pin` leads from one side of the box `s`, where a pin on the side `side` is on the same net,
/// to the other side of it.
fn feeds_back(
    (syms, nets, member): (&[Sym], &[NetInfo], &[PinsOnNets]),
    (s, side): (usize, Side),
    pin: Term,
) -> bool {
    let across = match side {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
        Side::Top | Side::Bottom => return false,
    };
    let lying = matches!(syms[pin.sym].shape, Shape::Two { vertical: false, .. });
    lying
        && matches!(syms[s].kind, SymbolKind::Part | SymbolKind::Glyph(_))
        && member[pin.sym].iter().any(|&(i, k)| {
            let mut terms = nets[i].terms.iter().take(LOOK);
            k != pin.pin && terms.any(|t| t.sym == s && syms[s].pins[t.pin].side == across)
        })
}

/// `evidence` is of the same symbols.
pub(crate) fn place(syms: &[Sym], nets: &[NetInfo], evidence: &[&Evidence]) -> Arrangement {
    let n = syms.len();
    // The pins of each symbol on pulling (non-rail) nets, in net then pin order. Every pair of pins of
    // different symbols on such a net asks for a relative position; the pairs are never listed, which
    // would be quadratic in the size of a net.
    let mut member: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for (ni, net) in nets.iter().enumerate().filter(|(_, net)| net.rail.is_none()) {
        for t in &net.terms {
            member[t.sym].push((ni, t.pin));
        }
    }

    // Breadth first from the first symbol of each component in start order: the first request that
    // reaches a symbol fixes its position. Expanding a net from one of its pins positions every other
    // symbol on it, so a net is expanded once.
    let mut pos: Vec<Option<(i64, i64)>> = vec![None; n];
    let mut hang: Vec<Option<Hang>> = vec![None; n];
    let mut comp = vec![0usize; n];
    let mut expanded = vec![false; nets.len()];
    let mut comps = 0;
    let rank = |s: usize| -> (u8, Reverse<usize>) {
        match (syms[s].kind, syms[s].pins.first().map(|p| p.side)) {
            (SymbolKind::Part | SymbolKind::Block, _) => (0, Reverse(syms[s].pins.len())),
            (SymbolKind::Port, Some(Side::Right)) => (1, Reverse(0)),
            (SymbolKind::Passive(_) | SymbolKind::Glyph(_), _) => (2, Reverse(0)),
            (SymbolKind::Port, _) => (3, Reverse(0)),
        }
    };
    let mut starts: Vec<usize> = (0..n).collect();
    starts.sort_by_key(|&s| (rank(s), s));
    for start in starts {
        if pos[start].is_some() {
            continue;
        }
        pos[start] = Some((0, 0));
        comp[start] = comps;
        let mut queue = VecDeque::from([start]);
        while let Some(s) = queue.pop_front() {
            let Some(here) = pos[s] else { continue };
            for &(ni, pin) in &member[s] {
                if expanded[ni] {
                    continue;
                }
                expanded[ni] = true;
                work::did(nets[ni].terms.len());
                let side = syms[s].pins[pin].side;
                for b in nets[ni].terms.iter().filter(|b| b.sym != s) {
                    if pos[b.sym].is_none() {
                        let their = syms[b.sym].pins[b.pin].side;
                        let sheet = (syms, nets, &member[..]);
                        let d = if feeds_back(sheet, (s, side), *b) {
                            (0, -1)
                        } else {
                            shift(side, their)
                        };
                        pos[b.sym] = Some((here.0 + d.0, here.1 + d.1));
                        comp[b.sym] = comps;
                        queue.push_back(b.sym);
                        let upright = matches!(syms[b.sym].shape, Shape::Two { vertical: true, .. });
                        if upright
                            && matches!(side, Side::Left | Side::Right)
                            && matches!(their, Side::Top | Side::Bottom)
                        {
                            hang[b.sym] = Some(Hang {
                                source: s,
                                dir: d.0,
                                up: their == Side::Bottom,
                                line: syms[s].pins[pin].at.1,
                            });
                        }
                    }
                }
            }
        }
        comps += 1;
    }

    // Lanes: when two or more symbols hang the same way from lines of one box (pull-ups on an I2C bus,
    // load capacitors on a crystal), stacking them in one column would pull them far from their lines.
    // Instead each gets a column of its own between the box and the column the walk gave them, the
    // ones above the lines paired with the ones below: the highest line nearest the box above, the
    // lowest nearest below, so a hanging wire crosses as few lines as possible.
    let mut laned = vec![false; n];
    let mut major: Vec<i64> = pos.iter().map(|p| p.map_or(0, |p| 2 * p.0)).collect();
    let mut minor = vec![0i64; n];
    // Per line source and direction: (above the line, order key, symbol).
    type Lanes = BTreeMap<(usize, i64), Vec<(bool, i64, usize)>>;
    let mut hanging: Lanes = BTreeMap::new();
    for (s, h) in hang.iter().enumerate() {
        if let Some(h) = h {
            let key = if h.up { -h.line } else { h.line };
            hanging.entry((h.source, h.dir)).or_default().push((h.up, key, s));
        }
    }
    for ((_, dir), mut list) in hanging {
        let ups = list.iter().filter(|h| h.0).count();
        if ups < 2 && list.len() - ups < 2 {
            continue;
        }
        list.sort_unstable();
        let mut next = [0i64; 2];
        for &(up, _, s) in &list {
            let k = &mut next[usize::from(up)];
            laned[s] = true;
            major[s] -= dir;
            minor[s] = *k * dir;
            *k += 1;
        }
    }

    // Units, columns and row hints. Columns are the walk's columns with the lanes between, numbered
    // from the left of each component.
    let mut keys: Vec<(usize, i64, i64)> = (0..n)
        .filter(|&s| pos[s].is_some())
        .map(|s| (comp[s], major[s], minor[s]))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut first_key = vec![0usize; comps];
    for (k, key) in keys.iter().enumerate().rev() {
        first_key[key.0] = k;
    }
    let mut unit = vec![0usize; n];
    let mut column = vec![0usize; n];
    let mut row = vec![0i64; n];
    for (s, p) in pos.iter().enumerate() {
        if let Some(p) = p {
            unit[s] = comp[s];
            let k = keys.binary_search(&(comp[s], major[s], minor[s])).unwrap_or(0);
            column[s] = k.saturating_sub(first_key[comp[s]]);
            row[s] = p.1;
        }
    }
    let mut units: Vec<Unit> = (0..comps)
        .map(|_| Unit {
            members: Vec::new(),
            columns: Vec::new(),
        })
        .collect();
    for s in 0..n {
        let u = &mut units[unit[s]];
        u.members.push(s);
        if u.columns.len() <= column[s] {
            u.columns.resize(column[s] + 1, Vec::new());
        }
        u.columns[column[s]].push(s);
    }
    for u in &mut units {
        for col in &mut u.columns {
            col.sort_by_key(|&s| (row[s], s));
        }
        for from_left in [true, false] {
            sweep(&mut u.columns, nets, &member, from_left);
        }
        // In a lane the symbol above the lines comes first.
        for col in &mut u.columns {
            if col.iter().all(|&s| laned[s]) {
                col.sort_by_key(|&s| (!hang[s].is_some_and(|h| h.up), s));
            }
        }
    }
    let level = flow::levels(nets, evidence, &comp, comps);
    let mut units: Vec<(usize, Unit)> = level.into_iter().zip(units).collect();
    units.sort_by_cached_key(|(level, u)| {
        let first = u.members.iter().map(|&s| (evidence[s].order, s)).min();
        (*level, Reverse(u.members.len()), first)
    });
    let units = units.into_iter().map(|(_, u)| u).collect();
    let lane = (0..n)
        .map(|s| hang[s].filter(|_| laned[s]).map(|h| h.up))
        .collect();
    Arrangement { units, column, lane }
}

/// One barycenter pass over the columns of one unit: each symbol with neighbors in the adjacent column
/// (left when `from_left`) moves to the mean slot of the pins it connects to there. Symbols without such
/// neighbors keep their place.
///
/// A pin's neighbors are all pins of its net in the adjacent column, so the sums are taken per net and
/// column once instead of per pair of pins.
fn sweep(columns: &mut [Vec<usize>], nets: &[NetInfo], member: &[Vec<(usize, usize)>], from_left: bool) {
    let count = columns.len();
    if count < 2 {
        return;
    }
    let order: Vec<usize> = if from_left {
        (1..count).collect()
    } else {
        (0..count - 1).rev().collect()
    };
    // Per net: (sum of `slot · 1024 + pin` over its pins in the adjacent column, their number).
    let mut acc: Vec<(i64, i64)> = vec![(0, 0); nets.len()];
    let mut touched: Vec<usize> = Vec::new();
    for c in order {
        let adjacent = if from_left { c - 1 } else { c + 1 };
        let pins = |c: usize| columns[c].iter().map(|&s| 1 + member[s].len()).sum::<usize>();
        work::did(pins(adjacent) + pins(c));
        for (k, &s) in columns[adjacent].iter().enumerate() {
            let slot = i64::try_from(k).unwrap_or(i64::MAX / 2048);
            for &(ni, pin) in &member[s] {
                let pin = i64::try_from(pin).unwrap_or(1023).min(1023);
                let a = &mut acc[ni];
                if a.1 == 0 {
                    touched.push(ni);
                }
                *a = (a.0 + slot * 1024 + pin, a.1 + 1);
            }
        }
        // (place in column, symbol, sum of neighbor slots, number of neighbors)
        let mut movable: Vec<(usize, usize, i64, i64)> = Vec::new();
        for (k, &s) in columns[c].iter().enumerate() {
            let (sum, n) = member[s].iter().fold((0i64, 0i64), |(sum, n), &(ni, _)| {
                (sum + acc[ni].0, n + acc[ni].1)
            });
            if n > 0 {
                movable.push((k, s, sum, n));
            }
        }
        for ni in touched.drain(..) {
            acc[ni] = (0, 0);
        }
        let places: Vec<usize> = movable.iter().map(|m| m.0).collect();
        movable.sort_by(|a, b| {
            (i128::from(a.2) * i128::from(b.3))
                .cmp(&(i128::from(b.2) * i128::from(a.3)))
                .then(a.0.cmp(&b.0))
        });
        for (place, m) in places.iter().zip(&movable) {
            columns[c][*place] = m.1;
        }
    }
}
