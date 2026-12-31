//! Wires of one net that lead twice from one point to another. A path the grid router looks for may run over a pin the
//! net has reached already, since a wire along a pin is a connection like any other, and then goes on to the wire that
//! reached it.

use std::collections::{BTreeMap, BTreeSet};

use zap_geom::schematic::{Xy, length};

use super::maze::{TURN, normalize};

type Piece = (Xy, Xy);

/// `wires` without loops: of each, the dearest way between two pins or branches is gone. The wires of `stated` stay.
pub(super) fn without_loops(
    wires: Vec<Piece>,
    stated: &[Piece],
    pins: &BTreeSet<Xy>,
    square: i64,
) -> Vec<Piece> {
    let mut pieces = normalize(&wires);
    if !has_loop(&pieces) {
        return wires;
    }
    while let Some(way) = dearest(&pieces, stated, pins, square) {
        pieces.retain(|piece| !way.contains(piece));
    }
    pieces
}

/// Where `at` leads to in `sets`, a forest of points.
fn root(sets: &BTreeMap<Xy, Xy>, mut at: Xy) -> Xy {
    while let Some(up) = sets.get(&at) {
        at = *up;
    }
    at
}

fn joined<'a>(pieces: impl Iterator<Item = &'a Piece>) -> (BTreeMap<Xy, Xy>, bool) {
    let mut sets = BTreeMap::new();
    let mut again = false;
    for &(a, b) in pieces {
        let (a, b) = (root(&sets, a), root(&sets, b));
        if a == b {
            again = true;
        } else {
            sets.insert(a, b);
        }
    }
    (sets, again)
}

fn has_loop(pieces: &[Piece]) -> bool {
    joined(pieces.iter()).1
}

/// The way that costs most of those whose ends are connected without it.
fn dearest(pieces: &[Piece], stated: &[Piece], pins: &BTreeSet<Xy>, square: i64) -> Option<BTreeSet<Piece>> {
    let mut at: BTreeMap<Xy, Vec<Piece>> = BTreeMap::new();
    for &piece in pieces {
        at.entry(piece.0).or_default().push(piece);
        at.entry(piece.1).or_default().push(piece);
    }
    let goes_on = |p: Xy, from: Piece| -> Option<Piece> {
        let here = at.get(&p).filter(|here| here.len() == 2 && !pins.contains(&p))?;
        here.iter().copied().find(|piece| *piece != from)
    };
    let mut seen: BTreeSet<Piece> = BTreeSet::new();
    let mut best: Option<(i64, BTreeSet<Piece>)> = None;
    for &piece in pieces {
        if seen.contains(&piece) {
            continue;
        }
        let mut way = BTreeSet::from([piece]);
        let mut cost = length(piece.0, piece.1);
        let mut ends = [piece.0, piece.1];
        for end in &mut ends {
            let mut last = piece;
            while let Some(next) = goes_on(*end, last).filter(|next| !way.contains(next)) {
                let turns = (next.0.0 == next.1.0) != (last.0.0 == last.1.0);
                cost += length(next.0, next.1) + if turns { TURN * square } else { 0 };
                way.insert(next);
                *end = if next.0 == *end { next.1 } else { next.0 };
                last = next;
            }
        }
        seen.extend(way.iter().copied());
        let others = joined(pieces.iter().filter(|piece| !way.contains(piece))).0;
        let is_twice = root(&others, ends[0]) == root(&others, ends[1]);
        let is_stated = way
            .iter()
            .any(|piece| stated.iter().any(|wire| lies_on(*piece, *wire)));
        if is_twice && !is_stated && best.as_ref().is_none_or(|(most, _)| cost > *most) {
            best = Some((cost, way));
        }
    }
    best.map(|(_, way)| way)
}

fn lies_on(piece: Piece, wire: Piece) -> bool {
    let within = |v: i64, a: i64, b: i64| a.min(b) <= v && v <= a.max(b);
    [piece.0, piece.1]
        .into_iter()
        .all(|p| within(p.0, wire.0.0, wire.1.0) && within(p.1, wire.0.1, wire.1.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// From the left to the pin at (4, 0) from below, and from the right over that pin to the first wire.
    const WIRES: [Piece; 5] = [
        ((0, 0), (2, 0)),
        ((2, 0), (2, -1)),
        ((2, -1), (4, -1)),
        ((4, -1), (4, 0)),
        ((9, 0), (2, 0)),
    ];

    fn pins() -> BTreeSet<Xy> {
        BTreeSet::from([(0, 0), (4, 0), (9, 0)])
    }

    #[test]
    fn the_way_with_more_turns_goes() {
        let left = without_loops(WIRES.to_vec(), &[], &pins(), 1);
        assert_eq!(left, [((0, 0), (2, 0)), ((2, 0), (4, 0)), ((4, 0), (9, 0))]);
    }

    #[test]
    fn a_stated_wire_stays() {
        let left = without_loops(WIRES.to_vec(), &WIRES[1..4], &pins(), 1);
        assert!(WIRES[1..4].iter().all(|w| {
            let turned = (w.1, w.0);
            left.contains(w) || left.contains(&turned)
        }));
        assert!(!has_loop(&left));
        assert_eq!(without_loops(WIRES.to_vec(), &WIRES, &pins(), 1).len(), 6);
    }

    #[test]
    fn wires_without_a_loop_are_as_they_were() {
        assert_eq!(without_loops(WIRES[..4].to_vec(), &[], &pins(), 1), WIRES[..4]);
    }
}
