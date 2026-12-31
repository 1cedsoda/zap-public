//! The width that copper takes from an impedance profile: per layer, the one a trace, or half of a pair, needs over the
//! planes of the profile's net.

use std::collections::BTreeMap;

use zap_base::num::Nm;
use zap_geom::board::signal::CrossSection;
use zap_geom::board::{Board, zones};
use zap_geom::stack::LayerStack;
use zap_model::{BoardLayout, ImpedanceSpec, Netlist};

use crate::pcb::lines;

/// The width on each layer (by its index in the stackup), and why a layer has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Widths {
    pub by_layer: BTreeMap<usize, Nm>,
    pub faults: Vec<String>,
}

/// The widths of `profile` on `layers`.
pub(super) fn widths(
    board: &Board,
    layout: &BoardLayout,
    netlist: &Netlist,
    profile: &ImpedanceSpec,
    layers: &[usize],
) -> Widths {
    let mut out = Widths::default();
    let reference = netlist.net_of(&profile.reference).map(|n| &n.name);
    let planes: Vec<usize> = layout
        .zones
        .iter()
        .filter(|z| reference.is_some() && netlist.net_of(&z.net).map(|n| &n.name) == reference)
        .filter_map(|z| zones::zone_layer(&board.stackup, &z.layer))
        .collect();
    let stack = LayerStack::of(board.stackup.clone());
    let ohms = profile.milliohms as f64 / 1e3;
    for &signal in layers {
        let section = CrossSection {
            signal,
            width: Nm::ZERO,
            gap: profile.gap,
            planes: planes.clone(),
        };
        match lines::shape(&stack, &section, ohms) {
            Ok(shape) => {
                out.by_layer.insert(signal, shape.width);
            }
            Err(why) => {
                let name = board.stackup.layer(signal).map_or("", |l| l.name.as_str());
                out.faults.push(format!("on `{name}`: {why}"));
            }
        }
    }
    out
}
