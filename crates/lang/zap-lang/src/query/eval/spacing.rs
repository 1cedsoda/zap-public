//! What `std::layout::spacing` asks (spec section 12.10): the voltages between the nets of a finished design, and the
//! distances it hands to the board.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use zap_base::diag::Span;
use zap_base::num::{Bound, Nm, Rational};
use zap_base::units::Dim;
use zap_model::ApartSpec;
use zap_model::refdes::{self, PACKAGE_PARAM, SYMBOL_PARAM};

use super::super::super::codes::KIND_BODY;
use super::super::super::program::{DefId, Space};
use super::super::fragment::PointRole;
use super::super::geometry::nanometres;
use super::super::quantity::Quantity;
use super::super::select::Element;
use super::super::value::{Domain, Value};
use super::Eval;
use super::finished::plain_struct;

/// How many of the nets without a voltage a finding names.
const SHOWN: usize = 5;

/// Whom a net is among: nets alike in this have the same distances.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Among {
    /// The statements about mains it is in.
    mains: Vec<bool>,
    /// On which sides of each barrier it is.
    barriers: Vec<(bool, bool)>,
}

impl Among {
    fn is_stated(&self) -> bool {
        self.mains.contains(&true) || self.barriers.iter().any(|b| b.0 || b.1)
    }

    /// Whether a statement says what is between the two.
    fn is_settled(&self, other: &Among) -> bool {
        let fed = self.mains.iter().zip(&other.mains).any(|(a, b)| *a && *b);
        let mut sides = self.barriers.iter().zip(&other.barriers);
        fed || sides.any(|(a, b)| (a.0 && b.1) || (a.1 && b.0))
    }
}

/// Nets with one range of voltages against one ground.
struct Level {
    ground: usize,
    low: i64,
    high: i64,
    among: Among,
    nets: Vec<usize>,
}

/// Voltages in whole microvolts.
const PER_VOLT: u64 = 1_000_000;

fn microvolts(of: &Bound) -> Option<i64> {
    of.round_scaled(PER_VOLT).map(|(v, _)| v)
}

/// A field of a struct or a fact.
fn field<'v>(of: &'v Value, name: &str) -> Option<&'v Value> {
    match of.plain() {
        Value::Struct(s) | Value::Fact(_, s) => s.field(name),
        _ => None,
    }
}

/// What an optional value holds; one that was handed over without `Some` is itself.
fn given(of: &Value) -> Option<&Value> {
    match of.plain() {
        Value::None => None,
        Value::Some(inner) => Some(inner),
        inner => Some(inner),
    }
}
impl Eval<'_, '_> {
    /// The answer of `keep_apart` or `potentials`; `None` for every other function.
    pub(super) fn ask_spacing(&mut self, def: DefId, args: &[(Arc<str>, Value)], at: Span) -> Option<Value> {
        let arg = |i: usize| args.get(i).map(|(_, v)| v.clone()).unwrap_or(Value::Error);
        match self.w.name(def) {
            "keep_apart" => {
                for (_, need) in arg(0).elements().unwrap_or_default() {
                    match self.asked_apart(&need) {
                        Some(spec) => self.finished.as_mut()?.apart.push(spec),
                        None => {
                            self.report(
                                KIND_BODY,
                                at,
                                "a distance to keep is a length, and its nets are nets",
                            );
                        }
                    }
                }
                Some(Value::List(Arc::from([])))
            }
            "potentials" => {
                let grounds: Vec<Vec<usize>> = arg(0)
                    .elements()?
                    .iter()
                    .map(|(_, of)| self.nets_in(of).into_iter().collect())
                    .collect();
                let (mains, barriers) = (arg(1).elements()?, arg(2).elements()?);
                let high = arg(3);
                let Value::Quantity(high) = high.plain() else {
                    return None;
                };
                let high = high.hull().upper().and_then(|v| microvolts(&v))?;
                let mains = mains.iter().map(|(_, m)| {
                    let nets = field(m, "nets").cloned().unwrap_or(Value::Error);
                    self.nets_in(&nets)
                });
                let mains: Vec<BTreeSet<usize>> = mains.collect();
                let barriers = barriers.iter().map(|(_, b)| {
                    let of = field(b, "of").cloned().unwrap_or(Value::Error);
                    let others = field(b, "others").and_then(given).map(|o| self.nets_in(o));
                    (self.nets_in(&of), others)
                });
                let barriers: Vec<(BTreeSet<usize>, Option<BTreeSet<usize>>)> = barriers.collect();
                self.potentials(def, &grounds, &mains, &barriers, high)
            }
            _ => None,
        }
    }

