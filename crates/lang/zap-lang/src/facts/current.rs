//! What the design states of the direct current through its nets (spec section 12.8), as what the copper of the finished
//! board is asked: for each net its sources, and who draws how much of them.
//!
//! A pin draws what `draws` or an operating `require(.., current:)` says at most. What is drawn behind a resistance, an
//! inductor, a diode or a linear regulator is drawn in front of it, too. The `current` of a net is the sum that it
//! carries; without one the limit of its source (`provide(.., current:)`, `regulates`) bounds what pins draw that say
//! nothing. Such a rest goes to one part at a time, a case each, as nobody says where it goes.
//!
//! Where nothing bounds it, a pin that means a supply input and says nothing leaves the current of its net unknown.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use zap_base::num::round::round_f64_to_i64;
use zap_geom::board::current::{Draw, NetFlow, USUAL_RISE};
use zap_model::{Path, refdes};

use super::super::query::design::View;
use super::super::query::eval::current::{Rail, Stated};
use super::super::query::facts::Fact;
use super::super::query::fragment::PointRole;
use super::super::query::path::Key;
use super::super::query::quantity::Quantity;
use super::super::query::select::Element;
use super::super::query::value::Value;
use super::read::Read;
use super::{Lowered, model};

/// Through a resistance from here on no supply is meant: what is behind it need not say what it draws.
const WEAK: f64 = 100.0;
/// Less than this is nobody's current.
const LEAST: f64 = 1e-6;

/// An instance and the position of a port in it.
type Pin = (usize, u32);

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    let rise = read.design.context.value("copper_rise");
    let rise = rise.and_then(|v| upper(&quantity(read, 0, v)?));
    let rise = rise.and_then(|k| round_f64_to_i64(k * 1e3)).filter(|mk| *mk > 0);
    let mut currents = Reading::new(read, out);
    currents.read_facts();
    out.statements.currents = Stated {
        rise_mk: rise.unwrap_or(USUAL_RISE),
        rails: currents.rails(),
    };
}

/// The most a set admits, or its least where it has no most: `>= 2A` is told of a net that carries 2 A.
fn upper(q: &Quantity) -> Option<f64> {
    let hull = q.hull();
    if hull.is_empty() {
        return None;
    }
    let bound = hull.upper().or_else(|| hull.lower())?;
    Some(bound.to_f64()).filter(|x| x.is_finite() && *x > 0.0)
}

fn quantity(read: &Read<'_, '_>, at: usize, value: &Value) -> Option<Quantity> {
    match value.plain() {
        Value::Quantity(q) => Some((**q).clone()),
        Value::Sym(s) => Some(s.eval(&View {
            design: read.design,
            at,
        })),
        Value::Some(of) => quantity(read, at, of),
        _ => None,
    }
}

fn is_fitted(read: &Read<'_, '_>, at: usize) -> bool {
    read.design.instances.get(at).is_some_and(|i| i.fitted)
}
/// Something that passes direct current on.
struct Link {
    /// The nets and pins on both sides; current may go either way unless it is `one_way` from the first.
    ends: [(usize, Pin); 2],
    one_way: bool,
    is_weak: bool,
}

struct Regulator {
    input: (usize, Pin),
    output: usize,
    quiescent: f64,
}

/// What one net has.
#[derive(Clone, Default)]
struct Of {
    /// The components' pins, in the order of the design.
    pins: Vec<Pin>,
    /// What the net is stated to carry.
    stated: Option<f64>,
    /// Drawn from the net without saying by which pin.
    bulk: f64,
    loads: BTreeMap<Pin, f64>,
    /// With the most each of them delivers.
    sources: BTreeMap<Pin, Option<f64>>,
    /// Pins that lead to a net of which nobody says what it carries.
    asking: BTreeSet<Pin>,
    /// Pins that take no direct current.
    blocked: BTreeSet<Pin>,
    /// The net it gets its current from.
    fed_by: Option<usize>,
    /// It gets it through a resistance that no supply is meant to run through: how much the source could deliver says
    /// nothing about it.
    is_fed_weakly: bool,
    is_supply: bool,
    is_return: bool,
}

