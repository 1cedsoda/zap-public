//! What a condition of a test reads (`r.v(net).max`, `w.reaches(..)`, `worst_case(..)`), answered from operating points
//! and simulations.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;

use zap_base::diag::Code;
use zap_base::num::{Bound, Limits, math};
use zap_lang::operating::{
    self, Bounded, Device, Dynamic, Modelled, OperatingPoint, Problem, Supply, Vendor, quantity,
};
use zap_lang::query::codes::IMPORT_MISSING;
use zap_lang::query::design::{Design, View};
use zap_lang::query::geometry::{Leaves, force, force_condition};
use zap_lang::query::outside::FileRead;
use zap_lang::query::path::Path;
use zap_lang::query::quantity::Quantity;
use zap_lang::query::substitute;
use zap_lang::query::value::{
    CellRef, Cond, Extreme, KernelCall, Loc, PointRef, Refs, Struct, Sym, Test, Value,
};
use zap_lang::query::world::World;
use zap_solvers::sim::{Analysis, EngineId, Probe, Request, Response, SimErrorKind, key};

use super::circuit::{At, Bench, Corner, Course, Drive, Given, names, text};
use super::{Engine, INVALID, MODEL_PINS, Mark, NO_MODEL, NO_SIMULATOR, Wave, WaveKind};

/// How many numbers a message names.
const NAMED: usize = 3;
/// The points of a frequency response per decade.
const PER_DECADE: u32 = 50;
/// The k of `worst_case`: at most 2^k corners are simulated besides the pass that finds what moves the value.
const SENSITIVE: usize = 5;
/// A change below this part of the value is the solver's, not that of a number.
const STILL: f64 = 1e-6;
/// The most curves of one kind for a net in a run.
const ALIKE: usize = 4;
/// The times at which the range of the samples is taken, besides those that carry the form of the nominal course.
const SPREAD: usize = 400;
/// Voltages less apart than this in volts read the same.
const SAME: f64 = 1e-6;
/// The most points of a [`Wave`].
const SHOWN: usize = 2000;
/// How far a [`Wave`] may be from what was simulated, as a part of its range.
const THINNED: f64 = 5e-4;

/// Why a condition has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub code: Code,
    pub message: String,
    /// What is wrong, where that is not the test.
    pub at: Option<Loc>,
}

fn stopped(code: Code, message: impl Into<String>) -> Stopped {
    Stopped {
        code,
        message: message.into(),
        at: None,
    }
}

fn invalid(message: impl Into<String>) -> Stopped {
    stopped(INVALID, message)
}

type Answer<T> = Result<T, Stopped>;

/// A simulated run: its circuit and what it asks for.
struct Run {
    /// Its place among the runs of the test.
    at: usize,
    call: KernelCall,
    bench: Bench,
    problems: Vec<Problem>,
    course: Course,
    analysis: Analysis,
}

/// What a number alone does to a value of `worst_case`.
struct Move {
    label: String,
    /// The greatest change that one of its ends makes.
    by: f64,
    /// Where it makes the value least and greatest; `None` for its nominal.
    down: Option<At>,
    up: Option<At>,
}

/// The least and greatest values that were found, with their corners.
struct Ends {
    low: (f64, Corner),
    high: (f64, Corner),
}

/// The range of the samples of a net at some times.
struct Spread {
    run: usize,
    net: usize,
    times: Vec<f64>,
    range: Vec<(f64, f64)>,
}

/// The voltage of a net in a run.
enum Voltage {
    Rest(Quantity),
    /// Times and volts.
    Course(Rc<Run>, Vec<(f64, f64)>),
}
/// What a condition compares of the course of a net.
enum Reading {
    Least,
    Greatest,
    /// Its value at the time that this call gives.
    Level(Arc<KernelCall>),
}

/// The side of a limit on which the measured value has to be.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Below,
    Above,
    Inside,
}
/// What reading one condition came across.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// The measured values, for people.
    pub measured: Vec<String>,
    /// What stands behind a value that is not the wanted one.
    pub causes: Vec<String>,
    /// It read a simulation other than through `worst_case`: samples change it.
    pub direct: bool,
    /// It read corners, whose range is one that was reached.
    pub worst: bool,
    /// The typical values that stood in those corners in place of a range: whatever holds there is not proven.
    pub typical: Vec<String>,
    /// Where the answer is seen on the curves.
    pub marks: Vec<Mark>,
}

impl Seen {
    fn say(list: &mut Vec<String>, line: String) {
        if !list.contains(&line) {
            list.push(line);
        }
    }
}

pub struct Measure<'r, 'w> {
    w: &'r World<'w>,
    design: &'r Design,
    engine: Option<&'r Engine>,
    id: Option<EngineId>,
    /// The nets as the test names them.
    names: Vec<String>,
    /// The nets that the assertions name.
    watched: BTreeSet<usize>,
    /// The nets that somebody wants to see besides, as they were named; `None` for one that the design does not have.
    probes: Vec<(String, Option<usize>)>,
    runs: Vec<Rc<Run>>,
    points: Vec<(KernelCall, Rc<OperatingPoint>)>,
    results: BTreeMap<String, Rc<Response>>,
    worst: Vec<(Value, Value, Seen)>,
    /// Where the numbers stand now.
    pub corner: Corner,
    pub seen: Seen,
    pub stopped: Option<Stopped>,
    pub notes: BTreeSet<String>,
    waves: Vec<Wave>,
    /// What the simulated corner is to be shown as.
    showing: Option<WaveKind>,
    /// The runs that the numbers of now were simulated in.
    asked: BTreeSet<usize>,
    /// The nets with a nominal course, with the range of their samples.
    spreads: Vec<Spread>,
    /// How many different circuits the engine was asked for.
    pub simulations: usize,
}

