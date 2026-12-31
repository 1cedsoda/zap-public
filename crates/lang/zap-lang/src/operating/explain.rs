//! Operating points as text: the list of a design, and how one answer came about.

use std::fmt::Write as _;

use zap_base::num::{Bound, Limits};

use super::super::query::design::Design;
use super::super::query::quantity::Quantity;
use super::super::query::value::Loc;
use super::super::query::world::World;
use super::{Answer, End, Kind, Limit, OperatingPoint, Pins, Problem, Unknown};

/// What an explanation is asked of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Topic {
    /// The voltage of a net, by position in [`Design::nets`].
    Voltage(usize),
    /// The current of an element, by position in [`OperatingPoint::elements`].
    Current(usize),
    Power(usize),
    /// The heat of an instance, by position in [`Design::instances`].
    Heat(usize),
}

pub(super) fn unit(value: &str) -> &'static str {
    match value {
        "resistance" | "series" => "Ω",
        "voltage" | "dropout" | "forward" | "breakdown" => "V",
        "capacitance" => "F",
        "inductance" => "H",
        _ => "A",
    }
}

/// A field of a fact of `std::model` in words.
pub fn quantity(field: &str) -> &str {
    match field {
        "series" => "series resistance",
        "quiescent" => "quiescent current",
        "limit" => "current limit",
        "forward" => "forward voltage",
        "breakdown" => "breakdown voltage",
        _ => field,
    }
}

fn said(nominal: &Bound, limits: &Limits, unit: &str) -> String {
    let nominal = nominal.to_f64();
    if limits.point_value().is_some() {
        return format!("{nominal} {unit}");
    }
    format!("{nominal} {unit} ({})", Quantity::from(*limits))
}

impl Unknown {
    pub fn said(self) -> &'static str {
        match self {
            Unknown::NoModel => "unknown: nothing with a model is connected",
            Unknown::Floating => "unknown: nothing holds it to a net that means `Return`",
            Unknown::Singular => "unknown: the equations have no single solution",
            Unknown::Range => "unknown: the tolerances are too wide to state a bound",
            Unknown::None => "not stated for a source",
        }
    }
}

impl OperatingPoint {
    /// The answers of a design (spec 16.6): nets, elements, heat and conditions, a line each.
    pub fn list(&self, w: &World<'_>, design: &Design) -> String {
        let mut out = String::new();
        for (net, point) in &self.nets {
            let answer = self.answer(design, &point.voltage, "V");
            let _ = writeln!(out, "{}: {answer}", design.nets[*net].name);
        }
        for (i, element) in self.elements.iter().enumerate() {
            let answer = self.answer(design, &element.current, "A");
            let _ = writeln!(out, "{}: {answer}", self.element(design, i));
        }
        for (at, heat) in &self.parts {
            let answer = self.answer(design, heat, "W");
            let _ = writeln!(out, "heat of {}: {answer}", named(design, *at));
        }
        for i in 0..self.conditions.len() {
            let _ = writeln!(out, "{}", self.condition(design, i));
        }
        for problem in &self.problems {
            let _ = writeln!(out, "{}", problem.said(w, design));
        }
        out
    }

    fn answer(&self, design: &Design, answer: &Result<Answer, Unknown>, unit: &str) -> String {
        match answer {
            Ok(a) => {
                let bound = if a.reached.is_some() { "" } else { ", enclosed" };
                format!(
                    "{}{bound}{}",
                    said(&a.nominal, &a.limits, unit),
                    without(design, &a.without)
                )
            }
            Err(why) => why.said().to_owned(),
        }
    }

    fn element(&self, design: &Design, i: usize) -> String {
        let element = &self.elements[i];
        let kind = match element.kind {
            Kind::Resistance => "resistance",
            Kind::Source => "source",
            Kind::Load => "load",
            Kind::Regulator => "regulator",
        };
        let [a, b] = element.nets.map(|n| &design.nets[n].name);
        let of = match element.instance {
            Some(at) if design.instances[at].path.is_root() => String::new(),
            Some(at) => format!("{} ", design.instances[at].path),
            None => "supplied ".to_owned(),
        };
        format!("{of}{kind} {a} -> {b}")
    }

