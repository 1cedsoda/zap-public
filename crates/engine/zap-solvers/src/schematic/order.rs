//! The order within the columns of one unit, by what its wires look like (step 5a of the design in `rules.rs`).
//!
//! The barycenter sweeps of `place.rs` see one neighboring column at a time and no wire. Here a symbol goes to another
//! place in its column when the unit, laid out that way, reads better: every order that is tried is laid out by `route.rs`,
//! so the crossings are those that are drawn. Of the nets that are left to the grid router they are estimated: wiring them
//! for every order would take many times as long. A unit without a crossing keeps the order it has.

use std::collections::BTreeMap;

use crate::schematic::place::Placement;
use crate::schematic::rules::{CROSSING, FALLBACK_PINS, FALLBACK_SPAN, HEIGHT, LABELLED, TRIES};
use crate::schematic::wiring::crossings;
use crate::schematic::work;
use zap_geom::schematic::symbol::Sym;
use zap_geom::schematic::{Layout, Metrics, Term, add};
use zap_model::schematic::Side;

#[cfg(test)]
mod tests;

/// The layout of the best order found from `placement` on, moving one symbol at a time, or of all
/// orders where they are few. The same input gives the same order.
pub(crate) fn settle(
    mut placement: Placement,
    syms: &[Sym],
    m: Metrics,
    lay: &dyn Fn(&Placement) -> Layout,
) -> Layout {
    let mut best = lay(&placement);
    let Cost {
        all: mut least,
        crossings,
    } = cost(&best, syms, m);
    if crossings == 0 {
        return best;
    }
    let pins: usize = syms.iter().map(|sym| sym.pins.len()).sum();
    let mut left = TRIES / pins.max(1);

    if orders(&placement) <= left {
        return all(placement, best, syms, m, lay);
    }
    let mut better = true;
    while better {
        better = false;
        for c in 0..placement.columns.len() {
            if !is_free(&placement, &placement.columns[c]) {
                continue;
            }
            for s in placement.columns[c].clone() {
                let column = placement.columns[c].clone();
                let Some(from) = column.iter().position(|&o| o == s) else {
                    continue;
                };
                let mut found: Option<Vec<usize>> = None;
                for to in (0..column.len()).filter(|&to| to != from) {
                    if left == 0 {
                        break;
                    }
                    left -= 1;
                    let mut tried = column.clone();
                    tried.remove(from);
                    tried.insert(to, s);
                    placement.columns[c].clone_from(&tried);
                    let layout = lay(&placement);
                    let cost = cost(&layout, syms, m).all;
                    if cost < least {
                        (least, best, found) = (cost, layout, Some(tried));
                    }
                }
                better |= found.is_some();
                placement.columns[c] = found.unwrap_or(column);
            }
        }
        better &= left > 0;
    }

    best
}

/// Whether nothing in the column hangs in a lane: what does stands by the height of its line.
fn is_free(placement: &Placement, column: &[usize]) -> bool {
    column.iter().all(|&s| placement.lane[s].is_none())
}

/// How many orders the columns have together.
fn orders(placement: &Placement) -> usize {
    let free = placement
        .columns
        .iter()
        .filter(|column| is_free(placement, column));
    free.flat_map(|column| 1..=column.len())
        .fold(1, usize::saturating_mul)
}

/// The best layout of all orders, `best` where none is better.
fn all(
    mut placement: Placement,
    mut best: Layout,
    syms: &[Sym],
    m: Metrics,
    lay: &dyn Fn(&Placement) -> Layout,
) -> Layout {
    let mut least = cost(&best, syms, m).all;
    let free: Vec<usize> = (0..placement.columns.len())
        .filter(|&c| is_free(&placement, &placement.columns[c]))
        .collect();
    let first = placement.columns.clone();
    for number in 1..orders(&placement) {
        // The digits of the number, to the base of the places left, say who comes next in each column.
        let mut rest = number;
        for &c in &free {
            let mut from = first[c].clone();
            placement.columns[c].clear();
            while !from.is_empty() {
                let next = from.remove(rest % from.len());
                rest /= from.len() + 1;
                placement.columns[c].push(next);
            }
        }
        let layout = lay(&placement);
        let cost = cost(&layout, syms, m).all;

        if cost < least {
            (least, best) = (cost, layout);
        }
    }
    best
}

/// How badly a layout reads.
#[derive(Clone, Copy, Debug)]
struct Cost {
    /// In squares of wire.
    all: i64,
    crossings: usize,
}

/// A net as the ways into its track: the heights of the pins left and right of it.
#[derive(Debug)]
struct Fan {
    net: usize,
    /// Whether the column router drew it.
    is_wired: bool,
    left: Vec<i64>,
    right: Vec<i64>,
    /// Where a symbol hangs from its line or stands on it: its place across, and the heights from the line to the far end
    /// of the symbol, which nothing passes without crossing the wire.
    hangs: Vec<(i64, (i64, i64))>,
    /// From where to where it goes, across and up.
    x: (i64, i64),
    y: (i64, i64),
}

