//! The operating point of a design (spec section 9.9): voltages, currents and dissipation at direct current, over all
//! tolerances, from the linear models that parts state with the facts of `std::model`.
//!
//! [`solve`] makes a network of these facts and answers with an [`Answer`] per net, element and part. An answer is a
//! proven range and says how it came about: which values it depends on, at which end of each it is least and greatest,
//! and which pins without a model would change it. What cannot be answered says why; nothing is assumed in silence.
//!
//! - [`linear`]: elimination over exact numbers
//! - [`bounds`]: what holds for all values at once
//! - [`network`]: the equations, and the range of what follows from them
//! - `explain`: answers as text

mod bounds;
mod dynamic;
mod explain;
mod linear;
mod network;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Bound, Limits};

use super::program::{DefId, Space};
use super::query::design::{Design, View};
use super::query::facts::Fact;
use super::query::fragment::PointRole;
use super::query::path::Key;
use super::query::quantity::Quantity;
use super::query::select::{Element as Selected, Selection};
use super::query::union::Classes;
use super::query::value::{Loc, MeaningRef, PointRef, Value};
use super::query::world::World;

pub use dynamic::{Device, Dynamic, Modelled, Typical, Vendor, dynamic};
pub use explain::{Topic, quantity};
pub use network::End;
use network::{Network, Output, Range, Refused, Resistor, Solver};

/// A net held at a voltage from outside, as a test supplies it. It replaces what the design says provides the net.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Supply {
    /// By position in [`Design::nets`].
    pub net: usize,
    pub voltage: Quantity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Resistance,
    /// A source that a model states, that a part provides (spec 9.3), or that a [`Supply`] brings.
    Source,
    Load,
    Regulator,
}

/// A linear element of the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Element {
    pub kind: Kind,
    /// The instance that states it, by position in [`Design::instances`]. `None` for a [`Supply`].
    pub instance: Option<usize>,
    /// The fact.
    pub loc: Option<Loc>,
    /// The nets it is between: `a` and `b`, `pos` and `neg`, `from` and `to`, or `output` and `input`.
    pub nets: [usize; 2],
    /// From the first net to the second through a resistance or load; out of `pos` or `output` of the others.
    pub current: Result<Answer, Unknown>,
    /// What it turns into heat. A source has none: it stands for something that is not modelled.
    pub power: Result<Answer, Unknown>,
}

/// A value that an element has from the design.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    /// By position in [`OperatingPoint::elements`].
    pub element: usize,
    /// `resistance`, `voltage`, `current` or `quiescent`.
    pub name: &'static str,
    pub limits: Limits,
    pub nominal: Bound,
}