impl<'r, 'w> Measure<'r, 'w> {
    pub fn new<'c>(
        w: &'r World<'w>,
        design: &'r Design,
        engine: Option<&'r Engine>,
        conditions: impl Iterator<Item = &'c Cond>,
        probes: &[String],
    ) -> Measure<'r, 'w> {
        let mut named = Named {
            design,
            nets: BTreeSet::new(),
        };
        for condition in conditions {
            condition.map_refs(&mut named);
        }
        let names = names(design);
        let find = |name: &String| {
            let own = names.iter().position(|n| n == name);
            own.or_else(|| design.nets.iter().position(|n| n.name.to_string() == *name))
        };
        let probes: Vec<_> = probes.iter().map(|name| (name.clone(), find(name))).collect();
        named.nets.extend(probes.iter().filter_map(|(_, net)| *net));
        Measure {
            w,
            design,
            engine,
            id: None,
            names,
            watched: named.nets,
            probes,
            runs: Vec::new(),
            points: Vec::new(),
            results: BTreeMap::new(),
            worst: Vec::new(),
            corner: Corner::new(),
            seen: Seen::default(),
            stopped: None,
            notes: BTreeSet::new(),
            waves: Vec::new(),
            showing: None,
            asked: BTreeSet::new(),
            spreads: Vec::new(),
            simulations: 0,
        }
    }

    /// Drops the results so far: the next sample has other numbers, and a thousand of them fill the memory.
    pub fn forget(&mut self) {
        self.results.clear();
        self.asked.clear();
    }

    /// The numbers of a sample that are farthest from the middle of their range, for people.
    pub fn farthest(&self) -> String {
        let open = self.open();
        let mut far: Vec<(f64, String)> = self
            .corner
            .iter()
            .filter_map(|(label, at)| {
                let (unit, low, _, high) = open.get(label)?;
                let At::Between(share) = at else { return None };
                let value = text(low + (high - low) * share, unit);
                Some(((share - 0.5).abs(), format!("{label} {value}")))
            })
            .collect();
        far.sort_by(|a, b| b.0.total_cmp(&a.0));
        let named: Vec<String> = far.into_iter().take(NAMED).map(|(_, said)| said).collect();
        named.join(", ")
    }

    /// Whether the condition holds, with the numbers in [`Measure::corner`]; `None` where it holds for some values only.
    pub fn holds(&mut self, condition: &Cond) -> Answer<Option<bool>> {
        self.seen = Seen::default();
        self.stopped = None;
        let (w, design) = (self.w, self.design);
        let answered = force_condition(w, condition, self);
        if let Some(stopped) = self.stopped.take() {
            return Err(stopped);
        }
        let answered = answered.map_err(|fault| stopped(fault.code, fault.message))?;
        if answered.later().is_some() {
            return Err(invalid("this asks for something that a test does not know"));
        }
        let held = answered.eval(&View { design, at: 0 });
        // The ends of a range of corners were reached, so a value on the wrong side was too.
        let held = held.or(self.seen.worst.then_some(false));
        if self.corner.is_empty() {
            self.mark_limits(condition);
        }
        if held == Some(true) && !self.seen.typical.is_empty() {
            let of = self.seen.typical.join(", ");
            let why = format!("no worst case is known of what has only a typical value: {of}");
            self.seen.causes = vec![why];
            return Ok(None);
        }
        Ok(held)
    }

    fn force(&mut self, value: &Value) -> Answer<Value> {
        let w = self.w;
        let found = force(w, value, self).map_err(|fault| stopped(fault.code, fault.message));
        match self.stopped.take() {
            Some(stopped) => Err(stopped),
            None => found,
        }
    }

    fn quantity_of(&mut self, call: &KernelCall, name: &str) -> Answer<Quantity> {
        match self.force(argument(call, name)?)? {
            Value::Quantity(q) => Ok((*q).clone()),
            Value::Int(i) => Ok(Quantity::point(i)),
            _ => Err(invalid(format!("the value of `{name}` is not known"))),
        }
    }

    fn bounded(&mut self, value: &Value, name: &str) -> Answer<Bounded> {
        let q = match self.force(value)? {
            Value::Quantity(q) => (*q).clone(),
            Value::Int(i) => Quantity::point(i),
            _ => return Err(invalid(format!("the value of `{name}` is not known"))),
        };
        let limits = q.hull();
        let nominal = q
            .nominal
            .filter(|n| limits.contains(*n))
            .or_else(|| limits.middle());
        match nominal.filter(|_| limits.is_bounded() && !limits.is_empty()) {
            Some(nominal) => Ok(Bounded { limits, nominal }),
            None => Err(invalid(format!("`{name}` has no bounds: a run needs a number"))),
        }
    }

    /// One number, where a range would leave open what is meant.
    fn number(&mut self, call: &KernelCall, name: &str) -> Answer<f64> {
        let q = self.quantity_of(call, name)?;
        q.single()
            .map(|b| b.to_f64())
            .ok_or_else(|| invalid(format!("`{name}` is one value, this is {q}")))
    }

    fn net(&self, call: &KernelCall, name: &str) -> Answer<usize> {
        net_of(self.design, argument(call, name)?)
            .ok_or_else(|| invalid(format!("`{name}` is no net of the design")))
    }

    fn net_name(&self, net: usize) -> String {
        self.names.get(net).cloned().unwrap_or_default()
    }

    // ---- runs -------------------------------------------------------------------------------------------------------------

    fn is(&self, call: &KernelCall, name: &str) -> bool {
        call.def.is_some_and(|def| self.w.is_std(def, "test", name))
    }

    fn drives(&mut self, call: &KernelCall) -> Answer<Vec<Drive>> {
        let supply = argument(call, "supply")?.elements();
        let supply = supply.ok_or_else(|| invalid("`supply` is a list of ramps"))?;
        let mut out = Vec::new();
        for (_, stimulus) in supply {
            let Value::Struct(stimulus) = stimulus.plain() else {
                return Err(invalid("`supply` is a list of ramps"));
            };
            let field = |name: &str| {
                stimulus
                    .field(name)
                    .ok_or_else(|| invalid("`supply` is a list of ramps"))
            };
            let net = net_of(self.design, field("at")?)
                .ok_or_else(|| invalid("a ramp is at no net of the design"))?;
            let [from, to, rise, after] = [field("from")?, field("to")?, field("in")?, field("after")?];
            out.push(Drive {
                net,
                from: self.bounded(from, "from")?,
                to: self.bounded(to, "to")?,
                rise: self.bounded(rise, "in")?,
                after: self.bounded(after, "after")?,
            });
        }
        Ok(out)
    }

    fn point(&mut self, call: &KernelCall) -> Answer<Rc<OperatingPoint>> {
        if let Some((_, found)) = self.points.iter().find(|(c, _)| c == call) {
            return Ok(Rc::clone(found));
        }
        let drives = self.drives(call)?;
        let supplies: Vec<Supply> = drives
            .iter()
            .map(|d| Supply {
                net: d.net,
                voltage: Quantity::from(d.to.limits).with_nominal(Some(d.to.nominal)),
            })
            .collect();
        let point = operating::solve(self.w, self.design, &supplies);
        for (i, condition) in point.conditions.iter().enumerate() {
            let said = point.condition(self.design, i);
            match condition.holds {
                Some(true) => {}
                Some(false) => {
                    return Err(invalid(format!(
                        "the operating point is not the real one: {said}"
                    )));
                }
                None => {
                    self.notes
                        .insert(format!("the operating point is only true if {said}"));
                }
            }
        }
        for problem in &point.problems {
            self.notes.insert(problem.said(self.w, self.design));
        }
        let point = Rc::new(point);
        self.points.push((call.clone(), Rc::clone(&point)));
        Ok(point)
    }

    fn run(&mut self, call: &KernelCall) -> Answer<Rc<Run>> {
        if let Some(found) = self.runs.iter().find(|r| r.call == *call) {
            return Ok(Rc::clone(found));
        }
        let drives = self.drives(call)?;
        let supplied: Vec<usize> = drives.iter().map(|d| d.net).collect();
        let models = operating::dynamic(self.w, self.design, &supplied);
        let mut given = Vec::new();
        for vendor in &models.vendors {
            given.push(self.given(vendor)?);
        }
        let Some(bench) = Bench::new(self.design, &self.names, &models, given, &drives) else {
            return Err(invalid(
                "no net means `Return`, so there is nothing to measure a voltage against",
            ));
        };
        let (course, analysis) = if self.is(call, "ac") {
            let input = self.net(call, "input")?;
            let input = bench.node(input).ok_or_else(|| self.nothing_at(input))?;
            let analysis = Analysis::Ac {
                from_hertz: self.number(call, "from")?,
                to_hertz: self.number(call, "to")?,
                points_per_decade: PER_DECADE,
            };
            (Course::Signal(input), analysis)
        } else {
            let analysis = Analysis::Transient {
                stop: self.number(call, "stop")?,
                max_step: self.number(call, "step")?,
            };
            (Course::Ramps, analysis)
        };
        self.notes.extend(bench.notes.iter().cloned());
        for problem in &models.problems {
            self.notes.insert(problem.said(self.w, self.design));
        }
        self.note_unmodelled(&models, &bench);
        self.note_sources(&models);
        let run = Rc::new(Run {
            at: self.runs.len(),
            call: call.clone(),
            bench,
            problems: models.problems,
            course,
            analysis,
        });
        self.runs.push(Rc::clone(&run));
        Ok(run)
    }

    /// The model of a maker, its pins in the order of its file. A pin that only one side has is an error at the fact.
    fn given(&self, vendor: &Vendor) -> Answer<Given> {
        let path = self
            .design
            .instances
            .get(vendor.instance)
            .map(|i| i.path.to_string());
        let part = path.unwrap_or_default();
        let wrong = |code: Code, message: String| Stopped {
            at: Some(vendor.loc),
            ..stopped(code, message)
        };
        let text = match self.w.read_file(vendor.loc.file, &vendor.file) {
            FileRead::Found { bytes, .. } => String::from_utf8_lossy(bytes.as_slice()).into_owned(),
            FileRead::Missing { path } => {
                let message = format!(
                    "the model of `{part}` is missing: there is no file `{}`",
                    path.path
                );
                return Err(wrong(IMPORT_MISSING, message));
            }
            FileRead::Invalid { message } => return Err(wrong(IMPORT_MISSING, message)),
            FileRead::Unknown => return Err(invalid("files cannot be read here")),
        };
        let Some(has) = subcircuit(&text, &vendor.name) else {
            let message = format!("`{}` has no subcircuit `{}`", vendor.file, vendor.name);
            return Err(wrong(MODEL_PINS, message));
        };
        let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let stated = |pin: &String| vendor.pins.iter().find(|(name, _)| same(name, pin));
        let missing: Vec<String> = has.iter().filter(|p| stated(p).is_none()).cloned().collect();
        let unknown = vendor
            .pins
            .iter()
            .filter(|(p, _)| !has.iter().any(|h| same(h, p)));
        let unknown: Vec<String> = unknown.map(|(p, _)| p.to_string()).collect();
        let name = &vendor.name;
        let [pins, others] = [missing, unknown].map(|pins| pins.join("`, `"));
        let message = match (pins.is_empty(), others.is_empty()) {
            _ if has.is_empty() => format!("the model `{name}` does not fit `{part}`: it has no pins"),
            (true, true) => String::new(),
            (false, true) => {
                format!("the model `{name}` does not fit `{part}`: no net is stated for its pin `{pins}`")
            }
            (true, false) => format!("the model `{name}` does not fit `{part}`: it has no pin `{others}`"),
            (false, false) => format!(
                "the model `{name}` does not fit `{part}`: no net is stated for its pin `{pins}`; it has no pin `{others}`"
            ),
        };
        if !message.is_empty() {
            return Err(wrong(MODEL_PINS, message));
        }
        Ok(Given {
            part,
            name: vendor.name.to_string(),
            pins: has
                .iter()
                .filter_map(|p| stated(p).map(|(_, node)| *node))
                .collect(),
            text,
        })
    }

    /// Says where the models come from: from the maker, from values checked against a datasheet, or from others.
    fn note_sources(&mut self, models: &Dynamic) {
        let path = |at: usize| self.design.instances.get(at).map(|i| i.path.to_string());
        let mut notes = Vec::new();
        for v in &models.vendors {
            notes.push(format!(
                "`{}` has the model `{}` of its maker from {} ({}), licence: {}",
                path(v.instance).unwrap_or_default(),
                v.name,
                v.origin,
                v.file,
                v.licence
            ));
        }
        let parts: BTreeSet<usize> = models.elements.iter().map(|e| e.instance).collect();
        let (mut checked, mut others) = (BTreeSet::new(), BTreeSet::new());
        for at in parts {
            let (Some(part), Some(path)) = (substitute::part_of(self.w, self.design, at), path(at)) else {
                continue;
            };
            let said = format!("`{path}` ({} {})", part.manufacturer, part.mpn);
            match part.source.as_str() {
                "Datasheet" => checked.insert(said),
                _ => others.insert(said),
            };
        }
        let [checked, others] = [checked, others].map(listed);
        notes.extend(checked.map(|all| {
            format!("models of `std::model` with values checked against the datasheet of the part: {all}")
        }));
        notes.extend(others.map(|all| {
            format!("models of `std::model` with values nobody checked against a datasheet: {all}")
        }));
        self.notes.extend(notes);
    }

    /// Why there is no answer about a net that depends on parts without a model.
    fn no_model(&self, net: usize, parts: &[String], problems: &[Problem]) -> Stopped {
        let open = |part: &str| {
            problems.iter().find_map(|p| match p {
                Problem::Open(at, _, name, _) => {
                    let of = self.design.instances.get(*at)?;
                    (of.path.to_string() == part).then_some(*name)
                }
                _ => None,
            })
        };
        let said = parts.iter().map(|part| match open(part) {
            Some(name) => format!("`{part}` (its {} has no bounds)", quantity(name)),
            None => format!("`{part}`"),
        });
        let said: Vec<String> = said.collect();
        let name = self.net_name(net);
        stopped(
            NO_MODEL,
            format!(
                "no model: the voltage of `{name}` depends on {}. What a part does is stated with the facts of \
                 `std::model`",
                said.join(", ")
            ),
        )
    }

    /// Says which parts and pins on the nets of the circuit are not in it.
    fn note_unmodelled(&mut self, models: &Dynamic, bench: &Bench) {
        let modelled = |e: &&Modelled| !matches!(e.device, Device::Source { modelled: false, .. });
        let partly: BTreeSet<usize> = models
            .elements
            .iter()
            .filter(modelled)
            .map(|e| e.instance)
            .collect();
        let (mut parts, mut pins) = (BTreeSet::new(), BTreeSet::new());
        for (at, i) in &models.unmodelled {
            let net = self.design.net(*at, PointRef::Own(*i));
            let Some(instance) = self.design.instances.get(*at) else {
                continue;
            };
            if net.and_then(|n| bench.node(n)).is_none() {
                continue;
            }
            match instance.fragment.points.get(*i as usize) {
                Some(point) if partly.contains(at) => {
                    pins.insert(format!("`{}`", instance.path.join(&point.path)))
                }
                _ => parts.insert(format!("`{}`", instance.path)),
            };
        }
        let parts = listed(parts).map(|all| format!("parts without a model, not simulated: {all}"));
        let pins = listed(pins).map(|all| format!("pins without a model, not simulated: {all}"));
        self.notes.extend(parts.into_iter().chain(pins));
    }
    fn nothing_at(&self, net: usize) -> Stopped {
        let name = self.net_name(net);
        let points = self.design.nets.get(net).map_or(&[][..], |n| &n.points);
        let at = points.iter().filter_map(|(at, _)| self.design.instances.get(*at));
        let parts = at.filter(|i| self.w.is_component(i.fragment.module));
        let parts: BTreeSet<String> = parts.map(|i| format!("`{}`", i.path)).collect();
        let message = match listed(parts) {
            None => {
                format!(
                    "no model: `{name}` has no voltage, as nothing with a model connects it to the circuit"
                )
            }
            Some(on) => format!(
                "no model: `{name}` has no voltage, as nothing with a model connects it to the circuit (on it: {on})"
            ),
        };
        stopped(NO_MODEL, message)
    }

    fn response(&mut self, run: &Run) -> Answer<Rc<Response>> {
        let Some(engine) = self.engine else {
            return Err(no_simulator("this program was started without one"));
        };
        let id = match &self.id {
            Some(id) => id.clone(),
            None => {
                let id = engine.simulator.engine().map_err(|e| no_simulator(&e.detail()))?;
                self.id.insert(id).clone()
            }
        };
        let bench = &run.bench;
        let mut nodes: BTreeSet<usize> = self.watched.iter().filter_map(|n| bench.node(*n)).collect();
        nodes.extend(bench.regulators().flat_map(|r| [r.input, r.output, r.ground]));
        nodes.remove(&bench.ground);
        let probes = nodes.iter().map(|n| Probe::voltage(bench.name(*n))).collect();
        let circuit = bench.circuit(&self.corner, run.course);
        let request = Request::new(circuit, run.analysis.clone(), probes);
        let failed = |e: &zap_solvers::sim::SimError| match e.kind() {
            SimErrorKind::EngineMissing { .. } => no_simulator(&e.detail()),
            _ => {
                let why = format!("{e} {}", e.detail());
                invalid(format!("the simulator gave no result: {why}"))
            }
        };
        let hash = key(&id, &request).map_err(|e| failed(&e))?.to_string();
        if let Some(found) = self.results.get(&hash) {
            return Ok(Rc::clone(found));
        }
        let response = engine
            .simulator
            .simulate(&request, engine.timeout)
            .map_err(|e| failed(&e))?;
        let response = Rc::new(response);
        self.simulations += 1;
        self.results.insert(hash, Rc::clone(&response));
        Ok(response)
    }

    fn need_models(&self, run: &Run, net: usize) -> Answer<()> {
        let lacking = run.bench.lacking(net);
        if lacking.is_empty() {
            return Ok(());
        }
        Err(self.no_model(net, &lacking, &run.problems))
    }

    /// The course of a net against ground as times and volts.
    fn trace(&mut self, run: &Run, net: usize) -> Answer<Vec<(f64, f64)>> {
        let bench = &run.bench;
        self.need_models(run, net)?;
        let node = bench.node(net).ok_or_else(|| self.nothing_at(net))?;
        let response = self.response(run)?;
        self.seen.direct = true;
        self.asked.insert(run.at);
        let times = response.axis.as_ref().map_or(&[][..], |a| &a.values);
        if node == bench.ground {
            return Ok(times.iter().map(|t| (*t, 0.0)).collect());
        }
        let trace = response.trace(&Probe::voltage(bench.name(node)));
        let volts = trace.map_or(&[][..], |t| &t.real);
        let out: Vec<(f64, f64)> = times.iter().copied().zip(volts.iter().copied()).collect();
        if out.is_empty() {
            return Err(invalid("the simulator gave a result without points"));
        }
        Ok(out)
    }

    /// Says what the regulators in the circuit do at a time.
    fn blame(&mut self, run: &Run, time: f64) {
        let Ok(response) = self.response(run) else { return };
        let bench = &run.bench;
        let volts = |node: usize| match node == bench.ground {
            true => Some(0.0),
            false => response
                .value_at(&Probe::voltage(bench.name(node)), time)
                .map(|(v, _)| v),
        };
        for r in bench.regulators() {
            if let (Some(input), Some(output), Some(ground)) =
                (volts(r.input), volts(r.output), volts(r.ground))
                && let Some(why) = r.trouble(bench, &self.corner, input - ground, output - ground)
            {
                Seen::say(&mut self.seen.causes, format!("at {} {why}", text(time, "s")));
            }
        }
    }

    // ---- measurements -------------------------------------------------------------------------------------------------------

    fn answer(&mut self, call: &KernelCall) -> Answer<Option<Value>> {
        for name in ["v", "settled", "reaches", "level", "gain", "phase", "worst_case"] {
            if self.is(call, name) {
                return Ok(Some(match name {
                    "v" => self.voltage(call)?,
                    "settled" => self.settled(call)?,
                    "reaches" => self.reaches(call)?,
                    "level" => self.level(call)?,
                    "worst_case" => self.worst_case(argument(call, "x")?)?,
                    name => self.response_at(call, name)?,
                }));
            }
        }
        Ok(None)
    }

    /// `r.v(net)`: the run and the net.
    fn course(&mut self, call: &KernelCall) -> Answer<(Arc<KernelCall>, usize)> {
        let Value::Kernel(run) = argument(call, "r")?.plain() else {
            return Err(invalid("this is the result of no run"));
        };
        Ok((Arc::clone(run), self.net(call, "at")?))
    }

    fn at_rest(&mut self, run: &KernelCall, net: usize) -> Answer<Quantity> {
        let name = self.net_name(net);
        let point = self.point(run)?;
        let found = point.nets.get(&net).map(|p| &p.voltage);
        match found {
            Some(Ok(answer)) => {
                let parts: BTreeSet<usize> = answer.without.iter().map(|(at, _)| *at).collect();
                let lacking = parts.iter().filter(|at| point.bare.contains(at));
                let lacking: Vec<String> = lacking
                    .filter_map(|at| Some(self.design.instances.get(*at)?.path.to_string()))
                    .collect();
                if !lacking.is_empty() {
                    return Err(self.no_model(net, &lacking, &point.problems));
                }
                let typical = answer.without.iter().find(|pin| point.typical.contains(pin));
                if let Some(part) = typical.and_then(|(at, _)| self.design.instances.get(*at)) {
                    return Err(stopped(
                        NO_MODEL,
                        format!(
                            "no model: the voltage of `{name}` depends on what `{}` takes, and only a typical value of \
                             that is known, no bound",
                            part.path
                        ),
                    ));
                }
                if !answer.without.is_empty() {
                    let pins: Vec<String> = answer
                        .without
                        .iter()
                        .filter_map(|(at, i)| {
                            let instance = self.design.instances.get(*at)?;
                            let point = instance.fragment.points.get(*i as usize)?;
                            Some(format!("`{}`", instance.path.join(&point.path)))
                        })
                        .collect();
                    self.notes.insert(format!(
                        "the voltage of `{name}` does not count the current of {}",
                        pins.join(", ")
                    ));
                }
                Ok(Quantity::from(answer.limits).with_nominal(Some(answer.nominal)))
            }
            Some(Err(operating::Unknown::NoModel)) => Err(self.nothing_at(net)),
            Some(Err(why)) => Err(invalid(format!("the voltage of `{name}` is {}", why.said()))),
            None => Err(invalid(format!("`{name}` is no electrical net"))),
        }
    }

    fn voltage(&mut self, call: &KernelCall) -> Answer<Value> {
        let (run, net) = self.course(call)?;
        let name = self.net_name(net);
        if self.is(&run, "operating_point") {
            let q = self.at_rest(&run, net)?;
            let nominal = q.nominal.map_or(0.0, |n| n.to_f64());
            let volts = format!("{} ({})", text(nominal, "V"), span(&q, "V"));
            let said = format!("`{name}` rests at {volts}");
            Seen::say(&mut self.seen.measured, said);
            return Ok(q.with_nominal(None).into());
        }
        if self.is(&run, "ac") {
            return Err(invalid(
                "`v` is about a course in time; ask `gain` or `phase` of a frequency response",
            ));
        }
        let run = self.run(&run)?;
        let trace = self.trace(&run, net)?;
        let first = trace[0];
        let (low, high) = trace.iter().fold((first, first), |(low, high), p| {
            (
                if p.1 < low.1 - SAME { *p } else { low },
                if p.1 > high.1 + SAME { *p } else { high },
            )
        });
        // The noise of the solver decides when a number is reached, never the number.
        let ends = |f: fn(f64, f64) -> f64, from: f64| trace.iter().map(|p| p.1).fold(from, f);
        let range = Limits::new(ends(f64::min, first.1), ends(f64::max, first.1));
        let said = format!(
            "`{name}` is between {} (at {}) and {} (at {})",
            text(low.1, "V"),
            text(low.0, "s"),
            text(high.1, "V"),
            text(high.0, "s")
        );
        Seen::say(&mut self.seen.measured, said);
        self.keep(&run, net, &trace);
        Ok(Quantity::from(range).into())
    }

    /// Keeps the course of a net at the nominal values, to be shown.
    fn keep(&mut self, run: &Run, net: usize, trace: &[(f64, f64)]) {
        let Analysis::Transient { stop, .. } = run.analysis else {
            return;
        };
        let kind = match self.showing {
            Some(kind) => kind,
            None if self.corner.is_empty() => WaveKind::Nominal,
            None => return,
        };
        let name = self.net_name(net);
        let alike = |w: &&Wave| w.run == run.at && w.net == name && w.kind == kind;
        let known = self.waves.iter().filter(alike).count();
        if known >= if kind == WaveKind::Nominal { 1 } else { ALIKE } {
            return;
        }
        let points = thinned(trace);
        if self.waves.iter().filter(alike).any(|w| w.points == points) {
            return;
        }
        if kind == WaveKind::Nominal {
            let even = (0..=SPREAD).map(|i| stop * i as f64 / SPREAD as f64);
            let mut times: Vec<f64> = even.chain(points.iter().map(|p| p.0)).collect();
            times.sort_by(f64::total_cmp);
            times.dedup();
            self.spreads.push(Spread {
                run: run.at,
                net,
                times,
                range: Vec::new(),
            });
        }
        let drawn = self.design.nets.get(net);
        self.waves.push(Wave {
            kind,
            run: run.at,
            net: name,
            drawn: drawn.map_or_else(String::new, |n| n.name.to_string()),
            stop,
            points,
        });
    }

    /// Takes the courses of a sample into the range of all; with `is_against` it is shown by itself too.
    pub fn take_sample(&mut self, is_against: bool) {
        let mut spreads = std::mem::take(&mut self.spreads);
        self.showing = is_against.then_some(WaveKind::Sample);
        let asked = std::mem::take(&mut self.asked);
        for spread in spreads.iter_mut().filter(|s| asked.contains(&s.run)) {
            let Some(run) = self.runs.get(spread.run).cloned() else {
                continue;
            };
            let Ok(trace) = self.trace(&run, spread.net) else {
                continue;
            };
            if is_against {
                self.keep(&run, spread.net, &trace);
            }
            spread.range.resize(spread.times.len(), (f64::MAX, f64::MIN));
            for (time, (low, high)) in spread.times.iter().zip(&mut spread.range) {
                let volts = value_at(&trace, *time);
                (*low, *high) = (low.min(volts), high.max(volts));
            }
        }
        self.showing = None;
        self.spreads = spreads;
    }

    /// The curves to show, those of the samples last.
    pub fn into_waves(mut self) -> Vec<Wave> {
        for spread in self.spreads.iter().filter(|s| !s.range.is_empty()) {
            let name = self.net_name(spread.net);
            let nominal = |w: &&Wave| w.run == spread.run && w.net == name && w.kind == WaveKind::Nominal;
            let Some(nominal) = self.waves.iter().find(nominal).cloned() else {
                continue;
            };
            let times = || spread.times.iter().copied();
            let low: Vec<_> = times().zip(spread.range.iter().map(|r| r.0)).collect();
            let high: Vec<_> = times().zip(spread.range.iter().map(|r| r.1)).collect();
            for (kind, points) in [(WaveKind::SamplesLow, low), (WaveKind::SamplesHigh, high)] {
                self.waves.push(Wave {
                    kind,
                    points: thinned(&points),
                    ..nominal.clone()
                });
            }
        }
        self.waves
    }

    /// Keeps the courses of the probed nets in every run in time, and says of which there is none and why. To be asked
    /// after the conditions, which make the runs.
    pub fn probe(&mut self) -> Vec<String> {
        let in_time = |r: &&Rc<Run>| matches!(r.analysis, Analysis::Transient { .. });
        let runs: Vec<Rc<Run>> = self.runs.iter().filter(in_time).cloned().collect();
        let mut without = Vec::new();
        for (name, net) in self.probes.clone() {
            let Some(net) = net else {
                without.push(format!("`{name}` is no net of what is tested"));
                continue;
            };
            if runs.is_empty() {
                without.push(format!(
                    "`{name}` has no curve: nothing is simulated over time here"
                ));
            }
            for run in &runs {
                match self.trace(run, net) {
                    Ok(trace) => self.keep(run, net, &trace),
                    Err(stopped) => Seen::say(&mut without, stopped.message),
                }
            }
        }
        without
    }

    /// Marks the course of a net where a condition is about it.
    fn mark(
        &mut self,
        run: &Run,
        net: &str,
        times: (f64, f64),
        limits: (Option<f64>, Option<f64>),
        corners: bool,
    ) {
        let mark = Mark {
            run: run.at,
            net: net.to_owned(),
            from: times.0,
            until: times.1,
            low: limits.0,
            high: limits.1,
            corners,
        };
        if self.corner.is_empty() && !self.seen.marks.contains(&mark) {
            self.seen.marks.push(mark);
        }
    }

    /// Marks the limits that a condition compares a measured voltage with. One that is negated or an alternative says
    /// nothing about the curve alone.
    fn mark_limits(&mut self, condition: &Cond) {
        match condition {
            Cond::And(a, b) => {
                self.mark_limits(a);
                self.mark_limits(b);
            }
            Cond::Test(Test::Le | Test::Lt, a, b) => {
                self.mark_limit(a, b, Wanted::Below);
                self.mark_limit(b, a, Wanted::Above);
            }
            Cond::Test(Test::In | Test::Eq, a, b) => {
                self.mark_limit(a, b, Wanted::Inside);
            }
            _ => {}
        }
    }

    fn mark_limit(&mut self, measured: &Sym, limit: &Arc<Sym>, wanted: Wanted) -> Option<()> {
        let (reading, course, corners) = self.reading(measured)?;
        let mut asked = Vec::new();
        calls_of(limit, &mut asked);
        if !asked.is_empty() {
            return None;
        }
        let (of, net) = self.course(&course).ok()?;
        let run = Rc::clone(self.runs.iter().find(|r| r.call == *of)?);
        let Analysis::Transient { stop, .. } = run.analysis else {
            return None;
        };
        // Reading the limit is no measurement.
        let seen = self.seen.clone();
        let limit = self.force(&Value::Sym(Arc::clone(limit)));
        let times = match &reading {
            Reading::Level(call) => self.number(call, "at").map(|at| (at, at)),
            _ => Ok((0.0, stop)),
        };
        self.seen = seen;
        let hull = match limit.ok()? {
            Value::Quantity(q) => q.hull(),
            Value::Int(i) => Quantity::point(i).hull(),
            _ => return None,
        };
        let (low, high) = (hull.lower().map(|b| b.to_f64()), hull.upper().map(|b| b.to_f64()));
        let (low, high) = match wanted {
            Wanted::Below => (None, low),
            Wanted::Above => (high, None),
            Wanted::Inside => (low, high),
        };
        // The least value above a limit keeps the course above it, but the greatest does not.
        let (low, high) = match reading {
            Reading::Least => (low, None),
            Reading::Greatest => (None, high),
            Reading::Level(_) => (low, high),
        };
        if low.is_some() || high.is_some() {
            let name = self.net_name(net);
            self.mark(&run, &name, times.ok()?, (low, high), corners);
        }
        Some(())
    }

    /// What a measured value reads: how, of which `r.v(net)`, and whether over the corners.
    fn reading(&self, sym: &Sym) -> Option<(Reading, Arc<KernelCall>, bool)> {
        let of_call = |call: &Arc<KernelCall>| match argument(call, "w").ok()?.plain() {
            Value::Kernel(of) if self.is(call, "level") => {
                Some((Reading::Level(Arc::clone(call)), Arc::clone(of), false))
            }
            _ => None,
        };
        match sym {
            Sym::Kernel(call) if self.is(call, "worst_case") => {
                let (reading, of, _) = match argument(call, "x").ok()?.plain() {
                    Value::Kernel(call) => of_call(call)?,
                    Value::Sym(sym) => self.reading(sym)?,
                    _ => return None,
                };
                Some((reading, of, true))
            }
            Sym::Kernel(call) => of_call(call),
            Sym::Extreme(end, of) => {
                let reading = match end {
                    Extreme::Min => Reading::Least,
                    Extreme::Max => Reading::Greatest,
                    _ => return None,
                };
                match &**of {
                    Sym::Kernel(call) if self.is(call, "v") => Some((reading, Arc::clone(call), false)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
    /// The voltage that `w` stands for, with the name of its net.
    fn waveform(&mut self, call: &KernelCall) -> Answer<(String, Voltage)> {
        let of = match argument(call, "w")?.plain() {
            Value::Kernel(of) if self.is(of, "v") => Arc::clone(of),
            _ => return Err(invalid("this is the course of no net: write `r.v(net)`")),
        };
        let (run, net) = self.course(&of)?;
        if self.is(&run, "operating_point") {
            let rest = self.at_rest(&run, net)?;
            return Ok((self.net_name(net), Voltage::Rest(rest)));
        }
        if self.is(&run, "ac") {
            return Err(invalid("a frequency response has no course in time"));
        }
        let run = self.run(&run)?;
        let trace = self.trace(&run, net)?;
        let name = self.net_name(net);
        self.keep(&run, net, &trace);
        Ok((name, Voltage::Course(run, trace)))
    }

    /// A time inside the run.
    fn time(&mut self, call: &KernelCall, name: &str, trace: &[(f64, f64)]) -> Answer<f64> {
        let time = self.number(call, name)?;
        let end = trace.last().map_or(time, |p| p.0);
        // An engine may end a rounding error early.
        if time < 0.0 || time > end * (1.0 + 1e-9) {
            return Err(invalid(format!(
                "`{name}` is {}, and the run ends at {}",
                text(time, "s"),
                text(end, "s")
            )));
        }
        Ok(time.min(end))
    }

    fn settled(&mut self, call: &KernelCall) -> Answer<Value> {
        let within = self.number(call, "within")?;
        let (name, Voltage::Course(run, trace)) = self.waveform(call)? else {
            return Ok(Value::Bool(true));
        };
        let by = self.time(call, "by", &trace)?;
        let end = trace.last().map_or(0.0, |p| p.1);
        let around = (within * end).abs();
        let band = (end - around, end + around);
        let from = inside_from(&trace, band);
        let until = trace.last().map_or(by, |p| p.0);
        self.mark(&run, &name, (by, until), (Some(band.0), Some(band.1)), false);
        let said = format!(
            "`{name}` ends at {} and stays within {} of it from {} on",
            text(end, "V"),
            text(within * 100.0, "%"),
            text(from.unwrap_or(by), "s"),
        );
        Seen::say(&mut self.seen.measured, said);
        let good = from.is_some_and(|t| t <= by);
        if !good {
            self.blame(&run, by);
        }
        Ok(Value::Bool(good))
    }

    fn reaches(&mut self, call: &KernelCall) -> Answer<Value> {
        let to = self.quantity_of(call, "to")?;
        let (name, voltage) = self.waveform(call)?;
        let (run, trace) = match voltage {
            Voltage::Course(run, trace) => (run, trace),
            Voltage::Rest(rest) => {
                let said = format!("`{name}` rests at {}", span(&rest, "V"));
                Seen::say(&mut self.seen.measured, said);
                return Ok(Value::Bool(to.contains(&rest)));
            }
        };
        let by = self.time(call, "by", &trace)?;
        let hull = to.hull();
        let band = (
            hull.lower().map_or(f64::NEG_INFINITY, |b| b.to_f64()),
            hull.upper().map_or(f64::INFINITY, |b| b.to_f64()),
        );
        let limits = (hull.lower().map(|b| b.to_f64()), hull.upper().map(|b| b.to_f64()));
        let until = trace.last().map_or(by, |p| p.0);
        self.mark(&run, &name, (by, until), limits, false);
        let wanted = span(&to, "V");
        let then = value_at(&trace, by);
        let from = inside_from(&trace, band);
        let good = from.is_some_and(|t| t <= by);
        let said = match from {
            Some(from) => format!(
                "`{name}` is {} at {} and stays inside {wanted} from {} on",
                text(then, "V"),
                text(by, "s"),
                text(from, "s")
            ),
            None => {
                let last = trace.last().copied().unwrap_or_default();
                format!(
                    "`{name}` is {} at {} and still outside {wanted} when the run ends at {}, with {}",
                    text(then, "V"),
                    text(by, "s"),
                    text(last.0, "s"),
                    text(last.1, "V")
                )
            }
        };
        Seen::say(&mut self.seen.measured, said);
        if !good {
            self.blame(&run, by);
        }
        Ok(Value::Bool(good))
    }

    fn level(&mut self, call: &KernelCall) -> Answer<Value> {
        let (name, voltage) = self.waveform(call)?;
        let (run, trace) = match voltage {
            Voltage::Course(run, trace) => (run, trace),
            Voltage::Rest(rest) => {
                let said = format!("`{name}` rests at {}", span(&rest, "V"));
                Seen::say(&mut self.seen.measured, said);
                return Ok(rest.into());
            }
        };
        let time = self.time(call, "at", &trace)?;
        let volts = value_at(&trace, time);
        let said = format!("`{name}` is {} at {}", text(volts, "V"), text(time, "s"));
        Seen::say(&mut self.seen.measured, said);
        self.blame(&run, time);
        Ok(Quantity::point(volts).into())
    }

    /// `gain` and `phase`.
    fn response_at(&mut self, call: &KernelCall, name: &str) -> Answer<Value> {
        let (run, net) = self.course(call)?;
        if !self.is(&run, "ac") {
            return Err(invalid(format!(
                "`{name}` is about a frequency response: `ac(..)`"
            )));
        }
        let hertz = self.number(call, "frequency")?;
        let run = self.run(&run)?;
        let bench = &run.bench;
        self.need_models(&run, net)?;
        let node = bench.node(net).ok_or_else(|| self.nothing_at(net))?;
        let response = self.response(&run)?;
        self.seen.direct = true;
        let found = match node == bench.ground {
            true => Some((0.0, 0.0)),
            false => response.value_at(&Probe::voltage(bench.name(node)), hertz),
        };
        let Some((real, imaginary)) = found else {
            return Err(invalid(format!(
                "{} is outside the frequencies of the run",
                text(hertz, "Hz")
            )));
        };
        let gain = math::hypot(real, imaginary);
        let phase = math::atan2(imaginary, real).to_degrees();
        let of = self.net_name(net);
        let said = format!(
            "`{of}` has a gain of {} and a phase of {} at {}",
            text(gain, ""),
            text(phase, "°"),
            text(hertz, "Hz")
        );
        Seen::say(&mut self.seen.measured, said);
        Ok(Quantity::point(if name == "gain" { gain } else { phase }).into())
    }

    // ---- corners ------------------------------------------------------------------------------------------------------------------

    /// The range of `x` over the corners. Each number alone is moved to its ends, which tells how much it moves `x` and
    /// where to. The [`SENSITIVE`] that move it most then stand at their ends in every combination. With more numbers
    /// than that, all but the first are one: they stand together where each makes `x` greatest, or least. An extreme
    /// inside the ranges is not found, so this is no proof.
    fn worst_case(&mut self, x: &Value) -> Answer<Value> {
        let known = self.worst.iter().find(|(of, ..)| of == x);
        let (value, seen) = match known {
            Some((_, value, seen)) => (value.clone(), seen.clone()),
            None => {
                let outer = std::mem::take(&mut self.corner);
                let seen = std::mem::take(&mut self.seen);
                let found = self.corners(x);
                self.corner = outer;
                self.seen = seen;
                let (range, seen) = found?;
                let value = Value::from(Quantity::from(range));
                self.worst.push((x.clone(), value.clone(), seen.clone()));
                (value, seen)
            }
        };
        self.seen.worst = true;
        for line in seen.measured {
            Seen::say(&mut self.seen.measured, line);
        }
        for line in seen.causes {
            Seen::say(&mut self.seen.causes, line);
        }
        for value in seen.typical {
            Seen::say(&mut self.seen.typical, value);
        }
        Ok(value)
    }

    fn corners(&mut self, x: &Value) -> Answer<(Limits, Seen)> {
        let base = self.ends(x)?;
        let nominal = self.seen.measured.join(", ");
        let mut knobs: BTreeMap<String, &'static str> = BTreeMap::new();
        let mut typical = Vec::new();
        if self.seen.direct {
            let mut asked = Vec::new();
            calls(x, &mut asked);
            for run in self.runs.iter().filter(|r| asked.contains(&r.call)) {
                let open = run.bench.knobs.iter().filter(|k| k.is_open());
                knobs.extend(open.map(|k| (k.label.clone(), k.unit)));
                for value in &run.bench.typical {
                    Seen::say(&mut typical, value.clone());
                }
            }
        }
        let mut ends = Ends {
            low: (base.0, Corner::new()),
            high: (base.1, Corner::new()),
        };
        let still = STILL * base.0.abs().max(base.1.abs());
        let mut moves = Vec::new();
        for label in knobs.keys() {
            let low = self.corner_of(x, Corner::from([(label.clone(), At::Low)]), &mut ends)?;
            let high = self.corner_of(x, Corner::from([(label.clone(), At::High)]), &mut ends)?;
            let changes = [low.0 - base.0, high.0 - base.0, low.1 - base.1, high.1 - base.1];
            let by = changes.into_iter().map(f64::abs).fold(0.0, f64::max);
            if by > still {
                let most = |low: f64, base: f64, high: f64| match low.max(high) {
                    end if end <= base => None,
                    _ if low > high => Some(At::Low),
                    _ => Some(At::High),
                };
                moves.push(Move {
                    label: label.clone(),
                    by,
                    down: most(-low.0, -base.0, -high.0),
                    up: most(low.1, base.1, high.1),
                });
            }
        }
        moves.sort_by(|a, b| b.by.total_cmp(&a.by));
        let alone = if moves.len() > SENSITIVE {
            SENSITIVE - 1
        } else {
            moves.len()
        };
        let (alone, rest) = moves.split_at(alone);
        let k = alone.len() + usize::from(!rest.is_empty());
        let count = 1usize << k;
        for pick in 0..count {
            let is_high = |bit: usize| pick >> bit & 1 == 1;
            let end = |bit| if is_high(bit) { At::High } else { At::Low };
            let own = alone.iter().enumerate().map(|(i, m)| (m.label.clone(), end(i)));
            let up = is_high(alone.len());
            let others = rest
                .iter()
                .filter_map(|m| Some((m.label.clone(), if up { m.up } else { m.down }?)));
            self.corner_of(x, own.chain(others).collect(), &mut ends)?;
        }
        let range = (ends.low.0, ends.high.0);
        self.seen.causes.clear();
        let (is_low, is_high) = match x.plain() {
            Value::Sym(sym) => match &**sym {
                Sym::Extreme(end, _) => (*end != Extreme::Max, *end != Extreme::Min),
                _ => (true, true),
            },
            _ => (true, true),
        };
        let shown = [
            (is_high, WaveKind::Highest, ends.high.1),
            (is_low, WaveKind::Lowest, ends.low.1),
        ];
        for (_, kind, corner) in shown.into_iter().filter(|(is, _, at)| *is && !at.is_empty()) {
            self.corner = corner;
            self.showing = Some(kind);
            let again = self.ends(x);
            self.showing = None;
            again?;
        }
        let most: Vec<String> = moves.iter().take(NAMED).map(|m| m.label.clone()).collect();
        let unit = if is_voltage(x) { "V" } else { "" };
        let (low, high) = (text(range.0, unit), text(range.1, unit));
        let mut said = match (k, rest.len()) {
            (0, _) => format!("over all tolerances the value is {low} to {high}"),
            (_, 0) => {
                format!("over the {count} corners of its tolerances (k = {k}) the value is {low} to {high}")
            }
            (_, rest) => format!(
                "over {count} corners of its tolerances (k = {k}, the {rest} numbers of least influence move as one) \
                 the value is {low} to {high}"
            ),
        };
        if !nominal.is_empty() {
            said = format!("{nominal}; {said}");
        }
        let found = self.seen.causes.iter();
        let mut causes: Vec<String> = found.map(|why| format!("in the worst corner {why}")).collect();
        if !most.is_empty() {
            causes.push(format!("it is moved most by: {}", most.join(", ")));
        }
        let seen = Seen {
            measured: vec![said],
            causes,
            typical,
            ..Seen::default()
        };
        Ok((Limits::new(range.0, range.1), seen))
    }

    /// The value of `x` with the numbers at `corner`, kept in `ends` if it is beyond them.
    fn corner_of(&mut self, x: &Value, corner: Corner, ends: &mut Ends) -> Answer<(f64, f64)> {
        self.corner = corner;
        let there = self.ends(x)?;
        if there.0 < ends.low.0 {
            ends.low = (there.0, self.corner.clone());
        }
        if there.1 > ends.high.0 {
            ends.high = (there.1, self.corner.clone());
        }
        Ok(there)
    }

    fn ends(&mut self, x: &Value) -> Answer<(f64, f64)> {
        let q = match self.force(x)? {
            Value::Quantity(q) => (*q).clone(),
            Value::Int(i) => Quantity::point(i),
            _ => return Err(invalid("`worst_case` is about a number")),
        };
        let hull = q.hull();
        match (hull.lower(), hull.upper()) {
            (Some(low), Some(high)) => Ok((low.to_f64(), high.to_f64())),
            _ => Err(invalid("`worst_case` is about a number with bounds")),
        }
    }

    /// The numbers with a range in the circuits built so far.
    pub fn open(&self) -> BTreeMap<String, (&'static str, f64, f64, f64)> {
        let knobs = self.runs.iter().flat_map(|r| &r.bench.knobs);
        knobs
            .filter(|k| k.is_open())
            .map(|k| (k.label.clone(), (k.unit, k.low, k.nominal, k.high)))
            .collect()
    }
}

impl Leaves for Measure<'_, '_> {
    fn call(&mut self, call: &KernelCall) -> Option<Value> {
        match self.answer(call) {
            Ok(found) => found,
            Err(stopped) => {
                self.stopped.get_or_insert(stopped);
                Some(Value::Error)
            }
        }
    }

    fn quantity(&mut self, sym: &Sym) -> Option<Quantity> {
        let view = View {
            design: self.design,
            at: 0,
        };
        (sym.later().is_none() && !sym.has_query()).then(|| sym.eval(&view))
    }
}

/// `None` for nothing.
fn listed(all: BTreeSet<String>) -> Option<String> {
    let all: Vec<String> = all.into_iter().collect();
    (!all.is_empty()).then(|| all.join(", "))
}

fn no_simulator(why: &str) -> Stopped {
    let message = format!("this test needs a simulator and there is none: {why}");
    stopped(NO_SIMULATOR, message)
}

/// The pins of a subcircuit in SPICE text, in their order; `None` if the text does not define it.
fn subcircuit(text: &str, name: &str) -> Option<Vec<String>> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.starts_with('*'));
    let is_head = |line: &&str| {
        let mut words = line.split_whitespace();
        words.next().is_some_and(|w| w.eq_ignore_ascii_case(".subckt"))
            && words.next().is_some_and(|w| w.eq_ignore_ascii_case(name))
    };
    let mut head = lines.find(is_head)?.to_owned();
    for more in lines.map_while(|l| l.strip_prefix('+')) {
        head.push(' ');
        head.push_str(more);
    }
    let pins = head.split_whitespace().skip(2);
    let pins = pins.take_while(|w| !w.contains(['=', ';', '$']) && !w.eq_ignore_ascii_case("params:"));
    Some(pins.map(str::to_owned).collect())
}

fn argument<'c>(call: &'c KernelCall, name: &str) -> Answer<&'c Value> {
    let found = call.args.iter().find(|(n, _)| &**n == name);
    found
        .map(|(_, v)| v)
        .ok_or_else(|| invalid(format!("`{}` has no argument `{name}`", call.name)))
}

