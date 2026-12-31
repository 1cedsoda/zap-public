//! A part's own pinout: which pad each pin goes onto. A part states it as the parameter
//! `pads: String` (`std::parts`), one `pin=pad` entry per pin, separated by spaces or new lines:
//!
//! ```text
//! vin=1 gnd=2 en=3 vout=5        a pin onto one pad
//! pwr.vcc=1,10,22 pwr.gnd=57     a pin onto several pads (power pins, the exposed pad)
//! pin[Gnd]=A1,B12                keyed pins as the design writes them
//! ```
//!
//! The pin is its path below the part (`pwr.vcc`), as [`zap_model::Path`] prints it. Pads the map does
//! not name stay unconnected (not-connected pins of the datasheet). [`assign_mapped`] checks the map
//! against the footprint and the part's pins: every pin needs an entry, every entry a pin and pads that
//! exist.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::diag::{Diagnostic, Span};
use zap_model::Path;

use crate::footprint::assign::Assignment;
use crate::footprint::codes;
use crate::footprint::model::Footprint;

#[cfg(test)]
mod tests;

/// The pads of each pin, by the pin's path below its part.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PinMap {
    entries: BTreeMap<String, Vec<String>>,
}

impl PinMap {
    /// Reads `pin=pad[,pad..]` entries separated by whitespace. A pin named twice, a pad given to two
    /// pins, an entry without `=` or without pads is a `footprint.pin_map` error (detached span; the
    /// caller places it).
    pub fn parse(text: &str) -> Result<PinMap, Diagnostic> {
        let mut entries: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut owner: BTreeMap<String, String> = BTreeMap::new();
        for entry in text.split_whitespace() {
            let Some((pin, pads)) = entry.split_once('=') else {
                return Err(error(format!("`{entry}` is not `pin=pad`")));
            };
            if pin.is_empty() || Path::parse(pin).is_none() {
                return Err(error(format!("`{pin}` in `{entry}` is not a pin path")));
            }
            let pads: Vec<String> = pads.split(',').map(str::to_owned).collect();
            if pads.iter().any(String::is_empty) {
                return Err(error(format!("`{entry}` has an empty pad number")));
            }
            for pad in &pads {
                if let Some(other) = owner.insert(pad.clone(), pin.to_owned()) {
                    return Err(error(format!("pad `{pad}` is given to `{other}` and `{pin}`")));
                }
            }
            if entries.insert(pin.to_owned(), pads).is_some() {
                return Err(error(format!("pin `{pin}` is named twice")));
            }
        }
        Ok(PinMap { entries })
    }

    /// The pads of the pin at `pin` (its path below the part).
    pub fn pads(&self, pin: &str) -> Option<&[String]> {
        self.entries.get(pin).map(Vec::as_slice)
    }

    /// Every entry, in pin order.
    pub fn entries(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.entries
            .iter()
            .map(|(pin, pads)| (pin.as_str(), pads.as_slice()))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// The outcome of [`assign_mapped`]: the assignment and what in the map does not fit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MappedAssignment {
    pub assignment: Assignment,
    /// Pad numbers of the map that the footprint does not have.
    pub unknown_pads: Vec<String>,
    /// Pins of the map that the part does not have.
    pub unknown_pins: Vec<String>,
}

/// Assigns the pins of the part at `scope` (full paths, as the design has them) to the pads of
/// `footprint` by `map`. Pins without an entry are [`Assignment::unassigned`].
pub fn assign_mapped(footprint: &Footprint, scope: &Path, pins: &[Path], map: &PinMap) -> MappedAssignment {
    let mut pads: Vec<Option<Path>> = vec![None; footprint.pads.len()];
    let mut unassigned = Vec::new();
    let mut named = BTreeSet::new();
    let mut unknown_pads = BTreeSet::new();
    for pin in pins {
        let name = relative(scope, pin);
        let Some(numbers) = map.pads(&name) else {
            unassigned.push(pin.clone());
            continue;
        };
        named.insert(name);
        for number in numbers {
            let mut found = false;
            for (slot, pad) in pads.iter_mut().zip(&footprint.pads) {
                if pad.number == *number {
                    *slot = Some(pin.clone());
                    found = true;
                }
            }
            if !found {
                unknown_pads.insert(number.clone());
            }
        }
    }
    let unknown_pins = map
        .entries()
        .map(|(pin, _)| pin)
        .filter(|pin| !named.contains(*pin))
        .map(str::to_owned)
        .collect();
    MappedAssignment {
        assignment: Assignment { pads, unassigned },
        unknown_pads: unknown_pads.into_iter().collect(),
        unknown_pins,
    }
}

/// The path of `pin` below `scope` as text (`pwr.vcc`); the whole path when it is not below it.
pub fn relative(scope: &Path, pin: &Path) -> String {
    match pin.segments().get(scope.segments().len()..) {
        Some(rest) if pin.starts_with(scope) => Path::from_segments(rest.to_vec()).to_string(),
        _ => pin.to_string(),
    }
}

fn error(message: String) -> Diagnostic {
    Diagnostic::error(codes::PIN_MAP, Span::DETACHED, message)
}