    fn nets_in(&mut self, value: &Value) -> BTreeSet<usize> {
        let of = self.elements_of(value);
        let selection = self.finished.as_ref().map(|f| f.selection());
        of.into_iter().filter_map(|e| selection?.net(e)).collect()
    }

    /// By the names of the nets, and of the pins by their paths: a pin without a net has none.
    fn names_in(&mut self, value: &Value) -> Option<BTreeSet<String>> {
        let of = self.elements_of(value);
        let selection = self.finished.as_ref()?.selection();
        let design = selection.design();
        let mut out = BTreeSet::new();
        for element in of {
            if let Some(net) = selection.net(element) {
                out.insert(design.nets.get(net)?.name.to_string());
            }
            if let Element::Port(..) = element {
                out.insert(design.path(element)?.to_string());
            }
        }
        Some(out)
    }

    fn asked_apart(&mut self, need: &Value) -> Option<ApartSpec> {
        let of = |name: &str| field(need, name).cloned();
        let length = |name: &str| -> Option<Nm> { nanometres(&of(name)?) };
        let is = |name: &str| match of(name)?.plain() {
            Value::Bool(b) => Some(*b),
            _ => None,
        };
        let others = of("b")?;
        let b = match given(&others) {
            Some(others) => Some(self.names_in(others)?),
            None => None,
        };
        Some(ApartSpec {
            a: self.names_in(&of("a")?)?,
            b,
            inner: length("inner")?,
            covered: length("covered")?,
            bare: length("bare")?,
            lead: length("lead")?,
            creepage: length("creepage")?,
            groove: length("groove")?,
            edge: is("edge")?,
            holes: is("holes")?,
            solid: is("solid")?,
        })
    }

    /// The ground that the voltage of each net counts from: its own, else the one all parts on it have that have only one.
    /// A part with two pins hands on the ground of its other net. Where that leaves it open there is none.
    fn grounds_of(&mut self, grounds: &[Vec<usize>], pins: &[Vec<Element>]) -> Vec<Option<usize>> {
        if grounds.len() <= 1 {
            return vec![Some(0); pins.len()];
        }
        let mut out: Vec<Option<usize>> = vec![None; pins.len()];
        for (i, nets) in grounds.iter().enumerate() {
            for net in nets {
                if let Some(slot) = out.get_mut(*net) {
                    *slot = Some(i);
                }
            }
        }
        let mut parts: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for (net, pins) in pins.iter().enumerate() {
            for pin in pins {
                if let Element::Port(part, _) = pin {
                    parts.entry(*part).or_default().insert(net);
                }
            }
        }
        let only = |nets: &BTreeSet<usize>, of: &[Option<usize>]| {
            let found: BTreeSet<usize> = nets.iter().filter_map(|n| of[*n]).collect();
            found.first().copied().filter(|_| found.len() == 1)
        };
        let own: BTreeMap<usize, Option<usize>> =
            parts.iter().map(|(p, nets)| (*p, only(nets, &out))).collect();
        loop {
            let mut found = Vec::new();
            for (net, pins) in pins.iter().enumerate().filter(|(net, _)| out[*net].is_none()) {
                let said = pins.iter().filter_map(|pin| {
                    let Element::Port(part, _) = pin else { return None };
                    let nets = parts.get(part)?;
                    let handed = || only(nets, &out).filter(|_| nets.len() == 2);
                    own.get(part).copied().flatten().or_else(handed)
                });
                let said: BTreeSet<usize> = said.collect();
                if let (Some(ground), 1) = (said.first(), said.len()) {
                    found.push((net, *ground));
                }
            }
            if found.is_empty() {
                return out;
            }
            for (net, ground) in found {
                out[net] = Some(ground);
            }
        }
    }

