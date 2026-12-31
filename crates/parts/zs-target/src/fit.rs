//! Turns a symbol into one for tools with stricter rules than KiCad: pins on a 100 mil grid, and no two
//! pins at one point.

use crate::PartBundle;
use crate::library::Library;
use std::collections::BTreeSet;
use zs_ir::{Graphic, IR_VERSION, Pin, PinMap, PinMapEntry, Pt, SymbolUnit};

/// 100 mil in grid units of the IR.
const STEP: f64 = 2.0;

fn shift(g: &mut Graphic, d: Pt) {
    let add = |p: &mut Pt| *p = Pt::new(p.x + d.x, p.y + d.y);
    match g {
        Graphic::Line { a, b, .. } | Graphic::Rect { a, b, .. } => {
            add(a);
            add(b);
        }
        Graphic::Circle { center, .. } => add(center),
        Graphic::Arc { start, mid, end, .. } => {
            add(start);
            add(mid);
            add(end);
        }
        Graphic::Poly { points, .. } => points.iter_mut().for_each(add),
        Graphic::Text { at, .. } => add(at),
    }
}

/// How far to move values so that they are multiples of [`STEP`]; 0 when no single move does it.
fn to_grid(values: impl Iterator<Item = f64> + Clone) -> f64 {
    let Some(first) = values.clone().next() else {
        return 0.0;
    };
    let off = first - (first / STEP).round() * STEP;
    let fits = values
        .map(|v| (v - off) / STEP)
        .all(|v| (v - v.round()).abs() < 1e-6);
    if fits { -off } else { 0.0 }
}

fn to_pin_grid(u: &mut SymbolUnit) {
    let d = Pt::new(
        to_grid(u.pins.iter().map(|p| p.at.x)),
        to_grid(u.pins.iter().map(|p| p.at.y)),
    );
    if d == Pt::new(0.0, 0.0) {
        return;
    }
    u.pins
        .iter_mut()
        .for_each(|p| p.at = Pt::new(p.at.x + d.x, p.at.y + d.y));
    u.body.iter_mut().for_each(|g| shift(g, d));
}

fn stacked(a: &Pin, b: &Pin) -> bool {
    a.at.dist(b.at) < 1e-6 && a.name == b.name && a.direction == b.direction
}

/// Whether KiCad's way to tie pins, drawing them on top of each other, is used.
pub(crate) fn has_stacked_pins(part: &PartBundle) -> bool {
    part.symbol.iter().flat_map(|s| &s.units).any(|u| {
        u.pins
            .iter()
            .enumerate()
            .any(|(i, p)| u.pins[..i].iter().any(|q| stacked(p, q)))
    })
}

/// The part with pins of one name at one point joined into a pin with several pads, and each unit moved so
/// that its pins are on the grid, where one move can do that.
pub(crate) fn fitted(part: &PartBundle) -> PartBundle {
    let mut out = part.clone();
    let Some(s) = &mut out.symbol else {
        return out;
    };
    let mut entries: Vec<PinMapEntry> = Vec::new();
    let mut seen = BTreeSet::new();
    for u in &mut s.units {
        let mut pins: Vec<(Pin, Vec<String>)> = Vec::new();
        for p in &u.pins {
            let pads = part.pads_of(p);
            match pins.iter_mut().find(|(q, _)| stacked(p, q)) {
                Some((q, all)) => {
                    // Only one of a stack is visible in KiCad, and not always the first.
                    q.hidden &= p.hidden;
                    all.extend(pads);
                }
                None => pins.push((p.clone(), pads)),
            }
        }
        u.pins = pins.iter().map(|(p, _)| p.clone()).collect();
        for (p, pads) in pins {
            if seen.insert(p.number.clone()) {
                entries.push(PinMapEntry { pin: p.number, pads });
            }
        }
        to_pin_grid(u);
    }
    out.pin_map = Some(PinMap {
        ir: IR_VERSION,
        entries,
    });
    out
}

pub(crate) fn fitted_library(lib: &Library) -> Library {
    let mut out = lib.clone();
    for p in &mut out.parts {
        p.part = fitted(&p.part);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_move_or_none() {
        assert_eq!(to_grid([3.0, -3.0].into_iter()), 1.0);
        assert_eq!(to_grid([4.0, -2.0].into_iter()), 0.0);
        assert_eq!(to_grid([3.0, 4.0].into_iter()), 0.0);
        assert_eq!(to_grid(std::iter::empty()), 0.0);
    }
}
