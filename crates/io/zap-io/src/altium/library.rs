//! Altium's libraries: symbols (`.SchLib`) and footprints (`.PcbLib`), written in KiCad's words so that one reader makes
//! modules of both, as [`crate::easyeda`] does. The streams are those that AltiumSharp (MIT) reads.

use std::collections::BTreeMap;
use std::io::Read as _;

use zap_base::num::{Angle, Nm};

use crate::altium::connect::library_symbol;
use crate::altium::error::AltiumError;
use crate::altium::lift::footprint;
use crate::altium::ole::Compound;
use crate::altium::pcb::library::{Library, storage_name};
use crate::altium::pcb::on_circle;
use crate::altium::record::{Reader, Record, Units};
use crate::altium::sch::{At, Component, Sheet};
use crate::kicad::sexpr::Sexpr;
use crate::kicad::symbol::{LibPin, PinType};
use crate::kicad::units::{kicad_deg, kicad_mm};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The text of a `.kicad_sym` file.
    Symbol,
    /// The text of a `.kicad_mod` file.
    Footprint,
    /// A STEP file, compressed: [`unpacked`] reads it.
    Model,
}

/// A definition of the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Converted {
    pub kind: Kind,
    /// Its name, which a file can have too.
    pub name: String,
    pub data: Vec<u8>,
    /// What did not carry over, a sentence each.
    pub left_out: Vec<String>,
}

/// The definitions of a library. `models` is the folder that the footprints name for their models.
pub fn read(bytes: &[u8], models: &str) -> Result<Vec<Converted>, AltiumError> {
    let file = Compound::open(bytes)?;
    if file.stream(&["Library", "Data"]).is_some() {
        return Ok(footprints(&Library::parse(bytes)?, models));
    }
    symbols(&file)
}

/// The STEP file of a [`Kind::Model`].
pub fn unpacked(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(data)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    match out.trim_ascii_start().starts_with(b"ISO-10303-21") {
        true => Ok(out),
        false => Err("the 3D model is no STEP file".to_owned()),
    }
}

/// A name that is one of a file too.
fn file_name(name: &str) -> String {
    name.trim().replace(['/', '\\', ':'], "_")
}

/// Names that a file system takes for one get a number.
#[derive(Default)]
struct Names(BTreeMap<String, usize>);

impl Names {
    fn fresh(&mut self, name: &str) -> String {
        let name = file_name(name);
        let count = self.0.entry(name.to_lowercase()).or_default();
        *count += 1;
        match *count {
            1 => name,
            n => format!("{name}__{n}"),
        }
    }
}

fn footprints(library: &Library, folder: &str) -> Vec<Converted> {
    let mut out = Vec::new();
    let mut names = Names::default();
    let mut paths = Vec::new();
    for model in &library.models {
        let own = model.name.rsplit(['/', '\\']).next().unwrap_or(&model.name);
        let (stem, end) = own.rsplit_once('.').unwrap_or((own, "step"));
        let is_step = ["step", "stp"].iter().any(|e| end.eq_ignore_ascii_case(e));
        paths.push((is_step && !model.data.is_empty()).then(|| {
            let name = names.fresh(stem);
            let path = format!("{folder}/{name}.step");
            out.push(Converted {
                kind: Kind::Model,
                name,
                data: model.data.clone(),
                left_out: Vec::new(),
            });
            path
        }));
    }
    let mut names = Names::default();
    for of in &library.footprints {
        let name = names.fresh(&of.name);
        let (text, losses) = footprint(of, &name, &|n| paths.get(n).cloned().flatten());
        out.push(Converted {
            kind: Kind::Footprint,
            name,
            data: text.into_bytes(),
            left_out: losses.into_iter().map(|l| l.message).collect(),
        });
    }
    out
}

