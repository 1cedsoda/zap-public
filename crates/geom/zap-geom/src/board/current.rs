//! Direct current through the copper of a board: what a design states of it ([`NetFlow`]), what the copper makes of it
//! ([`NetDrop`]), and how warm a conductor gets. As with [`super::signal`], who asks brings the currents;
//! `zap_rules::drc::current` solves the field. Results are integers: they are rounded once, where the solver ends.
//!
//! *Temperature rise* follows the equation of IPC-2221 (section 6.2), `I = k dT^0.44 A^0.725` with `A` in square mils
//! and `k` 0.048 outside and 0.024 inside. IPC-2152 gives charts and no equation, so nothing here cites it; its charts
//! allow inner layers more than the equation does. The equation is that of a long conductor alone in still air: a neck
//! between wide copper stays cooler than it says.

use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, Point2, math};
use zap_model::Path;

use super::measure::Item;
use crate::poly::Rect;

#[cfg(test)]
mod tests;

/// Of annealed copper at 20 °C, in ohm metres. At 60 °C it is 16% more.
pub const RESISTIVITY: f64 = 1.724e-8;
/// The copper in a plated hole: the average that IPC-6012 asks for in class 2.
pub const PLATING: Nm = Nm(20_000);
/// The rise that is allowed where a context states none, in millikelvin.
pub const USUAL_RISE: i64 = 10_000;

const OUTSIDE: f64 = 0.048;
const INSIDE: f64 = 0.024;
const BY_RISE: f64 = 0.44;
const BY_SECTION: f64 = 0.725;
/// Square mils in a square metre.
const SQUARE_MILS: f64 = 1.0 / (25.4e-6 * 25.4e-6);
/// Widths for a current are rounded up to this.
const WIDTH_STEP: i64 = 10_000;

/// Where a conductor lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cooling {
    Outside,
    /// Between laminates; the barrel of a via counts as one, too.
    Inside,
}

impl Cooling {
    fn factor(self) -> f64 {
        match self {
            Cooling::Outside => OUTSIDE,
            Cooling::Inside => INSIDE,
        }
    }
}

/// How much warmer than its surroundings a conductor of `section` square metres gets, in kelvin.
pub fn rise(amperes: f64, section: f64, cooling: Cooling) -> f64 {
    if amperes <= 0.0 {
        return 0.0;
    }
    if section <= 0.0 {
        return f64::INFINITY;
    }
    let carried = cooling.factor() * math::pow(section * SQUARE_MILS, BY_SECTION);
    math::pow(amperes / carried, 1.0 / BY_RISE)
}

/// The current that makes a conductor `kelvin` warmer.
pub fn capacity(section: f64, kelvin: f64, cooling: Cooling) -> f64 {
    cooling.factor() * math::pow(kelvin.max(0.0), BY_RISE) * math::pow(section * SQUARE_MILS, BY_SECTION)
}

/// The width a track of `thickness` needs, rounded up to 10 µm.
pub fn width_for(amperes: f64, thickness: Nm, kelvin: f64, cooling: Cooling) -> Nm {
    let per_section = amperes.max(0.0) / (cooling.factor() * math::pow(kelvin.max(1e-3), BY_RISE));
    let section = math::pow(per_section, 1.0 / BY_SECTION) / SQUARE_MILS;
    let width = section / metres(Nm(thickness.0.max(1))) * 1e9;
    let steps = (width / WIDTH_STEP as f64).ceil();
    Nm(round_f64_to_i64(steps).unwrap_or(i64::MAX / WIDTH_STEP) * WIDTH_STEP)
}

/// The copper of a plated hole of this finished diameter across its axis, in square metres.
pub fn barrel_section(drill: Nm) -> f64 {
    let (d, t) = (metres(drill), metres(PLATING));
    std::f64::consts::PI * (d + t) * t
}

/// How many vias share a current so that none gets more than `kelvin` warmer; at least one.
pub fn vias_for(amperes: f64, drill: Nm, kelvin: f64) -> usize {
    let each = capacity(barrel_section(drill), kelvin, Cooling::Inside);
    if each <= 0.0 {
        return 1;
    }
    let count = round_f64_to_i64((amperes / each - 1e-9).ceil());
    count.and_then(|n| usize::try_from(n).ok()).unwrap_or(1).max(1)
}

fn metres(n: Nm) -> f64 {
    n.0 as f64 * 1e-9
}

/// A pin that takes current out of the copper of its net, in microamperes; negative where it brings some.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Draw {
    pub pin: Path,
    pub ua: i64,
}

/// What is stated of the current through one net.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct NetFlow {
    pub net: String,
    /// The pins that hold the net; all at one potential, against which drops are told.
    pub sources: Vec<Path>,
    /// What is drawn at the same time. There are several where only the sum is stated: then each pin that may take the
    /// rest has a case in which it takes all of it.
    pub cases: Vec<Vec<Draw>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinDrop {
    pub pin: Path,
    /// The most it draws in any case.
    pub ua: i64,
    /// In nanovolts, at the pad where it is most; `None` where no copper leads there from a source.
    pub nv: Option<i64>,
    pub at: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConductorKind {
    Track,
    /// The narrowest place of an area, or of the copper around a pad in it.
    Neck,
    Via,
}

/// A piece of copper with the most current that any case sends through it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conductor {
    pub kind: ConductorKind,
    pub item: Item,
    pub at: Rect,
    /// The stackup index of the layer; of a via the upper one of the two between which it carries most.
    pub layer: usize,
    pub ua: i64,
    /// Of a track; of a neck that of a long conductor that gets as warm; the finished hole of a via.
    pub width: Nm,
    /// In milliamperes per square millimetre.
    pub density: i64,
    /// By the equation of IPC-2221, in millikelvin.
    pub rise_mk: i64,
}

/// A piece of copper for a drawing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patch {
    pub layer: usize,
    /// The ends of a piece of track of this width, or the corners of a cell of an area.
    pub a: Point2,
    pub b: Point2,
    pub width: Option<Nm>,
    /// In nanovolts.
    pub nv: i64,
    /// In milliamperes per square millimetre.
    pub density: i64,
}

/// What the copper of one net does with the stated currents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetDrop {
    pub net: String,
    pub pins: Vec<PinDrop>,
    /// The warmest first.
    pub conductors: Vec<Conductor>,
    /// With the most of all cases, as the pins and conductors.
    pub patches: Vec<Patch>,
    /// The equations were solved. Without it nothing here is known.
    pub solved: bool,
}

/// A finished board that says where current flows. Equal boards give equal answers.
pub trait Currents {
    fn flow(&self, of: &NetFlow) -> std::sync::Arc<NetDrop>;
}
