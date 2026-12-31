//! Pin and gate swaps: which members of a swap group take which nets, so that the connections of a part get short. An
//! interactive solver: what it finds is a proposal, and nothing is pinned. Accepting one is an edit of the source
//! (`Operation::SwapPins`).
//!
//! A member costs what its pins are away from the nearest other pad of their nets. The cheapest assignment of all is found
//! exactly. A module with several copies has one source, so its copies count together.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Nm, Point2};
use zap_geom::board::relation::Judge;
use zap_geom::board::{Footprints, Placements};
use zap_model::{Design, Path, PlaceAnchor, SwapGroup};

#[cfg(test)]
mod tests;

/// What a proposal has to save in each copy, or nobody would edit a design for it, and which part of the whole that is.
const WORTH: Nm = Nm(500_000);
const WORTH_OF: i64 = 50;

#[derive(Clone, Copy, Debug)]
pub struct SwapInput<'a> {
    pub design: &'a Design,
    pub placements: &'a Placements,
    pub footprints: &'a Footprints,
    pub groups: &'a [SwapGroup],
    /// Pins of nets with a pour, which reaches them wherever they are.
    pub poured: &'a BTreeSet<Path>,
}

/// Swaps in one group that make the connections of its part shorter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwapProposal {
    /// The part, in every copy of the module that has it.
    pub parts: Vec<Path>,
    /// Pairs of members below the part, one after the other.
    pub swaps: Vec<(Path, Path)>,
    /// How far the pins of the group are from their nets now and then, all copies together.
    pub before: Nm,
    pub after: Nm,
}

/// The proposals, by the first part.
pub fn propose(input: &SwapInput<'_>) -> Vec<SwapProposal> {
    let mut alike: BTreeMap<(String, Vec<&Path>), Vec<&SwapGroup>> = BTreeMap::new();
    for group in input.groups {
        let names = group.members.iter().map(|m| &m.name).collect();
        alike
            .entry((written_at(input.design, &group.part), names))
            .or_default()
            .push(group);
    }
    let judge = Judge::new(input.design, input.footprints, input.placements);
    let mut out: Vec<SwapProposal> = alike
        .values()
        .filter_map(|copies| of_group(input, &judge, copies))
        .collect();
    out.sort_by(|a, b| a.parts.cmp(&b.parts));
    out
}

/// What the instances that one statement makes have in common: the module around them and the name in it.
fn written_at(design: &Design, part: &Path) -> String {
    let around = part.owner(|p| design.instance(p).is_some());
    let module = design.instance(&around).map_or("", |i| i.type_name());
    let name = part.below(&around).unwrap_or_else(|| part.clone());
    format!("{module}.{name}")
}

fn of_group(input: &SwapInput<'_>, judge: &Judge<'_>, copies: &[&SwapGroup]) -> Option<SwapProposal> {
    let n = copies.first()?.members.len();
    // Of the nets that member `net` has, at the pads of member `at`.
    let mut costs = vec![vec![0_i64; n]; n];
    for group in copies {
        let own: BTreeSet<&Path> = group.members.iter().flat_map(|m| &m.pins).collect();
        for (net, row) in costs.iter_mut().enumerate() {
            let ends: Vec<Vec<Point2>> = group.members[net]
                .pins
                .iter()
                .map(|pin| ends(input, judge, pin, &own))
                .collect();
            for (at, cost) in row.iter_mut().enumerate() {
                for (pin, ends) in group.members[at].pins.iter().zip(&ends) {
                    let Some(from) = place(judge, &group.part, pin) else {
                        continue;
                    };
                    let nearest = ends.iter().map(|to| distance(from, *to)).min();
                    *cost = cost.saturating_add(nearest.unwrap_or(0));
                }
            }
        }
    }
    let total = |takes: &[usize]| -> i64 { takes.iter().enumerate().map(|(at, net)| costs[*net][at]).sum() };
    let now: Vec<usize> = (0..n).collect();
    // Of equally short ones the one that leaves the most as it is.
    let scale = n as i64 + 1;
    let weighted: Vec<Vec<i64>> = (0..n)
        .map(|at| {
            let of = |net: usize| costs[net][at].saturating_mul(scale) + i64::from(net != at);
            (0..n).map(of).collect()
        })
        .collect();
    let best = assign(&weighted);
    let (before, after) = (total(&now), total(&best));
    let saved = before.saturating_sub(after);
    if saved < WORTH.0.saturating_mul(copies.len() as i64) || saved.saturating_mul(WORTH_OF) < before {
        return None;
    }
    let mut lies = now;
    let mut swaps = Vec::new();
    let name = |i: usize| copies[0].members[i].name.clone();
    for (at, net) in best.iter().enumerate() {
        if let Some(from) = lies.iter().position(|l| l == net).filter(|from| *from != at) {
            lies.swap(at, from);
            swaps.push((name(at), name(from)));
        }
    }
    Some(SwapProposal {
        parts: copies.iter().map(|g| g.part.clone()).collect(),
        swaps,
        before: Nm(before),
        after: Nm(after),
    })
}