/// The net of a connection point as the root names it.
fn net_of(design: &Design, value: &Value) -> Option<usize> {
    match value.plain() {
        Value::Point(point) => design.net(0, *point),
        Value::Object(path) => net_at(design, path),
        _ => None,
    }
}

fn net_at(design: &Design, path: &Path) -> Option<usize> {
    design.instances.iter().enumerate().find_map(|(at, instance)| {
        let below = path.below(&instance.path)?;
        let i = instance.fragment.points.iter().position(|p| p.path == below)?;
        design.net(at, PointRef::Own(u32::try_from(i).ok()?))
    })
}

/// Whether a value is a measured voltage as it is; a calculated one may have any unit.
fn is_voltage(value: &Value) -> bool {
    match value.plain() {
        Value::Kernel(call) => &*call.name == "level",
        Value::Sym(sym) => match &**sym {
            Sym::Extreme(_, of) => matches!(&**of, Sym::Kernel(call) if &*call.name == "v"),
            Sym::Kernel(call) => &*call.name == "level",
            _ => false,
        },
        _ => false,
    }
}
/// The runs of the simulator that a value reads.
fn calls(value: &Value, out: &mut Vec<KernelCall>) {
    match value.plain() {
        Value::Kernel(call) => {
            if matches!(&*call.name, "transient" | "ac") {
                out.push((**call).clone());
            }
            call.args.iter().for_each(|(_, v)| calls(v, out));
        }
        Value::Sym(s) => calls_of(s, out),
        _ => {}
    }
}