fn symbols(file: &Compound) -> Result<Vec<Converted>, AltiumError> {
    let wrong = || AltiumError::format("a library of symbols or footprints".to_owned());
    let head = file.stream(&["FileHeader"]).ok_or_else(wrong)?;
    let mut reader = Reader::new("FileHeader", &head);
    let about = Record::parse(reader.block()?.0);
    if !about.text("HEADER").contains("Schematic Library") {
        return Err(wrong());
    }
    let mut listed = Vec::new();
    if reader.is_done() {
        listed.extend((0..).map_while(|n| about.get(&format!("LIBREF{n}")).map(str::to_owned)));
    } else {
        for _ in 0..reader.u32()? {
            listed.push(reader.block()?.short_text());
        }
    }
    let keys = file.stream(&["SectionKeys"]).unwrap_or_default();
    let keys = Reader::new("SectionKeys", &keys).records(0)?;
    let key = |name: &str| {
        let keys = keys.first()?;
        let mut known = (0..).map_while(|n| Some((n, keys.get(&format!("LIBREF{n}"))?)));
        let (n, _) = known.find(|(_, known)| *known == name)?;
        keys.get(&format!("SECTIONKEY{n}")).map(str::to_owned)
    };
    let mut names = Names::default();
    let mut out = Vec::new();
    for listed in listed.iter().filter(|n| !n.is_empty()) {
        let storage = key(listed).unwrap_or_else(|| storage_name(listed));
        let Some(data) = file.stream(&[&storage, "Data"]) else {
            continue;
        };
        let parts = file.stream(&[&storage, "PinFrac"]).unwrap_or_default();
        let records = records(&data, &fractions(&parts))?;
        if let Some(component) = Sheet::of_library(&records).components.first() {
            let name = names.fresh(listed);
            let (text, left_out) = symbol(&name, component, &records);
            out.push(Converted {
                kind: Kind::Symbol,
                name,
                data: text.into_bytes(),
                left_out,
            });
        }
    }
    Ok(out)
}

/// What the places of a pin have beyond whole steps of the grid, by its place among the pins: x, y and length.
type Fractions = BTreeMap<usize, [i64; 3]>;

/// A damaged stream has none: the pins stand on the grid then.
fn fractions(bytes: &[u8]) -> Fractions {
    let mut out = Fractions::new();
    let mut reader = Reader::new("PinFrac", bytes);
    if bytes.is_empty() || reader.block().is_err() {
        return out;
    }
    while let Ok(block) = reader.block() {
        // 0xD0, the number of the pin as a text, then how long the compressed numbers are.
        let name = block.after(1);
        let pin = name.short_text().parse();
        let rest = name.after(1 + usize::from(name.u8(0).unwrap_or(0)));
        let mut numbers = Vec::new();
        let read = flate2::read::ZlibDecoder::new(rest.after(4).0)
            .take(12)
            .read_to_end(&mut numbers);
        let numbers = crate::altium::record::Block(&numbers);
        let numbers = [0, 4, 8].map(|at| numbers.units(at).map_or(0, |u| u.0));
        if let (Ok(pin), Ok(_)) = (pin, read) {
            out.insert(pin, numbers);
        }
    }
    out
}

/// The records of a component, with its pins, which are bytes, as text like all others.
fn records(data: &[u8], fractions: &Fractions) -> Result<Vec<Record>, AltiumError> {
    let mut out = Vec::new();
    let mut pins = 0;
    let mut reader = Reader::new("Data", data);
    while !reader.is_done() {
        let (flags, block) = reader.flagged()?;
        if flags != 1 {
            out.push(Record::parse(block.0));
            continue;
        }
        out.push(pin(block.0, fractions.get(&pins).copied().unwrap_or_default())?);
        pins += 1;
    }
    Ok(out)
}

fn pin(bytes: &[u8], [x, y, length]: [i64; 3]) -> Result<Record, AltiumError> {
    let mut r = Reader::new("Data", bytes);
    let kind = r.u32()?;
    r.u8()?;
    let part = r.i16()?;
    let mode = r.u8()?;
    let [inner, outer, _, _] = [r.u8()?, r.u8()?, r.u8()?, r.u8()?];
    let description = r.short_text()?;
    r.u8()?;
    let (electrical, look) = (r.u8()?, r.u8()?);
    let (long, at_x, at_y) = (r.i16()?, r.i16()?, r.i16()?);
    r.take(4)?;
    let (name, number) = (r.short_text()?, r.short_text()?);
    let fields = [
        ("RECORD", kind.to_string()),
        ("OWNERPARTID", part.to_string()),
        ("OWNERPARTDISPLAYMODE", mode.to_string()),
        ("SYMBOL_INNEREDGE", inner.to_string()),
        ("SYMBOL_OUTEREDGE", outer.to_string()),
        ("DESCRIPTION", description),
        ("ELECTRICAL", electrical.to_string()),
        ("PINCONGLOMERATE", look.to_string()),
        ("PINLENGTH", long.to_string()),
        ("PINLENGTH_FRAC", length.to_string()),
        ("LOCATION.X", at_x.to_string()),
        ("LOCATION.X_FRAC", x.to_string()),
        ("LOCATION.Y", at_y.to_string()),
        ("LOCATION.Y_FRAC", y.to_string()),
        ("NAME", name),
        ("DESIGNATOR", number),
    ];
    Ok(Record::of(fields))
}

fn mm(units: i64) -> Sexpr {
    Sexpr::atom(kicad_mm(Units(units).nm()))
}

