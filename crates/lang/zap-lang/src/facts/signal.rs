//! What the facts of `std::si` and the relations of tracks are about (spec section 12.8), for the rules over the
//! finished board: signals as ways over the copper of nets, the pairs, the reference nets, and who asks for an impedance.
//!
//! An xSignal is a way over the design, not over the board: from pin to pin through parts that pass a signal on, which
//! their models or `passes` say, and over conductors.

use std::cell::Cell;
use std::collections::{BTreeMap, VecDeque};

use zap_base::num::Nm;
use zap_geom::board::signal::{Course, Leg, Lines, Spread};
use zap_model::Path;

use super::super::program::Space;
use super::super::query::eval::signal::{Asked, Signal};
use super::super::query::facts::{Fact, Identity};
use super::super::query::fragment::Finding;
use super::super::query::quantity::Quantity;
use super::super::query::select::Element;
use super::super::query::value::{MeaningRef, PointRef, Struct, Value};
use super::read::Read;
use super::shape::given;
use super::{Lowered, codes, model, relation, track};

/// In metres per second.
const SPEED_OF_LIGHT: f64 = 299_792_458.0;
/// How fast a signal is in a cable: usual polyethylene, between solid PVC and air.
const CABLE_SPEED: (f64, f64, f64) = (0.5, 0.66, 1.0);

pub(super) fn build(read: &Read<'_, '_>, out: &mut Lowered) {
    out.statements.signals.lines = lines(read, out);
    out.statements.signals.asked = asked(read);
    let ways = Ways::new(read);
    let mut known = BTreeMap::new();
    for (at, fact) in read.facts("si", "XSignal") {
        let Some(signal) = ways.signal(read, at, &fact.value, read.element(at, fact)) else {
            no_path(read, out, at, fact);
            continue;
        };
        let name = match &fact.identity {
            Identity::Named(name) => read.path_of(at).join(&model::path(name)),
            Identity::Site(site) => read.path_of(at).child(site.to_string().as_str()),
        };
        known.insert(name, signal.clone());
        let element = read.element(at, fact);
        out.statements.signals.signals.insert(element, vec![signal]);
    }
    for kind in ["LengthMatch", "DelayMatch", "LengthLimit", "DelayLimit"] {
        for (at, fact) in read.facts("si", kind) {
            let field = |name| given(fact.value.field(name));
            let mut signals = Vec::new();
            let known = Known::new(&ways, &known, read.element(at, fact));
            if let Some(to) = field("to") {
                add(read, at, to, &known, &mut signals);
                signals.truncate(1);
                signals.iter_mut().for_each(|s| s.leads = true);
            }
            let of = field("group").or(field("of"));
            of.into_iter()
                .for_each(|v| add(read, at, v, &known, &mut signals));
            if known.is_missing.get() {
                no_path(read, out, at, fact);
            }
            out.statements
                .signals
                .signals
                .insert(read.element(at, fact), signals);
        }
    }
    for (at, fact) in read.facts("relations", "Relation") {
        let kind = fact.value.field("kind").and_then(|k| read.variant(k));
        if matches!(kind, Some("same_length" | "skew" | "max_vias" | "path_length")) {
            let subjects = fact.value.field("subjects").and_then(Value::elements);
            let subjects: Vec<Value> = subjects.unwrap_or_default().into_iter().map(|(_, v)| v).collect();
            let signals = match (kind, subjects.as_slice()) {
                (Some("path_length"), [a, b]) => between(read, out, at, a, b).into_iter().collect(),
                _ => {
                    let mut signals = Vec::new();
                    let known = Known::new(&ways, &known, read.element(at, fact));
                    for subject in &subjects {
                        match laid(read, out, at, subject) {
                            Some(signal) => signals.push(signal),
                            None => add(read, at, subject, &known, &mut signals),
                        }
                    }
                    if known.is_missing.get() {
                        no_path(read, out, at, fact);
                    }
                    signals
                }
            };
            if !signals.is_empty() {
                out.statements
                    .signals
                    .signals
                    .insert(read.element(at, fact), signals);
            }
        }
    }
}

/// Whether the rules over the finished board can judge a relation of tracks.
pub(super) fn is_judged(
    read: &Read<'_, '_>,
    out: &Lowered,
    at: usize,
    subjects: &[Value],
    kind: &str,
) -> bool {
    match (kind, subjects) {
        ("same_length" | "skew" | "max_vias", _) => true,
        ("path_length", [a, b]) => between(read, out, at, a, b).is_some(),
        _ => false,
    }
}

