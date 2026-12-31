//! The quality card (`docs/parts/17-model-v2.typ`, "The surface"): what was checked, against what, and with which
//! numbers. It has no overall score, so a failure is never averaged away. Everything here is a pure function
//! of the neutral artifacts and the small input structs below; whoever knows outlines and claims fills them.

use crate::{Status as AgreementStatus, footprint_agreement};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zs_ir::geom::{self, Bounds};
use zs_ir::{
    Body, BodyShape, Footprint, Pad, PadKind, Pin, PinMap, PinType, Pt, Role, Side, Symbol, natural,
};

/// Pitch and row positions of a land pattern against the package drawing.
const PITCH_TOL: f64 = 0.02;
/// Exposed pads are often drawn smaller than the metal, to leave room for traces.
const EXPOSED_TOL: f64 = 0.5;
/// Copper gap between neighbours below which boards cannot be made cheaply.
const MIN_GAP: f64 = 0.1;
/// Courtyard excess of the densest IPC-7351 level.
const COURTYARD_MIN: f64 = 0.1;
/// Ink closer to a mask opening than this may land on the pad.
const SILK_MIN: f64 = 0.1;
const BODY_SIZE_TOL: f64 = 0.3;
const BODY_OFFSET_TOL: f64 = 0.3;
/// Geometry from files is rounded to a micrometre or so; limits are not failed by that.
const EPS: f64 = 1e-3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardStatus {
    Passed,
    Failed,
    /// Something needed for the check is missing; the detail says what.
    NotChecked,
    /// Agrees, but with a value somebody assumed.
    Assumed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub name: String,
    pub value: f64,
    /// What the value was compared with, if anything.
    pub expected: Option<f64>,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CardItem {
    /// Stable id: `pads.package`, `pads.library:KiCad`, `symbol.pins`, …
    pub id: String,
    pub status: CardStatus,
    /// What it was compared with, for people: `package drawing (datasheet p. 24)`.
    pub against: String,
    pub detail: String,
    pub numbers: Vec<Measure>,
    /// The pads, pins or properties a failure or assumption concerns.
    pub elements: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct QualityCard {
    pub items: Vec<CardItem>,
}

impl QualityCard {
    pub fn failures(&self) -> impl Iterator<Item = &CardItem> {
        self.items.iter().filter(|i| i.status == CardStatus::Failed)
    }
    pub fn item(&self, id: &str) -> Option<&CardItem> {
        self.items.iter().find(|i| i.id == id)
    }
}

/// How the terminals of a package are numbered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadOrder {
    CounterClockwise,
    Row,
    /// This terminal is the tab.
    Tab(String),
    /// This terminal is the cathode or the positive end.
    Polarized {
        marked: String,
    },
}

/// Nominal package dimensions in millimetres, from an outline or a drawing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Dimensions {
    /// Where they come from, e.g. `MO-178 AA`.
    pub source: String,
    /// Why they were assumed, when they were (a default outline behind an ambiguous name).
    pub assumed: Option<String>,
    /// Without the exposed pad.
    pub terminals: Option<u32>,
    pub pitch: Option<f64>,
    /// Tip to tip over the leads, across the rows.
    pub lead_span: Option<f64>,
    /// Along x and y in the orientation of the footprint.
    pub body: Option<Pt>,
    pub exposed_pad: Option<Pt>,
    pub order: Option<PadOrder>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TablePin {
    pub number: String,
    pub name: String,
    pub pin_type: Option<PinType>,
}

/// The pin table of a datasheet, or whatever the pins are known from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PinTable {
    pub source: String,
    pub assumed: Option<String>,
    pub pins: Vec<TablePin>,
}

/// The extent of a 3D model in footprint coordinates, seen from above.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BodyExtent {
    pub lo: Pt,
    pub hi: Pt,
    /// Where the model marks pin 1, if that is known.
    pub pin1: Option<Pt>,
}

impl BodyExtent {
    /// The extent of a box body. A model file has to be measured by whoever can read it.
    pub fn of(body: &Body) -> Option<BodyExtent> {
        let (l, w) = match &body.shape {
            BodyShape::Box { length, width, .. } | BodyShape::BoxWithLeads { length, width, .. } => {
                (*length, *width)
            }
            BodyShape::Model { .. } => return None,
        };
        let b = Bounds::of([(-l, -w), (l, -w), (l, w), (-l, w)].map(|(x, y)| {
            let p = Pt::new(x / 2.0 * body.scale[0], y / 2.0 * body.scale[1]);
            let r = geom::rotate(p, body.rotation[2]);
            Pt::new(r.x + body.offset[0], r.y + body.offset[1])
        }));
        Some(BodyExtent {
            lo: b.lo,
            hi: b.hi,
            pin1: None,
        })
    }
}

