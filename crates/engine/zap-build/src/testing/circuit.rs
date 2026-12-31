//! The circuit of a design for the simulator, from the facts of `std::model` ([`zap_lang::operating::dynamic`]).
//!
//! Every number with a tolerance is a [`Knob`]: a run gives each a place in its range, so nominal runs, corners and
//! samples are the same circuit with other numbers.
//!
//! The models are behavioural. A regulator is a current from input to output that grows with what the output lacks, up
//! to its limit, so its output stands up to 0.1 % low under load; it needs its dropout voltage and has no soft start. A
//! load takes its current from [`LOAD_FROM`] on. A diode is the exponential one through its stated point.

use std::collections::{BTreeMap, BTreeSet};

use zap_base::num::{Bound, math};
use zap_lang::operating::{Bounded, Device, Dynamic, Modelled, Typical, quantity};
use zap_lang::query::design::Design;
use zap_lang::query::value::PointRef;
use zap_solvers::sim::{Circuit, Element, Kind, Wave};

/// The deviation of a regulator's output, relative to its voltage, at which it gives its largest current.
const REGULATION: f64 = 1e-3;
/// The voltage in volts from which on a load takes all of its current.
const LOAD_FROM: f64 = 0.2;
/// The resistance in ohms that stands for none: an engine refuses 0.
const SHORT: f64 = 1e-6;
/// Holds a node to ground that no direct current reaches.
const LEAK: f64 = 1e9;
/// The time in seconds in which a voltage without a stated rise changes.
const STEP: f64 = 1e-9;
/// The thermal voltage at 27 °C.
const THERMAL: f64 = 0.025_85;
/// The forward voltage of one junction; a larger one is taken for several in series.
const JUNCTION: f64 = 0.6;

/// A number of the circuit with its range.
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    /// `ldo voltage`: what it is, for people and to find it again in another circuit of the design.
    pub label: String,
    pub unit: &'static str,
    pub low: f64,
    pub nominal: f64,
    pub high: f64,
    /// Whether `nominal` is only what is usual, without a bound; it then stands for the whole range.
    pub is_typical: bool,
}

impl Knob {
    pub fn is_open(&self) -> bool {
        self.low < self.high
    }
}

/// Where a number stands in its range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    Low,
    High,
    /// A share of the way from the low to the high end.
    Between(f64),
}

/// Where the numbers stand that are not at their nominal, by label.
pub type Corner = BTreeMap<String, At>;

/// A net that a test holds.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// By position in [`Design::nets`].
    pub net: usize,
    pub from: Bounded,
    pub to: Bounded,
    pub rise: Bounded,
    pub after: Bounded,
}

/// What the sources do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Course {
    /// The ramps over time.
    Ramps,
    /// The end of every ramp, with a small signal on this node.
    Signal(usize),
}

/// The place of a number in [`Bench::knobs`].
type Number = usize;

#[derive(Clone, Debug)]
enum Part {
    Resistor(Number),
    Capacitor {
        farads: Number,
        series: Option<Number>,
    },
    Inductor {
        henries: Number,
        series: Option<Number>,
    },
    Source(Number),
    Drive {
        from: Number,
        to: Number,
        rise: Number,
        after: Number,
    },
    Load(Number),
    Regulator(Regulator),
    Diode {
        forward: Number,
        at: Number,
        breakdown: Option<Number>,
    },
    /// The model of a maker: its subcircuit, and the node of each pin in the order it has there.
    Vendor {
        name: String,
        pins: Vec<usize>,
    },
}

/// The model of a maker as its file has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    /// The path of the part.
    pub part: String,
    pub name: String,
    pub pins: Vec<usize>,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Regulator {
    pub name: String,
    pub output: usize,
    pub input: usize,
    pub ground: usize,
    voltage: Number,
    quiescent: Number,
    dropout: Number,
    limit: Number,
}

#[derive(Clone, Debug)]
struct Placed {
    name: String,
    nodes: [usize; 2],
    part: Part,
}

impl Placed {
    /// Every node it is at.
    fn touched(&self) -> Vec<usize> {
        match &self.part {
            Part::Regulator(r) => vec![self.nodes[0], self.nodes[1], r.ground],
            Part::Vendor { pins, .. } => pins.clone(),
            _ => self.nodes.to_vec(),
        }
    }
}

