//! Ratings of transistors and diodes. Their sheets are lists of rows with a symbol, a parameter's name, test
//! conditions and values under `Min Typ Max` or `Value`; often a row's name and its values stand on different
//! lines. So the quantity is looked for first and its values around it, whatever table they are in.

use crate::layout::{self, Cell, Row};
use crate::units::unit_text;
use crate::{Extracted, Extraction, Extractor, Hint, PageText};
use regex::Regex;
use std::sync::OnceLock;
use zs_model::{Condition, Unit, Value};

/// The properties [`Discretes`] reads.
pub const PROPERTIES: &[&str] = &[
    "drain_source_voltage.abs_max",
    "gate_source_voltage.abs_max",
    "drain_current.abs_max",
    "on_resistance.guaranteed",
    "collector_emitter_voltage.abs_max",
    "emitter_base_voltage.abs_max",
    "collector_current.abs_max",
    "power_dissipation.abs_max",
    "reverse_voltage.abs_max",
    "standoff_voltage.recommended",
    "forward_current.abs_max",
    "surge_current.abs_max",
    "forward_voltage.guaranteed",
    "forward_voltage.typical",
    "reverse_current.guaranteed",
    "zener_voltage.nominal",
    "zener_voltage.guaranteed",
];

pub struct Discretes;

impl Extractor for Discretes {
    fn name(&self) -> &str {
        "discretes"
    }
    fn version(&self) -> u32 {
        3
    }
    fn extract(&self, doc: &PageText, hint: &Hint) -> Result<Extraction, String> {
        Ok(Extraction {
            values: values(doc, hint),
            ..Extraction::default()
        })
    }
}

macro_rules! rx {
    ($pat:expr) => {{
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| Regex::new($pat).expect("valid regex"))
    }};
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quantity {
    DrainSource,
    GateSource,
    DrainCurrent,
    OnResistance,
    CollectorEmitter,
    EmitterBase,
    CollectorCurrent,
    Power,
    /// Repetitive peak or working peak: what the diode is sold by.
    PeakReverse,
    Reverse,
    /// What a protection diode is worked at.
    Standoff,
    ForwardCurrent,
    /// The average rectified current, what a rectifier is rated by where the sheet has it.
    Average,
    Surge,
    ForwardVoltage,
    ReverseCurrent,
}

use Quantity::*;

impl Quantity {
    fn unit(self) -> Unit {
        match self {
            DrainSource | GateSource | CollectorEmitter | EmitterBase | PeakReverse | Reverse | Standoff
            | ForwardVoltage => Unit::Volt,
            DrainCurrent | CollectorCurrent | ForwardCurrent | Average | Surge | ReverseCurrent => {
                Unit::Ampere
            }
            OnResistance => Unit::Ohm,
            Power => Unit::Watt,
        }
    }
}

/// The quantity a symbol stands for, as written in its own cell.
fn by_symbol(cell: &str) -> Option<Quantity> {
    let s: String = cell
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    Some(match s.as_str() {
        "VDS" | "VDSS" => DrainSource,
        "VGS" | "VGSS" => GateSource,
        "ID" => DrainCurrent,
        "RDSON" => OnResistance,
        "VCEO" => CollectorEmitter,
        "VEBO" => EmitterBase,
        "IC" => CollectorCurrent,
        "PD" | "PC" | "PTOT" | "PT" | "PDTOT" => Power,
        "VRRM" | "VRWM" | "VRM" => PeakReverse,
        "VR" | "VDC" => Reverse,
        "IFAV" | "IO" | "IAV" => Average,
        "IF" => ForwardCurrent,
        "IFSM" => Surge,
        "VF" => ForwardVoltage,
        "IR" | "IRRM" => ReverseCurrent,
        _ => return None,
    })
}