/// A value the models rest on, and what it rests on itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputFact {
    pub property: String,
    pub value: String,
    /// Independent sources; two mirrors of one library are one.
    pub sources: Vec<String>,
    pub assumed: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CardInput<'a> {
    pub footprint: Option<&'a Footprint>,
    pub symbol: Option<&'a Symbol>,
    pub pin_map: Option<&'a PinMap>,
    pub body: Option<BodyExtent>,
    pub dimensions: Option<&'a Dimensions>,
    pub pin_table: Option<&'a PinTable>,
    /// The same package in other libraries, by library name.
    pub libraries: &'a [(String, Footprint)],
    pub inputs: &'a [InputFact],
}

struct Draft {
    item: CardItem,
    problems: Vec<String>,
}

impl Draft {
    fn new(id: &str, against: impl Into<String>) -> Draft {
        Draft {
            item: CardItem {
                id: id.into(),
                status: CardStatus::Passed,
                against: against.into(),
                detail: String::new(),
                numbers: vec![],
                elements: vec![],
            },
            problems: vec![],
        }
    }
    fn missing(id: &str, against: impl Into<String>, what: &str) -> CardItem {
        let mut d = Draft::new(id, against);
        d.item.status = CardStatus::NotChecked;
        d.item.detail = what.into();
        d.item
    }
    fn number(&mut self, name: &str, value: f64, expected: Option<f64>, unit: &str) {
        let round = |v: f64| (v * 1e4).round() / 1e4;
        self.item.numbers.push(Measure {
            name: name.into(),
            value: round(value),
            expected: expected.map(round),
            unit: unit.into(),
        });
    }
    fn mm(&mut self, name: &str, value: f64, expected: Option<f64>) {
        self.number(name, value, expected, "mm");
    }
    fn fail(&mut self, problem: impl Into<String>) {
        self.problems.push(problem.into());
    }
    fn element(&mut self, e: impl Into<String>) {
        let e = e.into();
        if !self.item.elements.contains(&e) {
            self.item.elements.push(e);
        }
    }
    /// Problems fail the check; without any, `good` is the detail and an assumption stays visible.
    fn done(mut self, good: impl Into<String>, assumed: Option<&String>) -> CardItem {
        if !self.problems.is_empty() {
            self.item.status = CardStatus::Failed;
            self.item.detail = self.problems.join("; ");
        } else {
            self.item.detail = good.into();
        }
        if let Some(why) = assumed {
            if self.item.status == CardStatus::Passed {
                self.item.status = CardStatus::Assumed;
            }
            self.item.detail += &format!(" (assumed: {why})");
        }
        self.item
    }
}

/// All checks, in the order a reader wants them.
pub fn quality_card(input: &CardInput) -> QualityCard {
    let mut items = vec![pads_against_package(input)];
    items.extend(pads_against_libraries(input));
    items.push(pin_1(input));
    items.push(numbering(input));
    items.extend(symbol_against_table(input));
    items.push(symbol_against_footprint(input));
    items.push(body_against_footprint(input));
    items.push(body_pin_1(input));
    items.push(courtyard(input));
    items.push(silkscreen(input));
    items.extend(inputs(input.inputs));
    QualityCard { items }
}

fn natural_sort(v: &mut Vec<String>) {
    v.sort_by(|a, b| natural(a, b));
    v.dedup();
}

/// The copper of each terminal as one rectangle.
fn lands(fp: &Footprint) -> Vec<(String, Bounds)> {
    fp.terminals()
        .into_iter()
        .map(|n| {
            let b = fp
                .copper_pads()
                .filter(|p| p.number == n)
                .fold(Bounds::EMPTY, |b, p| b.union(p.bounds()));
            (n, b)
        })
        .collect()
}

/// The exposed pad: a land around the centre with lands on both sides of it.
fn exposed(lands: &[(String, Bounds)]) -> Option<usize> {
    if lands.len() < 4 {
        return None;
    }
    let all = lands.iter().fold(Bounds::EMPTY, |b, (_, l)| b.union(*l)).center();
    let area = |b: &Bounds| b.width() * b.height();
    let (i, (_, b)) = lands
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| area(&a.1).total_cmp(&area(&b.1)))?;
    let others = lands.iter().enumerate().filter(|(k, _)| *k != i);
    let smaller = others.clone().all(|(_, (_, o))| area(o) * 1.5 < area(b));
    let c = b.center();
    let central = c.dist(all) < 0.25 * b.width().min(b.height());
    (smaller && central).then_some(i)
}

/// The smallest centre distance between lands that share a row or column. Of three leads (SOT-23, SOT-89,
/// DPAK) the middle one is on the other side, so there the step along the row counts.
fn pitch(lands: &[(String, Bounds)]) -> Option<f64> {
    let mut best = f64::INFINITY;
    if let [a, b, c] = lands {
        let centres = [a, b, c].map(|(_, l)| l.center());
        for along in [|p: &Pt| p.y, |p: &Pt| p.x] {
            let mut at = centres.each_ref().map(along);
            at.sort_by(f64::total_cmp);
            let (first, second) = (at[1] - at[0], at[2] - at[1]);
            if first > PITCH_TOL && (first - second).abs() < PITCH_TOL {
                return Some(first);
            }
        }
    }
    for (i, (_, a)) in lands.iter().enumerate() {
        for (_, b) in &lands[i + 1..] {
            let (p, q) = (a.center(), b.center());
            let (dx, dy) = ((p.x - q.x).abs(), (p.y - q.y).abs());
            if dx.min(dy) < PITCH_TOL {
                best = best.min(dx.max(dy));
            }
        }
    }
    best.is_finite().then_some(best)
}