    fn potentials(
        &mut self,
        def: DefId,
        grounds: &[Vec<usize>],
        mains: &[BTreeSet<usize>],
        barriers: &[(BTreeSet<usize>, Option<BTreeSet<usize>>)],
        high: i64,
    ) -> Option<Value> {
        let of = self.w.beside(def, Space::Value, "Potentials")?;
        let pair = self.w.beside(def, Space::Value, "PotentialPair")?;
        let carried = self.w.beside(def, Space::Value, "provided")?;
        let selection = self.finished.as_ref()?.selection();
        let count = selection.design().nets.len();
        let pins = (0..count).map(|net| selection.of(Domain::Pins, Element::Net(net)).unwrap_or_default());
        let pins: Vec<Vec<Element>> = pins.map(|p| p.into_iter().collect()).collect();
        let ground = self.grounds_of(grounds, &pins);
        let among = |net: usize| Among {
            mains: mains.iter().map(|m| m.contains(&net)).collect(),
            barriers: barriers
                .iter()
                .map(|(of, others)| {
                    let a = of.contains(&net);
                    (a, others.as_ref().map_or(!a, |o| o.contains(&net)))
                })
                .collect(),
        };
        let (mut levels, mut unknown, mut above): (Vec<Level>, Vec<usize>, Vec<usize>) = Default::default();
        let (mut highest, mut swing) = (0, 0);
        for net in (0..count).filter(|n| !pins[*n].is_empty()) {
            let volts: Arc<str> = "voltage".into();
            if !self.is_across(net, &volts) {
                continue;
            }
            let among = among(net);
            let fed = among.mains.contains(&true);
            let range = self.total_of(carried, net, &volts, true);
            let is_known = matches!(field(&range, "known"), Some(Value::Bool(true)));
            let hull = match field(&range, "set").map(Value::plain) {
                Some(Value::Quantity(set)) if is_known => Some(set.hull()),
                _ => None,
            };
            let ends = hull.and_then(|h| Some((microvolts(&h.lower()?)?, microvolts(&h.upper()?)?)));
            if let Some((low, top)) = ends {
                let peak = low.saturating_neg().max(top);
                let kind = if low < 0 && top > 0 {
                    &mut swing
                } else {
                    &mut highest
                };
                *kind = peak.max(*kind);
            }
            // Voltages count from the grounds, so without a word about it a ground is at zero.
            let is_ground = grounds.iter().any(|g| g.contains(&net));
            let ends = ends.or(is_ground.then_some((0, 0)));
            let (Some((low, top)), Some(ground)) = (ends, ground[net]) else {
                if !fed {
                    unknown.push(net);
                }
                continue;
            };
            if !among.is_stated() && low.saturating_neg().max(top) >= high {
                above.push(net);
            }
            let same =
                |l: &&mut Level| l.ground == ground && l.low == low && l.high == top && l.among == among;
            match levels.iter_mut().find(same) {
                Some(level) => level.nets.push(net),
                None => levels.push(Level {
                    ground,
                    low,
                    high: top,
                    among,
                    nets: vec![net],
                }),
            }
        }
        let mut pairs = Vec::new();
        for (i, a) in levels.iter().enumerate() {
            for (j, b) in levels.iter().enumerate().skip(i) {
                let alone = i == j && a.nets.len() < 2;
                if alone || a.ground != b.ground || a.among.is_settled(&b.among) {
                    continue;
                }
                let most = a.high.saturating_sub(b.low).max(b.high.saturating_sub(a.low));
                if most <= 0 {
                    continue;
                }
                let fields = vec![
                    ("a".into(), self.net_list(&a.nets)),
                    ("b".into(), self.net_list(&b.nets)),
                    ("most".into(), self.voltage(most)),
                ];
                pairs.push(plain_struct(pair, fields));
            }
        }
        let mut strangers = Vec::new();
        for i in 0..grounds.len() {
            for j in i + 1..grounds.len() {
                let on = |ground: usize| levels.iter().filter(move |l| l.ground == ground);
                let open = on(i).find_map(|x| {
                    let other = on(j).find(|y| !x.among.is_settled(&y.among))?;
                    Some([*x.nets.first()?, *other.nets.first()?])
                });
                // The boards of a panel are cut apart, so nothing has to join their grounds.
                let is_one = |[a, b]: &[usize; 2]| {
                    let design = self.finished.as_ref().map(|f| f.design());
                    design.is_none_or(|design| self.is_same_board(design, *a, *b))
                };
                if let Some(nets) = open.filter(is_one) {
                    let both = nets.map(|n| self.guest(Element::Net(n)));
                    strangers.push(Value::Tuple(both.into()));
                }
            }
        }
        let outside: Vec<usize> = unknown
            .iter()
            .copied()
            .filter(|n| self.leaves_the_board(*n, &pins[*n]))
            .collect();
        let fields = vec![
            ("pairs".into(), Value::List(pairs.into())),
            ("unknown".into(), self.unknown_nets(def, &unknown)?),
            ("outside".into(), self.unknown_nets(def, &outside)?),
            ("high".into(), self.net_list(&above)),
            ("strangers".into(), Value::List(strangers.into())),
            ("top".into(), self.voltage(highest)),
            ("swing".into(), self.voltage(swing)),
        ];
        Some(plain_struct(of, fields))
    }