fn calls_of(sym: &Sym, out: &mut Vec<KernelCall>) {
    match sym {
        Sym::Kernel(call) => calls(&Value::Kernel(Arc::clone(call)), out),
        Sym::Op(_, a, b) => {
            calls_of(a, out);
            calls_of(b, out);
        }
        Sym::Neg(a)
        | Sym::Pow(a, _)
        | Sym::Function(_, a)
        | Sym::AtLeast(a)
        | Sym::AtMost(a)
        | Sym::Extreme(_, a) => calls_of(a, out),
        Sym::Tolerance { nominal, plus, minus } => {
            [nominal, &plus.0, &minus.0]
                .into_iter()
                .for_each(|s| calls_of(s, out));
        }
        Sym::If(_, a, b) => {
            calls_of(a, out);
            calls_of(b, out);
        }
        Sym::Const(_) | Sym::Cell(..) | Sym::Len(_) | Sym::Later(_) => {}
    }
}

/// From when on a course stays inside a band; `None` if it is outside at the end.
fn inside_from(trace: &[(f64, f64)], (low, high): (f64, f64)) -> Option<f64> {
    let outside = trace.iter().rposition(|(_, v)| *v < low || *v > high);
    match outside {
        None => trace.first().map(|p| p.0),
        Some(i) => trace.get(i + 1).map(|p| p.0),
    }
}

