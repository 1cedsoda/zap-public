//! What the signal rules ask of a finished board (`docs/21-pro.typ`, "High-speed and signal integrity"): how far a
//! signal runs, which lines its copper makes, and where it loses its reference. As with [`super::measure`], who asks
//! brings the limits; `zap_rules::drc::signal` answers. What a cross-section is worth comes through [`LineModel`],
//! because the solvers lie above both.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::Nm;
use zap_model::{Path, ZoneLayer};

use super::current::Currents;
use super::measure::{Item, Measured, Spot};
use crate::poly::Rect;
use crate::stack::LayerStack;

/// Copper of a signal on one layer as a cross-section sees it. Layers are indices of the stackup of `stack`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CrossSection {
    pub signal: usize,
    pub width: Nm,
    /// Edge to edge distance to the other half of a pair; a single trace has none.
    pub gap: Option<Nm>,
    /// The layers with a reference plane.
    pub planes: Vec<usize>,
}

/// A number with the interval its method guarantees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spread {
    pub nominal: f64,
    pub low: f64,
    pub high: f64,
}

impl Spread {
    pub const ZERO: Spread = Spread {
        nominal: 0.0,
        low: 0.0,
        high: 0.0,
    };
    #[must_use]
    pub fn scaled(self, factor: f64) -> Spread {
        Spread {
            nominal: self.nominal * factor,
            low: self.low * factor,
            high: self.high * factor,
        }
    }

    #[must_use]
    pub fn plus(self, other: Spread) -> Spread {
        Spread {
            nominal: self.nominal + other.nominal,
            low: self.low + other.low,
            high: self.high + other.high,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineValues {
    /// In ohm: of a single trace against its planes, of a pair the differential one.
    pub impedance: Spread,
    /// In seconds per metre.
    pub delay: Spread,
}

/// Evaluates cross-sections. One call may take a field solution, so an adapter keeps what it found.
pub trait LineModel {
    /// `None` where the section is no line: without a plane, or with a material nobody knows.
    fn values(&self, stack: &LayerStack, section: &CrossSection) -> Option<LineValues>;
}

/// A way over the copper of one net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leg {
    pub net: String,
    /// The pins it runs between. Without one of them it runs to the pin that is farthest from the other.
    pub from: Option<Path>,
    pub to: Option<Path>,
}

/// What a length is measured along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Course {
    Legs(Vec<Leg>),
    /// The copper that the `track` at this place in the layout laid.
    Track(usize),
    /// The copper of that `track` between two of its nodes, by their place in it.
    Nodes {
        track: usize,
        from: usize,
        to: usize,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    /// Along the centre lines, with the barrels of the vias.
    pub length: Nm,
    /// In seconds.
    pub delay: Spread,
    pub vias: usize,
    /// Copper joins the ends of every leg.
    pub whole: bool,
    pub at: Option<Rect>,
}

/// What a net has of one cross-section.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    pub item: Item,
    pub layer: usize,
    pub width: Nm,
    /// To the other half of the pair, where it runs beside.
    pub gap: Option<Nm>,
    pub length: Nm,
    /// In ohm; of one half of a pair the differential impedance. `None` without a reference plane.
    pub impedance: Option<Spread>,
    pub at: Rect,
}

/// Nets by name.
pub type Nets = BTreeSet<String>;

/// What the lines of a board are made of beside their own copper.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// The nets whose areas are reference planes.
    pub references: Nets,
    /// The other half of each half of a differential pair.
    pub partners: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SignalMeasure {
    /// Where a track of `nets` has no reference plane under or over it: across its whole width, or, for longer than an
    /// antipad is, within `margin` beside it. `count` of the spot is how many planes end there, `size` how long it is.
    ReturnGaps { nets: Nets, margin: Nm },
    /// Vias of `nets` between layers with different reference planes, without a via that joins those planes, or a pad of
    /// one of the parts `bridges`, within the distance.
    ReturnVias {
        nets: Nets,
        within: Nm,
        bridges: Vec<Path>,
    },
    /// Two nets, no pair, that run side by side for longer than `longer`; one spot for each two layers.
    ParallelRuns {
        aggressors: Nets,
        victims: Nets,
        near: Nearness,
        longer: Nm,
        /// On neighbouring layers instead of on one.
        across_layers: bool,
    },
    /// Pins with fewer than `count` vias of their net, drilled at least as wide as `drill`, within the distance of their
    /// pads. `count` of the spot is what there is.
    SupplyVias {
        pins: BTreeSet<Path>,
        count: usize,
        drill: Nm,
        within: Nm,
    },
    /// Necks and strips of the areas of a net.
    PlaneNecks {
        net: String,
        layer: Option<ZoneLayer>,
        below: Nm,
    },
}

/// Closer than a distance, or than a multiple of the aggressor's width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Nearness {
    Distance(Nm),
    Widths(f64),
}

/// A finished board that answers for its signals. Equal boards give equal answers in the same order.
pub trait Signals {
    fn run(&self, course: &Course, lines: &Lines) -> Run;
    /// The lines the copper of a net makes.
    fn stretches(&self, net: &str, lines: &Lines) -> Vec<Stretch>;
    fn signal_spots(&self, measure: &SignalMeasure, lines: &Lines) -> Vec<Spot>;
    /// How much of the area under a part a net covers on a layer, from 0 to 1.
    fn cover(&self, part: &Path, net: &str, layer: &ZoneLayer) -> Option<f64>;
}

/// Everything the design rules ask of a board.
pub trait Surveyed: Measured + Signals + Currents {}

impl<T: Measured + Signals + Currents> Surveyed for T {}
