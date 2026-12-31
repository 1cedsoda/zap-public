//! What a `check` sees of the signals on the constructed board (spec section 12.8): the functions of `std::check` that
//! measure lengths, delays, lines, reference planes and supplies.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Bound, Nm, Rational};
use zap_base::units::Dim;
use zap_geom::board::measure::Spot;
use zap_geom::board::signal::{Course, Leg, Lines, Nearness, Nets, SignalMeasure, Spread};
use zap_geom::poly::Rect;
use zap_model::{Path, ZoneLayer};

use super::super::super::facts::model_path;
use super::super::super::program::{DefId, Space};
use super::super::geometry::nanometres;
use super::super::quantity::Quantity;
use super::super::select::Element;
use super::super::sym;
use super::super::value::{Domain, Struct, Value};
use super::Eval;
use super::board::{Board, optional, region};
use super::finished::plain_struct;

/// Impedances are told to a tenth of an ohm, delays to a tenth of a picosecond: less than what the models leave open.
const PER_OHM: i64 = 10;
const PER_SECOND: i64 = 10_000_000_000_000;

/// A signal a rule is about: a net, the copper of a track, or a way over several nets.
#[derive(Clone, Debug)]
pub(in super::super::super) struct Signal {
    pub of: Element,
    pub name: String,
    pub course: Course,
    /// The length and delay of the conductors between boards.
    pub beyond: (Nm, Spread),
    /// The others are matched to it.
    pub leads: bool,
}

impl Signal {
    pub fn over(of: Element, name: String, course: Course) -> Signal {
        Signal {
            of,
            name,
            course,
            beyond: (Nm::ZERO, Spread::ZERO),
            leads: false,
        }
    }

    /// The longest way between two pins of a net.
    pub fn over_net(of: Element, net: String) -> Signal {
        let leg = Leg {
            net: net.clone(),
            from: None,
            to: None,
        };
        Signal::over(of, net, Course::Legs(vec![leg]))
    }
}

/// An impedance that a `route` or a relation of tracks asks for.
#[derive(Clone, Debug)]
pub(in super::super::super) struct Asked {
    /// By position in the nets of the design.
    pub net: usize,
    pub single: Option<Quantity>,
    pub diff: Option<Quantity>,
    pub by: Element,
}

/// What the lowering of the design says about its signals.
#[derive(Clone, Debug, Default)]
pub(in super::super::super) struct Stated {
    /// By the fact that is about them.
    pub signals: BTreeMap<Element, Vec<Signal>>,
    pub lines: Lines,
    pub asked: Vec<Asked>,
}

const NAMES: [&str; 9] = [
    "reaches",
    "stretches",
    "profiled",
    "return_gaps",
    "return_vias",
    "parallel_runs",
    "few_vias",
    "plane_necks",
    "plane_share",
];

/// Whether a function of `std::check` asks for signals or supplies.
pub(super) fn is_about_signals(name: &str) -> bool {
    NAMES.contains(&name)
}

/// The set between two numbers, each rounded outwards to one of `per` steps in a unit.
fn between(low: f64, high: f64, per: i64) -> Quantity {
    let step = |x: f64| {
        let whole = Bound::from(round_f64_to_i64(x).unwrap_or(i64::MAX));
        Rational::new(1, i128::from(per)).map_or(whole, |r| whole.mul(&Bound::Exact(r)))
    };
    let (low, high) = (
        Quantity::point(step((low * per as f64).floor())),
        Quantity::point(step((high * per as f64).ceil())),
    );
    Quantity::range(&low, &high).unwrap_or(Quantity::ENTIRE)
}

/// A number to the nearest of `per` steps in a unit.
pub(super) fn nearest(x: f64, per: i64) -> Quantity {
    let steps = round_f64_to_i64(x * per as f64).unwrap_or(i64::MAX);
    let step = Rational::new(1, i128::from(per)).unwrap_or(Rational::ONE);
    Quantity::point(Bound::from(steps).mul(&Bound::Exact(step)))
}