fn point(head: &str, at: At) -> Sexpr {
    Sexpr::list(head, vec![mm(at.x), mm(at.y)])
}

/// What KiCad's libraries call a parameter that Altium's name otherwise.
fn property_name(name: &str) -> &str {
    let is = |known: &[&str]| known.iter().any(|k| name.eq_ignore_ascii_case(k));
    if is(&["Manufacturer 1", "Mfr", "Mfr."]) {
        "Manufacturer"
    } else if is(&[
        "Manufacturer Part Number 1",
        "Manufacturer Part Number",
        "Mfr Part Number",
        "Part Number",
        "PartNumber",
    ]) {
        "MPN"
    } else {
        name
    }
}

fn symbol(name: &str, component: &Component, records: &[Record]) -> (String, Vec<String>) {
    let own = library_symbol(name, component);
    let stated = |value: &str| {
        let value = match value.strip_prefix('=') {
            Some(of) => component.parameter(of).unwrap_or(""),
            None => value,
        };
        Some(value.trim())
            .filter(|v| !matches!(*v, "" | "*") && !v.starts_with('='))
            .map(str::to_owned)
    };
    let value = component.parameter("Comment").and_then(stated);
    let mut properties = vec![
        ("Reference".to_owned(), own.reference.clone()),
        ("Value".to_owned(), value.unwrap_or_else(|| name.to_owned())),
        ("Footprint".to_owned(), file_name(&own.footprint)),
        ("Description".to_owned(), own.description.clone()),
    ];
    for (key, value) in &component.parameters {
        let key = property_name(key);
        let is_known = properties.iter().any(|(k, _)| k.eq_ignore_ascii_case(key));
        if let Some(value) = stated(value).filter(|_| !is_known && !key.eq_ignore_ascii_case("Comment")) {
            properties.push((key.to_owned(), value));
        }
    }
    let mut node = vec![Sexpr::string(name)];
    let property = |(key, value)| Sexpr::list("property", vec![Sexpr::string(key), Sexpr::string(value)]);
    node.extend(properties.into_iter().map(property));

    let mut units: BTreeMap<u32, Vec<Sexpr>> = BTreeMap::new();
    let mut left_out = Vec::new();
    let mut lost = 0;
    for r in records {
        let shown = r.int("OWNERPARTDISPLAYMODE") == component.mode;
        let unit = u32::try_from(r.int("OWNERPARTID")).unwrap_or(0);
        match drawing(r) {
            Drawing::None => {}
            _ if !shown => {}
            Drawing::Unknown => lost += 1,
            Drawing::Some(node) => units.entry(unit).or_default().push(node),
        }
    }
    if lost > 0 {
        left_out.push(format!(
            "{lost} pictures or segments of the symbol `{name}` are left out"
        ));
    }
    let modes = component.pins.iter().any(|p| p.mode != component.mode);
    if modes {
        left_out.push(format!(
            "the symbol `{name}` has other drawings to choose from; they are left out"
        ));
    }
    for pin in &own.pins {
        units.entry(pin.unit).or_default().push(pin_node(pin));
    }
    for (unit, items) in units {
        let mut of = vec![Sexpr::string(format!("{name}_{unit}_1"))];
        of.extend(items);
        node.push(Sexpr::list("symbol", of));
    }
    let library = Sexpr::list("kicad_symbol_lib", vec![Sexpr::list("symbol", node)]);
    (library.write(), left_out)
}

fn pin_node(pin: &LibPin) -> Sexpr {
    let kind = match pin.kind {
        PinType::Input => "input",
        PinType::Output => "output",
        PinType::Bidirectional => "bidirectional",
        PinType::TriState => "tri_state",
        PinType::Passive => "passive",
        PinType::PowerIn => "power_in",
        PinType::OpenCollector => "open_collector",
        PinType::OpenEmitter => "open_emitter",
        _ => "unspecified",
    };
    let length = |v: Nm| Sexpr::atom(kicad_mm(v));
    let mut out = vec![
        Sexpr::atom(kind),
        Sexpr::atom(pin.shape.clone()),
        Sexpr::list(
            "at",
            vec![
                length(pin.at.0),
                length(pin.at.1),
                Sexpr::atom(kicad_deg(pin.angle)),
            ],
        ),
        Sexpr::list("length", vec![length(pin.length)]),
    ];
    if pin.hidden {
        out.push(Sexpr::list("hide", vec![Sexpr::atom("yes")]));
    }
    out.push(Sexpr::list("name", vec![Sexpr::string(pin.name.clone())]));
    out.push(Sexpr::list("number", vec![Sexpr::string(pin.number.clone())]));
    Sexpr::list("pin", out)
}