/// The points of a course that carry its form: straight lines between them stay within [`THINNED`] of its range.
fn thinned(trace: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let volts = || trace.iter().map(|p| p.1);
    let range = volts().fold(f64::MIN, f64::max) - volts().fold(f64::MAX, f64::min);
    let mut within = (range * THINNED).max(SAME);
    loop {
        let kept = bends(trace, within);
        if kept.len() <= SHOWN {
            return kept;
        }
        within *= 2.0;
    }
}

/// The ends of a course and, between two points that stay, the point farthest from their line if it is farther than
/// `within` (Douglas and Peucker, with the distance in volts).
fn bends(trace: &[(f64, f64)], within: f64) -> Vec<(f64, f64)> {
    let Some(last) = trace.len().checked_sub(1) else {
        return Vec::new();
    };
    let mut kept = BTreeSet::from([0, last]);
    let mut open = vec![(0, last)];
    while let Some((from, to)) = open.pop() {
        let ends = [trace[from], trace[to]];
        let mut farthest = (within, None);
        for (i, (time, volts)) in trace.iter().enumerate().take(to).skip(from + 1) {
            let away = (volts - value_at(&ends, *time)).abs();
            if away > farthest.0 {
                farthest = (away, Some(i));
            }
        }
        if let Some(i) = farthest.1 {
            kept.insert(i);
            open.extend([(from, i), (i, to)]);
        }
    }
    kept.into_iter().map(|i| trace[i]).collect()
}