fn pads_against_package(input: &CardInput) -> CardItem {
    const ID: &str = "pads.package";
    let Some(d) = input.dimensions else {
        return Draft::missing(ID, "package dimensions", "no package dimensions known");
    };
    let against = format!("package dimensions ({})", d.source);
    let Some(fp) = input.footprint else {
        return Draft::missing(ID, against, "no footprint");
    };
    let mut c = Draft::new(ID, against);
    let mut lands = lands(fp);
    let ep = exposed(&lands).map(|i| lands.remove(i));
    let mut compared = Vec::new();

    if let Some(n) = d.terminals {
        compared.push("terminals");
        let found = lands.len() as u32 + u32::from(ep.is_some() && d.exposed_pad.is_none());
        c.number("terminals", f64::from(found), Some(f64::from(n)), "");
        if found != n {
            c.fail(format!("{found} terminals, the package has {n}"));
        }
    }
    if let Some(expected) = d.pitch
        && lands.len() > 2
    {
        match pitch(&lands) {
            Some(p) => {
                compared.push("pitch");
                c.mm("pitch", p, Some(expected));
                if (p - expected).abs() > PITCH_TOL {
                    c.fail(format!("pitch {p:.3} mm, the package has {expected:.3} mm"));
                }
            }
            None => c.fail("no two lands in a row to measure the pitch"),
        }
    }
    if let Some(span) = d.lead_span {
        compared.push("lead span");
        let all = lands.iter().fold(Bounds::EMPTY, |b, (_, l)| b.union(*l));
        let outer = all.width().max(all.height());
        // Rows are measured on the axis whose extent fits the span better; a long two-row package is
        // longer than its leads are wide.
        let across = [all.width(), all.height()]
            .into_iter()
            .filter(|w| *w >= span - EPS)
            .min_by(|a, b| (a - span).total_cmp(&(b - span)));
        c.mm(
            "copper extent across the leads",
            across.unwrap_or(outer),
            Some(span),
        );
        if across.is_none() {
            c.fail(format!(
                "copper reaches {outer:.3} mm, the leads span {span:.3} mm"
            ));
        }
    }
    if let Some(e) = d.exposed_pad {
        compared.push("exposed pad");
        match &ep {
            None => c.fail("the package has an exposed pad, the footprint has none"),
            Some((n, b)) => {
                let (w, h) = (b.width(), b.height());
                c.mm("exposed pad x", w, Some(e.x));
                c.mm("exposed pad y", h, Some(e.y));
                let off = (w - e.x).abs().max((h - e.y).abs());
                if off > EXPOSED_TOL {
                    c.element(n);
                    c.fail(format!(
                        "exposed pad {w:.2} × {h:.2} mm, the package has {:.2} × {:.2} mm",
                        e.x, e.y
                    ));
                }
            }
        }
    }
    if compared.is_empty() {
        c.item.status = CardStatus::NotChecked;
        c.item.detail = "the known dimensions say nothing about the pads".into();
        return c.item;
    }
    if let Some((gap, a, b)) = smallest_gap(fp) {
        c.mm("smallest copper gap", gap, Some(MIN_GAP));
        if gap < MIN_GAP - EPS {
            c.element(&a);
            c.element(&b);
            c.fail(format!("pads {a} and {b} are {gap:.3} mm apart"));
        }
    }
    c.done(format!("{} agree", compared.join(", ")), d.assumed.as_ref())
}

/// The smallest distance between copper of different terminals on one side.
fn smallest_gap(fp: &Footprint) -> Option<(f64, String, String)> {
    let pads: Vec<(&Pad, Vec<Pt>)> = fp
        .copper_pads()
        .filter(|p| !p.number.is_empty())
        .map(|p| (p, p.polygon(0.0)))
        .collect();
    let mut best: Option<(f64, String, String)> = None;
    for (i, (p, a)) in pads.iter().enumerate() {
        for (q, b) in &pads[i + 1..] {
            let same_side = [Side::Top, Side::Bottom]
                .iter()
                .any(|s| p.on(Role::Copper, *s) && q.on(Role::Copper, *s));
            if p.number == q.number || !same_side {
                continue;
            }
            let gap = (0..a.len())
                .map(|k| geom::segment_polygon_distance(a[k], a[(k + 1) % a.len()], b))
                .fold(f64::INFINITY, f64::min);
            if best.as_ref().is_none_or(|(g, ..)| gap < *g) {
                best = Some((gap, p.number.clone(), q.number.clone()));
            }
        }
    }
    best
}