/// The quantity a parameter's name says, for sheets whose symbols are pictures or cut.
fn by_name(text: &str) -> Option<Quantity> {
    let t = text.to_lowercase().replace(['−', '–', '-'], " ");
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let has = |ws: &[&str]| ws.iter().any(|w| t.contains(w));
    // Names that only contain a rated quantity's: a test point, a leakage, a derating.
    if has(&[
        "breakdown",
        "threshold",
        "saturation",
        "leakage",
        "cut off",
        "cutoff",
        "zero gate",
        "on state drain",
        "on voltage",
        "derat",
        "thermal",
        "recovery",
        "charge",
        "transconductance",
        "rms",
        "capacitance",
        "body diode",
        "diode forward",
        "source current",
    ]) {
        return None;
    }
    let peak = has(&["pulse", "peak", "repetitive"]);
    if has(&["average"]) && has(&["forward", "rectified"]) && t.contains("current") {
        return Some(Average);
    }
    Some(if has(&["drain source voltage", "drain to source voltage"]) {
        DrainSource
    } else if has(&["gate source voltage", "gate to source voltage"]) {
        GateSource
    } else if has(&["on resistance", "on state resistance"]) {
        OnResistance
    } else if t.contains("drain current") && !peak {
        DrainCurrent
    } else if has(&["collector emitter voltage"]) {
        CollectorEmitter
    } else if has(&["emitter base voltage"]) {
        EmitterBase
    } else if t.contains("collector current") && !peak {
        CollectorCurrent
    } else if has(&["power dissipation", "device dissipation", "total dissipation"]) {
        Power
    } else if has(&["surge"]) {
        Surge
    } else if has(&["stand off voltage", "standoff voltage", "reverse working voltage"]) {
        Standoff
    } else if has(&["repetitive peak reverse voltage", "peak reverse voltage"]) {
        PeakReverse
    } else if has(&["forward voltage"]) {
        ForwardVoltage
    } else if has(&["reverse current"]) {
        ReverseCurrent
    } else if has(&["reverse voltage", "dc blocking voltage"]) {
        Reverse
    } else if t.contains("forward") && t.contains("current") && !peak {
        ForwardCurrent
    } else {
        return None;
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Min,
    Typ,
    Max,
    /// `Value`, `Rating`: a limit in a table of ratings.
    Plain,
}

/// The value columns of a header row, by their middle.
fn columns(r: &Row) -> Vec<(Role, f32)> {
    let cells = layout::cells(&r.words);
    if cells.len() < 3 {
        return Vec::new();
    }
    let out: Vec<(Role, f32)> = r
        .words
        .iter()
        .filter_map(|w| {
            let t = w.text.to_lowercase();
            let role = match t.trim_matches(|c: char| !c.is_alphanumeric()) {
                "min" | "minimum" => Role::Min,
                "typ" | "typical" | "nom" => Role::Typ,
                "max" | "maximum" => Role::Max,
                "value" | "values" | "rating" | "ratings" | "limit" | "limits" => Role::Plain,
                _ => return None,
            };
            // `Rating | Symbol | Value`: the first heads the names.
            if role == Role::Plain && cells[0].x0 == w.bbox[0] {
                return None;
            }
            Some((role, (w.bbox[0] + w.bbox[2]) / 2.0))
        })
        .collect();
    let named = cells.iter().any(|c| {
        let t = c.text().to_lowercase();
        ["symbol", "unit", "parameter", "characteristic", "rating"]
            .iter()
            .any(|w| t.contains(w))
    });
    if named { out } else { Vec::new() }
}

/// The scale to the base unit, and the unit.
type Scaled = (f64, Unit);

/// Value, whether both signs are meant, the unit written behind it.
type Number = (f64, bool, Option<Scaled>);

/// A value cell: `±20`, `-4.5`, `< 26.5mΩ`, `1.0`.
fn number(text: &str) -> Option<Number> {
    let c = rx!(r"^[<≤]?\s*([±+\-−–]?)\s*(\d+(?:\.\d+)?)\s*([a-zA-ZµμuΩ\x{2126}]{0,5})$")
        .captures(text.trim())?;
    let unit = match &c[3] {
        "" => None,
        u => Some(electrical(u)?),
    };
    let x: f64 = c[2].parse().ok()?;
    let sign = if ["-", "−", "–"].contains(&&c[1]) {
        -1.0
    } else {
        1.0
    };
    Some((sign * x, &c[1] == "±", unit))
}

/// `Vdc`, `mAdc`, `Ohms`, `u A`: the spellings of a unit column.
fn electrical(text: &str) -> Option<(f64, Unit)> {
    let t: String = text.split_whitespace().collect();
    let t = t.strip_suffix("dc").or(t.strip_suffix("DC")).unwrap_or(&t);
    let t = match t {
        "Ohms" | "Ohm" | "ohm" | "OHM" => "Ω",
        "Volts" | "Volt" => "V",
        "Amps" | "Amp" | "Ampere" => "A",
        t => t,
    };
    // U+2126 is the ohm sign, U+03A9 the letter.
    unit_text(&t.replace(['u', 'µ', 'μ'], "µ").replace('\u{2126}', "Ω"))
}

struct Line {
    page: u32,
    row: Row,
    cells: Vec<Cell>,
    text: String,
    quantity: Option<Quantity>,
    /// The row begins where names begin, or has a symbol: it is not the continuation of another.
    named: bool,
    /// With the middle of the cell.
    values: Vec<(Number, f32)>,
    /// The value columns above it.
    columns: Vec<(Role, f32)>,
    header: bool,
    /// The part's own column where each part of the family has one.
    own: Option<f32>,
}

fn lines(doc: &PageText, mpn: &str) -> Vec<Line> {
    let up = mpn.to_uppercase();
    let mut out: Vec<Line> = Vec::new();
    for page in doc.pages.iter().take(8) {
        let mut head: Vec<(Role, f32)> = Vec::new();
        let mut own: Option<f32> = None;
        let mut left = f32::MAX;
        for row in layout::rows(page) {
            let cells = layout::cells(&row.words);
            let text = row.text();
            let cols = columns(&row);
            let header = !cols.is_empty();
            if !cols.is_empty() {
                head = cols;
                own = None;
                left = row.words.first().map_or(f32::MAX, |w| w.bbox[0]);
            }
            // `SS32 | SS33 | SS34 | …` and `2N7000 | 2N7002 | NDS7002A` heads a column for each part.
            let parts: Vec<&crate::Word> = row
                .words
                .iter()
                .filter(|w| rx!(r"^\d?[A-Z]{1,6}-?\d{1,4}[A-Z]{0,3}$").is_match(&w.text))
                .collect();
            if parts.len() >= 3 {
                let fit = parts
                    .iter()
                    .filter(|w| up.starts_with(w.text.as_str()))
                    .max_by_key(|w| w.text.len());
                if let Some(w) = fit {
                    own = Some((w.bbox[0] + w.bbox[2]) / 2.0);
                    left = row.words[0].bbox[0];
                }
            }
            let symbol = cells.iter().find_map(|c| by_symbol(&c.text()));
            let name = cells
                .iter()
                .filter(|c| !c.text().contains('='))
                .find_map(|c| by_name(&c.text()));
            let start = row.words.first().map_or(f32::MAX, |w| w.bbox[0]);
            let first = cells.first().map(Cell::text).unwrap_or_default();
            let condition = first.contains('=') || first.starts_with('(');
            // Right of the unit there is no value: a lead's number in a drawing beside the table.
            // Left of the value columns `V` is the symbol, whose index stands on a line of its own.
            let from = head.iter().map(|(_, x)| *x).fold(f32::MAX, f32::min);
            let unit_at = cells
                .iter()
                .filter(|c| head.is_empty() || c.x1 > from)
                .find(|c| number(&c.text()).is_none() && electrical(&c.text()).is_some())
                .map_or(f32::MAX, |c| c.x0);
            let values = cells
                .iter()
                .filter(|c| c.x0 < unit_at)
                .filter_map(|c| {
                    let (x, both, unit) = number(&c.text())?;
                    Some(((x, both, unit), (c.x0 + c.x1) / 2.0))
                })
                .collect();
            out.push(Line {
                page: page.number,
                // The name wins over the symbol where they differ: `I F` can be a peak.
                quantity: match (symbol, name) {
                    (Some(PeakReverse), Some(Reverse)) => symbol,
                    (Some(s), Some(n)) if s != n && s.unit() == n.unit() => name,
                    // `Average Peak Forward Current; D.C. = 50 %` is no rating for direct current.
                    (Some(Average), _) if text.to_lowercase().contains("peak") => None,
                    (Some(_), _) if excluded(&text) => None,
                    _ => symbol.or(name),
                },
                named: symbol.is_some()
                    || !condition
                        && start < left + 8.0
                        && first.chars().any(char::is_alphabetic)
                        && number(&first).is_none(),
                cells,
                text,
                row,
                values,
                columns: head.clone(),
                header,
                own,
            });
        }
    }
    out
}

/// A symbol of a rated quantity in the row of something else (`I D` pulsed).
fn excluded(text: &str) -> bool {
    let t = text.to_lowercase();
    [
        "pulsed",
        "peak collector",
        "peak drain",
        "breakdown",
        "body diode",
    ]
    .iter()
    .any(|w| t.contains(w))
}

#[derive(Clone, Debug)]
struct Found {
    quantity: Quantity,
    role: Role,
    value: f64,
    both: bool,
    /// Stated for a hot part, not for room temperature.
    hot: bool,
    /// The lines around, for what a sheet says of the conditions in the name's second line.
    around: String,
    /// The text of the row with the value.
    own: String,
    /// The row's text with that of the name and the lines between.
    text: String,
    page: u32,
    bbox: Option<[f32; 4]>,
}

/// The names of parts that a row of values begins with: `BC547 / BC550` of `BC547 / BC550 45`.
fn of_parts<'l>(l: &'l Line, family: &str) -> Vec<&'l str> {
    let words = l
        .row
        .words
        .iter()
        .map(|w| w.text.trim_matches(|c: char| !c.is_ascii_alphanumeric()));
    let digits = |w: &str| {
        w.strip_prefix(family)
            .is_some_and(|r| r.len() >= 2 && r.as_bytes()[..2].iter().all(u8::is_ascii_digit))
    };
    words.filter(|w| !family.is_empty() && digits(w)).collect()
}