    fn voltage(&mut self, microvolts: i64) -> Value {
        let volts = Rational::new(i128::from(microvolts), i128::from(PER_VOLT)).unwrap_or(Rational::ZERO);
        let volts = Arc::new(Quantity::point(Bound::from(volts)));
        self.knows_dim(&volts, Dim::VOLTAGE);
        Value::Quantity(volts)
    }

    fn unknown_nets(&mut self, def: DefId, nets: &[usize]) -> Option<Value> {
        let of = self.w.beside(def, Space::Value, "Unknown")?;
        let fields = vec![
            ("nets".into(), self.net_list(nets)),
            ("shown".into(), self.net_list(&nets[..nets.len().min(SHOWN)])),
        ];
        Some(plain_struct(of, fields))
    }

    /// Whether a net has a pin of a connector, or is a port of the root.
    fn leaves_the_board(&self, net: usize, pins: &[Element]) -> bool {
        let on_connector = |pin: &Element| matches!(pin, Element::Port(part, _) if self.is_connector(*part));
        self.is_outside(net) || pins.iter().any(on_connector)
    }

    /// Whether a net reaches a port of the root, or of a board that the root is a panel of.
    pub(super) fn is_outside(&self, net: usize) -> bool {
        let Some(design) = self.finished.as_ref().map(|f| f.design()) else {
            return false;
        };
        let boards = self.panel_boards(design);
        let is_port = |(at, i): &(usize, u32)| {
            let of = design
                .instances
                .get(*at)
                .and_then(|of| of.fragment.points.get(*i as usize));
            (*at == 0 || boards.contains(at)) && of.is_some_and(|p| p.role == PointRole::Port)
        };
        design.nets.get(net).is_some_and(|n| n.points.iter().any(is_port))
    }
    fn is_connector(&self, part: usize) -> bool {
        let instances = self.finished.as_ref().map(|f| &f.design().instances);
        let Some(of) = instances.and_then(|i| i.get(part)).map(|i| &i.fragment) else {
            return false;
        };
        let variant = |name: &str| {
            let (_, value) = of.members.iter().find(|(n, _)| **n == *name)?;
            match value.plain() {
                Value::Variant { def, index, .. } => self.w.variant(*def, *index),
                _ => None,
            }
        };
        let (symbol, package) = (variant(SYMBOL_PARAM), variant(PACKAGE_PARAM));
        refdes::usual_prefix(symbol, package, self.w.name(of.module)) == "J"
    }

    fn net_list(&mut self, nets: &[usize]) -> Value {
        let nets = nets.iter().map(|n| self.guest(Element::Net(*n)));
        Value::List(nets.collect())
    }
}
