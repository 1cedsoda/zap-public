//! How well a sheet reads, in numbers: what the arrangement is judged by, in the test that keeps it
//! from getting worse and in the benchmark.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::AddAssign;

use zap_base::num::Point2;
use zap_model::schematic::{LabelKind, Options, Side, SymbolKind};

use super::{PlacedSymbol, Schematic};

/// Lengths are in squares of the standard grid. Those of several sheets are their sums ([`AddAssign`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Measures {
    /// How often wires of two nets cross. The line of a bus is none of them.
    pub crossings: usize,
    pub wire: i64,
    /// Signal nets with a label at a pin instead of a wire.
    pub labelled: usize,
    /// Pairs of an output and an input of two boxes on a signal net where the input lies left of the output: signals read
    /// from left to right.
    pub backward: usize,
    /// Of the smallest box around the ports and all symbols that connect to something; those that do not lie in a row of
    /// their own.
    pub width: i64,
    pub height: i64,
    /// Of the sheets together, which the sums of width and height do not give.
    pub area: i64,
}

impl Measures {
    pub fn of(sheet: &Schematic) -> Measures {
        let grid = Options::default().grid.0;
        let length = |a: Point2, b: Point2| (a.x.0 - b.x.0).abs() + (a.y.0 - b.y.0).abs();
        let labels = sheet.labels.iter();
        let labels = labels.filter(|l| l.kind == LabelKind::Net && l.pin.is_some());
        let labelled: BTreeSet<&str> = labels.map(|l| l.net.as_str()).collect();
        let is_connected =
            |s: &&PlacedSymbol| s.kind == SymbolKind::Port || s.pins.iter().any(|p| p.net.is_some());
        let connected = || sheet.symbols.iter().filter(is_connected);
        let span = |lo: Option<i64>, hi: Option<i64>| (hi.unwrap_or(0) - lo.unwrap_or(0)) / grid;
        let width = span(
            connected().map(|s| s.min.x.0).min(),
            connected().map(|s| s.max.x.0).max(),
        );
        let height = span(
            connected().map(|s| s.min.y.0).min(),
            connected().map(|s| s.max.y.0).max(),
        );
        Measures {
            crossings: crossings(sheet),
            wire: sheet.wires.iter().map(|w| length(w.from, w.to)).sum::<i64>() / grid,
            labelled: labelled.len(),
            backward: backward(sheet),
            width,
            height,
            area: width * height,
        }
    }
}

impl AddAssign for Measures {
    fn add_assign(&mut self, other: Measures) {
        self.crossings += other.crossings;
        self.wire += other.wire;
        self.labelled += other.labelled;
        self.backward += other.backward;
        self.width += other.width;
        self.height += other.height;
        self.area += other.area;
    }
}

fn crossings(sheet: &Schematic) -> usize {
    let mut upright: Vec<(i64, i64, i64, &str)> = Vec::new();
    for w in sheet.wires.iter().filter(|w| w.from.x == w.to.x) {
        let (a, b) = (w.from.y.0.min(w.to.y.0), w.from.y.0.max(w.to.y.0));
        upright.push((w.from.x.0, a, b, &w.net));
    }
    upright.sort_unstable();
    let level = sheet.wires.iter().filter(|w| w.from.y == w.to.y);
    level
        .map(|w| {
            let (lo, hi) = (w.from.x.0.min(w.to.x.0), w.from.x.0.max(w.to.x.0));
            let from = upright.partition_point(|v| v.0 <= lo);
            let near = upright.iter().skip(from).take_while(|v| v.0 < hi);
            near.filter(|v| v.3 != w.net && v.1 < w.from.y.0 && w.from.y.0 < v.2)
                .count()
        })
        .sum()
}

fn backward(sheet: &Schematic) -> usize {
    let rails = sheet.labels.iter().filter(|l| l.kind != LabelKind::Net);
    let rails: BTreeSet<&str> = rails.map(|l| l.net.as_str()).collect();
    // By net the pins on the right and on the left of boxes: the place across and the box.
    type Pins = Vec<(i64, usize)>;
    let mut ends: BTreeMap<&str, (Pins, Pins)> = BTreeMap::new();
    let boxes = sheet.symbols.iter().enumerate();
    for (s, symbol) in boxes.filter(|(_, s)| matches!(s.kind, SymbolKind::Part | SymbolKind::Block)) {
        for pin in &symbol.pins {
            let Some(net) = pin.net.as_deref().filter(|net| !rails.contains(net)) else {
                continue;
            };
            let (out, into) = ends.entry(net).or_default();
            match pin.side {
                Side::Right => out.push((pin.at.x.0, s)),
                Side::Left => into.push((pin.at.x.0, s)),
                Side::Top | Side::Bottom => {}
            }
        }
    }
    let pairs = ends.values().map(|(out, into)| {
        let against = |(from, a): &(i64, usize)| into.iter().filter(|(to, b)| b != a && to < from).count();
        out.iter().map(against).sum::<usize>()
    });
    pairs.sum()
}