fn found(lines: &[Line], mpn: &str) -> Vec<Found> {
    let mut out = Vec::new();
    let up = mpn.to_uppercase();
    // `BC` of `BC547B`, `2N` of `2N3906`: what the parts of one sheet have in common.
    let family = rx!(r"^\d?[A-Z]+").find(&up).map_or("", |m| m.as_str());
    for (i, l) in lines.iter().enumerate() {
        let Some(q) = l.quantity else { continue };
        let near =
            |j: usize| lines[j].page == l.page && (lines[j].row.center() - l.row.center()).abs() < 34.0;
        // The rows the values may stand on: its own, else the unnamed ones around it up to the next name.
        let mut rows: Vec<usize> = vec![i];
        if l.values.is_empty() {
            let after = (i + 1..lines.len())
                .take_while(|&j| near(j) && !lines[j].named)
                .collect::<Vec<_>>();
            let before = (0..i)
                .rev()
                .take_while(|&j| near(j) && !lines[j].named && lines[j].quantity.is_none())
                .collect::<Vec<_>>();
            // A line between two names belongs to the one without values of its own.
            let free = before
                .last()
                .and_then(|&j| j.checked_sub(1))
                .is_none_or(|j| !lines[j].values.is_empty() || !lines[j].named || lines[j].header);
            if free {
                rows.extend(before);
            }
            rows.extend(after);
        } else if matches!(q, OnResistance | ForwardVoltage | ReverseCurrent) {
            // More conditions of the same quantity above and below.
            let above: Vec<usize> = (0..i)
                .rev()
                .take_while(|&j| {
                    near(j) && !lines[j].named && lines[j].quantity.is_none() && !lines[j].values.is_empty()
                })
                .collect();
            let free = above
                .last()
                .and_then(|&j| j.checked_sub(1))
                .is_none_or(|j| !lines[j].values.is_empty() || lines[j].header);
            let same = |j: usize| {
                let of = |k: usize| condition_name(&lines[k].text);
                of(j).is_some() && of(j) == of(i)
            };
            if free {
                rows.extend(above.into_iter().filter(|&j| same(j)));
            }
            rows.extend(
                (i + 1..lines.len())
                    .take_while(|&j| near(j) && !lines[j].named && lines[j].quantity.is_none()),
            );
        }
        // A row for each part of the family under the name: only that of the part counts.
        let has_parts = |j: usize| !lines[j].values.is_empty() && !of_parts(&lines[j], family).is_empty();
        let more = |j: &usize| lines[*j].page == l.page && lines[*j].quantity.is_none() && has_parts(*j);
        let ours = |j: &usize| of_parts(&lines[*j], family).iter().any(|p| up.starts_with(p));
        let below: Vec<usize> = (i + 1..lines.len()).take_while(more).collect();
        if has_parts(i) && !ours(&i) || l.values.is_empty() && !below.is_empty() {
            // The name may stand in the middle of its rows; what lies above is else of the quantity before.
            let mut above = (0..i).rev().take_while(more).take_while(|&j| near(j));
            let found = below.iter().copied().find(&ours).or_else(|| above.find(&ours));
            rows = found.into_iter().collect();
        }
        rows.retain(|&j| j == i || !excluded(&lines[j].text));
        let around = (i.saturating_sub(3)..(i + 4).min(lines.len()))
            .filter(|&j| near(j))
            .map(|j| lines[j].text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let unit_near = || {
            let mut near: Vec<usize> = (i.saturating_sub(4)..(i + 5).min(lines.len()))
                .filter(|&j| lines[j].page == l.page)
                .collect();
            near.sort_by_key(|&j| j.abs_diff(i));
            near.into_iter().find_map(|j| {
                let last = lines[j].cells.last()?;
                electrical(&last.text()).filter(|(_, u)| *u == q.unit())
            })
        };
        for &j in &rows {
            let r = &lines[j];
            if r.values.is_empty() {
                continue;
            }
            let of_row = r
                .cells
                .iter()
                .rev()
                .find_map(|c| electrical(&c.text()))
                .filter(|(_, u)| *u == q.unit());
            let mut values = r.values.clone();
            // One column per part: the value over the part's own.
            if let Some(x) = r.own
                && values.len() > 1
            {
                values.sort_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()));
                values.truncate(1);
            }
            // The conditions may stand on the next line, in brackets under the name.
            let mut text = l.text.clone();
            if j != i {
                text = format!("{text} {}", r.text);
            }
            if let Some(n) = lines.get(j + 1)
                && near(j + 1)
                && n.values.is_empty()
                && n.quantity.is_none()
            {
                text = format!("{text} {}", n.text);
            }
            // The temperature may be set a little higher or lower than the values it belongs to.
            let own = temperature(&r.text);
            let hot = own
                .or_else(|| {
                    [j.checked_sub(1), Some(j + 1)]
                        .into_iter()
                        .flatten()
                        .filter_map(|k| lines.get(k))
                        .filter(|n| n.values.is_empty() && (n.row.center() - r.row.center()).abs() < 9.0)
                        .find_map(|n| temperature(&n.text))
                })
                .is_some_and(|t| t > 50.0);
            for ((x, both, unit), at) in values {
                let Some((scale, u)) = unit.or(of_row).or_else(unit_near) else {
                    continue;
                };
                if u != q.unit() {
                    continue;
                }
                let role = r
                    .columns
                    .iter()
                    .min_by(|a, b| (a.1 - at).abs().total_cmp(&(b.1 - at).abs()))
                    .map_or(Role::Plain, |c| c.0);
                out.push(Found {
                    quantity: q,
                    role: if r.own.is_some() { Role::Plain } else { role },
                    value: x * scale,
                    both,
                    hot,
                    own: r.text.clone(),
                    around: around.clone(),
                    text: text.clone(),
                    page: l.page,
                    bbox: r.row.bbox(),
                });
            }
        }
    }
    out
}