/// `ldo` dropout 320 mV.
fn typical(design: &Design, value: &Typical) -> String {
    let path = design.instances.get(value.instance).map(|i| i.path.to_string());
    let number = text(value.nominal.to_f64(), value.unit());
    match path.filter(|p| !p.is_empty()) {
        Some(path) => format!("`{path}` {} {number}", quantity(value.name)),
        None => format!("{} {number}", quantity(value.name)),
    }
}

/// The nets by the shortest name that the module under test has for them, which is how its test writes them.
pub fn names(design: &Design) -> Vec<String> {
    let mut names: Vec<String> = design.nets.iter().map(|n| n.name.to_string()).collect();
    let depth = |name: &str| name.matches(['.', '[']).count();
    let points = design
        .instances
        .first()
        .map_or(&[][..], |root| &root.fragment.points);
    for (i, point) in points.iter().enumerate() {
        let net = u32::try_from(i)
            .ok()
            .and_then(|i| design.net(0, PointRef::Own(i)));
        if let Some(name) = net.and_then(|net| names.get_mut(net)) {
            let own = point.path.to_string();
            if depth(&own) < depth(name) {
                *name = own;
            }
        }
    }
    names
}
/// The circuit of a design under test, with open numbers.
#[derive(Clone, Debug)]
pub struct Bench {
    pub knobs: Vec<Knob>,
    pub ground: usize,
    node_of: Vec<usize>,
    /// The nets by name, for those that are nodes.
    names: BTreeMap<usize, String>,
    parts: Vec<Placed>,
    /// Nodes that no direct current reaches.
    adrift: Vec<usize>,
    /// The model text of makers, each once.
    texts: Vec<String>,
    /// The nodes whose voltage something ideal holds.
    held: BTreeSet<usize>,
    /// For each other node a set of those whose voltage a current at it can move.
    near: Vec<usize>,
    /// The parts without a model by such a set.
    lacking: BTreeMap<usize, BTreeSet<String>>,
    /// What the circuit takes for granted, for people.
    pub notes: Vec<String>,
    /// The numbers that no datasheet bounds and that stand at their typical value: no corner reaches their ends.
    pub typical: Vec<String>,
}

/// Sets of nodes that something joins.
struct Joined(Vec<usize>);

impl Joined {
    fn new(len: usize) -> Joined {
        Joined((0..len).collect())
    }

    fn find(&self, mut i: usize) -> usize {
        while self.0[i] != i {
            i = self.0[i];
        }
        i
    }

    /// `false` if they were joined already.
    fn join(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b)] = a.min(b);
        a != b
    }
}

