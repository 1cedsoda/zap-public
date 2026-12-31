//! Which pin goes onto which pad for a part without its own pin-to-pad map ([`crate::footprint::PinMap`]): a
//! footprint whose pads name their pins ([`crate::footprint::Pad::signal`]) is matched by name; otherwise pins in
//! path order go onto the pads in number order ([`PinOrder`]). Holes without copper never get a pin.

use zap_model::{Key, Path, Segment};

use crate::footprint::model::{Footprint, PadKind, PinOrder};

#[cfg(test)]
mod tests;

/// The outcome of [`assign`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assignment {
    /// The pin of each pad, by pad index (`None`: the pad stays unconnected).
    pub pads: Vec<Option<Path>>,
    /// Pins that found no pad, in path order.
    pub unassigned: Vec<Path>,
}

/// The name a pin is matched by: its last segment (`vbus`, the key `Gnd` of `pin[Gnd]`).
pub fn pin_name(pin: &Path) -> Option<&str> {
    match pin.segments().last()? {
        Segment::Name(name) | Segment::Key(Key::Name(name) | Key::Atom(name)) => Some(name),
        Segment::Made(_) | Segment::Index(_) => None,
    }
}

/// Assigns `pins` (in path order) to the pads of `footprint`.
pub fn assign(footprint: &Footprint, pins: &[Path]) -> Assignment {
    let mut pads: Vec<Option<Path>> = vec![None; footprint.pads.len()];
    let mut used = vec![false; pins.len()];
    if footprint.pads.iter().any(|p| p.signal.is_some()) {
        for (slot, pad) in pads.iter_mut().zip(&footprint.pads) {
            let Some(signal) = &pad.signal else { continue };
            if let Some(i) = pins.iter().position(|pin| pin_name(pin) == Some(signal.as_str())) {
                *slot = Some(pins[i].clone());
                used[i] = true;
            }
        }
    } else {
        let order: Vec<usize> = match footprint.pin_order {
            PinOrder::Interleaved { rows } if rows > 1 && pins.len().is_multiple_of(rows as usize) => {
                let rows = rows as usize;
                let run = pins.len() / rows;
                (0..run)
                    .flat_map(|i| (0..rows).map(move |r| r * run + i))
                    .collect()
            }
            PinOrder::Sequential | PinOrder::Interleaved { .. } => (0..pins.len()).collect(),
        };
        let mut next = order.into_iter();
        for (slot, pad) in pads.iter_mut().zip(&footprint.pads) {
            if matches!(pad.kind, PadKind::Hole(_)) {
                continue;
            }
            let Some(i) = next.next() else { break };
            *slot = Some(pins[i].clone());
            used[i] = true;
        }
    }
    let unassigned = pins
        .iter()
        .zip(&used)
        .filter(|(_, u)| !**u)
        .map(|(p, _)| p.clone())
        .collect();
    Assignment { pads, unassigned }
}