/// The symbol a line of conditions starts with (`V GS = 10 V, …`).
fn condition_name(text: &str) -> Option<String> {
    let t: String = text.split_whitespace().collect();
    let c = rx!(r"([VI][A-Za-z]{1,3})=").captures(&t)?;
    Some(c[1].to_uppercase())
}

/// The condition of a value: on its own row, else in the name's.
fn stated(f: &Found, symbol: &str, unit: Unit) -> Option<f64> {
    condition(&f.own, symbol, unit).or_else(|| condition(&f.text, symbol, unit))
}
/// `T A = 70 °C`, `@T C =100℃`.
fn temperature(text: &str) -> Option<f64> {
    let c = rx!(r"T\s?[a-zA-Z]{0,3}\s*[=≤]\s*\+?(\d{2,3})\s*(?:°\s?C|℃|º\s?C|C\b)").captures(text)?;
    c[1].parse().ok()
}
/// `V GS = -4.5 V` in a text, in base units.
fn condition(text: &str, symbol: &str, unit: Unit) -> Option<f64> {
    let t: String = text.split_whitespace().collect();
    let re = Regex::new(&format!(
        r"(?i){symbol}=([±+\-−–]?)(\d+(?:\.\d+)?)([a-zµμ]*?)(?:dc)?(?:[^a-zµμ]|$)"
    ))
    .ok()?;
    let c = re.captures(&t)?;
    let x: f64 = c[2].parse().ok()?;
    let (scale, u) = electrical(&c[3])?;
    let sign = if ["-", "−", "–"].contains(&&c[1]) {
        -1.0
    } else {
        1.0
    };
    (u == unit).then_some(sign * x * scale)
}