impl Bench {
    /// `None` without a net that means `Return`.
    pub fn new(
        design: &Design,
        names: &[String],
        models: &Dynamic,
        given: Vec<Given>,
        drives: &[Drive],
    ) -> Option<Bench> {
        let ground = *models.returns.first()?;
        let mut bench = Bench {
            knobs: Vec::new(),
            ground,
            node_of: models.node_of.clone(),
            names: BTreeMap::new(),
            parts: Vec::new(),
            adrift: Vec::new(),
            texts: Vec::new(),
            held: BTreeSet::new(),
            near: Vec::new(),
            lacking: BTreeMap::new(),
            notes: Vec::new(),
            typical: models.typical.iter().map(|t| typical(design, t)).collect(),
        };
        let name_of = |net: usize| names.get(net).cloned().unwrap_or_default();
        for drive in drives {
            let net = name_of(drive.net);
            let label = |what: &str| format!("ramp of `{net}` {what}");
            let part = Part::Drive {
                from: bench.knob(label("start"), "V", &drive.from),
                to: bench.knob(label("end"), "V", &drive.to),
                rise: bench.knob(label("rise time"), "s", &drive.rise),
                after: bench.knob(label("delay"), "s", &drive.after),
            };
            let node = models.node_of[drive.net];
            bench.place(format!("ramp of {net}"), [node, ground], part);
        }
        let mut used: BTreeSet<String> = BTreeSet::new();
        let (mut ideal, mut held) = (Vec::new(), Vec::new());
        for element in &models.elements {
            let path = design.instances.get(element.instance).map(|i| i.path.to_string());
            // The module itself, or the test, states it about a net.
            let own = || {
                let what = match &element.device {
                    Device::Load(_) => "load",
                    Device::Source { .. } => "source",
                    _ => "model",
                };
                format!("{what} on {}", name_of(element.nodes[0]))
            };
            let path = path.filter(|p| !p.is_empty());
            let owned = path.is_none();
            let path = path.unwrap_or_else(own);
            let mut name = path.clone();
            let mut n = 2;
            while !used.insert(name.clone()) {
                name = format!("{path} ({n})");
                n += 1;
            }
            if let Device::Source {
                voltage,
                modelled: false,
            } = &element.device
            {
                held.push(format!(
                    "`{}` is at {} from the start: `{path}` provides it and has no model",
                    name_of(element.nodes[0]),
                    text(voltage.nominal.to_f64(), "V")
                ));
            }
            let series = match &element.device {
                Device::Capacitor { series, .. } | Device::Inductor { series, .. } => Some(series),
                _ => None,
            };
            if series == Some(&None) {
                ideal.push(format!("`{path}`"));
            }
            let of = match owned {
                true => name.clone(),
                false => format!("`{name}`"),
            };
            bench.element(name, &of, element);
        }
        bench.notes.extend(held);
        if !bench.typical.is_empty() {
            let all = bench.typical.join(", ");
            bench.notes.push(format!(
                "only a typical value is stated, and that is simulated: {all}"
            ));
        }
        if !ideal.is_empty() {
            let all = ideal.join(", ");
            bench.notes.push(format!(
                "no series resistance is stated and none is simulated: {all}"
            ));
        }
        for given in given {
            let Given {
                part,
                name,
                pins,
                text,
            } = given;
            if !bench.texts.contains(&text) {
                bench.texts.push(text);
            }
            let (first, last) = (pins.first().copied()?, pins.last().copied()?);
            bench.place(part, [first, last], Part::Vendor { name, pins });
        }
        // Without even a typical number the reader takes none.
        // What the design under test states itself is there without the net.
        let is_named = |k: &Knob| {
            let own = |t: &String| {
                !t.starts_with('`') && !k.label.starts_with('`') && {
                    t.split_whitespace()
                        .next()
                        .is_some_and(|what| k.label.contains(what))
                }
            };
            bench.typical.iter().any(|t| t.starts_with(&k.label) || own(t))
        };
        let unknown = bench.knobs.iter().filter(|k| k.is_typical && !is_named(k));
        let unknown: Vec<&str> = unknown.map(|k| k.label.as_str()).collect();
        if !unknown.is_empty() {
            let all = unknown.join(", ");
            bench.notes.push(format!("not stated, taken as none: {all}"));
        }
        bench.connect(&name_of);
        bench.reach(design, models);
        Some(bench)
    }

    fn knob(&mut self, label: String, unit: &'static str, value: &Bounded) -> Number {
        let nominal = value.nominal.to_f64();
        let is_typical = value.is_typical();
        let end = |bound: Option<Bound>| bound.filter(|_| !is_typical).map_or(nominal, |b| b.to_f64());
        self.knobs.push(Knob {
            label,
            unit,
            low: end(value.limits.lower()),
            nominal,
            high: end(value.limits.upper()),
            is_typical,
        });
        self.knobs.len() - 1
    }

    fn place(&mut self, name: String, nodes: [usize; 2], part: Part) {
        self.parts.push(Placed { name, nodes, part });
    }

    /// `of` is its name in a sentence.
    fn element(&mut self, name: String, of: &str, element: &Modelled) {
        let mut knob = |what: &str, unit, value: &Bounded| self.knob(format!("{of} {what}"), unit, value);
        let part = match &element.device {
            Device::Resistance(r) => Part::Resistor(knob("resistance", "Ω", r)),
            Device::Source { voltage, .. } => Part::Source(knob("voltage", "V", voltage)),
            Device::Load(current) => Part::Load(knob("current", "A", current)),
            Device::Capacitor { capacitance, series } => Part::Capacitor {
                farads: knob("capacitance", "F", capacitance),
                series: series.as_ref().map(|r| knob("series resistance", "Ω", r)),
            },
            Device::Inductor { inductance, series } => Part::Inductor {
                henries: knob("inductance", "H", inductance),
                series: series.as_ref().map(|r| knob("series resistance", "Ω", r)),
            },
            Device::Diode {
                forward,
                at,
                breakdown,
            } => Part::Diode {
                forward: knob("forward voltage", "V", forward),
                at: knob("current", "A", at),
                breakdown: breakdown.as_ref().map(|v| knob("breakdown voltage", "V", v)),
            },
            Device::Regulator {
                ground,
                voltage,
                quiescent,
                dropout,
                limit,
            } => Part::Regulator(Regulator {
                voltage: knob("voltage", "V", voltage),
                quiescent: knob("quiescent current", "A", quiescent),
                dropout: knob("dropout", "V", dropout),
                limit: knob("current limit", "A", limit),
                output: element.nodes[0],
                input: element.nodes[1],
                ground: *ground,
                name: name.clone(),
            }),
        };
        self.place(name, element.nodes, part);
    }