fn pads_against_libraries(input: &CardInput) -> Vec<CardItem> {
    if input.libraries.is_empty() {
        return vec![Draft::missing(
            "pads.library",
            "library footprints",
            "no library has this package",
        )];
    }
    input
        .libraries
        .iter()
        .map(|(name, other)| {
            let id = format!("pads.library:{name}");
            let against = format!("{name} {}", other.name);
            let Some(fp) = input.footprint else {
                return Draft::missing(&id, against, "no footprint");
            };
            let mut c = Draft::new(&id, against);
            let r = footprint_agreement(&id, fp, other);
            let a: crate::Agreement = serde_json::from_value(r.data).expect("agreement is in the result");
            c.number("matched pads", a.matched as f64, None, "");
            c.mm("largest offset", a.max_offset, Some(crate::OFFSET_TOL));
            c.mm("largest size difference", a.max_size_delta, None);
            if a.rotation != 0.0 {
                c.number("rotation of the other", a.rotation, Some(0.0), "°");
            }
            for (list, what) in [
                (&a.missing, "missing in the library"),
                (&a.extra, "only in the library"),
                (&a.oversize, "of another size"),
            ] {
                if !list.is_empty() {
                    list.iter().for_each(|n| c.element(n));
                    c.fail(format!("pads {} {what}", list.join(", ")));
                }
            }
            if a.max_offset > crate::OFFSET_TOL {
                for (n, (off, _)) in &a.per_pad {
                    if *off > crate::OFFSET_TOL {
                        c.element(n);
                    }
                }
                c.fail(format!("pads are up to {:.3} mm apart", a.max_offset));
            }
            if r.status == AgreementStatus::Fail && c.problems.is_empty() {
                c.fail(r.detail);
            }
            let turned = if a.rotation == 0.0 {
                String::new()
            } else {
                format!(", after turning it by {}°", a.rotation)
            };
            c.done(format!("{} pads agree{turned}", a.matched), None)
        })
        .collect()
}

fn first_terminal(fp: &Footprint) -> Option<&Pad> {
    fp.copper_pads().find(|p| p.number == "1" || p.number == "A1")
}

fn marked_terminal(d: Option<&Dimensions>) -> Option<&str> {
    match d?.order.as_ref()? {
        PadOrder::Polarized { marked } => Some(marked),
        _ => None,
    }
}

fn pin_1(input: &CardInput) -> CardItem {
    const ID: &str = "pads.pin_1";
    let against = "convention: pin 1 at the top left, cathode on the left";
    let Some(fp) = input.footprint else {
        return Draft::missing(ID, against, "no footprint");
    };
    let mut c = Draft::new(ID, against);
    let assumed = input.dimensions.and_then(|d| d.assumed.as_ref());
    let terminals = fp.terminals();
    if terminals.len() <= 2 {
        let Some(marked) = marked_terminal(input.dimensions) else {
            return Draft::missing(ID, against, "two terminals without a known polarity");
        };
        let Some(p) = fp.copper_pads().find(|p| p.number == marked) else {
            c.element(marked);
            c.fail(format!("no pad {marked} for the marked terminal"));
            return c.done("", assumed);
        };
        c.mm("x of the marked pad", p.at.x, None);
        if p.at.x >= 0.0 {
            c.element(marked);
            c.fail(format!("the marked pad {marked} is on the right"));
        }
        return c.done(format!("marked pad {marked} on the left"), assumed);
    }
    let Some(p) = first_terminal(fp) else {
        c.fail("no pad 1 or A1");
        return c.done("", None);
    };
    c.mm("x", p.at.x, None);
    c.mm("y", p.at.y, None);
    let r = crate::pin1(fp);
    if r.status != AgreementStatus::Pass {
        c.element(&p.number);
        c.fail(r.detail.clone());
    }
    if let Some(mark) = fp.pin1
        && p.at.dist(mark) > p.size.x.max(p.size.y)
    {
        c.element(&p.number);
        c.fail(format!(
            "the pin 1 mark is {:.2} mm from pad {}",
            p.at.dist(mark),
            p.number
        ));
    }
    c.done(r.detail, None)
}