enum Drawing {
    /// The record draws nothing.
    None,
    Unknown,
    Some(Sexpr),
}

/// The widths of Altium's lines by their number: the smallest is the default of the sheet.
const WIDTHS: [i64; 4] = [0, 100_000, 300_000, 500_000];
/// Into how many lines an arc is cut that KiCad has no word for.
const CUTS: i64 = 48;
const FULL_TURN: i64 = 360_000_000;

/// A line, area or text of a symbol.
fn drawing(r: &Record) -> Drawing {
    let at = |x: &str, y: &str| At {
        x: r.grid(x).0,
        y: r.grid(y).0,
    };
    let from = at("LOCATION.X", "LOCATION.Y");
    let line: Vec<At> = (1..=r.int("LOCATIONCOUNT").clamp(0, 10_000))
        .map(|n| at(&format!("X{n}"), &format!("Y{n}")))
        .collect();
    let is_solid = r.is_set("ISSOLID");
    let ink = r.int("AREACOLOR") == r.int("COLOR");
    let style = |is_area: bool| {
        let width = usize::try_from(r.int("LINEWIDTH"))
            .ok()
            .and_then(|n| WIDTHS.get(n));
        let fill = match (is_area && is_solid, ink) {
            (true, true) => "outline",
            (true, false) => "background",
            (false, _) => "none",
        };
        [
            Sexpr::list(
                "stroke",
                vec![Sexpr::list("width", vec![mm(width.copied().unwrap_or(0))])],
            ),
            Sexpr::list("fill", vec![Sexpr::list("type", vec![Sexpr::atom(fill)])]),
        ]
    };
    let shape = |head: &str, mut of: Vec<Sexpr>, is_area: bool| {
        of.extend(style(is_area));
        Drawing::Some(Sexpr::list(head, of))
    };
    let polyline = |points: &[At], is_area: bool| {
        let points = points.iter().map(|p| point("xy", *p)).collect();
        shape("polyline", vec![Sexpr::list("pts", points)], is_area)
    };
    match r.int("RECORD") {
        4 => {
            let text = r.text("TEXT").trim();
            if text.is_empty() || text.starts_with('=') || r.is_set("ISHIDDEN") {
                return Drawing::None;
            }
            let mut place = vec![mm(from.x), mm(from.y)];
            place.push(Sexpr::atom((900 * (r.int("ORIENTATION") & 3)).to_string()));
            Drawing::Some(Sexpr::list(
                "text",
                vec![Sexpr::string(text), Sexpr::list("at", place)],
            ))
        }
        5 if line.len() == 4 => {
            let points = line.iter().map(|p| point("xy", *p)).collect();
            shape("bezier", vec![Sexpr::list("pts", points)], false)
        }
        6 if line.len() > 1 => polyline(&line, false),
        7 if line.len() > 2 => {
            let mut ring = line;
            ring.extend(ring.first().copied());
            polyline(&ring, true)
        }
        8 | 11 | 12 => {
            let kind = r.int("RECORD");
            let first = r.grid("RADIUS").0;
            let second = if kind == 12 {
                first
            } else {
                r.grid("SECONDARYRADIUS").0
            };
            let (start, end) = (r.angle("STARTANGLE"), r.angle("ENDANGLE"));
            let sweep = match (end.0 - start.0).rem_euclid(FULL_TURN) {
                _ if kind == 8 => FULL_TURN,
                0 => FULL_TURN,
                sweep => sweep,
            };
            if first <= 0 || second <= 0 {
                return Drawing::None;
            }
            let on = |turn: i64| {
                let angle = Angle(start.0 + turn).normalized();
                At {
                    x: on_circle(from, first, angle).x,
                    y: on_circle(from, second, angle).y,
                }
            };
            let is_whole = sweep == FULL_TURN;
            if first != second {
                let points: Vec<At> = (0..=CUTS).map(|n| on(sweep * n / CUTS)).collect();
                polyline(&points, kind == 8)
            } else if is_whole {
                let radius = Sexpr::list("radius", vec![mm(first)]);
                shape("circle", vec![point("center", from), radius], kind == 8)
            } else {
                let ends = [("start", 0), ("mid", sweep / 2), ("end", sweep)];
                let ends = ends.map(|(head, turn)| point(head, on(turn)));
                shape("arc", ends.into(), false)
            }
        }
        10 | 14 => {
            let corners = vec![point("start", from), point("end", at("CORNER.X", "CORNER.Y"))];
            shape("rectangle", corners, true)
        }
        13 => polyline(&[from, at("CORNER.X", "CORNER.Y")], false),
        5..=7 | 9 | 30 => Drawing::Unknown,
        _ => Drawing::None,
    }
}