    /// Keeps what hangs together with ground and finds the nodes that no direct current reaches.
    fn connect(&mut self, name_of: &dyn Fn(usize) -> String) {
        let len = self.node_of.len();
        let (mut sources, mut all, mut direct) = (Joined::new(len), Joined::new(len), Joined::new(len));
        let notes = &mut self.notes;
        self.parts.retain(|p| {
            let [a, b] = p.nodes;
            if matches!(p.part, Part::Vendor { .. }) {
                return true;
            }
            if a == b {
                return false;
            }
            if matches!(p.part, Part::Source(_) | Part::Drive { .. }) && !sources.join(a, b) {
                notes.push(format!(
                    "the source `{}` is left out: others hold its nets already",
                    p.name
                ));
                return false;
            }
            true
        });
        for p in &self.parts {
            let [a, b] = p.nodes;
            for node in p.touched() {
                all.join(a, node);
            }
            if !matches!(
                p.part,
                Part::Capacitor { .. } | Part::Load(_) | Part::Regulator(_) | Part::Vendor { .. }
            ) {
                direct.join(a, b);
            }
        }
        let ground = self.ground;
        self.parts.retain(|p| all.find(p.nodes[0]) == all.find(ground));
        let mut nodes = BTreeSet::from([ground]);
        nodes.extend(self.parts.iter().flat_map(Placed::touched));
        let mut seen = BTreeSet::from([direct.find(ground)]);
        for node in &nodes {
            if seen.insert(direct.find(*node)) {
                self.adrift.push(*node);
            }
        }
        self.names = nodes.into_iter().map(|n| (n, name_of(n))).collect();
    }

    /// Finds which parts without a model could move the voltage of which nodes: a current at a node moves all that hangs
    /// together with it other than over a node that an ideal source holds.
    fn reach(&mut self, design: &Design, models: &Dynamic) {
        self.held.insert(self.ground);
        for p in &self.parts {
            if matches!(p.part, Part::Source(_) | Part::Drive { .. }) && p.nodes[1] == self.ground {
                self.held.insert(p.nodes[0]);
            }
        }
        let mut near = Joined::new(self.node_of.len());
        let mut join = |nodes: Vec<usize>| {
            let mut free = nodes.into_iter().filter(|n| !self.held.contains(n));
            if let Some(first) = free.next() {
                free.for_each(|n| {
                    near.join(first, n);
                });
            }
        };
        for p in &self.parts {
            join(p.touched());
        }
        let mut of: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (at, i) in models
            .unmodelled
            .iter()
            .filter(|(at, _)| models.bare.contains(at))
        {
            let net = design.net(*at, PointRef::Own(*i));
            of.entry(*at)
                .or_default()
                .extend(net.map(|net| self.node_of[net]));
        }
        for nodes in of.values() {
            join(nodes.clone());
        }
        self.near = (0..self.node_of.len()).map(|n| near.find(n)).collect();
        for (at, nodes) in of {
            let Some(instance) = design.instances.get(at) else {
                continue;
            };
            for node in nodes.iter().filter(|n| !self.held.contains(n)) {
                let set = self.lacking.entry(self.near[*node]).or_default();
                set.insert(instance.path.to_string());
            }
        }
    }

    /// The parts without a model on which the voltage of a net depends.
    pub fn lacking(&self, net: usize) -> Vec<String> {
        let node = self.node_of.get(net).filter(|n| !self.held.contains(n));
        let set = node
            .and_then(|n| self.near.get(*n))
            .and_then(|n| self.lacking.get(n));
        set.into_iter().flatten().cloned().collect()
    }

    /// The node of a net, if it is part of the circuit.
    pub fn node(&self, net: usize) -> Option<usize> {
        let node = *self.node_of.get(net)?;
        self.names.contains_key(&node).then_some(node)
    }

    pub fn name(&self, node: usize) -> &str {
        self.names.get(&node).map_or("", String::as_str)
    }

    pub fn regulators(&self) -> impl Iterator<Item = &Regulator> {
        self.parts.iter().filter_map(|p| match &p.part {
            Part::Regulator(r) => Some(r),
            _ => None,
        })
    }