/// The component pins without a model, as instance and position in its points.
pub type Pins = BTreeSet<(usize, u32)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// With every value at its nominal; the middle of a range that has none.
    pub nominal: Bound,
    /// Every number that is possible.
    pub limits: Limits,
    /// Where each value stands (by position in [`OperatingPoint::values`]) when the least and the greatest number are
    /// reached. `None` if `limits` may be wider than what can happen.
    pub reached: Option<[BTreeMap<usize, End>; 2]>,
    /// The pins whose current would change this and is not in it.
    pub without: Pins,
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Unknown {
    /// Nothing with a model is connected.
    NoModel,
    /// No resistance or source leads to a net that means `Return`.
    Floating,
    /// The equations have no single solution.
    Singular,
    /// The ranges are so wide that no bound can be stated.
    Range,
    /// It has no such quantity.
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetPoint {
    /// The net the voltage is against: the first that means `Return` among those that are connected.
    pub reference: Option<usize>,
    pub voltage: Result<Answer, Unknown>,
    /// The nominal current of each element into the net and the nets that conductors join to it. The sum is zero.
    pub balance: Vec<(usize, Bound)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Limit {
    /// Input above output by at least the dropout voltage.
    Headroom,
    /// The output current between zero and the limit.
    Current,
}

/// What must hold for the model of a regulator to be true. Where it does not, its answers and all that depend on them
/// are not true either.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub element: usize,
    pub limit: Limit,
    pub have: Result<Answer, Unknown>,
    pub need: Limits,
    /// `None` if it holds for some values only, or if pins without a model decide.
    pub holds: Option<bool>,
}

/// Something in the statements that kept an element out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// A value of a model is not bounded: the instance, the fact, the value, and its nominal if it is only typical.
    Open(usize, Loc, &'static str, Option<Bound>),
    /// Provisions of one net that have no voltage in common.
    Conflict(usize, Vec<Loc>),
    /// A source in a loop of sources.
    Loop(Option<usize>, Option<Loc>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperatingPoint {
    pub elements: Vec<Element>,
    pub values: Vec<Given>,
    /// By position in [`Design::nets`]; only those of the electrical medium.
    pub nets: BTreeMap<usize, NetPoint>,
    /// The heat of each instance with a resistance, load or regulator.
    pub parts: BTreeMap<usize, Result<Answer, Unknown>>,
    pub conditions: Vec<Condition>,
    /// The connected component pins that no model covers, on nets with a voltage or not.
    pub unmodelled: Pins,
    /// Those of them whose current is known as a typical value alone, or not at all, though the part has a model.
    pub typical: Pins,
    /// The parts of `unmodelled` that state no model with which one could calculate.
    pub bare: BTreeSet<usize>,
    pub problems: Vec<Problem>,
}

/// A value of a model: a number to calculate with, and what is possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounded {
    /// Open on a side where only a typical value is known.
    pub limits: Limits,
    /// The middle of a range that has none.
    pub nominal: Bound,
}

impl Bounded {
    /// The values of `q` that are possible at all.
    fn of(q: &Quantity, possible: &Limits) -> Option<Bounded> {
        let limits = q.hull().intersect(possible);
        let nominal = q.nominal.filter(|n| limits.contains(*n));
        (!limits.is_empty() && limits.is_bounded()).then_some(())?;
        Some(Bounded {
            limits,
            nominal: nominal.or_else(|| limits.middle())?,
        })
    }

    /// As [`Bounded::of`]; without bounds the nominal, which is then only typical.
    fn or_typical(q: &Quantity, possible: &Limits) -> Option<Bounded> {
        Bounded::of(q, possible).or_else(|| {
            let limits = q.hull().intersect(possible);
            let nominal = q.nominal.filter(|n| limits.contains(*n))?;
            Some(Bounded { limits, nominal })
        })
    }

    /// Whether the number is no more than what is usual: no part has to keep to it.
    pub fn is_typical(&self) -> bool {
        !self.limits.is_bounded()
    }
}

enum Model {
    Resistance(Bounded),
    Source(Bounded),
    Load(Bounded),
    Regulator(Box<Regulator>),
}

struct Regulator {
    ground: usize,
    voltage: Bounded,
    /// Zero without a bound where the part says nothing of it.
    quiescent: Bounded,
    dropout: Bounded,
    limit: Bounded,
}

/// An element before it is solved; its ends are nodes.
struct Part {
    instance: Option<usize>,
    loc: Option<Loc>,
    nets: [usize; 2],
    /// The pins that its model covers, with their nets.
    pins: Vec<((usize, u32), usize)>,
    model: Model,
}

/// A pin that a part holds at a voltage.
struct Provision {
    pin: (usize, u32),
    net: usize,
    loc: Loc,
    voltage: Quantity,
}

struct Reader<'s, 'a> {
    w: &'s World<'a>,
    design: &'s Design,
    parts: Vec<Part>,
    covered: Pins,
    /// The instances whose pins are contacts to something outside of the design.
    contacts: BTreeSet<usize>,
    /// Where an instance has a source of its own, by instance and node.
    driven: BTreeSet<(usize, usize)>,
    returns: Vec<usize>,
    /// The first net of those that conductors join, by net.
    node_of: Vec<usize>,
    problems: Vec<Problem>,
    /// For a simulation, which needs numbers and proves nothing: the values without bounds that were read at their
    /// nominal. `None` where only bounds count.
    typical: Option<RefCell<Vec<Typical>>>,
}

fn positive() -> Limits {
    Limits::at_least(Bound::ZERO)
}

/// A part that is not fitted is open between its pins (spec 10.2): its models count nowhere.
fn is_fitted(design: &Design, at: usize) -> bool {
    design.instances.get(at).is_some_and(|i| i.fitted)
}
/// The operating point of a settled design.
pub fn solve(w: &World<'_>, design: &Design, supplies: &[Supply]) -> OperatingPoint {
    let mut reader = Reader::new(w, design);
    for (at, fact) in design.facts().filter(|(at, _)| is_fitted(design, *at)) {
        reader.model(at, fact);
    }
    reader.provided(supplies);
    let unmodelled = reader.unmodelled();
    let bare = reader.bare(&unmodelled);
    let Reader {
        parts,
        node_of,
        returns,
        problems,
        ..
    } = reader;
    let mut circuit = Circuit::new(parts, node_of, &returns, unmodelled, problems);
    circuit.solve();
    let mut point = circuit.finish(w, design);
    point.bare = bare;
    point
}

impl<'s, 'a> Reader<'s, 'a> {
    fn new(w: &'s World<'a>, design: &'s Design) -> Reader<'s, 'a> {
        let systems = design.systems(w);
        let nets = 0..design.nets.len();
        let node_of = nets
            .clone()
            .map(|n| systems.with(n).next().unwrap_or(n))
            .collect();
        let meaning = w.program.std_def("electrical", Space::Meaning, "Return");
        let selection = Selection::new(w, design);
        let is_return = |net: &usize| {
            let meaning = meaning.map(|def| MeaningRef {
                def,
                number: None,
                members: Vec::new(),
            });
            meaning.is_some_and(|m| selection.has(Selected::Net(*net), &m) == Some(true))
        };
        Reader {
            w,
            design,
            parts: Vec::new(),
            covered: Pins::new(),
            contacts: BTreeSet::new(),
            driven: BTreeSet::new(),
            returns: nets.filter(is_return).collect(),
            node_of,
            problems: Vec::new(),
            typical: None,
        }
    }

    fn std(&self, file: &str, name: &str) -> Option<DefId> {
        self.w.program.std_def(file, Space::Value, name)
    }

    fn pin(&self, at: usize, point: PointRef) -> Option<(usize, u32)> {
        match point {
            PointRef::Own(i) => Some((at, i)),
            PointRef::Child(child, i) => {
                let children = &self.design.instances.get(at)?.children;
                Some((*children.get(child as usize)?, i))
            }
        }
    }

    fn quantity(&self, at: usize, value: &Value) -> Option<Quantity> {
        match value.plain() {
            Value::Quantity(q) => Some((**q).clone()),
            Value::Sym(s) => Some(s.eval(&View {
                design: self.design,
                at,
            })),
            _ => None,
        }
    }

    /// The value `name` of a model of the instance `at`.
    fn bounded(&self, at: usize, name: &'static str, q: &Quantity, possible: &Limits) -> Option<Bounded> {
        Bounded::of(q, possible).or_else(|| {
            let typical = self.typical.as_ref()?;
            let nominal = q.nominal.filter(|n| possible.contains(*n))?;
            typical.borrow_mut().push(Typical {
                instance: at,
                name,
                nominal,
            });
            Bounded::or_typical(q, possible)
        })
    }

    fn model(&mut self, at: usize, fact: &Fact) {
        let is = |name: &str| self.std("model", name) == Some(fact.value.def);
        let end = |name: &str| match fact.value.field(name)?.plain() {
            Value::Point(point) => Some((self.design.net(at, *point)?, self.pin(at, *point)?)),
            _ => None,
        };
        if is("ContactModel") {
            self.contacts.insert(at);
            return;
        }

        let value = |name: &'static str, possible: &Limits| {
            let q = fact.value.field(name).and_then(|v| self.quantity(at, v));
            let nominal = q.as_ref().and_then(|q| q.nominal);
            let bounded = q.and_then(|q| self.bounded(at, name, &q, possible));
            bounded.ok_or(Problem::Open(at, fact.loc, name, nominal))
        };
        let names: &[&str] = if [
            "ResistanceModel",
            "BlockingModel",
            "CapacitorModel",
            "InductorModel",
        ]
        .iter()
        .any(|n| is(n))
        {
            &["a", "b"]
        } else if is("SourceModel") {
            &["pos", "neg"]
        } else if is("LoadModel") {
            &["from", "to"]
        } else if is("RegulatorModel") {
            &["output", "input", "ground"]
        } else {
            return;
        };
        let ends: Vec<_> = names.iter().filter_map(|n| end(n)).collect();
        let [(first, _), (second, _), rest @ ..] = ends.as_slice() else {
            return;
        };
        let (first, second) = (*first, *second);
        let drives = is("SourceModel") || is("RegulatorModel");
        let model = if is("BlockingModel") || is("CapacitorModel") {
            Ok(None)
        } else if is("ResistanceModel") {
            value("resistance", &positive()).map(|r| Some(Model::Resistance(r)))
        } else if is("InductorModel") {
            value("series", &positive()).map(|r| Some(Model::Resistance(r)))
        } else if is("SourceModel") {
            value("voltage", &Limits::ENTIRE).map(|v| Some(Model::Source(v)))
        } else if is("LoadModel") {
            value("current", &Limits::ENTIRE).map(|i| Some(Model::Load(i)))
        } else if let [(ground, _)] = rest {
            let regulator = || {
                // What it takes for itself moves its input alone: where that has no bounds its output is still known.
                let none = Bounded {
                    limits: positive(),
                    nominal: Bound::ZERO,
                };
                Ok(Some(Model::Regulator(Box::new(Regulator {
                    ground: *ground,
                    voltage: value("voltage", &Limits::ENTIRE)?,
                    dropout: value("dropout", &positive())?,
                    quiescent: value("quiescent", &positive())
                        .ok()
                        .or_else(|| {
                            Bounded::or_typical(
                                &self.quantity(at, fact.value.field("quiescent")?)?,
                                &positive(),
                            )
                        })
                        .unwrap_or(none),
                    limit: value("limit", &positive())?,
                }))))
            };
            regulator()
        } else {
            return;
        };
        match model {
            Err(problem) => self.problems.push(problem),
            Ok(model) => {
                self.covered.extend(ends.iter().map(|(_, pin)| *pin));
                if drives {
                    self.driven.insert((at, self.node_of[first]));
                }
                self.parts.extend(model.map(|model| Part {
                    instance: Some(at),
                    loc: Some(fact.loc),
                    nets: [first, second],
                    pins: ends.iter().map(|(net, pin)| (*pin, *net)).collect(),
                    model,
                }));
            }
        }
    }

    /// The nets that a part or a test holds at a voltage.
    fn provided(&mut self, supplies: &[Supply]) {
        let Some(ground) = self.returns.first().copied() else {
            return;
        };
        let mut held = BTreeSet::new();
        for supply in supplies {
            let node = self.node_of[supply.net];
            if let Some(voltage) = Bounded::of(&supply.voltage, &Limits::ENTIRE)
                && held.insert(node)
            {
                self.parts.push(Part {
                    instance: None,
                    loc: None,
                    nets: [supply.net, ground],
                    pins: Vec::new(),
                    model: Model::Source(voltage),
                });
            }
        }
        let provision = self.std("electrical", "Provision");
        let mut stated: BTreeMap<usize, Vec<Provision>> = BTreeMap::new();
        for (at, fact) in self
            .design
            .facts()
            .filter(|(_, f)| Some(f.value.def) == provision)
        {
            let Some(Value::Point(point)) = fact.value.field("at").map(Value::plain) else {
                continue;
            };
            let of = self
                .design
                .point(at, *point)
                .and_then(|(i, _)| self.design.instances.get(i));
            if of.is_some_and(|i| !i.fitted) {
                continue;
            }
            let voltage = fact.value.field("bounds").and_then(|bounds| {
                let bounds = bounds.elements()?;
                let (_, v) = bounds
                    .into_iter()
                    .find(|(k, _)| *k == Key::Name("voltage".into()))?;
                self.quantity(at, &v)
            });
            let (Some(net), Some(pin), Some(voltage)) =
                (self.design.net(at, *point), self.pin(at, *point), voltage)
            else {
                continue;
            };
            let node = self.node_of[net];
            let bounded = voltage.hull().is_bounded();
            if !bounded || self.driven.contains(&(at, node)) {
                continue;
            }
            self.covered.insert(pin);
            if !held.contains(&node) {
                stated.entry(node).or_default().push(Provision {
                    pin,
                    net,
                    loc: fact.loc,
                    voltage,
                });
            }
        }
        for provisions in stated.into_values() {
            let Some(first) = provisions.first() else {
                continue;
            };
            let voltages = provisions.iter().map(|p| &p.voltage);
            let common = voltages.fold(Quantity::ENTIRE, |a, b| a.intersect(b));
            let at = first.pin.0;
            match Bounded::of(&common, &Limits::ENTIRE) {
                Some(voltage) => self.parts.push(Part {
                    instance: Some(at),
                    loc: Some(first.loc),
                    nets: [first.net, self.return_of(at).unwrap_or(ground)],
                    pins: provisions.iter().map(|p| (p.pin, p.net)).collect(),
                    model: Model::Source(voltage),
                }),
                None => {
                    let places = provisions.iter().map(|p| p.loc).collect();
                    self.problems.push(Problem::Conflict(first.net, places));
                }
            }
        }
    }

    /// The first `Return` net that an instance is connected to.
    fn return_of(&self, at: usize) -> Option<usize> {
        let points = self.design.instances.get(at)?.fragment.points.len();
        let own = (0..u32::try_from(points).ok()?).filter_map(|i| self.design.net(at, PointRef::Own(i)));
        own.filter(|n| self.returns.contains(n)).min()
    }

    /// The parts with a pin in `unmodelled` that cannot be calculated with: no pin of theirs has a model, or a value of a
    /// model of theirs has no bound. What a contact leads to is outside of the design and not theirs.
    fn bare(&self, unmodelled: &BTreeMap<(usize, u32), usize>) -> BTreeSet<usize> {
        let covered: BTreeSet<usize> = self.covered.iter().map(|(at, _)| *at).collect();
        let open = self.problems.iter().filter_map(|p| match p {
            Problem::Open(at, ..) => Some(*at),
            _ => None,
        });
        let open: BTreeSet<usize> = open.collect();
        let parts = unmodelled.keys().map(|(at, _)| *at);
        parts
            .filter(|at| !self.contacts.contains(at) && (!covered.contains(at) || open.contains(at)))
            .collect()
    }

    /// Connected pins of components without a model, by node. A part with all its pins on one node, such as a test
    /// point, takes no current.
    fn unmodelled(&self) -> BTreeMap<(usize, u32), usize> {
        let mut out = BTreeMap::new();
        for (at, instance) in self.design.instances.iter().enumerate() {
            if !instance.fitted || !self.w.is_component(instance.fragment.module) {
                continue;
            }
            let points = instance.fragment.points.iter().zip(0..);
            let pins = points.filter(|(p, _)| {
                p.role == PointRole::Port && !p.unused && self.w.medium(p.kind) == Some("electrical")
            });
            let pins: Vec<(u32, usize)> = pins
                .filter_map(|(_, i)| Some((i, self.node_of[self.design.net(at, PointRef::Own(i))?])))
                .collect();
            let nodes: BTreeSet<usize> = pins.iter().map(|(_, node)| *node).collect();
            if nodes.len() > 1 {
                let open = pins
                    .into_iter()
                    .filter(|(i, _)| !self.covered.contains(&(at, *i)));
                out.extend(open.map(|(i, node)| ((at, i), node)));
            }
        }
        out
    }
}

type Solved = Result<Answer, Unknown>;

struct Circuit {
    parts: Vec<Part>,
    node_of: Vec<usize>,
    unmodelled: BTreeMap<(usize, u32), usize>,
    typical: Pins,
    problems: Vec<Problem>,
    /// By node with an element: the node its voltage is against.
    reference: BTreeMap<usize, usize>,
    /// The nodes whose voltage nothing fixes.
    floating: BTreeSet<usize>,
    values: Vec<Given>,
    voltages: BTreeMap<usize, Solved>,
    currents: Vec<Solved>,
    powers: Vec<Solved>,
    conditions: Vec<Condition>,
}

impl Part {
    /// The nets whose voltages it relates, and those that current passes to besides.
    fn fixes(&self) -> Option<[usize; 2]> {
        match &self.model {
            Model::Resistance(_) | Model::Source(_) => Some(self.nets),
            Model::Load(_) => None,
            Model::Regulator(r) => Some([self.nets[0], r.ground]),
        }
    }

    fn touches(&self) -> Vec<usize> {
        let mut nets = self.nets.to_vec();
        if let Model::Regulator(r) = &self.model {
            nets.push(r.ground);
        }
        nets
    }

    fn is_source(&self) -> bool {
        matches!(self.model, Model::Source(_) | Model::Regulator(_))
    }
}

/// What an element is in the network of its block.
struct Built {
    part: usize,
    current: Output,
    resistor: Option<Resistor>,
}

impl Circuit {
    fn new(
        parts: Vec<Part>,
        node_of: Vec<usize>,
        returns: &[usize],
        unmodelled: BTreeMap<(usize, u32), usize>,
        problems: Vec<Problem>,
    ) -> Circuit {
        let mut circuit = Circuit {
            parts: Vec::new(),
            unmodelled,
            typical: Pins::new(),
            problems,
            reference: BTreeMap::new(),
            floating: BTreeSet::new(),
            values: Vec::new(),
            voltages: BTreeMap::new(),
            currents: Vec::new(),
            powers: Vec::new(),
            conditions: Vec::new(),
            node_of,
        };
        let mut sources = Classes::new(circuit.node_of.len());
        for part in parts {
            if part.is_source()
                && let Some([a, b]) = part.fixes().map(|n| n.map(|n| circuit.node_of[n]))
            {
                if sources.find(a) == sources.find(b) {
                    circuit.problems.push(Problem::Loop(part.instance, part.loc));
                    circuit.uncover(&part);
                    continue;
                }
                sources.join(a, b);
            }
            if let Model::Regulator(r) = &part.model
                && r.quiescent.is_typical()
            {
                // The output, its first pin, does not depend on it.
                for (pin, net) in part.pins.iter().skip(1) {
                    circuit.unmodelled.insert(*pin, circuit.node_of[*net]);
                    circuit.typical.insert(*pin);
                }
            }
            circuit.parts.push(part);
        }
        circuit.refer(returns);
        circuit.currents = vec![Err(Unknown::Floating); circuit.parts.len()];
        circuit.powers = vec![Err(Unknown::Floating); circuit.parts.len()];
        circuit
    }

    /// The current of a source that is left out is not known at its pins.
    fn uncover(&mut self, part: &Part) {
        let pins = part.pins.iter().map(|(pin, net)| (*pin, self.node_of[*net]));
        self.unmodelled.extend(pins);
    }

    /// Chooses the reference of each connected part of the circuit and finds what nothing holds to it.
    fn refer(&mut self, returns: &[usize]) {
        let len = self.node_of.len();
        let (mut connected, mut held) = (Classes::new(len), Classes::new(len));
        let mut nodes = BTreeSet::new();
        for part in &self.parts {
            let touched: Vec<usize> = part.touches().iter().map(|n| self.node_of[*n]).collect();
            for node in &touched {
                nodes.insert(*node);
                connected.join(touched[0], *node);
            }
            if let Some([a, b]) = part.fixes() {
                held.join(self.node_of[a], self.node_of[b]);
            }
        }
        let mut first: BTreeMap<usize, usize> = BTreeMap::new();
        for net in returns {
            let node = self.node_of[*net];
            if nodes.contains(&node) {
                first.entry(connected.find(node)).or_insert(node);
            }
        }
        for node in nodes {
            match first.get(&connected.find(node)) {
                Some(reference) if held.find(node) == held.find(*reference) => {
                    self.reference.insert(node, *reference);
                }
                _ => {
                    self.floating.insert(node);
                }
            }
        }
    }

    /// The node of a net unless it is a reference or floating.
    fn free(&self, net: usize) -> Option<usize> {
        let node = self.node_of[net];
        self.reference.get(&node).filter(|r| **r != node).map(|_| node)
    }

    /// Solves each block: what hangs together other than over a reference.
    fn solve(&mut self) {
        let mut blocks = Classes::new(self.node_of.len());
        for part in &self.parts {
            let free: Vec<usize> = part.touches().iter().filter_map(|n| self.free(*n)).collect();
            free.iter().for_each(|n| blocks.join(free[0], *n));
        }
        let mut of: BTreeMap<usize, (Vec<usize>, Vec<usize>)> = BTreeMap::new();
        for (node, reference) in &self.reference {
            if node == reference {
                let zero = Answer::exactly(Bound::ZERO);
                self.voltages.insert(*node, Ok(zero));
            } else {
                of.entry(blocks.find(*node)).or_default().0.push(*node);
            }
        }
        for (i, part) in self.parts.iter().enumerate() {
            if let Some(node) = part.touches().iter().find_map(|n| self.free(*n)) {
                of.entry(blocks.find(node)).or_default().1.push(i);
            }
        }
        for (nodes, parts) in of.into_values() {
            self.block(&nodes, &parts);
        }
    }

    fn block(&mut self, nodes: &[usize], parts: &[usize]) {
        let mut network = Network::default();
        let index: BTreeMap<usize, usize> = nodes.iter().map(|n| (*n, network.unknown())).collect();
        let first_value = self.values.len();
        let mut built = Vec::new();
        for i in parts {
            built.extend(self.build(*i, &mut network, &index));
        }
        let solver = match Solver::new(&network) {
            Ok(solver) => solver,
            Err(refused) => {
                let why = match refused {
                    Refused::Singular => Unknown::Singular,
                    Refused::Range => Unknown::Range,
                };
                for node in nodes {
                    self.voltages.insert(*node, Err(why));
                }
                for i in parts {
                    self.currents[*i] = Err(why);
                    self.powers[*i] = Err(why);
                }
                return;
            }
        };
        let pins: Vec<((usize, u32), usize)> = self
            .unmodelled
            .iter()
            .filter_map(|(pin, node)| Some((*pin, *index.get(node)?)))
            .collect();
        let answer = |out: &Output, range: Option<Range>| -> Solved {
            let range = range.ok_or(Unknown::Range)?;
            let open = pins.iter().filter(|(_, node)| solver.depends_on(out, *node));
            let ends =
                |ends: BTreeMap<usize, End>| ends.into_iter().map(|(v, e)| (first_value + v, e)).collect();
            Ok(Answer {
                nominal: range.nominal,
                limits: range.limits,
                reached: range.reached.map(|both| both.map(|e| ends(e.ends))),
                without: open.map(|(pin, _)| *pin).collect(),
            })
        };
        for node in nodes {
            let out = Network::voltage(index.get(node).copied(), None);
            self.voltages.insert(*node, answer(&out, solver.range(&out)));
        }
        for b in &built {
            let part = &self.parts[b.part];
            let current = answer(&b.current, solver.range(&b.current));
            let at = |net: usize| index.get(&self.node_of[net]).copied();
            let across = |a: usize, b: usize| {
                let out = Network::voltage(at(a), at(b));
                answer(&out, solver.range(&out))
            };
            let known = |net: usize| !self.floating.contains(&self.node_of[net]);
            let power = match (&part.model, &b.resistor) {
                (Model::Resistance(_), Some(resistor)) => answer(&b.current, solver.power(resistor)),
                (Model::Load(_), _) if part.nets.iter().all(|n| known(*n)) => {
                    let voltage = across(part.nets[0], part.nets[1]);
                    voltage.and_then(|v| Ok(v.times(current.as_ref().map_err(|e| *e)?)))
                }
                (Model::Regulator(regulator), _) if known(part.nets[1]) => {
                    let own = Answer::of(&regulator.quiescent);
                    let drop = across(part.nets[1], part.nets[0]);
                    let input = across(part.nets[1], regulator.ground);
                    drop.and_then(|drop| {
                        let passed = drop.times(current.as_ref().map_err(|e| *e)?);
                        Ok(passed.plus(&input?.times(&own)))
                    })
                }
                (Model::Source(_), _) => Err(Unknown::None),
                _ => Err(Unknown::Floating),
            };
            if let Model::Regulator(regulator) = &part.model {
                let Regulator { dropout, limit, .. } = &**regulator;
                let drop = if known(part.nets[1]) {
                    across(part.nets[1], part.nets[0])
                } else {
                    Err(Unknown::Floating)
                };
                let above = |least| Limits::between(least, None);
                let below = |most| Limits::between(Some(Bound::ZERO), most);
                let headroom = Condition::new(
                    b.part,
                    Limit::Headroom,
                    drop,
                    above(dropout.limits.upper()),
                    &above(dropout.limits.lower()),
                );

                let current = Condition::new(
                    b.part,
                    Limit::Current,
                    current.clone(),
                    below(limit.limits.lower()),
                    &below(limit.limits.upper()),
                );
                self.conditions.extend([headroom, current]);
            }
            self.currents[b.part] = current;
            self.powers[b.part] = power;
        }
    }

    /// Adds an element to the network, and its values in the order of the network's variables.
    fn build(&mut self, part: usize, network: &mut Network, index: &BTreeMap<usize, usize>) -> Option<Built> {
        let of = &self.parts[part];
        let at = |net: usize| index.get(&self.node_of[net]).copied();
        let [first, second] = of.nets.map(at);
        let mut resistor = None;
        let mut given = Vec::new();
        let current = match &of.model {
            Model::Resistance(r) => {
                let is_short = self.node_of[of.nets[0]] == self.node_of[of.nets[1]];
                if is_short || of.nets.iter().any(|n| self.floating.contains(&self.node_of[*n])) {
                    let zero = Answer::exactly(Bound::ZERO);
                    if is_short {
                        self.currents[part] = Ok(zero.clone());
                        self.powers[part] = Ok(zero);
                    }
                    return None;
                }
                let made = network.resistor(first, second, &r.limits, r.nominal)?;
                given.push(("resistance", *r));
                let current = made.current.clone();
                resistor = Some(made);
                current
            }
            Model::Source(v) => {
                given.push(("voltage", *v));
                network.source(first, second, &v.limits, v.nominal)?.1
            }
            Model::Load(i) => {
                given.push(("current", *i));
                network.load(first, second, &i.limits, i.nominal)?.1
            }
            Model::Regulator(regulator) => {
                let Regulator {
                    ground,
                    voltage,
                    quiescent,
                    ..
                } = &**regulator;
                let ground = at(*ground);
                given.push(("voltage", *voltage));
                given.push(("quiescent", *quiescent));
                let (_, current) = network.source(first, ground, &voltage.limits, voltage.nominal)?;
                // What the source draws from its ground is drawn from the input instead.
                network.mirrored(&current, second, ground);
                let own = match quiescent.is_typical() {
                    true => Limits::point(quiescent.nominal),
                    false => quiescent.limits,
                };
                network.load(second, ground, &own, quiescent.nominal)?;
                current
            }
        };
        self.values.extend(given.into_iter().map(|(name, v)| Given {
            element: part,
            name,
            limits: v.limits,
            nominal: v.nominal,
        }));
        Some(Built {
            part,
            current,
            resistor,
        })
    }

    fn finish(self, w: &World<'_>, design: &Design) -> OperatingPoint {
        let mut parts: BTreeMap<usize, Solved> = BTreeMap::new();
        for (part, power) in self.parts.iter().zip(&self.powers) {
            let Some(at) = part.instance.filter(|_| !matches!(part.model, Model::Source(_))) else {
                continue;
            };
            let sum = match (parts.remove(&at), power.clone()) {
                (None, power) => power,
                (Some(Ok(a)), Ok(b)) => Ok(a.plus(&b)),
                (Some(Err(why)), _) | (_, Err(why)) => Err(why),
            };
            parts.insert(at, sum);
        }
        for (at, power) in &mut parts {
            if let Ok(power) = power {
                let own = self.unmodelled.keys().filter(|(instance, _)| instance == at);
                power.without.extend(own.copied());
            }
        }
        let mut balance: BTreeMap<usize, Vec<(usize, Bound)>> = BTreeMap::new();
        for (i, (part, current)) in self.parts.iter().zip(&self.currents).enumerate() {
            let Ok(current) = current else { continue };
            let i_out = current.nominal;
            let mut flows = match &part.model {
                Model::Source(_) => vec![(part.nets[0], i_out), (part.nets[1], i_out.neg())],
                Model::Resistance(_) | Model::Load(_) => {
                    vec![(part.nets[0], i_out.neg()), (part.nets[1], i_out)]
                }
                Model::Regulator(r) => vec![
                    (part.nets[0], i_out),
                    (part.nets[1], i_out.add(&r.quiescent.nominal).neg()),
                    (r.ground, r.quiescent.nominal),
                ],
            };
            flows.retain(|(net, _)| !self.floating.contains(&self.node_of[*net]));
            for (net, current) in flows {
                balance.entry(self.node_of[net]).or_default().push((i, current));
            }
        }
        let electrical = design.nets.iter().enumerate();
        let nets = electrical
            .filter(|(_, net)| w.medium(net.kind) == Some("electrical"))
            .map(|(i, _)| {
                let node = self.node_of[i];
                let floating = self.floating.contains(&node);
                let none = if floating {
                    Unknown::Floating
                } else {
                    Unknown::NoModel
                };
                let point = NetPoint {
                    reference: self.reference.get(&node).copied(),
                    voltage: self.voltages.get(&node).cloned().unwrap_or(Err(none)),
                    balance: balance.get(&node).cloned().unwrap_or_default(),
                };
                (i, point)
            })
            .collect();
        let solved = self.currents.into_iter().zip(self.powers);
        let elements = self
            .parts
            .into_iter()
            .zip(solved)
            .map(|(part, (current, power))| Element {
                kind: match part.model {
                    Model::Resistance(_) => Kind::Resistance,
                    Model::Source(_) => Kind::Source,
                    Model::Load(_) => Kind::Load,
                    Model::Regulator(_) => Kind::Regulator,
                },
                instance: part.instance,
                loc: part.loc,
                nets: part.nets,
                current,
                power,
            })
            .collect();
        OperatingPoint {
            elements,
            values: self.values,
            nets,
            parts,
            conditions: self.conditions,
            unmodelled: self.unmodelled.into_keys().collect(),
            typical: self.typical,
            bare: BTreeSet::new(),
            problems: self.problems,
        }
    }
}

impl Answer {
    fn exactly(value: Bound) -> Answer {
        Answer {
            nominal: value,
            limits: Limits::point(value),
            reached: Some([BTreeMap::new(), BTreeMap::new()]),
            without: Pins::new(),
        }
    }

    fn of(value: &Bounded) -> Answer {
        Answer {
            limits: value.limits,
            reached: None,
            ..Answer::exactly(value.nominal)
        }
    }

    /// Both factors may depend on the same values, so the range holds every product and may be too wide.
    fn times(&self, other: &Answer) -> Answer {
        self.with(
            other,
            self.nominal.mul(&other.nominal),
            self.limits.mul(&other.limits),
        )
    }

    fn plus(&self, other: &Answer) -> Answer {
        self.with(
            other,
            self.nominal.add(&other.nominal),
            self.limits.add(&other.limits),
        )
    }

    fn with(&self, other: &Answer, nominal: Bound, limits: Limits) -> Answer {
        let point = limits.point_value().is_some();
        Answer {
            nominal,
            limits,
            reached: point.then(|| [BTreeMap::new(), BTreeMap::new()]),
            without: self.without.union(&other.without).copied().collect(),
        }
    }
}

impl Condition {
    /// `need` is enough whatever the limit of the part is exactly, `possible` is what the most favourable part allows.
    fn new(element: usize, limit: Limit, have: Solved, need: Limits, possible: &Limits) -> Condition {
        let known = have.as_ref().ok().filter(|h| h.without.is_empty());
        let holds = known.and_then(|h| {
            if need.contains_limits(&h.limits) {
                Some(true)
            } else if possible.intersect(&h.limits).is_empty() {
                Some(false)
            } else {
                None
            }
        });
        Condition {
            element,
            limit,
            have,
            need,
            holds,
        }
    }
}

impl OperatingPoint {
    /// Whether every condition of the models holds for all values.
    pub fn is_valid(&self) -> bool {
        self.conditions.iter().all(|c| c.holds == Some(true))
    }
}
