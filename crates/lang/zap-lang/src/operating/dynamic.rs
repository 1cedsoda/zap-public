//! The models of a design as a simulator needs them: those of the operating point, and what stores energy or does not
//! conduct linearly (`stores`, `induces`, `rectifies` of `std::model`).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

use zap_base::num::Bound;

use super::super::query::design::Design;
use super::super::query::facts::Fact;
use super::super::query::path::Key;
use super::super::query::quantity::Quantity;
use super::super::query::value::{Loc, Value};
use super::super::query::world::World;
use super::explain::unit;
use super::{Bounded, Model, Part, Pins, Problem, Reader, Supply, is_fitted, positive};

/// An element between nodes. A node is the first of the nets that conductors join, by position in [`Design::nets`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modelled {
    /// The instance that states it, by position in [`Design::instances`].
    pub instance: usize,
    /// The fact.
    pub loc: Loc,
    /// `a` and `b`, `pos` and `neg`, `from` and `to`, `output` and `input`, or `anode` and `cathode`.
    pub nodes: [usize; 2],
    pub device: Device,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Device {
    Resistance(Bounded),
    /// An ideal voltage. `modelled` is false for a part that only `provide`s one.
    Source {
        voltage: Bounded,
        modelled: bool,
    },
    Load(Bounded),
    Regulator {
        ground: usize,
        voltage: Bounded,
        quiescent: Bounded,
        dropout: Bounded,
        limit: Bounded,
    },
    Capacitor {
        capacitance: Bounded,
        /// `None` where the design does not bound it.
        series: Option<Bounded>,
    },
    Inductor {
        inductance: Bounded,
        series: Option<Bounded>,
    },
    Diode {
        forward: Bounded,
        /// The current at which it drops `forward`.
        at: Bounded,
        breakdown: Option<Bounded>,
    },
}

/// A model in the language of the simulator that the maker of a part gives out (`simulates`). It takes the place of
/// everything else the part states of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vendor {
    pub instance: usize,
    /// The fact.
    pub loc: Loc,
    /// The path of the file as written, relative to the file of the fact.
    pub file: Arc<str>,
    /// The subcircuit in it.
    pub name: Arc<str>,
    /// The node of each pin of the subcircuit, by the name it has there.
    pub pins: Vec<(Arc<str>, usize)>,
    pub origin: Arc<str>,
    pub licence: Arc<str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dynamic {
    pub elements: Vec<Modelled>,
    pub vendors: Vec<Vendor>,
    /// The nodes that mean `Return`, in path order.
    pub returns: Vec<usize>,
    /// The node of each net.
    pub node_of: Vec<usize>,
    /// The connected component pins that no model covers.
    pub unmodelled: Pins,
    /// The parts among them that cannot be simulated.
    pub bare: BTreeSet<usize>,
    pub problems: Vec<Problem>,
    /// The values that stand at their nominal because nothing bounds them.
    pub typical: Vec<Typical>,
}

/// A value of a model of which only the nominal is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Typical {
    /// By position in [`Design::instances`].
    pub instance: usize,
    /// As the function of `std::model` names it.
    pub name: &'static str,
    pub nominal: Bound,
}

impl Typical {
    pub fn unit(&self) -> &'static str {
        unit(self.name)
    }
}

/// The models of a settled design in which something outside holds the nets `supplied`: what provides those in the
/// design is left out.
pub fn dynamic(w: &World<'_>, design: &Design, supplied: &[usize]) -> Dynamic {
    let mut reader = Reader::new(w, design);
    reader.typical = Some(RefCell::default());
    let mut elements = Vec::new();
    let facts = || design.facts().filter(|(at, _)| is_fitted(design, *at));
    let vendors: Vec<Vendor> = facts().filter_map(|(at, fact)| reader.vendor(at, fact)).collect();
    let replaced: BTreeSet<usize> = vendors.iter().map(|v| v.instance).collect();
    for (at, fact) in facts().filter(|(at, _)| !replaced.contains(at)) {
        match reader.stored(at, fact) {
            Some(element) => elements.push(element),
            None => reader.model(at, fact),
        }
    }
    let supplies: Vec<Supply> = supplied
        .iter()
        .map(|net| Supply {
            net: *net,
            voltage: Quantity::point(0),
        })
        .collect();
    let stated = reader.parts.len();
    reader.provided(&supplies);
    let node = |net: usize| reader.node_of[net];
    for (i, part) in reader.parts.iter().enumerate() {
        elements.extend(element(part, i < stated, &node));
    }
    let mut returns: Vec<usize> = reader.returns.iter().map(|n| node(*n)).collect();
    returns.dedup();
    let unmodelled = reader.unmodelled();
    Dynamic {
        elements,
        vendors,
        returns,
        bare: reader.bare(&unmodelled),
        unmodelled: unmodelled.into_keys().collect(),
        node_of: reader.node_of,
        problems: reader.problems,
        typical: reader.typical.map(RefCell::into_inner).unwrap_or_default(),
    }
}