fn cost(layout: &Layout, syms: &[Sym], m: Metrics) -> Cost {
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX / 1024);
    let wire = layout.wires.iter();
    let mut wire: i64 = wire.map(|(_, a, b)| (a.0 - b.0).abs() + (a.1 - b.1).abs()).sum();
    let height = layout.max.1 - layout.min.1;
    let mut pins: BTreeMap<usize, Vec<Term>> = BTreeMap::new();
    for (net, term) in &layout.labels {
        pins.entry(*net).or_default().push(*term);
    }
    let mut labelled = 0;
    let mut fans = Vec::new();
    for (net, terms) in pins.into_iter().filter(|(_, terms)| terms.len() > 1) {
        let fan = fan(net, &terms, layout, syms);
        let far = fan.x.1 - fan.x.0 + fan.y.1 - fan.y.0;
        if terms.len() <= FALLBACK_PINS && far <= FALLBACK_SPAN * m.g {
            // The grid router finds it a way.
            wire += far;
            fans.push(fan);
        } else {
            labelled += 1;
        }
    }
    let crossings = drawn_crossings(layout) + expected_crossings(layout, fans);
    let all = (wire + HEIGHT * height) / m.g + CROSSING * count(crossings) + LABELLED * labelled;
    Cost { all, crossings }
}

fn fan(net: usize, terms: &[Term], layout: &Layout, syms: &[Sym]) -> Fan {
    let at = |t: &Term| add(layout.offset[t.sym], syms[t.sym].pins[t.pin].at);
    let (mut x, mut y) = ((i64::MAX, i64::MIN), (i64::MAX, i64::MIN));
    for p in terms.iter().map(at) {
        x = (x.0.min(p.0), x.1.max(p.0));
        y = (y.0.min(p.1), y.1.max(p.1));
    }
    let heights = |side: Side| -> Vec<i64> {
        let there = terms.iter().filter(|t| syms[t.sym].pins[t.pin].side == side);
        there.map(|t| at(t).1).collect()
    };
    let (left, right) = (heights(Side::Right), heights(Side::Left));
    let upright = terms
        .iter()
        .filter(|t| matches!(syms[t.sym].pins[t.pin].side, Side::Top | Side::Bottom));
    let hangs = upright.map(|t| {
        let ((x, y), sym) = (at(t), &syms[t.sym]);
        let line = left
            .iter()
            .chain(&right)
            .copied()
            .min_by_key(|line| (line - y).abs());
        let far = match sym.pins[t.pin].side {
            Side::Top => layout.offset[t.sym].1 + sym.min.1,
            _ => layout.offset[t.sym].1 + sym.max.1,
        };
        let line = line.unwrap_or(y);
        (x, (line.min(far).min(y), line.max(far).max(y)))
    });
    Fan {
        net,
        is_wired: false,
        hangs: hangs.collect(),
        left,
        right,
        x,
        y,
    }
}

/// How often the nets `fans`, which the grid router will wire, are going to cross each other and those that are drawn: of
/// every two the better order of their tracks, as `route.rs` has it.
fn expected_crossings(layout: &Layout, mut fans: Vec<Fan>) -> usize {
    if fans.is_empty() {
        return 0;
    }
    // Of a drawn net the level wires to its track are the ways.
    let mut track: BTreeMap<usize, i64> = BTreeMap::new();
    for (net, a, b) in &layout.wires {
        if a.0 == b.0 {
            track.insert(*net, a.0);
        }
    }
    let mut drawn: BTreeMap<usize, Fan> = BTreeMap::new();
    for (net, a, b) in layout.wires.iter().filter(|(_, a, b)| a.1 == b.1) {
        let fan = drawn.entry(*net).or_insert_with(|| Fan {
            net: *net,
            is_wired: true,
            left: Vec::new(),
            right: Vec::new(),
            hangs: Vec::new(),
            x: (i64::MAX, i64::MIN),
            y: (i64::MAX, i64::MIN),
        });
        fan.x = (fan.x.0.min(a.0.min(b.0)), fan.x.1.max(a.0.max(b.0)));
        fan.y = (fan.y.0.min(a.1), fan.y.1.max(a.1));
        match track.get(net) {
            Some(track) if a.0.min(b.0) >= *track => fan.right.push(a.1),
            _ => fan.left.push(a.1),
        }
    }
    fans.extend(drawn.into_values());
    let within = |ys: &[i64], span: (i64, i64)| ys.iter().filter(|y| span.0 < **y && **y < span.1).count();
    // The ways of `by` past what hangs from `of`: it crosses where it has no height to go by.
    let past = |of: &Fan, by: &Fan| {
        let ways = by.left.len() + by.right.len();
        let blocks = |(x, span): &&(i64, (i64, i64))| {
            by.x.0 < *x
                && *x < by.x.1
                && ways > 0
                && within(&by.left, *span) + within(&by.right, *span) == ways
        };
        of.hangs.iter().filter(blocks).count()
    };
    let span = |fan: &Fan| {
        let ways = || fan.left.iter().chain(&fan.right).copied();
        (ways().min().unwrap_or(0), ways().max().unwrap_or(0))
    };
    // From left to right, so that every net is compared only with those that begin before it ends.
    fans.sort_by_key(|fan| (fan.x, fan.net));
    let mut count = 0;
    for (i, a) in fans.iter().enumerate() {
        for b in fans.iter().skip(i + 1).take_while(|b| b.x.0 < a.x.1) {
            work::did(1);
            if !(a.is_wired && b.is_wired) && a.x.0 < b.x.1 && a.y.0 <= b.y.1 && b.y.0 <= a.y.1 {
                let (over_a, over_b) = (span(a), span(b));
                let a_first = within(&a.right, over_b) + within(&b.left, over_a);
                let b_first = within(&b.right, over_a) + within(&a.left, over_b);
                count += a_first.min(b_first) + past(a, b) + past(b, a);
            }
        }
    }
    count
}

/// How often drawn wires of two nets cross.
fn drawn_crossings(layout: &Layout) -> usize {
    crossings(layout.wires.iter().map(|(net, a, b)| (*net, (*a, *b))))
}