    pub fn value(&self, number: usize, corner: &Corner) -> f64 {
        let Some(knob) = self.knobs.get(number) else {
            return 0.0;
        };
        match corner.get(&knob.label) {
            None => knob.nominal,
            Some(At::Low) => knob.low,
            Some(At::High) => knob.high,
            Some(At::Between(share)) => knob.low + (knob.high - knob.low) * share,
        }
    }

    /// The circuit with every number in its place.
    pub fn circuit(&self, corner: &Corner, course: Course) -> Circuit {
        let mut out = Circuit {
            ground: self.name(self.ground).to_owned(),
            elements: Vec::new(),
            models: self.texts.clone(),
        };
        let signal = match course {
            Course::Ramps => None,
            Course::Signal(node) => Some(node),
        };
        // Where nothing holds the net of the signal, it is on a source of its own that lets no current through.
        let mut carried = false;
        for (i, p) in self.parts.iter().enumerate() {
            let value = |number: Number| self.value(number, corner);
            let [a, b] = p.nodes.map(|n| self.name(n).to_owned());
            let inner = format!("{}, inside", p.name);
            let mut add = |name: &str, nodes: Vec<String>, kind: Kind| {
                out.elements.push(Element {
                    name: name.to_owned(),
                    nodes,
                    kind,
                });
            };
            let ohms = |r: f64| Kind::Resistor { ohms: r.max(SHORT) };
            let mut ac = || {
                let here = signal == Some(p.nodes[0]) && !carried;
                carried |= here;
                f64::from(u8::from(here))
            };
            match &p.part {
                Part::Resistor(r) => add(&p.name, vec![a, b], ohms(value(*r))),
                Part::Capacitor { farads, series } => {
                    let kind = Kind::Capacitor {
                        farads: value(*farads),
                    };
                    self.in_series(&mut add, (&p.name, &inner), [a, b], kind, series.map(value));
                }
                Part::Inductor { henries, series } => {
                    let kind = Kind::Inductor {
                        henries: value(*henries),
                    };
                    self.in_series(&mut add, (&p.name, &inner), [a, b], kind, series.map(value));
                }
                Part::Source(volts) => {
                    let wave = Wave::Dc { value: value(*volts) };
                    add(&p.name, vec![a, b], Kind::VoltageSource { wave, ac: ac() });
                }
                Part::Drive {
                    from,
                    to,
                    rise,
                    after,
                } => {
                    let [from, to, rise, after] = [from, to, rise, after].map(|n| value(*n));
                    let wave = match course {
                        Course::Ramps if (from - to).abs() > 0.0 => {
                            let after = after.max(0.0);
                            let mut points = vec![(0.0, from)];
                            if after > 0.0 {
                                points.push((after, from));
                            }
                            points.push((after + rise.max(STEP), to));
                            Wave::Linear { points }
                        }
                        _ => Wave::Dc { value: to },
                    };
                    add(&p.name, vec![a, b], Kind::VoltageSource { wave, ac: ac() });
                }
                Part::Load(amps) => {
                    let model = format!("zap_load_{i}");
                    let amps = value(*amps);
                    out.models.push(format!(
                        ".subckt {model} p n\nb1 p n i=({amps:e})*min(1,max(0,v(p,n)/{LOAD_FROM:e}))\n.ends"
                    ));
                    add(&p.name, vec![a, b], model_of(model));
                }
                Part::Regulator(r) => {
                    let model = format!("zap_regulator_{i}");
                    let [volts, own, drop, limit] = [r.voltage, r.quiescent, r.dropout, r.limit].map(value);
                    let (volts, limit) = (volts.max(SHORT), limit.max(0.0));
                    let slope = volts * REGULATION;
                    out.models.push(format!(
                        ".subckt {model} vi vo g\n\
                         b1 vi vo i={limit:e}*min(1,max(0,(min({volts:e},max(0,v(vi,g)-({drop:e})))-v(vo,g))/{slope:e}))\n\
                         b2 vi g i={own:e}*min(1,max(0,v(vi,g)/{volts:e}))\n.ends"
                    ));
                    let ground = self.name(r.ground).to_owned();
                    add(&p.name, vec![b, a, ground], model_of(model));
                }
                Part::Vendor { name, pins } => {
                    let nodes = pins.iter().map(|n| self.name(*n).to_owned()).collect();
                    add(&p.name, nodes, model_of(name.clone()));
                }
                Part::Diode {
                    forward,
                    at,
                    breakdown,
                } => {
                    let model = format!("zap_diode_{i}");
                    let (forward, at) = (value(*forward).max(SHORT), value(*at).max(SHORT));
                    let junctions = (forward / JUNCTION).max(1.0);
                    let saturation = at / (math::exp(forward / (junctions * THERMAL)) - 1.0);
                    let breaks = breakdown.map(value).filter(|v| *v > 0.0);
                    let breaks = breaks.map_or_else(String::new, |v| format!(" bv={v:e} ibv=1e-3"));
                    out.models.push(format!(
                        ".model {model} d(is={saturation:e} n={junctions:e}{breaks})"
                    ));
                    add(&p.name, vec![a, b], model_of(model));
                }
            }
        }
        if let Some(node) = signal.filter(|n| !carried && *n != self.ground) {
            out.elements.push(Element {
                name: "small signal".to_owned(),
                nodes: vec![self.name(node).to_owned(), out.ground.clone()],
                kind: Kind::VoltageSource {
                    wave: Wave::Dc { value: 0.0 },
                    ac: 1.0,
                },
            });
        }
        for node in &self.adrift {
            out.elements.push(Element {
                name: format!("leak of {}", self.name(*node)),
                nodes: vec![self.name(*node).to_owned(), out.ground.clone()],
                kind: Kind::Resistor { ohms: LEAK },
            });
        }
        out
    }