struct Reading<'r, 'q, 'a> {
    read: &'r Read<'q, 'a>,
    nets: Vec<Of>,
    links: Vec<Link>,
    regulators: Vec<Regulator>,
    /// The pins that mean a supply.
    supplied: BTreeSet<Pin>,
    /// The pins that mean a return.
    returning: BTreeSet<Pin>,
    /// The letters of the parts' designators.
    letters: BTreeMap<usize, String>,
    /// What a part may draw that nobody states, of all its supplies the most.
    rests: BTreeMap<usize, f64>,
}

impl<'r, 'q, 'a> Reading<'r, 'q, 'a> {
    fn new(read: &'r Read<'q, 'a>, out: &Lowered) -> Reading<'r, 'q, 'a> {
        let design = read.design;
        let mut nets = Vec::new();
        let (mut supplied, mut returning) = (BTreeSet::new(), BTreeSet::new());
        let mut letters = BTreeMap::new();
        for (n, net) in design.nets.iter().enumerate() {
            let meanings = out.meanings.get(&model::path(&net.name));
            let means = |name: &str| meanings.is_some_and(|m| m.iter().any(|x| x == name));
            let mut of = Of {
                pins: read.pins(Some(n)),
                is_supply: means("Supply"),
                is_return: means("Return") || means("Earth") || means("Shield"),
                ..Of::default()
            };
            of.pins
                .retain(|(at, _)| design.instances.get(*at).is_some_and(|i| i.fitted));
            for &(at, point) in &of.pins {
                let known = out.pin_meanings.get(&read.point_path(at, point));
                let means = |name: &str| known.is_some_and(|m| m.iter().any(|x| x == name));
                if means("Supply") {
                    supplied.insert((at, point));
                }
                if means("Return") {
                    returning.insert((at, point));
                }
                letters.entry(at).or_insert_with(|| {
                    let prefix = refdes::prefix(&out.design, &read.path_of(at));
                    prefix.map(String::from).unwrap_or_default()
                });
            }
            let sig = read.w.signatures.interfaces.get(&net.kind);
            let field = sig.and_then(|s| s.fields.iter().position(|f| f.name == "current"));
            let var = field.and_then(|f| design.net_var(n, u16::try_from(f).ok()?));
            of.stated = var.and_then(|v| upper(&design.value(v)));
            nets.push(of);
        }
        Reading {
            read,
            nets,
            links: Vec::new(),
            regulators: Vec::new(),
            supplied,
            returning,
            letters,
            rests: BTreeMap::new(),
        }
    }

    fn is_connector(&self, pin: Pin) -> bool {
        self.letters.get(&pin.0).is_some_and(|l| l == "J")
    }

    fn is_fitted(&self, at: usize) -> bool {
        is_fitted(self.read, at)
    }

    /// The net a value of a fact names, and the pin if it is one.
    fn end(&self, at: usize, fact: &Fact, name: &str) -> Option<(usize, Option<Pin>)> {
        let Value::Point(point) = fact.value.field(name)?.plain() else {
            return None;
        };
        let net = self.read.design.net(at, *point)?;
        let (instance, i) = self.read.design.point(at, *point)?;
        let of = self
            .read
            .design
            .instances
            .get(instance)?
            .fragment
            .points
            .get(i as usize)?;
        let is_pin = self.read.is_component(instance) && of.role == PointRole::Port;
        Some((net, is_pin.then_some((instance, i))))
    }

    fn amount(&self, at: usize, fact: &Fact, name: &str) -> Option<f64> {
        upper(&quantity(self.read, at, fact.value.field(name)?)?)
    }

    fn load(&mut self, net: usize, pin: Option<Pin>, amperes: f64) {
        let Some(of) = self.nets.get_mut(net) else { return };
        match pin {
            Some(pin) => *of.loads.entry(pin).or_default() += amperes,
            None => of.bulk += amperes,
        }
    }

    fn read_facts(&mut self) {
        let read = self.read;
        for name in ["BlockingModel", "CapacitorModel"] {
            for (at, fact) in read.facts("model", name) {
                for end in ["a", "b"] {
                    if let Some((net, Some(pin))) = self.end(at, fact, end) {
                        self.nets[net].blocked.insert(pin);
                    }
                }
            }
        }
        for (name, ends, value) in [
            ("ResistanceModel", ["a", "b"], "resistance"),
            ("InductorModel", ["a", "b"], "series"),
            ("DiodeModel", ["anode", "cathode"], ""),
        ] {
            for (at, fact) in read.facts("model", name).filter(|(at, _)| is_fitted(read, *at)) {
                let [Some((a, Some(p))), Some((b, Some(q)))] = ends.map(|e| self.end(at, fact, e)) else {
                    continue;
                };
                self.links.push(Link {
                    ends: [(a, p), (b, q)],
                    one_way: name == "DiodeModel",
                    is_weak: self.amount(at, fact, value).is_some_and(|r| r >= WEAK),
                });
            }
        }
        for (at, fact) in read
            .facts("model", "SourceModel")
            .filter(|(at, _)| is_fitted(read, *at))
        {
            if let Some((net, Some(pin))) = self.end(at, fact, "pos") {
                self.nets[net].sources.entry(pin).or_default();
            }
        }
        for (at, fact) in read
            .facts("model", "LoadModel")
            .filter(|(at, _)| is_fitted(read, *at))
        {
            let Some(amperes) = self.amount(at, fact, "current") else {
                continue;
            };
            for end in ["from", "to"] {
                if let Some((net, pin)) = self.end(at, fact, end) {
                    // A return without a pin says nothing about where the current is.
                    if pin.is_some() || end == "from" {
                        self.load(net, pin, amperes);
                    }
                }
            }
        }
        for (at, fact) in read
            .facts("model", "RegulatorModel")
            .filter(|(at, _)| is_fitted(read, *at))
        {
            let [Some((input, Some(p))), Some((output, Some(q)))] =
                ["input", "output"].map(|e| self.end(at, fact, e))
            else {
                continue;
            };
            let quiescent = self.amount(at, fact, "quiescent").unwrap_or(0.0);
            let limit = self.amount(at, fact, "limit");
            self.nets[output].sources.insert(q, limit);
            if let Some((ground, pin @ Some(_))) = self.end(at, fact, "ground") {
                self.load(ground, pin, quiescent);
            }
            self.regulators.push(Regulator {
                input: (input, p),
                output,
                quiescent,
            });
        }
        for (at, fact) in read.facts("electrical", "Provision") {
            let Some(point) = fact.value.field("at") else {
                continue;
            };
            let voltage = self.bound(at, fact, "voltage").is_some();
            let limit = self.bound(at, fact, "current").and_then(|q| upper(&q));
            for element in read.elements(at, point) {
                let Element::Port(i, p) = element else { continue };
                let Some(net) = read.selection.net(element).filter(|_| self.is_fitted(i)) else {
                    continue;
                };
                if voltage || limit.is_some() {
                    let known = self.nets[net].sources.entry((i, p)).or_default();
                    *known = match (*known, limit) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                }
            }
        }
        self.read_requirements();
    }

    fn bound(&self, at: usize, fact: &Fact, name: &str) -> Option<Quantity> {
        let bounds = fact.value.field("bounds")?.elements()?;
        let (_, bound) = bounds.into_iter().find(|(k, _)| *k == Key::Name(name.into()))?;
        quantity(self.read, at, &bound)
    }

    fn read_requirements(&mut self) {
        let read = self.read;
        for (at, fact) in read.facts("electrical", "Requirement") {
            let level = fact.value.field("level").and_then(|l| read.variant(l));
            let amperes = self.bound(at, fact, "current").and_then(|q| upper(&q));
            let (Some(amperes), Some(point), Some("operating")) = (amperes, fact.value.field("at"), level)
            else {
                continue;
            };
            for element in read.elements(at, point) {
                let Some(net) = read.selection.net(element) else {
                    continue;
                };
                match element {
                    Element::Port(i, _) if !self.is_fitted(i) => {}
                    Element::Port(i, p) => {
                        let known = self.nets[net].loads.entry((i, p)).or_default();
                        // Said twice, by a model and by a requirement, it is the same current.
                        *known = known.max(amperes);
                        self.return_of(i, amperes);
                    }
                    _ => self.nets[net].bulk += amperes,
                }
            }
        }
    }

    /// The pins of a part that current leaves by to a net: of those on it the ones meant for that, as an input tied to
    /// ground takes none.
    fn return_pins(&self, net: &Of, at: usize) -> Vec<Pin> {
        let all: Vec<Pin> = net.pins.iter().copied().filter(|p| p.0 == at).collect();
        let meant: Vec<Pin> = all
            .iter()
            .copied()
            .filter(|p| self.returning.contains(p))
            .collect();
        if meant.is_empty() { all } else { meant }
    }

    /// What a part takes from a supply leaves it by its return pins, alike by each.
    fn return_of(&mut self, at: usize, amperes: f64) {
        let mut on: BTreeMap<usize, Vec<Pin>> = BTreeMap::new();
        for (net, of) in self.nets.iter().enumerate().filter(|(_, of)| of.is_return) {
            on.insert(net, self.return_pins(of, at));
        }
        if let Some((net, pins)) = on.into_iter().find(|(_, pins)| !pins.is_empty()) {
            for pin in &pins {
                self.load(net, Some(*pin), amperes / pins.len() as f64);
            }
        }
    }

    /// Lets current run from the nets with a source over the links to those without.
    fn feed(&mut self) {
        let mut beside: Vec<Vec<usize>> = vec![Vec::new(); self.nets.len()];
        for (i, link) in self.links.iter().enumerate() {
            beside[link.ends[0].0].push(i);
            if !link.one_way {
                beside[link.ends[1].0].push(i);
            }
        }
        let has_source = |of: &Of| !of.sources.is_empty() && !of.is_return;
        let is_entry = |s: &Self, of: &Of| of.is_supply && of.pins.iter().any(|p| s.is_connector(*p));
        let mut reached: Vec<bool> = self
            .nets
            .iter()
            .map(|of| has_source(of) || of.is_return)
            .collect();
        let mut open: VecDeque<usize> = (0..self.nets.len())
            .filter(|n| has_source(&self.nets[*n]))
            .collect();
        for round in 0..3 {
            while let Some(net) = open.pop_front() {
                for link in beside[net].iter().map(|i| &self.links[*i]) {
                    let [a, b] = link.ends;
                    let to = if a.0 == net { b } else { a };
                    if !reached[to.0] {
                        reached[to.0] = true;
                        self.nets[to.0].fed_by = Some(net);
                        self.nets[to.0].is_fed_weakly = link.is_weak;
                        self.nets[to.0].sources.insert(to.1, None);
                        open.push_back(to.0);
                    }
                }
            }
            // Then from where a supply comes in through a connector, then from every net that says what it carries.
            for net in 0..self.nets.len() {
                let of = &self.nets[net];
                let begins = if round == 0 {
                    is_entry(self, of)
                } else {
                    of.stated.is_some()
                };
                if !reached[net] && begins {
                    reached[net] = true;
                    open.push_back(net);
                }
            }
        }
    }

    /// The nets, each after those that draw through it.
    fn order(&self) -> Vec<usize> {
        let mut above: Vec<Vec<usize>> = vec![Vec::new(); self.nets.len()];
        for (net, of) in self.nets.iter().enumerate() {
            above[net].extend(of.fed_by);
        }
        for r in &self.regulators {
            above[r.output].push(r.input.0);
        }
        let mut waits = vec![0_usize; self.nets.len()];
        above.iter().flatten().for_each(|n| waits[*n] += 1);
        let mut open: VecDeque<usize> = (0..self.nets.len()).filter(|n| waits[*n] == 0).collect();
        let mut out = Vec::new();
        while let Some(net) = open.pop_front() {
            out.push(net);
            for up in &above[net] {
                waits[*up] -= 1;
                if waits[*up] == 0 {
                    open.push_back(*up);
                }
            }
        }
        // Nets that feed each other in a ring come last, without what the ring would add.
        let known: BTreeSet<usize> = out.iter().copied().collect();
        out.extend((0..self.nets.len()).filter(|n| !known.contains(n)));
        out
    }

    /// The most the sources of a net deliver.
    fn limit(&self, net: usize) -> Option<f64> {
        let (mut net, mut steps) = (net, 0);
        while let Some(up) = self.nets[net].fed_by {
            if self.nets[net].stated.is_some() || steps > self.nets.len() {
                break;
            }
            if self.nets[net].is_fed_weakly {
                return None;
            }
            (net, steps) = (up, steps + 1);
        }
        let of = &self.nets[net];
        let each = of.sources.values().copied();
        of.stated.or_else(|| each.reduce(|a, b| Some(a? + b?)).flatten())
    }

    /// Whether a pin that says nothing is one that should: a supply input, or the way to a net with such a pin.
    fn asks(&self, net: usize, pin: &Pin) -> bool {
        self.supplied.contains(pin) || self.nets[net].asking.contains(pin)
    }
    /// The pins of a net that may draw what nobody states, best guess first: supply inputs and connectors, else all but
    /// test points, else those.
    fn silent(&self, net: usize, sources: &BTreeSet<Pin>) -> Vec<Pin> {
        let of = &self.nets[net];
        let silent = of.pins.iter().copied();
        let silent =
            silent.filter(|p| !sources.contains(p) && !of.loads.contains_key(p) && !of.blocked.contains(p));
        let silent: Vec<Pin> = silent.collect();
        let is_test_point = |p: &Pin| self.letters.get(&p.0).is_some_and(|l| l == "TP");
        let is_likely = |p: &Pin| self.asks(net, p) || self.is_connector(*p);
        let pick = |of: &dyn Fn(&Pin) -> bool| silent.iter().copied().filter(|p| of(p)).collect::<Vec<Pin>>();
        for found in [pick(&is_likely), pick(&|p| !is_test_point(p))] {
            if !found.is_empty() {
                return found;
            }
        }
        silent
    }

    /// The pins that hold a net: those that say so or feed it, else those of a connector, else of the first part.
    fn sources(&self, net: usize) -> BTreeSet<Pin> {
        let of = &self.nets[net];
        if !of.sources.is_empty() {
            return of.sources.keys().copied().collect();
        }
        let free = || {
            of.pins
                .iter()
                .copied()
                .filter(|p| !of.loads.contains_key(p) && !of.blocked.contains(p))
        };
        let first = free().find(|p| self.is_connector(*p)).or_else(|| free().next());
        first.map_or_else(BTreeSet::new, |first| free().filter(|p| p.0 == first.0).collect())
    }

    fn path(&self, pin: Pin) -> Path {
        self.read.point_path(pin.0, pin.1)
    }

    fn rails(&mut self) -> Vec<Rail> {
        self.feed();
        let feeding: BTreeMap<(usize, usize), (Pin, bool)> = self
            .links
            .iter()
            .flat_map(|l| {
                let [(a, p), (b, q)] = l.ends;
                [((a, b), (p, l.is_weak)), ((b, a), (q, l.is_weak))]
            })
            .collect();
        // Pins of links that take nothing away from their net.
        for link in &self.links {
            for ((net, pin), (other, _)) in [(link.ends[0], link.ends[1]), (link.ends[1], link.ends[0])] {
                let feeds = self.nets[other].fed_by == Some(net) && !link.is_weak;
                if !feeds && !self.nets[net].sources.contains_key(&pin) {
                    self.nets[net].blocked.insert(pin);
                }
            }
        }
        let mut out = Vec::new();
        for net in self.order() {
            if self.nets[net].is_return {
                continue;
            }
            let sources = self.sources(net);
            let silent = self.silent(net, &sources);
            let of = &self.nets[net];
            let known: f64 = of.loads.values().sum();
            let says_all = of.stated.is_some() || of.bulk > LEAST;
            let asks: Vec<Pin> = silent.iter().copied().filter(|p| self.asks(net, p)).collect();
            // Who says nothing on a net of which somebody says something is no load, unless it is a supply input.
            let open = if known > LEAST { asks } else { silent.clone() };
            let total = match of.stated {
                Some(stated) => Some(stated.max(known)),
                None if of.bulk > LEAST => Some(known + of.bulk),
                None if open.is_empty() => Some(known),
                None => self.limit(net).map(|l| l.max(known)),
            };
            let open_is_lent = !says_all && !open.is_empty();
            let is_unknown = total.is_none() && of.is_supply;
            let rest = total.map_or(0.0, |t| t - known);
            let takers = if says_all { &silent } else { &open };
            let mut parts: BTreeMap<usize, Vec<Pin>> = BTreeMap::new();
            if rest > LEAST {
                takers.iter().for_each(|p| parts.entry(p.0).or_default().push(*p));
            }
            let draw = |pin: Pin, amperes: f64| Draw {
                pin: self.path(pin),
                ua: round_f64_to_i64(amperes * 1e6).unwrap_or(i64::MAX),
            };
            let loads: Vec<Draw> = of
                .loads
                .iter()
                .map(|(p, a)| draw(*p, *a))
                .filter(|d| d.ua != 0)
                .collect();
            let taken: Vec<usize> = parts.keys().copied().collect();
            let taking: BTreeSet<Pin> = parts.values().flatten().chain(of.loads.keys()).copied().collect();
            let mut cases: Vec<Vec<Draw>> = parts
                .into_values()
                .map(|pins| {
                    let each = pins.iter().map(|p| draw(*p, rest / pins.len() as f64));
                    loads.iter().cloned().chain(each).collect()
                })
                .collect();
            if cases.is_empty() && !loads.is_empty() {
                cases.push(loads);
            }
            for at in taken {
                let most = self.rests.entry(at).or_default();
                *most = most.max(rest);
            }
            let unstated = if is_unknown { open } else { Vec::new() };
            // What it takes, the net before it gives. A bound that comes from there says nothing new to it.
            let is_lent = open_is_lent && of.fed_by.is_some();
            let through = total.filter(|_| !is_lent);
            let mut ways: Vec<(usize, Pin, f64)> = Vec::new();
            if let Some(up) = of.fed_by
                && let Some((pin, false)) = feeding.get(&(up, net))
            {
                ways.push((up, *pin, 0.0));
            }
            let behind = self.regulators.iter().filter(|r| r.output == net);
            ways.extend(behind.map(|r| (r.input.0, r.input.1, r.quiescent)));
            for (up, pin, own) in ways {
                match through {
                    Some(amperes) if amperes + own > LEAST => self.load(up, Some(pin), amperes + own),
                    Some(_) => {}
                    None => {
                        self.nets[up].asking.insert(pin);
                    }
                }
            }
            if cases.is_empty() && unstated.is_empty() {
                continue;
            }
            out.push(Rail {
                net,
                total_ua: total.and_then(|t| round_f64_to_i64(t * 1e6)),
                flow: self.flow(net, &sources, cases),
                is_return: false,
                pins: self.elements(taking),
                unstated: unstated
                    .into_iter()
                    .map(|p| (Element::Port(p.0, p.1), self.path(p)))
                    .collect(),
            });
        }
        out.extend(self.returns(&out));
        out.sort_by_key(|r| r.net);
        out
    }

    fn elements(&self, pins: BTreeSet<Pin>) -> BTreeMap<Path, Element> {
        let element = |p: Pin| (self.path(p), Element::Port(p.0, p.1));
        pins.into_iter().map(element).collect()
    }

    fn flow(&self, net: usize, sources: &BTreeSet<Pin>, cases: Vec<Vec<Draw>>) -> NetFlow {
        let name = self.read.design.nets.get(net).map(|n| n.name.to_string());
        NetFlow {
            net: name.unwrap_or_default(),
            sources: sources.iter().map(|p| self.path(*p)).collect(),
            cases,
        }
    }

    /// Whether a part takes a supply that comes from another one, so that one it provides is no beginning.
    fn is_supplied(&self, at: usize) -> bool {
        let takes = |of: &Of, p: &Pin| {
            p.0 == at
                && !of.sources.contains_key(p)
                && (self.supplied.contains(p) || of.loads.contains_key(p))
        };
        let mut nets = self.nets.iter().filter(|of| !of.is_return);
        nets.any(|of| of.sources.keys().any(|p| p.0 != at) && of.pins.iter().any(|p| takes(of, p)))
    }

    /// The nets that take back what parts draw, held where the supplies come from. A regulator passes the return of what
    /// is behind it on, so it is no such place. What nobody states a part to draw comes back from one part at a time, as
    /// it goes there.
    fn returns(&self, rails: &[Rail]) -> Vec<Rail> {
        let regulated: BTreeSet<usize> = self.regulators.iter().map(|r| r.input.1.0).collect();
        let mut origins: BTreeSet<usize> = BTreeSet::new();
        for rail in rails.iter().filter(|r| self.nets[r.net].fed_by.is_none()) {
            let from = self.sources(rail.net);
            let from = from.iter().map(|p| p.0);
            origins.extend(from.filter(|at| !regulated.contains(at) && !self.is_supplied(*at)));
        }
        let mut out = Vec::new();
        for (net, of) in self.nets.iter().enumerate().filter(|(_, of)| of.is_return) {
            let sources: BTreeSet<Pin> = of
                .pins
                .iter()
                .copied()
                .filter(|p| origins.contains(&p.0))
                .collect();
            let loads = of.loads.iter().filter(|(p, _)| !sources.contains(p));
            let known: BTreeMap<Pin, f64> = loads.map(|(p, a)| (*p, *a)).collect();
            let mut cases = Vec::new();
            for (at, rest) in self.rests.iter().filter(|(at, _)| !regulated.contains(at)) {
                let pins = self.return_pins(of, *at);
                if pins.is_empty() || pins.iter().any(|p| sources.contains(p)) {
                    continue;
                }
                let mut case = known.clone();
                for pin in &pins {
                    let amperes = case.entry(*pin).or_default();
                    // What it states of another of its supplies may be part of that.
                    *amperes = amperes.max(rest / pins.len() as f64);
                }
                cases.push(case);
            }
            if cases.is_empty() {
                cases.push(known);
            }
            let taking: BTreeSet<Pin> = cases.iter().flat_map(BTreeMap::keys).copied().collect();
            let cases: Vec<Vec<Draw>> = cases
                .iter()
                .map(|case| {
                    let draws = case.iter().map(|(p, a)| Draw {
                        pin: self.path(*p),
                        ua: round_f64_to_i64(a * 1e6).unwrap_or(i64::MAX),
                    });
                    draws.filter(|d| d.ua > 0).collect()
                })
                .filter(|case: &Vec<Draw>| !case.is_empty())
                .collect();
            let total = cases.iter().map(|case| case.iter().map(|d| d.ua).sum()).max();
            if sources.is_empty() || cases.is_empty() {
                continue;
            }
            out.push(Rail {
                net,
                total_ua: total,
                flow: self.flow(net, &sources, cases),
                is_return: true,
                pins: self.elements(taking),
                unstated: Vec::new(),
            });
        }
        out
    }
}