fn no_path(read: &Read<'_, '_>, out: &mut Lowered, at: usize, fact: &Fact) {
    let message = "no way from `from` to `to` over parts that pass a signal on";
    let hint = "a resistor, a capacitor, an inductor and a conductor pass it on; say `passes(a, b)` for any other part";
    let finding = Finding::error(codes::SI_NO_PATH, fact.loc, message).with_hint(hint);
    out.found(read, at, finding);
}

/// The xSignals of the design, for a fact that names some.
struct Known<'k> {
    ways: &'k Ways,
    signals: &'k BTreeMap<Path, Signal>,
    /// The fact, which an xSignal written inside it belongs to.
    by: Element,
    is_missing: Cell<bool>,
}

impl<'k> Known<'k> {
    fn new(ways: &'k Ways, signals: &'k BTreeMap<Path, Signal>, by: Element) -> Known<'k> {
        Known {
            ways,
            signals,
            by,
            is_missing: Cell::new(false),
        }
    }
}
/// The signals a value names: xSignals, and nets.
fn add(read: &Read<'_, '_>, at: usize, value: &Value, known: &Known<'_>, out: &mut Vec<Signal>) {
    let mut push = |signal: Signal| {
        if !out.iter().any(|s| s.name == signal.name) {
            out.push(signal);
        }
    };
    match value.plain() {
        Value::List(items) | Value::Tuple(items) => {
            items.iter().for_each(|v| add(read, at, v, known, out));
        }
        Value::Some(of) => add(read, at, of, known, out),
        value => {
            let around = read.path_of(at);
            let name = match value {
                Value::Fact(name, _) | Value::Object(name) => Some(around.join(&model::path(name))),
                Value::Struct(fact) => fact.site.as_deref().map(|s| around.child(s.to_string().as_str())),
                _ => None,
            };
            if let Some(signal) = name.and_then(|n| known.signals.get(&n)) {
                push(signal.clone());
                return;
            }
            if let Value::Struct(inline) = value
                && read.w.is_std(inline.def, "si", "XSignal")
            {
                match known.ways.signal(read, at, inline, known.by) {
                    Some(signal) => push(signal),
                    None => known.is_missing.set(true),
                }
                return;
            }
            for element in read.elements(at, value) {
                let net = match element {
                    Element::Net(net) => Some(net),
                    Element::Port(i, p) => read.design.net(i, PointRef::Own(p)),
                    Element::Instance(_) | Element::Fact(..) => None,
                };
                if let Some(signal) = net.and_then(|n| whole(read, n)) {
                    push(signal);
                }
            }
        }
    }
}

/// A net as a signal: the longest way between two of its pins.
fn whole(read: &Read<'_, '_>, net: usize) -> Option<Signal> {
    let name = read.design.nets.get(net)?.name.to_string();
    Some(Signal::over_net(Element::Net(net), name))
}

/// The copper that a track laid.
fn laid(read: &Read<'_, '_>, out: &Lowered, at: usize, value: &Value) -> Option<Signal> {
    let path = relation::track_of(read, at, value)?;
    let index = out.layout.tracks.iter().position(|t| t.path == path)?;
    let of = *out.statements.tracks.get(index)?;
    Some(Signal::over(of, path.to_string(), Course::Track(index)))
}

/// The copper of a track between two of its ends or items.
fn between(read: &Read<'_, '_>, out: &Lowered, at: usize, a: &Value, b: &Value) -> Option<Signal> {
    let of = track::stretch(read, out, at, (a, b), None)?;
    let index = out.layout.tracks.iter().position(|t| t.path == of.track)?;
    let track = out.layout.tracks.get(index)?;
    let (from, to) = zap_geom::board::relation::tracks::stretch(track, &of.from, &of.to)?;
    let course = Course::Nodes {
        track: index,
        from,
        to,
    };
    let element = *out.statements.tracks.get(index)?;
    Some(Signal::over(element, of.track.to_string(), course))
}

// ---- pairs, planes and impedances ---------------------------------------------------------------------------------------------