fn value_at(trace: &[(f64, f64)], time: f64) -> f64 {
    let after = trace.partition_point(|p| p.0 < time);
    match (after.checked_sub(1).and_then(|i| trace.get(i)), trace.get(after)) {
        (Some(a), Some(b)) if b.0 > a.0 => a.1 + (b.1 - a.1) * (time - a.0) / (b.0 - a.0),
        (_, Some(p)) | (Some(p), None) => p.1,
        (None, None) => 0.0,
    }
}

/// `3.2 V to 3.4 V`.
pub fn span(q: &Quantity, unit: &str) -> String {
    let hull = q.hull();
    let said = |b: Bound| text(b.to_f64(), unit);
    match (hull.lower(), hull.upper()) {
        (Some(a), Some(b)) if a == b => said(a),
        (Some(a), Some(b)) => format!("{} to {}", said(a), said(b)),
        (Some(a), None) => format!("at least {}", said(a)),
        (None, Some(b)) => format!("at most {}", said(b)),
        (None, None) => "any value".to_owned(),
    }
}

/// Collects the nets that a condition names.
struct Named<'d> {
    design: &'d Design,
    nets: BTreeSet<usize>,
}

impl Refs for Named<'_> {
    fn instance(&mut self, child: u32) -> Value {
        Value::Instance(child)
    }
    fn point(&mut self, point: PointRef) -> Value {
        self.nets.extend(self.design.net(0, point));
        Value::Point(point)
    }
    fn cell(&mut self, cell: CellRef, known: Option<&Arc<Quantity>>) -> Sym {
        Sym::Cell(cell, known.cloned())
    }
    fn object(&mut self, path: &Path) -> Value {
        self.nets.extend(net_at(self.design, path));
        Value::Object(path.clone())
    }
    fn fact(&mut self, path: &Path, fact: &Arc<Struct>) -> Value {
        Value::Fact(path.clone(), Arc::clone(fact))
    }
}