    /// Whether a condition of the models holds, and what decides it.
    pub fn condition(&self, design: &Design, i: usize) -> String {
        let c = &self.conditions[i];
        let (what, unit) = match c.limit {
            Limit::Headroom => ("input above output", "V"),
            Limit::Current => ("output current", "A"),
        };
        let holds = match c.holds {
            Some(true) => "holds",
            Some(false) => "does not hold",
            None => "is not proven",
        };
        let need = Quantity::from(c.need);
        let have = self.answer(design, &c.have, unit);
        format!(
            "{}: {what} {need} {unit} {holds}: {have}",
            self.element(design, c.element)
        )
    }
}

impl Problem {
    /// As text: what is left out and why.
    pub fn said(&self, w: &World<'_>, design: &Design) -> String {
        match self {
            Problem::Open(at, loc, name, typical) => {
                let of = named(design, *at);
                let typical = typical.map_or(String::new(), |v| {
                    format!(" (typically {} {})", v.to_f64(), unit(name))
                });
                let place = place(w, loc);
                format!(
                    "{of} has no model: its {} has no bounds{typical}, {place}",
                    quantity(name)
                )
            }
            Problem::Conflict(net, places) => {
                let places: Vec<String> = places.iter().map(|l| place(w, l)).collect();
                let name = &design.nets[*net].name;
                format!(
                    "{name} is provided at voltages that exclude each other: {}",
                    places.join(", ")
                )
            }
            Problem::Loop(at, loc) => {
                let of = at.map_or("a supply".to_owned(), |at| named(design, at));
                let place = loc
                    .as_ref()
                    .map_or(String::new(), |l| format!(", {}", place(w, l)));
                format!("{of} is left out: other sources already hold its nets{place}")
            }
        }
    }
}

impl OperatingPoint {
    /// How an answer came about: the currents it balances, the values it depends on and where each of them stands at
    /// the two ends of the range.
    pub fn explain(&self, w: &World<'_>, design: &Design, topic: Topic) -> Option<String> {
        let (title, answer, unit) = match topic {
            Topic::Voltage(net) => {
                let point = self.nets.get(&net)?;
                let of = &design.nets[net].name;
                let to = point.reference.map(|r| &design.nets[r].name);
                let title = to.map_or(format!("voltage of {of}"), |to| {
                    format!("voltage of {of} against {to}")
                });
                (title, &point.voltage, "V")
            }
            Topic::Current(i) => {
                let current = &self.elements.get(i)?.current;
                (format!("current of {}", self.element(design, i)), current, "A")
            }
            Topic::Power(i) => {
                let power = &self.elements.get(i)?.power;
                (format!("power of {}", self.element(design, i)), power, "W")
            }
            Topic::Heat(at) => {
                let heat = self.parts.get(&at)?;
                (format!("heat of {}", named(design, at)), heat, "W")
            }
        };
        let mut out = format!("{title}: {}\n", self.answer(design, answer, unit));
        let Ok(answer) = answer else {
            return Some(out);
        };
        match topic {
            Topic::Voltage(net) => self.balance(design, net, &mut out),
            Topic::Current(i) | Topic::Power(i) => self.law(design, i, &mut out),
            Topic::Heat(at) => {
                for (i, e) in self.elements.iter().enumerate() {
                    if e.instance == Some(at) && e.kind != Kind::Source {
                        self.law(design, i, &mut out);
                    }
                }
            }
        }
        match &answer.reached {
            Some([low, high]) => {
                let all: std::collections::BTreeSet<usize> = low.keys().chain(high.keys()).copied().collect();
                for i in all {
                    let v = &self.values[i];
                    let ends = [("least", low), ("greatest", high)]
                        .into_iter()
                        .filter_map(|(name, ends)| {
                            let end = match ends.get(&i)? {
                                End::Low => v.limits.lower()?.to_f64().to_string(),
                                End::High => v.limits.upper()?.to_f64().to_string(),
                                End::Between => "a value between its ends".to_owned(),
                            };
                            Some(format!("{name} at {end}"))
                        });
                    let ends: Vec<String> = ends.collect();
                    let _ = writeln!(out, "  {}: {}", self.given(w, design, i), ends.join(", "));
                }
            }
            None => {
                out.push_str("  the range holds every possible value and may be wider than what is reached\n")
            }
        }
        for (i, c) in self.conditions.iter().enumerate() {
            if c.holds != Some(true) {
                let _ = writeln!(out, "  only true if {}", self.condition(design, i));
            }
        }
        Some(out)
    }