fn element(part: &Part, modelled: bool, node: &dyn Fn(usize) -> usize) -> Option<Modelled> {
    let device = match &part.model {
        Model::Resistance(r) => Device::Resistance(*r),
        Model::Source(voltage) => Device::Source {
            voltage: *voltage,
            modelled,
        },
        Model::Load(current) => Device::Load(*current),
        Model::Regulator(r) => Device::Regulator {
            ground: node(r.ground),
            voltage: r.voltage,
            quiescent: r.quiescent,
            dropout: r.dropout,
            limit: r.limit,
        },
    };
    Some(Modelled {
        // A supply has none; the caller knows it.
        instance: part.instance?,
        loc: part.loc?,
        nodes: part.nets.map(node),
        device,
    })
}

impl Reader<'_, '_> {
    /// The model of the maker that a fact names. Its pins count as covered.
    fn vendor(&mut self, at: usize, fact: &Fact) -> Option<Vendor> {
        if self.std("model", "SpiceModel") != Some(fact.value.def) {
            return None;
        }
        let text = |name: &str| match fact.value.field(name).map(Value::plain) {
            Some(Value::Str(text)) => Some(Arc::clone(text)),
            _ => None,
        };
        let (mut pins, mut covered) = (Vec::new(), Vec::new());
        for (key, value) in fact.value.field("pins")?.elements()? {
            let (Key::Name(name), Value::Point(point)) = (key, value.plain()) else {
                continue;
            };
            let node = self.node_of[self.design.net(at, *point)?];
            pins.push((name, node));
            // What the part provides there comes from the model.
            self.driven.insert((at, node));
            covered.extend(self.pin(at, *point));
        }
        self.covered.extend(covered);
        Some(Vendor {
            instance: at,
            loc: fact.loc,
            file: text("file")?,
            name: text("name")?,
            pins,
            origin: text("origin")?,
            licence: text("licence")?,
        })
    }
    /// The element of a fact that the operating point knows nothing of, or only a part.
    fn stored(&mut self, at: usize, fact: &Fact) -> Option<Modelled> {
        let is = |name: &str| self.std("model", name) == Some(fact.value.def);
        let ends = if is("CapacitorModel") || is("InductorModel") {
            ["a", "b"]
        } else if is("DiodeModel") {
            ["anode", "cathode"]
        } else {
            return None;
        };
        let end = |name: &str| match fact.value.field(name)?.plain() {
            Value::Point(point) => Some((self.design.net(at, *point)?, self.pin(at, *point)?)),
            _ => None,
        };
        let [(a, first), (b, second)] = [end(ends[0])?, end(ends[1])?];

        let stated = |name: &str| fact.value.field(name).and_then(|v| self.quantity(at, v));
        let value = |name: &'static str| self.bounded(at, name, &stated(name)?, &positive());
        let above_zero = |name: &'static str| {
            let nominal = || stated(name).and_then(|q| q.nominal);
            value(name)
                .filter(|v| v.nominal != Bound::ZERO)
                .ok_or_else(|| Problem::Open(at, fact.loc, name, nominal()))
        };
        let device = if is("CapacitorModel") {
            above_zero("capacitance").map(|capacitance| Device::Capacitor {
                capacitance,
                series: value("series"),
            })
        } else if is("InductorModel") {
            above_zero("inductance").map(|inductance| Device::Inductor {
                inductance,
                series: value("series"),
            })
        } else {
            above_zero("forward").and_then(|forward| {
                Ok(Device::Diode {
                    forward,
                    at: above_zero("at")?,
                    breakdown: value("breakdown"),
                })
            })
        };
        match device {
            Ok(device) => {
                self.covered.extend([first, second]);
                Some(Modelled {
                    instance: at,
                    loc: fact.loc,
                    nodes: [self.node_of[a], self.node_of[b]],
                    device,
                })
            }
            // The operating point may still know its resistance.
            Err(problem) => {
                self.problems.push(problem);
                None
            }
        }
    }
}