    fn in_series(
        &self,
        add: &mut dyn FnMut(&str, Vec<String>, Kind),
        (name, inner): (&str, &str),
        [a, b]: [String; 2],
        kind: Kind,
        series: Option<f64>,
    ) {
        match series.filter(|r| *r > SHORT) {
            Some(ohms) => {
                add(name, vec![a, inner.to_owned()], kind);
                add(inner, vec![inner.to_owned(), b], Kind::Resistor { ohms });
            }
            None => add(name, vec![a, b], kind),
        }
    }
}

fn model_of(model: String) -> Kind {
    Kind::Model {
        model,
        params: BTreeMap::new(),
    }
}

impl Regulator {
    /// Why it does not hold its output with these voltages at its input and output; `None` if it does.
    pub fn trouble(&self, bench: &Bench, corner: &Corner, input: f64, output: f64) -> Option<String> {
        let value = |n| bench.value(n, corner);
        let (volts, drop, limit) = (value(self.voltage), value(self.dropout), value(self.limit));
        let [name, from] = [&*self.name, bench.name(self.input)];
        let reach = input - drop;
        if reach < volts * (1.0 - REGULATION) {
            return Some(format!(
                "the regulator `{name}` has {} at its input `{from}` and needs {}",
                text(input, "V"),
                text(volts + drop, "V")
            ));
        }
        (volts - output >= volts * REGULATION).then(|| {
            format!(
                "the regulator `{name}` gives its limit of {} and that is not enough yet",
                text(limit, "A")
            )
        })
    }
}

/// A number with four digits and a prefix: `2.131 V`, `412 µs`.
pub fn text(value: f64, unit: &str) -> String {
    const PREFIXES: [(&str, f64); 9] = [
        ("G", 1e9),
        ("M", 1e6),
        ("k", 1e3),
        ("", 1.0),
        ("m", 1e-3),
        ("µ", 1e-6),
        ("n", 1e-9),
        ("p", 1e-12),
        ("f", 1e-15),
    ];
    let size = value.abs();
    // Simulated zeros are never exact.
    if size < 1e-15 {
        return if unit.is_empty() {
            "0".to_owned()
        } else {
            format!("0 {unit}")
        };
    }
    // Rounded first, so that 999.96 m is 1.
    let digits = 3 - math::log10(size).floor() as i32;
    let scale = math::pow(10.0, f64::from(digits.abs()));
    let rounded = if digits >= 0 {
        (value * scale).round() / scale
    } else {
        (value / scale).round() * scale
    };
    let (prefix, factor) = match unit {
        "" | "%" | "°" => ("", 1.0),
        _ => PREFIXES
            .into_iter()
            .find(|(_, f)| rounded.abs() >= *f * (1.0 - 1e-9))
            .unwrap_or(("f", 1e-15)),
    };
    let number = format!("{:.4}", rounded / factor);
    let number = number.trim_end_matches('0').trim_end_matches('.');
    match unit {
        "" => number.to_owned(),
        "%" | "°" => format!("{number}{unit}"),
        _ => format!("{number} {prefix}{unit}"),
    }
}