    fn given(&self, w: &World<'_>, design: &Design, i: usize) -> String {
        let v = &self.values[i];
        let element = &self.elements[v.element];
        let of = self.element(design, v.element);
        let from = element
            .loc
            .as_ref()
            .map_or(String::new(), |l| format!(", {}", place(w, l)));
        format!(
            "{of}, {} {}{from}",
            v.name,
            said(&v.nominal, &v.limits, unit(v.name))
        )
    }

    fn balance(&self, design: &Design, net: usize, out: &mut String) {
        for (i, current) in self.nets.get(&net).map_or(&[][..], |p| &p.balance) {
            let _ = writeln!(out, "  {} A from {}", current.to_f64(), self.element(design, *i));
        }
    }

    /// The equation of an element with its nominal values.
    fn law(&self, design: &Design, i: usize, out: &mut String) {
        let element = &self.elements[i];
        let volts = |net: usize| self.nets.get(&net)?.voltage.as_ref().ok().map(|a| a.nominal);
        let [a, b] = element.nets.map(volts);
        let (Some(a), Some(b), Ok(current)) = (a, b, &element.current) else {
            return;
        };
        let (a, b, current) = (a.to_f64(), b.to_f64(), current.nominal.to_f64());
        let of = self.element(design, i);
        let value = |name: &str| {
            let mut values = self.values.iter().filter(|v| v.element == i && v.name == name);
            values.next().map_or(0.0, |v| v.nominal.to_f64())
        };
        let _ = match element.kind {
            Kind::Resistance => {
                writeln!(
                    out,
                    "  {of}: ({a} V - {b} V) / {} Ω = {current} A",
                    value("resistance")
                )
            }
            Kind::Load => writeln!(out, "  {of}: {current} A at {a} V - {b} V"),
            Kind::Source => writeln!(out, "  {of}: {current} A to hold {a} V over {b} V"),
            Kind::Regulator => writeln!(
                out,
                "  {of}: {current} A from {b} V to {a} V, and {} A of its own at {b} V",
                value("quiescent")
            ),
        };
    }
}

fn named(design: &Design, at: usize) -> String {
    match design.instances.get(at).filter(|i| !i.path.is_root()) {
        Some(instance) => instance.path.to_string(),
        None => "the root".to_owned(),
    }
}
fn without(design: &Design, pins: &Pins) -> String {
    if pins.is_empty() {
        return String::new();
    }
    let name = |(at, i): &(usize, u32)| {
        let instance = design.instances.get(*at)?;
        let point = instance.fragment.points.get(*i as usize)?;
        Some(instance.path.join(&point.path).to_string())
    };
    let mut names: Vec<String> = pins.iter().filter_map(name).collect();
    names.sort();
    format!(", not counting {}", names.join(" "))
}

/// `main.zap:12`.
fn place(w: &World<'_>, loc: &Loc) -> String {
    let file = w.program.file(loc.file);
    let before = file.text.get(..loc.span(w.program).start as usize);
    let line = before.map_or(0, |t| t.matches('\n').count()) + 1;
    format!("{}:{line}", file.path.path)
}
