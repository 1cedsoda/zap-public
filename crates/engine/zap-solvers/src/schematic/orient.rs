//! Turning two-terminal passives to fit what they connect (step 1 of the design in `rules.rs`). Box symbols
//! are never turned here; stated symbols keep their stated turn.

use std::cmp::Ordering;

use crate::schematic::rules;
use crate::schematic::rules::LOOK;
use zap_geom::schematic::NetInfo;
use zap_geom::schematic::symbol::{Orient, Sym};
use zap_model::schematic::classify;
use zap_model::schematic::{Side, SymbolKind};

/// The orientation of each symbol the arrangement turns; `None` keeps the symbol's default, which already
/// stands a passive with a rail upright, supply up and ground down. `movable` says which symbols the
/// arrangement places (not stated ones).
///
/// A passive between two signal nets
/// - stands upright when both nets reach pins on one side of one box (a crystal on `xin` and `xout`, a
///   capacitor across two pins), the end on the higher pin on top, so it sits beside those pins;
/// - lies with the ends to their pins when they are on the left and right of one box;
/// - lies otherwise, the end whose net is driven (an output pin of a box, an input port of the sheet)
///   first, so signal flows left to right; when that ties, the anode of a polarized part first, else the
///   first pin in path order.
pub(crate) fn orient(syms: &[Sym], nets: &[NetInfo], movable: &[bool]) -> Vec<Option<Orient>> {
    let mut net_of: Vec<Vec<Option<usize>>> = syms.iter().map(|s| vec![None; s.pins.len()]).collect();
    let mut on_rail: Vec<bool> = vec![false; syms.len()];
    for (ni, net) in nets.iter().enumerate() {
        for t in &net.terms {
            if net.rail.is_some() {
                on_rail[t.sym] = true;
            } else {
                net_of[t.sym][t.pin] = Some(ni);
            }
        }
    }
    let boxed = |s: usize| {
        matches!(
            syms[s].kind,
            SymbolKind::Part | SymbolKind::Block | SymbolKind::Glyph(_)
        )
    };
    // (box, side, height) of the box pins on a net, other than those of `me`.
    let box_pins = |ni: usize, me: usize| -> Vec<(usize, Side, i64)> {
        nets[ni]
            .terms
            .iter()
            .filter(|t| t.sym != me && boxed(t.sym))
            .take(LOOK)
            .map(|t| {
                let pin = &syms[t.sym].pins[t.pin];
                (t.sym, pin.side, pin.at.1)
            })
            .collect()
    };
    // How strongly a net is driven from outside `me`: +1 per output pin of a box or input port of the
    // sheet on it (pins on the right side), -1 per input (pins on the left side).
    let drive = |ni: usize, me: usize| -> i64 {
        nets[ni]
            .terms
            .iter()
            .filter(|t| t.sym != me && !matches!(syms[t.sym].kind, SymbolKind::Passive(_)))
            .take(LOOK)
            .map(|t| match syms[t.sym].pins[t.pin].side {
                Side::Right => 1,
                Side::Left => -1,
                Side::Top | Side::Bottom => 0,
            })
            .sum()
    };
    (0..syms.len())
        .map(|s| {
            let sym = &syms[s];
            let rule = rules::turning(sym.kind);
            if !movable[s] || !rule.free || on_rail[s] || sym.pins.len() != 2 {
                return None;
            }
            if !matches!(sym.kind, SymbolKind::Passive(_)) {
                return None;
            }
            let (Some(a), Some(b)) = (net_of[s][0], net_of[s][1]) else {
                return None;
            };
            let (pa, pb) = (box_pins(a, s), box_pins(b, s));
            let bridge = pa.iter().find_map(|&(sa, side, ya)| {
                pb.iter()
                    .find(|&&(sb, sideb, _)| {
                        sb == sa && sideb == side && matches!(side, Side::Left | Side::Right)
                    })
                    .map(|&(_, _, yb)| (ya, yb))
            });
            if let Some((ya, yb)) = bridge {
                return Some(Orient {
                    vertical: true,
                    first: usize::from(ya < yb),
                });
            }
            // From one side of a box to the other (the feedback of an amplifier) it lies above the box, each end
            // on its own side.
            let around = pa.iter().find_map(|&(sa, side, _)| {
                let mut there = pb.iter().filter(|p| p.0 == sa);
                match side {
                    Side::Left => there.any(|p| p.1 == Side::Right).then_some(0),
                    Side::Right => there.any(|p| p.1 == Side::Left).then_some(1),
                    Side::Top | Side::Bottom => None,
                }
            });
            if let Some(first) = around {
                return Some(Orient {
                    vertical: false,
                    first,
                });
            }
            let first = match drive(a, s).cmp(&drive(b, s)) {
                Ordering::Greater => 0,
                Ordering::Less => 1,
                Ordering::Equal if rule.polarized => anode(sym),
                Ordering::Equal => 0,
            };
            Some(Orient {
                vertical: false,
                first,
            })
        })
        .collect()
}

/// The pin, in path order, that is the anode or positive end; the first when the names do not say.
fn anode(sym: &Sym) -> usize {
    let name = |k: usize| sym.pins.get(k).and_then(|p| classify::is_anode(&p.name));
    match (name(0), name(1)) {
        (Some(false), _) | (None, Some(true)) => 1,
        _ => 0,
    }
}