fn lines(read: &Read<'_, '_>, out: &Lowered) -> Lines {
    let mut lines = Lines::default();
    let mut pair = |a: String, b: String| {
        if a != b {
            lines.partners.insert(a.clone(), b.clone());
            lines.partners.insert(b, a);
        }
    };
    let def = read.w.program.std_def("iface", Space::Value, "DiffPair");
    for (at, instance) in read.design.instances.iter().enumerate() {
        let pairs = instance.fragment.interfaces.iter();
        for (path, _) in pairs.filter(|(_, of)| Some(*of) == def) {
            let net = |half: &str| {
                let points = &instance.fragment.points;
                let i = points.iter().position(|p| p.path == path.child(half))?;
                let net = read.design.net(at, PointRef::Own(u32::try_from(i).ok()?))?;
                Some(read.design.nets.get(net)?.name.to_string())
            };
            if let (Some(p), Some(n)) = (net("p"), net("n")) {
                pair(p, n);
            }
        }
    }
    let netlist = out.design.netlist();
    let net_of = |track: &Path| {
        let track = out.layout.tracks.iter().find(|t| t.path == *track)?;
        let net = track.on_net().find_map(|path| netlist.net_of(path))?;
        Some(net.name.clone())
    };
    for bundle in &out.layout.bundles {
        if let [a, b] = bundle.members.as_slice()
            && let (Some(a), Some(b)) = (net_of(a), net_of(b))
        {
            pair(a, b);
        }
    }
    let carries = |of: &[String]| of.iter().any(|m| m == "Return" || m == "Supply");
    let planes = out.meanings.iter().filter(|(_, of)| carries(of));
    lines.references.extend(planes.map(|(net, _)| net.to_string()));
    let routes = out.layout.autoroutes.iter().filter_map(|r| r.profile.as_ref());
    let tracks = out.layout.tracks.iter().filter_map(|t| t.profile.as_ref());
    let named = routes.chain(tracks).filter_map(|p| netlist.net_of(&p.reference));
    lines.references.extend(named.map(|n| n.name.clone()));
    lines
}

/// The nets that are routed by an impedance profile, with what it says of a single trace and of a pair.
fn asked(read: &Read<'_, '_>) -> Vec<Asked> {
    let mut out: Vec<Asked> = Vec::new();
    let mut ask = |at: usize, fact: &Fact, nets: Vec<usize>, profile: Option<&Value>| {
        let Some(Value::Struct(profile)) = profile.map(Value::plain) else {
            return;
        };
        let of = |name| read.quantity(at, given(profile.field(name))?);
        let (single, diff): (Option<Quantity>, Option<Quantity>) = (of("single"), of("diff"));
        for net in nets {
            let asked = Asked {
                net,
                single: single.clone(),
                diff: diff.clone(),
                by: read.element(at, fact),
            };
            if !out.iter().any(|a| a.net == net && a.by == asked.by) {
                out.push(asked);
            }
        }
    };
    let nets = |at, value: &Value| {
        let elements = read.elements(at, value).into_iter();
        let nets = elements.filter_map(|e| match e {
            Element::Net(net) => Some(net),
            Element::Port(i, p) => read.design.net(i, PointRef::Own(p)),
            _ => None,
        });
        nets.collect::<Vec<usize>>()
    };
    for (at, fact) in read.facts("layout", "Route") {
        if let Some(of) = fact.value.field("nets") {
            ask(at, fact, nets(at, of), given(fact.value.field("profile")));
        }
    }
    for (at, fact) in read.facts("relations", "Relation") {
        if fact.value.field("kind").and_then(|k| read.variant(k)) != Some("profile") {
            continue;
        }
        let subjects = fact.value.field("subjects").and_then(Value::elements);
        let mut on = Vec::new();
        for (_, subject) in subjects.unwrap_or_default() {
            let Some(path) = relation::track_of(read, at, &subject) else {
                continue;
            };
            let mut tracks = read.facts("layout", "Track");
            if let Some((i, track)) = tracks.find(|(i, f)| track::track_path(read, *i, f) == path)
                && let Some(ends) = track.value.field("ends")
            {
                on.extend(nets(i, ends).into_iter().take(1));
            }
        }
        let profile = relation::option(&fact.value, "profile");
        ask(at, fact, on, profile.as_ref());
    }
    out
}

// ---- xSignals -----------------------------------------------------------------------------------------------------------------

/// One step from net to net.
#[derive(Clone)]
struct Step {
    to: usize,
    /// The pins it leaves and enters by, where they are pins.
    pins: (Option<Pin>, Option<Pin>),
    length: Option<Quantity>,
}

type Pin = (usize, u32);

/// What passes signals on, by net.
struct Ways {
    steps: BTreeMap<usize, Vec<Step>>,
    /// Nets a signal ends on: through a pull-up and a supply everything is joined to everything.
    closed: Vec<bool>,
    /// The instances of the board that is laid out.
    board: std::ops::Range<usize>,
}