impl<'w> Eval<'_, 'w> {
    pub(super) fn ask_signals(
        &mut self,
        def: DefId,
        args: &[(Arc<str>, Value)],
        board: &Board<'w>,
        call: Span,
    ) -> Option<Value> {
        let arg = |i: usize| args.get(i).map(|(_, v)| v.clone()).unwrap_or(Value::Error);
        let length = |i: usize| args.get(i).and_then(|(_, v)| nanometres(v));
        let lines = &board.stated().signals.lines;
        let measure = match self.w.name(def) {
            "reaches" => return self.reaches(def, board, &arg(0), call),
            "stretches" => return self.stretches(def, board, &arg(0)),
            "profiled" => return self.profiled(def, board),
            "plane_share" => {
                let part = match self.elements_of(&arg(0)).first()? {
                    Element::Instance(at) => {
                        self.finished.as_ref()?.design().instances.get(*at)?.path.clone()
                    }
                    _ => return None,
                };
                let net = self.net_names(&arg(1)).into_iter().next()?;
                let part = model_path(&part);
                let share = board.port().cover(&part, &net, &self.copper_role(&arg(2))?);
                let share = share.map(|s| Value::Quantity(Arc::new(nearest(s, 1000))));
                return Some(optional(share));
            }
            "return_gaps" => SignalMeasure::ReturnGaps {
                nets: self.net_names(&arg(0)),
                margin: length(1)?,
            },
            "return_vias" => {
                let design = self.finished.as_ref()?.design();
                let parts = self.elements_of(&arg(2)).into_iter().filter_map(|e| match e {
                    Element::Instance(at) => design.instances.get(at),
                    _ => None,
                });
                SignalMeasure::ReturnVias {
                    bridges: parts.map(|i| model_path(&i.path)).collect(),
                    nets: self.net_names(&arg(0)),
                    within: length(1)?,
                }
            }
            "parallel_runs" => SignalMeasure::ParallelRuns {
                aggressors: self.net_names(&arg(0)),
                victims: self.net_names(&arg(1)),
                longer: length(2)?,
                near: match length(3) {
                    Some(gap) => Nearness::Distance(gap),
                    None => Nearness::Widths(sym::sym(&arg(4))?.known()?.single()?.to_f64()),
                },
                across_layers: matches!(arg(5).plain(), Value::Bool(true)),
            },
            "few_vias" => SignalMeasure::SupplyVias {
                pins: self.pin_paths(&arg(0)),
                count: match arg(1).plain() {
                    Value::Int(n) => usize::try_from(*n).ok()?,
                    _ => return None,
                },
                drill: length(2)?,
                within: length(3)?,
            },
            "plane_necks" => SignalMeasure::PlaneNecks {
                net: self.net_names(&arg(0)).into_iter().next()?,
                layer: self.copper_role(&arg(1)),
                below: length(2)?,
            },
            _ => return None,
        };
        let mut out = Vec::new();
        for spot in board.port().signal_spots(&measure, lines) {
            if !self.step(call) {
                return Some(Value::Error);
            }
            out.push(self.spot(def, board, spot));
        }
        Some(Value::List(out.into()))
    }

    /// The names of the nets a value names.
    fn net_names(&mut self, value: &Value) -> Nets {
        let Some(selection) = self.finished.as_ref().map(|f| f.selection()) else {
            return Nets::new();
        };
        let nets = self
            .elements_of(value)
            .into_iter()
            .filter_map(|e| selection.net(e));
        let nets: BTreeSet<usize> = nets.collect();
        let named = nets.into_iter().filter_map(|n| selection.design().nets.get(n));
        named.map(|n| n.name.to_string()).collect()
    }

    /// The pins a value names; a net stands for all that are on it.
    fn pin_paths(&mut self, value: &Value) -> BTreeSet<Path> {
        let Some(selection) = self.finished.as_ref().map(|f| f.selection()) else {
            return BTreeSet::new();
        };
        let mut out = BTreeSet::new();
        for element in self.elements_of(value) {
            let pins: Vec<Element> = match element {
                Element::Net(_) => selection
                    .of(Domain::Pins, element)
                    .into_iter()
                    .flatten()
                    .collect(),
                element => vec![element],
            };
            let paths = pins.into_iter().filter_map(|p| selection.design().path(p));
            out.extend(paths.map(|p| model_path(&p)));
        }
        out
    }

    /// A copper layer as the board names it by its role.
    fn copper_role(&self, value: &Value) -> Option<ZoneLayer> {
        let Value::Variant { def, index, data } = value.plain() else {
            return match value {
                Value::Some(of) => self.copper_role(of),
                _ => None,
            };
        };
        Some(match (self.w.variant(*def, *index)?, &**data) {
            ("top", _) => ZoneLayer::Top,
            ("bottom", _) => ZoneLayer::Bottom,
            ("inner", [(_, Value::Int(n))]) => ZoneLayer::Inner(usize::try_from(*n).ok()?),
            ("custom", [(_, Value::Str(name))]) => ZoneLayer::Named(name.to_string()),
            _ => return None,
        })
    }

    /// A number with a unit in texts.
    pub(super) fn dimmed(&mut self, q: Quantity, dim: Dim) -> Value {
        let q = Arc::new(q);
        self.knows_dim(&q, dim);
        Value::Quantity(q)
    }

    /// The box as a `Place`, which a finding takes to where it is.
    pub(super) fn place(&mut self, def: DefId, at: Option<Rect>, layer: Option<Value>, spot: Spot) -> Value {
        let area = at.as_ref().and_then(region);
        let place = self.w.beside(def, Space::Value, "Place");
        let Some(place) = place.filter(|_| area.is_some()) else {
            return Value::None;
        };
        let fields = vec![
            ("layer".into(), optional(layer)),
            ("area".into(), optional(area)),
            ("gap".into(), Value::None),
        ];
        let place = Arc::new(Struct {
            def: place,
            fields,
            site: None,
            call: None,
        });
        if let Some(finished) = &mut self.finished {
            finished.places.push((Arc::clone(&place), spot));
        }
        Value::Some(Arc::new(Value::Struct(place)))
    }

    /// The signals a fact is about, or the nets a value names, each with how far it runs.
    fn reaches(&mut self, def: DefId, board: &Board<'w>, of: &Value, call: Span) -> Option<Value> {
        let reach = self.w.beside(def, Space::Value, "Reach")?;
        let stated = &board.stated().signals;
        let mut signals: Vec<Signal> = Vec::new();
        for element in self.elements_of(of) {
            match stated.signals.get(&element) {
                Some(known) => signals.extend(known.iter().cloned()),
                None => {
                    let selection = self.finished.as_ref()?.selection();
                    let net = selection.net(element);
                    let named = net.and_then(|n| Some((n, selection.design().nets.get(n)?)));
                    if let Some((n, net)) = named {
                        signals.push(Signal::over_net(Element::Net(n), net.name.to_string()));
                    }
                }
            }
        }
        let mut out = Vec::new();
        for signal in signals {
            if !self.step(call) {
                return Some(Value::Error);
            }
            let run = board.port().run(&signal.course, &stated.lines);
            let delay = run.delay.plus(signal.beyond.1);
            let length = Nm(run.length.0.saturating_add(signal.beyond.0.0));
            let place = self.place(def, run.at, None, Spot::nowhere(run.at));
            let fields = vec![
                ("of".into(), self.guest(signal.of)),
                ("name".into(), Value::text(signal.name)),
                ("length".into(), self.length(length)),
                (
                    "delay".into(),
                    self.dimmed(between(delay.low, delay.high, PER_SECOND), Dim::TIME),
                ),
                (
                    "typical".into(),
                    self.dimmed(nearest(delay.nominal, PER_SECOND), Dim::TIME),
                ),
                (
                    "vias".into(),
                    Value::Int(i64::try_from(run.vias).unwrap_or(i64::MAX)),
                ),
                ("whole".into(), Value::Bool(run.whole)),
                ("leads".into(), Value::Bool(signal.leads)),
                ("place".into(), place),
            ];
            out.push(plain_struct(reach, fields));
        }
        Some(Value::List(out.into()))
    }

    fn stretches(&mut self, def: DefId, board: &Board<'w>, net: &Value) -> Option<Value> {
        let of = self.w.beside(def, Space::Value, "Stretch")?;
        let lines = &board.stated().signals.lines;
        let mut out = Vec::new();
        for net in self.net_names(net) {
            for s in board.port().stretches(&net, lines) {
                let layer = self.layer(board, s.layer);
                let item = s.item.clone();
                let mut spot = Spot::nowhere(Some(s.at));
                (spot.items, spot.layer) = (vec![item.clone()], Some(s.layer));
                let place = self.place(def, Some(s.at), layer, spot);
                let known = s.impedance.is_some();
                let z = s.impedance.unwrap_or(Spread::ZERO);
                let gap = s.gap.map(|g| self.length(g));
                let fields = vec![
                    ("item".into(), self.item(def, board, &item)),
                    ("width".into(), self.length(s.width)),
                    ("gap".into(), optional(gap)),
                    ("length".into(), self.length(s.length)),
                    ("known".into(), Value::Bool(known)),
                    (
                        "impedance".into(),
                        self.dimmed(between(z.low, z.high, PER_OHM), Dim::RESISTANCE),
                    ),
                    ("place".into(), place),
                ];
                out.push(plain_struct(of, fields));
            }
        }
        Some(Value::List(out.into()))
    }

    fn profiled(&mut self, def: DefId, board: &Board<'w>) -> Option<Value> {
        let of = self.w.beside(def, Space::Value, "Profiled")?;
        let design = self.finished.as_ref()?.design();
        let stated = &board.stated().signals;
        let mut out = Vec::new();
        for asked in &stated.asked {
            let name = design.nets.get(asked.net)?.name.to_string();
            let paired = stated.lines.partners.contains_key(&name);
            let Some(set) = (if paired { &asked.diff } else { &asked.single }) else {
                continue;
            };
            let fields = vec![
                ("net".into(), self.guest(Element::Net(asked.net))),
                ("impedance".into(), self.dimmed(set.clone(), Dim::RESISTANCE)),
                ("stated".into(), self.guest(asked.by)),
            ];
            out.push(plain_struct(of, fields));
        }
        Some(Value::List(out.into()))
    }
}