fn numbering(input: &CardInput) -> CardItem {
    const ID: &str = "pads.numbering";
    let order = input.dimensions.and_then(|d| Some((d, d.order.as_ref()?)));
    let Some((d, order)) = order else {
        return Draft::missing(ID, "numbering of the package", "the numbering is not known");
    };
    let against = format!("numbering of the package ({})", d.source);
    let Some(fp) = input.footprint else {
        return Draft::missing(ID, against, "no footprint");
    };
    let mut c = Draft::new(ID, against);
    let mut lands = lands(fp);
    let good = match order {
        PadOrder::CounterClockwise => {
            if d.exposed_pad.is_some()
                && let Some(i) = exposed(&lands)
            {
                lands.remove(i);
            }
            let center = lands.iter().fold(Bounds::EMPTY, |b, (_, l)| b.union(*l)).center();
            let angle = |b: &Bounds| {
                let p = b.center();
                (p.y - center.y).atan2(p.x - center.x).to_degrees()
            };
            let mut turn = 0.0;
            for w in lands.windows(2) {
                let step = (angle(&w[1].1) - angle(&w[0].1)).rem_euclid(360.0);
                turn += step;
                if step <= 0.0 || step >= 180.0 {
                    c.element(&w[1].0);
                    c.fail(format!("{} does not follow {} counter-clockwise", w[1].0, w[0].0));
                }
            }
            c.number("turn from first to last", turn, None, "°");
            if turn >= 360.0 && c.problems.is_empty() {
                c.fail("the numbers go around more than once");
            }
            "counter-clockwise from pin 1".to_owned()
        }
        PadOrder::Row => {
            let centers: Vec<Pt> = lands.iter().map(|(_, b)| b.center()).collect();
            let b = Bounds::of(centers.iter().copied());
            let along = |p: &Pt| if b.width() >= b.height() { p.x } else { -p.y };
            for (i, w) in centers.windows(2).enumerate() {
                if along(&w[1]) <= along(&w[0]) {
                    c.element(&lands[i + 1].0);
                    c.fail(format!("{} is not after {}", lands[i + 1].0, lands[i].0));
                }
            }
            "in one row from pin 1".to_owned()
        }
        PadOrder::Tab(tab) => {
            let area = |b: &Bounds| b.width() * b.height();
            let largest = lands
                .iter()
                .max_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))
                .map(|(n, _)| n.clone());
            if largest.as_ref() != Some(tab) {
                c.element(largest.clone().unwrap_or_default());
                c.fail(format!(
                    "the largest pad is {}, the tab is terminal {tab}",
                    largest.unwrap_or_default()
                ));
            }
            format!("the tab is pad {tab}")
        }
        PadOrder::Polarized { marked } => {
            // The names on the symbol say which pad it takes for the cathode or the positive end.
            let named = input.symbol.and_then(|s| {
                s.pins()
                    .find(|p| matches!(p.name.as_str(), "K" | "C" | "+" | "CATHODE"))
            });
            match (input.symbol, named) {
                (Some(_), Some(p)) if !pads_of(input, p).contains(marked) => {
                    c.element(&p.number);
                    c.fail(format!(
                        "the symbol's {} is on pin {}, the marked terminal is {marked}",
                        p.name, p.number
                    ));
                }
                (Some(_), Some(_)) => {}
                _ => {
                    c.item.status = CardStatus::NotChecked;
                    c.item.detail = "no symbol pin names the cathode or the positive end".into();
                    return c.item;
                }
            }
            format!("the marked terminal is {marked} in symbol and footprint")
        }
    };
    c.done(good, d.assumed.as_ref())
}

/// Names as people read them: `~{RESET}`, `!RESET`, `/RESET` and `nRESET#` differ in notation only as far
/// as the first three go; the letters are the datasheet's.
fn plain_name(name: &str) -> String {
    name.replace("~{", "")
        .chars()
        .filter(|c| c.is_alphanumeric() || "+-".contains(*c))
        .collect::<String>()
        .to_uppercase()
}

/// One spelling for names that differ only in how far they are written out (`G` and `GATE`), so that a
/// symbol does not fail for its library's style. Different names of the same net (`VSS`, `GND`) stay apart.
fn usual_name(name: &str) -> String {
    let plain = plain_name(name);
    let usual = match plain.as_str() {
        "GATE" => "G",
        "SOURCE" => "S",
        "DRAIN" => "D",
        "BASE" => "B",
        "COLLECTOR" => "C",
        "EMITTER" => "E",
        "ANODE" => "A",
        "CATHODE" => "K",
        "INPUT" | "VIN" | "VI" => "IN",
        "OUTPUT" | "VOUT" | "VO" => "OUT",
        "GROUND" => "GND",
        "+VS" | "VS+" | "+V" => "V+",
        "-VS" | "VS-" | "-V" => "V-",
        // An amplifier's symbol names the inputs of each unit by their sign alone.
        "+IN" | "IN+" | "+IN1" | "+IN2" | "+IN3" | "+IN4" | "IN1+" | "IN2+" | "IN3+" | "IN4+" => "+",
        "-IN" | "IN-" | "-IN1" | "-IN2" | "-IN3" | "-IN4" | "IN1-" | "IN2-" | "IN3-" | "IN4-" => "-",
        other => other,
    };
    usual.to_owned()
}
fn same_name(pin: &Pin, table: &str) -> bool {
    let wanted = usual_name(table);
    if usual_name(&pin.name) == wanted || pin.alternates.iter().any(|a| usual_name(&a.name) == wanted) {
        return true;
    }
    // One side lists all functions of the pin (`PA0/ADC0`), the other the first or another one.
    let parts = |s: &str| -> Vec<String> {
        s.split(['/', ',', '('])
            .map(usual_name)
            .filter(|p| !p.is_empty())
            .collect()
    };
    let (a, b) = (parts(&pin.name), parts(table));
    (a.len() > 1 || b.len() > 1) && a.iter().any(|x| b.contains(x))
}

/// Types that mean the same to a rule check, or where one side only says less.
fn same_type(a: PinType, b: PinType) -> bool {
    let class = |t: PinType| match t {
        PinType::TriState => PinType::Output,
        PinType::PowerOut => PinType::Output,
        PinType::Free => PinType::NoConnect,
        t => t,
    };
    a == PinType::Unspecified || b == PinType::Unspecified || class(a) == class(b)
}

