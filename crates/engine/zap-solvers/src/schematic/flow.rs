//! The order of the circuits on a sheet follows the supply: where it enters, what makes other supplies of it, who uses
//! them, and last the plugs that only pass them on.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::schematic::{Evidence, NetInfo};
use zap_model::schematic::RailKind;

/// How many supplies lie before each circuit. `of` has the circuit of each symbol, `count` is their number.
pub(super) fn levels(nets: &[NetInfo], evidence: &[&Evidence], of: &[usize], count: usize) -> Vec<usize> {
    // Who gives each rail, and who takes it: a rail that no part provides comes in at the plugs on it.
    let mut rails: Vec<(BTreeSet<usize>, BTreeSet<usize>)> = Vec::new();
    for net in nets.iter().filter(|net| net.rail == Some(RailKind::Supply)) {
        let from = |is: &dyn Fn(usize, usize) -> bool| -> BTreeSet<usize> {
            let terms = net.terms.iter().filter(|t| is(t.sym, t.pin));
            terms.map(|t| of[t.sym]).collect()
        };
        let mut gives = from(&|s, pin| evidence[s].gives.contains(&pin));
        if gives.is_empty() {
            gives = from(&|s, _| evidence[s].plug);
        }
        let takes: BTreeSet<usize> = from(&|_, _| true).difference(&gives).copied().collect();
        if !gives.is_empty() && !takes.is_empty() {
            rails.push((gives, takes));
        }
    }
    let mut waits = vec![0usize; count];
    let mut out_of: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut open: Vec<usize> = rails.iter().map(|(gives, _)| gives.len()).collect();
    for (r, (gives, takes)) in rails.iter().enumerate() {
        for &u in takes {
            waits[u] += 1;
        }
        for &u in gives {
            out_of[u].push(r);
        }
    }
    let mut level = vec![0usize; count];
    let mut done = vec![false; count];
    let mut ready: Vec<usize> = (0..count).rev().filter(|&u| waits[u] == 0).collect();
    let mut next = 0;
    loop {
        // Supplies that feed each other: the first circuit of the circle starts it.
        let u = match ready.pop() {
            Some(u) => u,
            None => {
                while next < count && done[next] {
                    next += 1;
                }
                if next == count {
                    break;
                }
                next
            }
        };
        if std::mem::replace(&mut done[u], true) {
            continue;
        }
        for &r in &out_of[u] {
            open[r] -= 1;
            for &v in rails[r].1.iter().filter(|&&v| !done[v]) {
                level[v] = level[v].max(level[u] + 1);
                if open[r] == 0 {
                    waits[v] -= 1;
                    if waits[v] == 0 {
                        ready.push(v);
                    }
                }
            }
        }
    }
    let mut plugs: BTreeMap<usize, bool> = BTreeMap::new();
    for (s, u) in of.iter().enumerate() {
        *plugs.entry(*u).or_insert(true) &= evidence[s].plug;
    }
    let last = level.iter().max().map_or(0, |l| l + 1);
    for (u, only) in plugs {
        if only && level[u] > 0 {
            level[u] = last;
        }
    }
    level
}