impl Ways {
    fn new(read: &Read<'_, '_>) -> Ways {
        let mut ways = Ways {
            steps: BTreeMap::new(),
            closed: vec![false; read.design.nets.len()],
            board: read.design.subtree(read.main_board()),
        };
        let end = |at: usize, value: Option<&Value>| -> Option<(usize, Option<Pin>)> {
            let (i, p) = read.points(at, value?).first().copied()?;
            let net = read.design.net(i, PointRef::Own(p))?;
            Some((net, read.is_component(i).then_some((i, p))))
        };
        let models = [
            ("model", "ResistanceModel"),
            ("model", "CapacitorModel"),
            ("model", "InductorModel"),
            ("si", "PassThrough"),
        ];
        for (module, name) in models {
            for (at, fact) in read.facts(module, name) {
                let fitted = read.design.instances.get(at).is_some_and(|i| i.fitted);
                if let (true, Some(a), Some(b)) = (
                    fitted,
                    end(at, fact.value.field("a")),
                    end(at, fact.value.field("b")),
                ) {
                    ways.join(a, b, None);
                }
            }
        }
        for (at, fact) in read.facts("conductor", "Conductor") {
            if let (Some(a), Some(b)) = (end(at, fact.value.field("a")), end(at, fact.value.field("b"))) {
                let length = given(fact.value.field("length")).and_then(|v| read.quantity(at, v));
                ways.join(a, b, length);
            }
        }
        for name in ["Supply", "Return", "Shield", "Earth"] {
            let def = read.w.program.std_def("electrical", Space::Meaning, name);
            let Some(def) = def else { continue };
            let meaning = MeaningRef {
                def,
                number: None,
                members: Vec::new(),
            };
            for (net, closed) in ways.closed.iter_mut().enumerate() {
                *closed |= read.selection.has(Element::Net(net), &meaning) == Some(true);
            }
        }
        ways
    }

    fn join(&mut self, a: (usize, Option<Pin>), b: (usize, Option<Pin>), length: Option<Quantity>) {
        let mut step = |from: (usize, Option<Pin>), to: (usize, Option<Pin>)| {
            self.steps.entry(from.0).or_default().push(Step {
                to: to.0,
                pins: (from.1, to.1),
                length: length.clone(),
            });
        };
        step(a, b);
        step(b, a);
    }

    /// The way of an xSignal through the fewest parts, of equals the one stated first.
    fn signal(&self, read: &Read<'_, '_>, at: usize, stated: &Struct, of: Element) -> Option<Signal> {
        let end = |name| {
            let (i, p) = read.points(at, stated.field(name)?).first().copied()?;
            let net = read.design.net(i, PointRef::Own(p))?;
            Some((net, read.is_component(i).then_some((i, p))))
        };
        let (from, to): ((usize, Option<Pin>), (usize, Option<Pin>)) = (end("from")?, end("to")?);
        let mut before: BTreeMap<usize, (usize, Step)> = BTreeMap::new();
        let mut queue = VecDeque::from([from.0]);
        while let Some(net) = queue.pop_front() {
            if net == to.0 {
                break;
            }
            if net != from.0 && self.closed.get(net) == Some(&true) {
                continue;
            }
            for step in self.steps.get(&net).into_iter().flatten() {
                if step.to != from.0 && !before.contains_key(&step.to) {
                    before.insert(step.to, (net, step.clone()));
                    queue.push_back(step.to);
                }
            }
        }
        let mut legs = Vec::new();
        let mut beyond = (Nm::ZERO, Spread::ZERO);
        let (mut net, mut leaves) = (to.0, to.1);
        loop {
            let step = if net == from.0 {
                None
            } else {
                Some(before.get(&net)?)
            };
            let enters = step.map_or(from.1, |(_, s)| s.pins.1);
            let here = |pin: &Pin| self.board.contains(&pin.0);
            // Copper of another board is not known here.
            if [enters, leaves].iter().flatten().all(here) {
                let name = |pin: Option<Pin>| pin.map(|(i, p)| read.point_path(i, p));
                legs.push(Leg {
                    net: read.design.nets.get(net)?.name.to_string(),
                    from: name(enters),
                    to: name(leaves),
                });
            }
            let Some((back, step)) = step else { break };
            if let Some((length, delay)) = step.length.as_ref().and_then(conductor) {
                beyond = (Nm(beyond.0.0.saturating_add(length.0)), beyond.1.plus(delay));
            }
            (net, leaves) = (*back, step.pins.0);
        }
        legs.reverse();
        let name = match given(stated.field("name")) {
            Some(Value::Str(name)) => name.to_string(),
            _ => String::new(),
        };
        Some(Signal {
            beyond,
            ..Signal::over(of, name, Course::Legs(legs))
        })
    }
}

/// The length and the delay of a conductor that states its length.
fn conductor(length: &Quantity) -> Option<(Nm, Spread)> {
    let hull = length.hull();
    let (low, high) = (hull.lower()?.to_f64(), hull.upper()?.to_f64());
    let middle = (low + high) / 2.0;
    let (slow, usual, fast) = CABLE_SPEED;
    let delay = Spread {
        nominal: middle / (usual * SPEED_OF_LIGHT),
        low: low / (fast * SPEED_OF_LIGHT),
        high: high / (slow * SPEED_OF_LIGHT),
    };
    Some((Nm(zap_base::num::round::round_f64_to_i64(middle * 1e9)?), delay))
}