fn symbol_against_table(input: &CardInput) -> Vec<CardItem> {
    let ids = ["symbol.pins", "symbol.names", "symbol.types"];
    let Some(t) = input.pin_table.filter(|t| !t.pins.is_empty()) else {
        return ids
            .map(|id| Draft::missing(id, "pin table", "no confirmed pin table"))
            .to_vec();
    };
    let against = format!("pin table ({})", t.source);
    let Some(s) = input.symbol else {
        return ids
            .map(|id| Draft::missing(id, against.clone(), "no symbol"))
            .to_vec();
    };
    let [mut pins, mut names, mut types] = ids.map(|id| Draft::new(id, against.clone()));
    let mut drawn: BTreeMap<&str, &Pin> = BTreeMap::new();
    for p in s.pins() {
        drawn.entry(&p.number).or_insert(p);
    }
    let pick = |other: &dyn Fn(&str) -> bool, from: Vec<String>| {
        let mut v: Vec<String> = from.into_iter().filter(|n| !other(n)).collect();
        natural_sort(&mut v);
        v
    };
    let listed = |n: &str| t.pins.iter().any(|p| p.number == n);
    let missing = pick(
        &|n| drawn.contains_key(n),
        t.pins.iter().map(|p| p.number.clone()).collect(),
    );
    let extra = pick(&listed, s.pin_numbers());
    pins.number("pins", drawn.len() as f64, Some(t.pins.len() as f64), "");
    for (list, what) in [(missing, "missing in the symbol"), (extra, "not in the table")] {
        if !list.is_empty() {
            list.iter().for_each(|n| pins.element(n));
            pins.fail(format!("pins {} {what}", list.join(", ")));
        }
    }

    let (mut compared, mut typed) = (0, 0);
    for row in &t.pins {
        let Some(p) = drawn.get(row.number.as_str()) else {
            continue;
        };
        if !row.name.is_empty() && !matches!(p.name.as_str(), "" | "~") {
            compared += 1;
            if !same_name(p, &row.name) {
                names.element(&row.number);
                names.fail(format!("pin {}: {}, table {}", row.number, p.name, row.name));
            }
        }
        if let Some(want) = row.pin_type.filter(|w| *w != PinType::Unspecified)
            && p.pin_type != PinType::Unspecified
        {
            typed += 1;
            if !same_type(p.pin_type, want) {
                types.element(&row.number);
                types.fail(format!(
                    "pin {} {}: {}, table {}",
                    row.number,
                    row.name,
                    type_name(p.pin_type),
                    type_name(want)
                ));
            }
        }
    }
    names.number("compared", f64::from(compared), None, "");
    types.number("compared", f64::from(typed), None, "");
    let assumed = t.assumed.as_ref();
    let finish = |d: Draft, n: i32, what: &str| {
        if n == 0 {
            let mut item = d.item;
            item.status = CardStatus::NotChecked;
            item.detail = format!("symbol or table states no {what}");
            item
        } else {
            d.done(format!("{n} {what} agree"), assumed)
        }
    };
    let good = format!("{} pins agree", drawn.len());
    vec![
        pins.done(good, assumed),
        finish(names, compared, "names"),
        finish(types, typed, "types"),
    ]
}

fn type_name(t: PinType) -> String {
    serde_json::to_value(t)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_default()
}

fn pads_of(input: &CardInput, pin: &Pin) -> Vec<String> {
    input
        .pin_map
        .and_then(|m| m.entries.iter().find(|e| e.pin == pin.number))
        .map(|e| e.pads.clone())
        .unwrap_or_else(|| vec![pin.number.clone()])
}

fn symbol_against_footprint(input: &CardInput) -> CardItem {
    const ID: &str = "symbol.footprint";
    let (Some(s), Some(fp)) = (input.symbol, input.footprint) else {
        return Draft::missing(ID, "footprint pads", "needs a symbol and a footprint");
    };
    let mut c = Draft::new(ID, format!("footprint {}", fp.name));
    let pads = fp.terminals();
    let mut used = Vec::new();
    let mut open = Vec::new();
    for p in s.pins() {
        let own = pads_of(input, p);
        if own.is_empty() || own.iter().any(|n| !pads.contains(n)) {
            open.push(p.number.clone());
        }
        used.extend(own);
    }
    natural_sort(&mut open);
    let free: Vec<String> = pads.iter().filter(|n| !used.contains(n)).cloned().collect();
    c.number("pins", s.pin_numbers().len() as f64, None, "");
    c.number("pads", pads.len() as f64, None, "");
    for (list, what) in [(open, "pins without a pad"), (free, "pads without a pin")] {
        if !list.is_empty() {
            list.iter().for_each(|n| c.element(n));
            c.fail(format!("{what}: {}", list.join(", ")));
        }
    }
    c.done("every pin has its pad", None)
}