fn place(judge: &Judge<'_>, part: &Path, pin: &Path) -> Option<Point2> {
    judge.point(&PlaceAnchor::Pin {
        part: part.clone(),
        pin: pin.clone(),
    })
}

/// The pads that the net of `pin` has besides those of the group.
fn ends(input: &SwapInput<'_>, judge: &Judge<'_>, pin: &Path, own: &BTreeSet<&Path>) -> Vec<Point2> {
    let nets = input.design.netlist();
    let Some(net) = nets.net_of(pin) else {
        return Vec::new();
    };
    if net.pins.iter().any(|p| input.poured.contains(p)) {
        return Vec::new();
    }
    let others = net.pins.iter().filter(|p| !own.contains(p));
    others
        .filter_map(|p| place(judge, &p.owner(|at| input.design.instance(at).is_some()), p))
        .collect()
}

fn distance(a: Point2, b: Point2) -> i64 {
    let (dx, dy) = (a.x.0.abs_diff(b.x.0), a.y.0.abs_diff(b.y.0));
    let square = u128::from(dx) * u128::from(dx) + u128::from(dy) * u128::from(dy);
    i64::try_from(square.isqrt()).unwrap_or(i64::MAX / 1_000_000)
}

/// The column of each row in the cheapest assignment of a square matrix (Kuhn and Munkres, with potentials).
fn assign(cost: &[Vec<i64>]) -> Vec<usize> {
    let n = cost.len();
    // Row and column 0 stand for nothing.
    let (mut of_row, mut of_column) = (vec![0_i64; n + 1], vec![0_i64; n + 1]);
    let mut row_at = vec![0_usize; n + 1];
    for row in 1..=n {
        row_at[0] = row;
        let mut column = 0;
        let mut least = vec![i64::MAX; n + 1];
        let mut from = vec![0_usize; n + 1];
        let mut seen = vec![false; n + 1];
        while row_at[column] != 0 {
            seen[column] = true;
            let at = row_at[column];
            let (mut delta, mut next) = (i64::MAX, 0);
            for j in (1..=n).filter(|j| !seen[*j]) {
                let reduced = cost[at - 1][j - 1] - of_row[at] - of_column[j];
                if reduced < least[j] {
                    (least[j], from[j]) = (reduced, column);
                }
                if least[j] < delta {
                    (delta, next) = (least[j], j);
                }
            }
            for j in 0..=n {
                if seen[j] {
                    of_row[row_at[j]] += delta;
                    of_column[j] -= delta;
                } else {
                    least[j] = least[j].saturating_sub(delta);
                }
            }
            column = next;
        }
        while column != 0 {
            row_at[column] = row_at[from[column]];
            column = from[column];
        }
    }
    let mut out = vec![0; n];
    for column in 1..=n {
        out[row_at[column] - 1] = column - 1;
    }
    out
}