fn values(doc: &PageText, hint: &Hint) -> Vec<Extracted> {
    let mut all = found(&lines(doc, &hint.mpn), &hint.mpn);
    all.retain(|f| !f.hot);
    // `R qJA` for the thermal resistance: the Symbol font's letters are lost, and with them the micro.
    let greek_lost = doc
        .pages
        .iter()
        .any(|p| p.lines.iter().any(|l| rx!(r"\bR\s?qJ[ACL]\b").is_match(&l.text)));
    // Whole amperes are no leakage: the unit lost its prefix.
    all.retain(|f| f.quantity != ReverseCurrent || f.value < 0.05 && !(greek_lost && f.value >= 1e-4));
    let limits = |q: Quantity| {
        all.iter()
            .filter(move |f| f.quantity == q && matches!(f.role, Role::Max | Role::Plain))
    };
    let mut out: Vec<Extracted> = Vec::new();
    let mut push = |property: &str, value: Value, conditions: Vec<Condition>, f: &Found| {
        out.push(Extracted {
            property: property.into(),
            value,
            conditions,
            page: f.page,
            bbox: f.bbox,
            text: f.text.clone(),
            confidence: 0.8,
        });
    };
    let first = |q: Quantity| limits(q).find(|f| f.value != 0.0);
    // The rating at 25 °C is the highest of those by temperature.
    let highest = |q: Quantity| {
        let page = first(q)?.page;
        limits(q)
            .filter(|f| f.page == page)
            .max_by(|a, b| a.value.abs().total_cmp(&b.value.abs()))
    };
    let with = |name: &str, x: f64, unit: Unit| {
        vec![Condition {
            name: name.into(),
            value: Value::qty(x, unit),
        }]
    };
    let transistor = first(DrainSource).is_some() && first(GateSource).is_some();
    let bipolar = first(CollectorEmitter).is_some() && first(CollectorCurrent).is_some();
    let reverse = first(PeakReverse).or_else(|| first(Reverse));
    let diode = !transistor
        && !bipolar
        && reverse.is_some()
        && (first(ForwardCurrent).is_some() || first(Average).is_some() || first(Surge).is_some());
    if transistor {
        if let Some(f) = first(DrainSource) {
            let v = Value::qty(f.value.abs(), Unit::Volt);
            push("drain_source_voltage.abs_max", v, vec![], f);
        }
        if let Some(f) = first(GateSource) {
            let x = f.value.abs();
            let v = Value::Range {
                min: Some(-x),
                max: Some(x),
                unit: Unit::Volt,
            };
            // `+12` alone says one side; a gate that is not symmetric would be read wrong.
            if f.both || f.text.contains('±') {
                push("gate_source_voltage.abs_max", v, vec![], f);
            }
        }
        if let Some(f) = highest(DrainCurrent) {
            let v = Value::qty(f.value.abs(), Unit::Ampere);
            push("drain_current.abs_max", v, vec![], f);
        }
        // The resistance at the highest gate voltage the sheet guarantees it for.
        let on = all
            .iter()
            .filter(|f| f.quantity == OnResistance && f.role == Role::Max)
            .filter_map(|f| Some((stated(f, "VGS", Unit::Volt)?, f)))
            .fold(None::<(f64, &Found)>, |best, x| match best {
                Some(b) if b.0.abs() >= x.0.abs() => Some(b),
                _ => Some(x),
            });
        if let Some((vgs, f)) = on {
            let v = Value::qty(f.value, Unit::Ohm);
            let c = with("gate_source_voltage", vgs, Unit::Volt);
            push("on_resistance.guaranteed", v, c, f);
        }
    }
    if bipolar {
        for (q, p, u) in [
            (CollectorEmitter, "collector_emitter_voltage.abs_max", Unit::Volt),
            (EmitterBase, "emitter_base_voltage.abs_max", Unit::Volt),
            (CollectorCurrent, "collector_current.abs_max", Unit::Ampere),
        ] {
            if let Some(f) = first(q) {
                push(p, Value::qty(f.value.abs(), u), vec![], f);
            }
        }
    }
    if diode && let Some(r) = reverse {
        let v = Value::qty(r.value.abs(), Unit::Volt);
        push("reverse_voltage.abs_max", v, vec![], r);
        let rated = first(Average).or_else(|| first(ForwardCurrent));
        if let Some(f) = rated {
            let v = Value::qty(f.value, Unit::Ampere);
            push("forward_current.abs_max", v, vec![], f);
        }
        if let Some(f) = highest(Surge) {
            let v = Value::qty(f.value, Unit::Ampere);
            push("surge_current.abs_max", v, vec![], f);
        }
        let at = |f: &Found| {
            stated(f, "IF", Unit::Ampere).or_else(|| {
                // `Maximum instantaneous forward voltage at 3.0A`.
                let c = rx!(r"(?i)(?:\bat|@)\s*(\d+(?:\.\d+)?)\s*(m?A)\b").captures(&f.text)?;
                let (scale, _) = electrical(&c[2])?;
                Some(c[1].parse::<f64>().ok()? * scale)
            })
        };
        // The forward voltage at the highest current the diode may carry.
        for (role, p) in [
            (Role::Max, "forward_voltage.guaranteed"),
            (Role::Typ, "forward_voltage.typical"),
        ] {
            let best = all
                .iter()
                .filter(|f| {
                    f.quantity == ForwardVoltage
                        && (f.role == role
                            || role == Role::Max
                                && f.role == Role::Plain
                                && !f.text.to_lowercase().contains("typ"))
                })
                .filter_map(|f| Some((at(f)?, f)))
                .filter(|(i, _)| rated.is_none_or(|r| *i <= 1.01 * r.value))
                .fold(None::<(f64, &Found)>, |best, x| match best {
                    Some(b) if b.0 >= x.0 => Some(b),
                    _ => Some(x),
                });
            if let Some((i, f)) = best {
                let v = Value::qty(f.value, Unit::Volt);
                push(p, v, with("forward_current", i, Unit::Ampere), f);
            }
        }
        // At 25 °C, the least; the hot leakage is another matter.
        let leak = limits(ReverseCurrent)
            .filter_map(|f| {
                let around = f.around.to_lowercase().replace(' ', "");
                let rated = around.contains("blockingvoltage") || around.contains("atrated");
                let v = stated(f, "VR", Unit::Volt).or_else(|| rated.then_some(r.value.abs()))?;
                Some((v, f))
            })
            .fold(None::<(f64, &Found)>, |best, x| match best {
                Some(b) if b.0 > x.0 || b.0 == x.0 && b.1.value <= x.1.value => Some(b),
                _ => Some(x),
            });
        if let Some((v, f)) = leak {
            let x = Value::qty(f.value, Unit::Ampere);
            push(
                "reverse_current.guaranteed",
                x,
                with("reverse_voltage", v, Unit::Volt),
                f,
            );
        }
    }
    // The sheet states it as a limit to work at, under whichever column.
    if !transistor
        && !bipolar
        && let Some(f) = all.iter().find(|f| f.quantity == Standoff && f.value != 0.0)
    {
        let v = Value::qty(f.value.abs(), Unit::Volt);
        push("standoff_voltage.recommended", v, vec![], f);
    }
    let zener = zener(doc, &hint.mpn);
    if (transistor || bipolar || diode || zener.is_some())
        && let Some(f) = first(Power)
    {
        let v = Value::qty(f.value, Unit::Watt);
        push("power_dissipation.abs_max", v, vec![], f);
    }
    out.extend(zener.into_iter().flatten());
    out
}