fn body_against_footprint(input: &CardInput) -> CardItem {
    const ID: &str = "body.footprint";
    let Some(body) = input.body else {
        return Draft::missing(ID, "footprint", "no 3D model, or its extent is not known");
    };
    let Some(fp) = input.footprint else {
        return Draft::missing(ID, "footprint", "no footprint");
    };
    let mut c = Draft::new(ID, format!("footprint {}", fp.name));
    let b = Bounds {
        lo: body.lo,
        hi: body.hi,
    };
    c.mm("body x", b.width(), None);
    c.mm("body y", b.height(), None);
    let copper = fp
        .copper_pads()
        .filter(|p| p.kind != PadKind::NpThroughHole)
        .fold(Bounds::EMPTY, |b, p| b.union(p.bounds()));
    if copper.is_empty() {
        return Draft::missing(ID, c.item.against, "the footprint has no pads");
    }
    let through = fp.pads.iter().any(|p| p.kind == PadKind::ThroughHole);
    let offset = b.center().dist(copper.center());
    c.mm("centre offset", offset, (!through).then_some(BODY_OFFSET_TOL));
    // Connectors hang over the board edge on purpose; surface mounted packages sit centred.
    if !through && offset > BODY_OFFSET_TOL {
        c.fail(format!("the body is {offset:.2} mm off the centre of the pads"));
    }
    if copper.lo.x > b.hi.x || copper.hi.x < b.lo.x || copper.lo.y > b.hi.y || copper.hi.y < b.lo.y {
        c.fail("the body does not touch the area of the pads");
    }
    let assumed = match input.dimensions.and_then(|d| Some((d, d.body?))) {
        Some((d, want)) => {
            for (name, have, want) in [
                ("x against the package", b.width(), want.x),
                ("y against the package", b.height(), want.y),
            ] {
                c.mm(name, have, Some(want));
            }
            // A model includes its leads, so it may be larger than the plastic, never smaller.
            let small = (want.x - b.width()).max(want.y - b.height());
            let limit = d.lead_span.unwrap_or(0.0).max(want.x).max(want.y) + BODY_SIZE_TOL;
            if small > BODY_SIZE_TOL {
                c.fail(format!(
                    "the body is {:.2} × {:.2} mm, the package {:.2} × {:.2} mm",
                    b.width(),
                    b.height(),
                    want.x,
                    want.y
                ));
            } else if b.width() > limit || b.height() > limit {
                c.fail(format!(
                    "the body is {:.2} × {:.2} mm, larger than the package with its leads",
                    b.width(),
                    b.height()
                ));
            }
            d.assumed.as_ref()
        }
        None => None,
    };
    c.done("the body sits on its pads", assumed)
}

fn body_pin_1(input: &CardInput) -> CardItem {
    const ID: &str = "body.pin_1";
    let mark = input.body.and_then(|b| Some((b, b.pin1?)));
    let Some((body, mark)) = mark else {
        return Draft::missing(ID, "pad 1", "where the 3D model marks pin 1 is not known");
    };
    let Some(first) = input.footprint.and_then(first_terminal) else {
        return Draft::missing(ID, "pad 1", "the footprint has no pad 1");
    };
    let mut c = Draft::new(ID, format!("pad {}", first.number));
    let center = Bounds {
        lo: body.lo,
        hi: body.hi,
    }
    .center();
    let side = |v: f64| if v.abs() < 0.05 { 0.0 } else { v.signum() };
    let (mx, my) = (side(mark.x - center.x), side(mark.y - center.y));
    let (px, py) = (side(first.at.x), side(first.at.y));
    c.mm("distance", mark.dist(first.at), None);
    if mx * px < 0.0 || my * py < 0.0 {
        c.element(&first.number);
        c.fail("the model marks pin 1 in another corner than the footprint");
    }
    c.done("same corner", None)
}

fn courtyard(input: &CardInput) -> CardItem {
    const ID: &str = "footprint.courtyard";
    let against = format!("pads and body, at least {COURTYARD_MIN} mm");
    let Some(fp) = input.footprint else {
        return Draft::missing(ID, against, "no footprint");
    };
    let areas: Vec<Vec<Pt>> = geom::areas(fp, Role::Courtyard, Side::Top)
        .iter()
        .map(|a| geom::flatten(a, true))
        .collect();
    let mut c = Draft::new(ID, against);
    if areas.is_empty() {
        let drawn = fp.graphics.iter().any(|d| d.layer.role == Role::Courtyard);
        c.fail(if drawn {
            "the courtyard is not a closed outline"
        } else {
            "no courtyard"
        });
        return c.done("", None);
    }
    // Clearance of a shape: its smallest distance to the outline of an area that holds all of it.
    let clearance = |shape: &[Pt]| -> Option<f64> {
        areas
            .iter()
            .filter(|a| shape.iter().all(|p| geom::contains(a, *p)))
            .map(|a| {
                let mut best = f64::INFINITY;
                for i in 0..shape.len() {
                    for k in 0..a.len() {
                        best = best.min(geom::segment_distance(
                            shape[i],
                            shape[(i + 1) % shape.len()],
                            a[k],
                            a[(k + 1) % a.len()],
                        ));
                    }
                }
                best
            })
            .max_by(f64::total_cmp)
    };
    let mut least = f64::INFINITY;
    for p in fp.copper_pads() {
        let name = if p.number.is_empty() { "?" } else { &p.number };
        match clearance(&p.polygon(0.0)) {
            None => {
                c.element(name);
                c.fail(format!("pad {name} reaches out of the courtyard"));
            }
            Some(d) => {
                least = least.min(d);
                if d < COURTYARD_MIN - EPS {
                    c.element(name);
                    c.fail(format!("pad {name} is {d:.3} mm from the courtyard"));
                }
            }
        }
    }
    if least.is_finite() {
        c.mm("least clearance to a pad", least, Some(COURTYARD_MIN));
    }
    if let Some(b) = input.body {
        let corners = [b.lo, Pt::new(b.hi.x, b.lo.y), b.hi, Pt::new(b.lo.x, b.hi.y)];
        match clearance(&corners) {
            Some(d) => c.mm("least clearance to the body", d, None),
            None => c.fail("the body reaches out of the courtyard"),
        }
    }
    c.done("encloses pads and body", None)
}

