use std::cell::Cell;

use super::*;
use zap_geom::schematic::symbol::{Shape, SymPin};
use zap_model::Path;
use zap_model::schematic::{Options, PassiveKind, SymbolKind};

/// A box with so many pins; where they are does not matter to what is laid out here.
fn boxes(pins: usize) -> Vec<Sym> {
    let pin = SymPin {
        path: Path::root(),
        name: String::new(),
        number: None,
        side: Side::Left,
        at: (0, 0),
        attach: (0, 0),
        upright: false,
        wide: false,
        bus: false,
        combed: false,
    };
    vec![Sym {
        instance: Path::root(),
        label: String::new(),
        fields: Vec::new(),
        kind: SymbolKind::Part,
        shape: Shape::Two {
            kind: PassiveKind::Resistor,
            vertical: false,
            anode_first: true,
            compact: false,
        },
        art: None,
        pins: vec![pin; pins],
        combs: Vec::new(),
        min: (0, 0),
        max: (0, 0),
    }]
}

/// Two columns of `n` symbols a net each, the right one in the order of `placement`: every pair of nets that changes places
/// crosses once.
fn lay(placement: &Placement, n: usize) -> Layout {
    let at = |c: usize, s: usize| {
        let row = placement.columns[c].iter().position(|&o| o == s).unwrap();
        -1_000 * i64::try_from(row).unwrap()
    };
    let mut out = Layout::default();
    for net in 0..n {
        let (from, to) = (at(0, net), at(1, n + net));
        let x = 100 + i64::try_from(net).unwrap();
        out.wires.push((net, (0, from), (x, from)));
        out.wires.push((net, (x, from), (x, to)));
        out.wires.push((net, (x, to), (200, to)));
    }
    out
}

fn placement(right: &[usize]) -> Placement {
    let n = right.len();
    Placement {
        column: (0..2 * n).map(|s| s / n).collect(),
        columns: vec![(0..n).collect(), right.iter().map(|r| n + r).collect()],
        lane: vec![None; 2 * n],
    }
}

fn metrics() -> Metrics {
    Metrics::of(&Options::default())
}

#[test]
fn wires_that_cross_are_untangled() {
    // With the pins of the second one there are too many orders to try all.
    for pins in [16, 100] {
        let found = settle(placement(&[3, 1, 0, 2]), &boxes(pins), metrics(), &|p| lay(p, 4));
        assert_eq!(drawn_crossings(&found), 0);
    }
}

#[test]
fn an_order_without_a_crossing_is_laid_out_once() {
    let tries = Cell::new(0);
    settle(placement(&[0, 1, 2, 3]), &boxes(16), metrics(), &|p| {
        tries.set(tries.get() + 1);
        lay(p, 4)
    });
    assert_eq!(tries.get(), 1);
}

#[test]
fn a_large_unit_is_tried_no_more_often_than_its_size_allows() {
    let tries = Cell::new(0);
    let right: Vec<usize> = (0..40).rev().collect();
    settle(placement(&right), &boxes(TRIES / 5), metrics(), &|p| {
        tries.set(tries.get() + 1);
        lay(p, 40)
    });
    assert!(tries.get() <= 6, "{}", tries.get());
}
