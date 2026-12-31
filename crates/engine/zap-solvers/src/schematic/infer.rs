//! Sides for pins that neither an option, a name nor a rail decides (`led[2]`, `data[0]`, `pb6`,
//! `i2c.scl`). Splitting them by path order tears buses apart and sends wires around the sheet; instead the
//! pins of one group (an array or an interface port: `led[*]`, `i2c.*`) take one side, chosen by what they
//! connect to on non-rail nets:
//!
//! - a pin with a known role on another symbol votes for facing it: its output makes the group an input
//!   (left), its input makes it an output (right);
//! - a pin of unknown role on another symbol votes by size: the symbol with more pins drives (an MCU drives
//!   a sensor or an LED bar), ties go to the earlier symbol in path order, so two unknown groups face each
//!   other.
//!
//! Two-terminal passives neither vote nor are decided: they turn to fit whatever they connect. A group
//! without votes, or with as many for each side, stays undecided and is split as before. A temporary rule
//! like the name rules in `classify`: once ports carry directions they decide.
//!
//! Two undecided pins of one box joined by one passive (`xin` and `xout` by a crystal) both go right, so
//! the passive can stand beside them with two straight wires instead of reaching around the box.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use zap_model::{Path, Segment};

use zap_geom::schematic::{NetInfo, Term};
use zap_model::schematic::PinRole;

/// A symbol as the inference sees it.
#[derive(Clone, Debug)]
pub(crate) struct SymIn {
    /// A two-terminal passive: neither votes nor is decided.
    pub passive: bool,
    /// Pin names relative to the instance, in pin order.
    pub names: Vec<Path>,
}

/// The group of a pin: its first named step (`led` for `led[2]`, `i2c` for `i2c.scl`).
fn group(name: &Path) -> Option<&str> {
    name.segments().iter().find_map(|s| match s {
        Segment::Name(n) => Some(n.as_str()),
        Segment::Index(_) | Segment::Key(_) | Segment::Made(_) => None,
    })
}

fn count(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX / 4)
}

/// Fills the `None` entries of `roles[sym][pin]` with `Input` or `Output` where the votes decide. `roles`
/// holds the roles known so far (options, names, rails), one entry per pin of `syms`; `nets` index the
/// same symbols and pins.
pub(crate) fn fill(roles: &mut [Vec<Option<PinRole>>], syms: &[SymIn], nets: &[NetInfo]) {
    // Earlier ranks drive later ones: more pins first, then path order.
    let rank = |s: usize| (Reverse(syms[s].names.len()), s);
    let mut net_of: BTreeMap<Term, usize> = BTreeMap::new();
    // Per net, sorted: the symbols of its known outputs and inputs, the ranks of its unknown pins.
    let mut outputs: Vec<Vec<usize>> = vec![Vec::new(); nets.len()];
    let mut inputs: Vec<Vec<usize>> = vec![Vec::new(); nets.len()];
    let mut unknown: Vec<Vec<(Reverse<usize>, usize)>> = vec![Vec::new(); nets.len()];
    for (ni, net) in nets.iter().enumerate().filter(|(_, net)| net.rail.is_none()) {
        for t in &net.terms {
            net_of.insert(*t, ni);
            if syms[t.sym].passive {
                continue;
            }
            match roles[t.sym][t.pin] {
                Some(PinRole::Output) => outputs[ni].push(t.sym),
                Some(PinRole::Input) => inputs[ni].push(t.sym),
                Some(PinRole::Supply | PinRole::Return) => {}
                None => unknown[ni].push(rank(t.sym)),
            }
        }
        outputs[ni].sort_unstable();
        inputs[ni].sort_unstable();
        unknown[ni].sort_unstable();
    }
    // The entries of a sorted list that are not `x`.
    let others = |list: &[usize], x: usize| {
        count(list.len() - (list.partition_point(|&v| v <= x) - list.partition_point(|&v| v < x)))
    };

    for (s, sym) in syms.iter().enumerate() {
        if sym.passive {
            continue;
        }
        let me = rank(s);
        // Votes per group, positive for the right side.
        let mut votes: BTreeMap<&str, i64> = BTreeMap::new();
        for (k, name) in sym.names.iter().enumerate() {
            if roles[s][k].is_some() {
                continue;
            }
            let Some(g) = group(name) else { continue };
            let vote = votes.entry(g).or_insert(0);
            let Some(&ni) = net_of.get(&Term { sym: s, pin: k }) else {
                continue;
            };
            let list = &unknown[ni];
            let driven = count(list.len() - list.partition_point(|&r| r <= me));
            let drivers = count(list.partition_point(|&r| r < me));
            *vote += others(&inputs[ni], s) - others(&outputs[ni], s) + driven - drivers;
        }
        for (k, name) in sym.names.iter().enumerate() {
            if roles[s][k].is_none() {
                roles[s][k] = group(name)
                    .and_then(|g| votes.get(g))
                    .and_then(|&v| match v.signum() {
                        1 => Some(PinRole::Output),
                        -1 => Some(PinRole::Input),
                        _ => None,
                    });
            }
        }
    }

    // Undecided box pins on each end of a passive; a box with one on each end gets both on the right.
    let open = |ni: usize, roles: &[Vec<Option<PinRole>>]| -> Vec<Term> {
        nets[ni]
            .terms
            .iter()
            .filter(|t| !syms[t.sym].passive && roles[t.sym][t.pin].is_none())
            .take(crate::schematic::rules::LOOK)
            .copied()
            .collect()
    };
    for (s, sym) in syms.iter().enumerate() {
        if !sym.passive || sym.names.len() != 2 {
            continue;
        }
        let (Some(&a), Some(&b)) = (
            net_of.get(&Term { sym: s, pin: 0 }),
            net_of.get(&Term { sym: s, pin: 1 }),
        ) else {
            continue;
        };
        if a == b {
            continue;
        }
        let (on_a, on_b) = (open(a, &*roles), open(b, &*roles));
        let pair = on_a
            .iter()
            .find_map(|ta| on_b.iter().find(|tb| tb.sym == ta.sym).map(|tb| (*ta, *tb)));
        if let Some((ta, tb)) = pair {
            roles[ta.sym][ta.pin] = Some(PinRole::Output);
            roles[tb.sym][tb.pin] = Some(PinRole::Output);
        }
    }
}

#[cfg(test)]
mod tests;