fn silkscreen(input: &CardInput) -> CardItem {
    const ID: &str = "footprint.silkscreen";
    let against = format!("mask openings, at least {SILK_MIN} mm");
    let Some(fp) = input.footprint else {
        return Draft::missing(ID, against, "no footprint");
    };
    let mut c = Draft::new(ID, against);
    let mut least = f64::INFINITY;
    let mut lines = 0;
    for side in [Side::Top, Side::Bottom] {
        let openings: Vec<(&Pad, Vec<Pt>)> = fp
            .pads
            .iter()
            .filter(|p| p.on(Role::Mask, side) || p.kind == PadKind::NpThroughHole)
            .map(|p| (p, p.polygon(p.mask_margin.unwrap_or(0.0))))
            .collect();
        for d in &fp.graphics {
            if d.layer.role != Role::Silkscreen || d.layer.side != side {
                continue;
            }
            let half = d.graphic.width() / 2.0;
            for (a, b, curve) in geom::edges(&d.graphic, true) {
                lines += 1;
                let ends = [geom::Vertex { at: a, curve }, geom::Vertex::line(b)];
                let mut path = geom::flatten(&ends, false);
                path.push(b);
                for (p, opening) in &openings {
                    let gap = path
                        .windows(2)
                        .map(|w| geom::segment_polygon_distance(w[0], w[1], opening))
                        .fold(f64::INFINITY, f64::min)
                        - half;
                    least = least.min(gap);
                    if gap < SILK_MIN - EPS {
                        let name = if p.number.is_empty() { "?" } else { &p.number };
                        c.element(name);
                    }
                }
            }
        }
    }
    if lines == 0 {
        c.item.status = CardStatus::NotChecked;
        c.item.detail = "no silkscreen lines".into();
        return c.item;
    }
    if least.is_finite() {
        c.mm("least clearance", least.max(0.0), Some(SILK_MIN));
    }
    if !c.item.elements.is_empty() {
        let list = c.item.elements.join(", ");
        c.fail(if least <= EPS {
            format!("ink on the openings of pads {list}")
        } else {
            format!("ink {least:.3} mm from the openings of pads {list}")
        });
    }
    c.done("ink stays off the pads", None)
}

/// What the models rest on. One source is not a failure, but nothing confirmed it either.
fn inputs(facts: &[InputFact]) -> Vec<CardItem> {
    if facts.is_empty() {
        return vec![Draft::missing(
            "inputs",
            "independent sources",
            "the inputs are not known",
        )];
    }
    let assumed: Vec<&InputFact> = facts.iter().filter(|f| f.assumed.is_some()).collect();
    let known = || facts.iter().filter(|f| f.assumed.is_none());
    let single: Vec<&InputFact> = known().filter(|f| f.sources.len() < 2).collect();
    let several: Vec<&InputFact> = known().filter(|f| f.sources.len() >= 2).collect();
    let mut out = Vec::new();
    let mut add =
        |id: &str, status, against: &str, facts: Vec<&InputFact>, line: &dyn Fn(&InputFact) -> String| {
            if facts.is_empty() {
                return;
            }
            let mut c = Draft::new(id, against);
            c.number("values", facts.len() as f64, None, "");
            c.item.status = status;
            c.item.detail = facts.iter().map(|f| line(f)).collect::<Vec<_>>().join("; ");
            c.item.elements = facts.iter().map(|f| f.property.clone()).collect();
            out.push(c.item);
        };
    add("inputs.assumed", CardStatus::Assumed, "nothing", assumed, &|f| {
        let why = f.assumed.as_deref().unwrap_or_default();
        format!("{} {}: {why}", f.property, f.value)
    });
    add(
        "inputs.single_source",
        CardStatus::NotChecked,
        "one source each",
        single,
        &|f| {
            let from = f.sources.first().map_or("no source", String::as_str);
            format!("{} {}: only {from}", f.property, f.value)
        },
    );
    add(
        "inputs.confirmed",
        CardStatus::Passed,
        "two or more independent sources",
        several,
        &|f| format!("{} {}: {}", f.property, f.value, f.sources.join(", ")),
    );
    out
}