/// The part's own row in the table of a Zener series: `BZX84C3V3 | 3.1 | 3.3 | 3.5 | 5 | 95`.
fn zener(doc: &PageText, mpn: &str) -> Option<Vec<Extracted>> {
    let is_zener = doc
        .pages
        .iter()
        .take(3)
        .any(|p| p.lines.iter().any(|l| l.text.to_lowercase().contains("zener")));
    if !is_zener {
        return None;
    }
    let up = mpn.to_uppercase();
    for page in &doc.pages {
        for r in layout::rows(page) {
            let Some(at) = r.words.iter().position(|w| {
                let t = w.text.to_uppercase();
                let t = t.trim_matches(|c: char| !c.is_alphanumeric());
                t.len() >= 6
                    && t.bytes().any(|b| b.is_ascii_digit())
                    && (up.starts_with(t) || t.len() >= 8 && up.contains(t))
            }) else {
                continue;
            };
            let xs: Vec<f64> = r.words[at + 1..]
                .iter()
                .filter_map(|w| w.text.parse().ok())
                .collect();
            // Minimum, nominal and maximum of one voltage lie within a tolerance, in order.
            let Some(w) = xs
                .windows(3)
                .find(|w| w[0] < w[1] && w[1] < w[2] && w[2] < 1.35 * w[0] && (1.5..=200.0).contains(&w[1]))
            else {
                continue;
            };
            let one = |property: &str, value: Value| Extracted {
                property: property.into(),
                value,
                conditions: Vec::new(),
                page: page.number,
                bbox: r.bbox(),
                text: r.text(),
                confidence: 0.8,
            };
            return Some(vec![
                one("zener_voltage.nominal", Value::qty(w[1], Unit::Volt)),
                one(
                    "zener_voltage.guaranteed",
                    Value::Range {
                        min: Some(w[0]),
                        max: Some(w[2]),
                        unit: Unit::Volt,
                    },
                ),
            ]);
        }
    }
    None
}
