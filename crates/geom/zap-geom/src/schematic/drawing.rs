//! Drawings of parts as data: the strokes a `symbol` module makes and where pins leave it, and which pin of a part
//! leaves where. The frame is the symbol's own, y up.

use std::collections::BTreeMap;
use std::sync::Arc;

use zap_base::num::{Nm, Point2};
use zap_model::Path;
use zap_model::schematic::Side;

use crate::value::Curve;

/// The square of the grid drawings are made for; a sheet with another grid scales them.
pub const SQUARE: Nm = Nm(2_540_000);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stroke {
    pub shape: Curve,
    /// Zero for an area without a line around it.
    pub width: Nm,
    pub filled: bool,
    /// Drawn only for a part with the pin of this anchor.
    pub pin: Option<String>,
}

/// Where a pin leaves the drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub name: String,
    /// Other names a part may have for the pin.
    pub also: Vec<String>,
    /// The connection point.
    pub at: Point2,
    pub edge: Side,
    /// How far the line from the connection point leads into the drawing.
    pub lead: Nm,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawing {
    pub strokes: Vec<Stroke>,
    pub anchors: Vec<Anchor>,
}

/// Which anchor a pin has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    /// The index of the anchor.
    pub anchor: usize,
    /// The unit of a part that is drawn several times (`ch[1]` of `ch[1].inp`, `b` of `inp_b`); `None` for a pin all
    /// units share.
    pub unit: Option<String>,
}

/// A part with a drawing of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartSymbol {
    pub drawing: Arc<Drawing>,
    /// The narrower drawing of a part with two pins, for where something passes close beside it.
    pub compact: Option<Arc<Drawing>>,
    /// Every pin in path order with its place; a pin without one is reported.
    pub pins: Vec<(Path, Option<Seat>)>,
}

impl PartSymbol {
    /// The index of the anchor of `pin`.
    pub fn anchor(&self, pin: &Path) -> Option<usize> {
        let (_, seat) = self.pins.iter().find(|(path, _)| path == pin)?;
        Some(seat.as_ref()?.anchor)
    }
}
/// The pins of a part on its drawing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seats {
    /// By pin, as given; `None` for one the drawing does not have.
    pub pins: Vec<Option<Seat>>,
    /// Pins that share an anchor of one unit with an earlier pin.
    pub doubled: Vec<usize>,
}

impl Seats {
    pub fn units(&self) -> usize {
        let units = self.pins.iter().flatten().filter_map(|s| s.unit.as_deref());
        units.collect::<std::collections::BTreeSet<_>>().len().max(1)
    }
}

impl Anchor {
    fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name) || self.also.iter().any(|n| n.eq_ignore_ascii_case(name))
    }
}

impl Drawing {
    /// Finds the anchor of every pin by its name: the whole path, else its last word (`a.inp` is `inp`), else that word
    /// without a unit of one character (`inp_a`). With `several` the rest of the name tells the units apart.
    pub fn seats(&self, pins: &[&str], several: bool) -> Seats {
        let mut out = Seats {
            pins: pins.iter().map(|pin| self.seat(pin)).collect(),
            doubled: Vec::new(),
        };
        let mut uses: BTreeMap<usize, usize> = BTreeMap::new();
        for seat in out.pins.iter().flatten() {
            *uses.entry(seat.anchor).or_default() += 1;
        }
        let mut taken = std::collections::BTreeSet::new();
        for (i, seat) in out.pins.iter_mut().enumerate() {
            let Some(seat) = seat else { continue };
            // What only one pin of the part is, no unit has for itself.
            if !several || uses.get(&seat.anchor) == Some(&1) {
                seat.unit = None;
            }
            if !taken.insert((seat.anchor, seat.unit.clone())) {
                out.doubled.push(i);
            }
        }
        out
    }

    fn seat(&self, pin: &str) -> Option<Seat> {
        let find = |name: &str| self.anchors.iter().position(|a| a.is(name));
        let seat = |anchor, unit: Option<&str>| Seat {
            anchor,
            unit: unit.map(str::to_owned),
        };
        if let Some(anchor) = find(pin) {
            return Some(seat(anchor, None));
        }
        let (owner, last) = pin.rsplit_once('.').map_or((None, pin), |(o, l)| (Some(o), l));
        if let Some(anchor) = find(last) {
            return Some(seat(anchor, owner));
        }
        let (stem, unit) = last.rsplit_once('_')?;
        if unit.chars().count() != 1 {
            return None;
        }
        Some(seat(find(stem)?, owner.or(Some(unit))))
    }
}

#[cfg(test)]
mod tests;
