//! Eagle and Fusion Electronics libraries (`.lbr`), the XML format of EAGLE 6 and later. Written as version
//! 7.7.0: its DTD is published, Fusion opens it, and Altium's importer accepts 6.4 to 9.4
//! (`docs/parts/16-targets.typ`). Eagle uses millimetres with y up, like the IR.

use crate::library::{Library, NamedPart};
use crate::{
    Capabilities, Evidence, Fidelity, File, Method, PartBundle, Profile, Target, common_losses, fit,
    plain_pin_losses, safe_name, stacked_loss, unique_names,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use zs_ir::geom::{self, Bounds, Vertex};
use zs_ir::*;

const VERSION: &str = "7.7.0";
const GRID: f64 = 1.27;
const PIN_LENGTHS: [(f64, &str); 4] = [(7.62, "long"), (5.08, "middle"), (2.54, "short"), (0.0, "point")];
const MILLING: u32 = 46;
const SYMBOLS: u32 = 94;

/// Number, name, colour and fill, as EAGLE ships them; only layers this module writes.
const LAYERS: [(u32, &str, u32, u32); 26] = [
    (1, "Top", 4, 1),
    (16, "Bottom", 1, 1),
    (17, "Pads", 2, 1),
    (18, "Vias", 2, 1),
    (19, "Unrouted", 6, 1),
    (20, "Dimension", 15, 1),
    (21, "tPlace", 7, 1),
    (22, "bPlace", 7, 1),
    (25, "tNames", 7, 1),
    (26, "bNames", 7, 1),
    (27, "tValues", 7, 1),
    (28, "bValues", 7, 1),
    (29, "tStop", 7, 3),
    (30, "bStop", 7, 6),
    (31, "tCream", 7, 4),
    (32, "bCream", 7, 5),
    (39, "tKeepout", 4, 11),
    (40, "bKeepout", 1, 11),
    (41, "tRestrict", 4, 10),
    (42, "bRestrict", 1, 10),
    (45, "Holes", 7, 1),
    (MILLING, "Milling", 3, 1),
    (51, "tDocu", 7, 1),
    (52, "bDocu", 7, 1),
    (95, "Names", 7, 1),
    (96, "Values", 7, 1),
];

/// Eagle's keepout layers mark where no other component may be, which is what a courtyard is; its restrict
/// layers keep copper out.
fn layer(l: Layer) -> u32 {
    let top = match l.role {
        Role::Copper => return if l.side == Side::Top { 1 } else { 16 },
        Role::Silkscreen => 21,
        Role::Mask => 29,
        Role::Paste => 31,
        Role::Courtyard => 39,
        Role::Keepout => 41,
        Role::Fabrication | Role::Assembly => 51,
    };
    top + u32::from(l.side == Side::Bottom)
}

fn role(number: u32) -> Option<Layer> {
    let (role, side) = match number {
        1 => (Role::Copper, Side::Top),
        16 => (Role::Copper, Side::Bottom),
        21 | 22 => (Role::Silkscreen, side_of(number, 21)),
        29 | 30 => (Role::Mask, side_of(number, 29)),
        31 | 32 => (Role::Paste, side_of(number, 31)),
        39 | 40 => (Role::Courtyard, side_of(number, 39)),
        41 | 42 => (Role::Keepout, side_of(number, 41)),
        51 | 52 => (Role::Fabrication, side_of(number, 51)),
        _ => return None,
    };
    Some(Layer { role, side })
}

fn side_of(number: u32, top: u32) -> Side {
    if number == top { Side::Top } else { Side::Bottom }
}

fn num(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[derive(Default)]
struct Xml(String);

impl Xml {
    fn tag(&mut self, name: &str, attrs: &[(&str, &str)], end: &str) {
        let _ = write!(self.0, "<{name}");
        for (k, v) in attrs {
            let _ = write!(self.0, " {k}=\"{}\"", escape(v));
        }
        let _ = writeln!(self.0, "{end}");
    }
    fn open(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.tag(name, attrs, ">");
    }
    fn empty(&mut self, name: &str, attrs: &[(&str, &str)]) {
        self.tag(name, attrs, "/>");
    }
    fn close(&mut self, name: &str) {
        let _ = writeln!(self.0, "</{name}>");
    }
    fn text(&mut self, name: &str, attrs: &[(&str, &str)], text: &str) {
        self.tag(name, attrs, &format!(">{}</{name}>", escape(text)));
    }

    fn wire(&mut self, a: Pt, b: Pt, curve: f64, width: f64, layer: u32) {
        let (x1, y1, x2, y2) = (num(a.x), num(a.y), num(b.x), num(b.y));
        let (width, layer, curve) = (num(width), layer.to_string(), num(curve));
        let mut attrs = vec![
            ("x1", x1.as_str()),
            ("y1", &y1),
            ("x2", &x2),
            ("y2", &y2),
            ("width", &width),
            ("layer", &layer),
        ];
        if curve != "0" {
            attrs.push(("curve", &curve));
        }
        self.empty("wire", &attrs);
    }

    fn polygon(&mut self, outline: &[Vertex], width: f64, layer: u32) {
        self.open(
            "polygon",
            &[("width", &num(width)), ("layer", &layer.to_string())],
        );
        for v in outline {
            let (x, y, curve) = (num(v.at.x), num(v.at.y), num(v.curve));
            if curve == "0" {
                self.empty("vertex", &[("x", &x), ("y", &y)]);
            } else {
                self.empty("vertex", &[("x", &x), ("y", &y), ("curve", &curve)]);
            }
        }
        self.close("polygon");
    }

    fn graphic(&mut self, g: &Graphic, layer: u32, scale: f64, solid: bool, close: bool) {
        let s = |p: Pt| Pt::new(p.x * scale, p.y * scale);
        match g {
            Graphic::Circle {
                center,
                radius,
                width,
                fill,
            } => {
                let c = s(*center);
                // EAGLE fills a circle whose width is zero, so a hairline needs some width.
                let (r, w) = if *fill && solid {
                    ((radius + width / 2.0) * scale, 0.0)
                } else {
                    (radius * scale, (width * scale).max(0.01))
                };
                self.empty(
                    "circle",
                    &[
                        ("x", &num(c.x)),
                        ("y", &num(c.y)),
                        ("radius", &num(r)),
                        ("width", &num(w)),
                        ("layer", &layer.to_string()),
                    ],
                );
            }
            Graphic::Text { at, text, size } => {
                let p = s(*at);
                self.text(
                    "text",
                    &[
                        ("x", &num(p.x)),
                        ("y", &num(p.y)),
                        ("size", &num(size * scale)),
                        ("layer", &layer.to_string()),
                        ("align", "center"),
                    ],
                    text,
                );
            }
            g if g.filled() && solid => {
                let outline: Vec<Vertex> = geom::edges(g, false)
                    .into_iter()
                    .map(|(a, _, curve)| Vertex { at: s(a), curve })
                    .chain(match g {
                        Graphic::Poly { points, .. } => points.last().map(|p| Vertex::line(s(*p))),
                        _ => None,
                    })
                    .collect();
                self.polygon(&outline, g.width() * scale, layer);
            }
            g => {
                for (a, b, curve) in geom::edges(g, close) {
                    self.wire(s(a), s(b), curve, g.width() * scale, layer);
                }
            }
        }
    }

    fn placeholder(&mut self, text: &str, at: Pt, size: f64, layer: u32) {
        self.text(
            "text",
            &[
                ("x", &num(at.x)),
                ("y", &num(at.y)),
                ("size", &num(size)),
                ("layer", &layer.to_string()),
            ],
            text,
        );
    }
}

fn rot(degrees: f64) -> String {
    format!("R{}", num(degrees.rem_euclid(360.0)))
}

/// Pads that become a `pad` or `smd` element, and so need a name.
fn contacts(fp: &Footprint) -> Vec<&Pad> {
    fp.copper_pads()
        .filter(|p| p.kind != PadKind::NpThroughHole)
        .collect()
}

fn contact_names(fp: &Footprint) -> Vec<String> {
    unique_names(contacts(fp).iter().map(|p| p.number.as_str()), "@")
        .iter()
        .map(|n| n.replace(char::is_whitespace, "_"))
        .collect()
}

/// Whether an element of its own draws the pad's copper exactly.
fn native_shape(p: &Pad) -> bool {
    let equal = (p.size.x - p.size.y).abs() < 1e-6;
    match p.shape {
        PadShape::Trapezoid { .. } | PadShape::Polygon { .. } => false,
        PadShape::Rect | PadShape::Circle | PadShape::Oval if p.drill.is_some() => equal,
        PadShape::RoundRect { .. } => p.drill.is_none(),
        _ => true,
    }
}

fn slot(x: &mut Xml, p: &Pad, d: &Drill) {
    if let Some(len) = d.slot.filter(|l| *l > d.diameter) {
        let h = (len - d.diameter) / 2.0;
        x.wire(
            p.to_footprint(Pt::new(-h, 0.0)),
            p.to_footprint(Pt::new(h, 0.0)),
            0.0,
            d.diameter,
            MILLING,
        );
    }
}

fn opening(x: &mut Xml, p: &Pad, role: Role, grow: f64) {
    for l in p.layers.iter().filter(|l| l.role == role) {
        x.polygon(&p.placed_outline(grow), 0.0, layer(*l));
    }
}

fn write_contact(x: &mut Xml, p: &Pad, name: &str) {
    let native = native_shape(p);
    let auto_stop = native && p.has(Role::Mask) && p.mask_margin.is_none();
    let auto_cream = native && p.has(Role::Paste) && p.paste_margin.is_none();
    let yes = |b: bool| if b { "yes" } else { "no" };
    let (px, py, r) = (num(p.at.x), num(p.at.y), rot(p.rotation));
    if let Some(d) = &p.drill {
        let shape = match p.shape {
            PadShape::Rect if native => "square",
            _ => "round",
        };
        x.empty(
            "pad",
            &[
                ("name", name),
                ("x", &px),
                ("y", &py),
                ("drill", &num(d.diameter)),
                ("diameter", &num(p.size.x.min(p.size.y))),
                ("shape", shape),
                ("rot", &r),
                ("stop", yes(auto_stop)),
            ],
        );
        slot(x, p, d);
    } else {
        let size = match p.shape {
            // The anchor has to stay inside the shape its polygon draws.
            PadShape::Trapezoid { delta } => Pt::new(p.size.x - delta.y.abs(), p.size.y - delta.x.abs()),
            PadShape::Circle => {
                let d = p.size.x.min(p.size.y);
                Pt::new(d, d)
            }
            _ => p.size,
        };
        let short = p.size.x.min(p.size.y).max(1e-9);
        let roundness = if native {
            (p.corner_radius() / short * 200.0).round()
        } else {
            0.0
        };
        let side = if p.on(Role::Copper, Side::Top) { "1" } else { "16" };
        x.empty(
            "smd",
            &[
                ("name", name),
                ("x", &px),
                ("y", &py),
                ("dx", &num(size.x)),
                ("dy", &num(size.y)),
                ("layer", side),
                ("roundness", &num(roundness)),
                ("rot", &r),
                ("stop", yes(auto_stop)),
                ("cream", yes(auto_cream)),
            ],
        );
    }
    if !native {
        opening(x, p, Role::Copper, 0.0);
    }
    if !auto_stop {
        opening(x, p, Role::Mask, p.mask_margin.unwrap_or(0.0));
    }
    if !auto_cream {
        opening(x, p, Role::Paste, p.paste_margin.unwrap_or(0.0));
    }
}

fn write_package(x: &mut Xml, fp: &Footprint) {
    x.open("package", &[("name", &fp.name)]);
    if !fp.description.is_empty() {
        x.text("description", &[], &fp.description);
    }
    let mut names = contact_names(fp).into_iter();
    for p in &fp.pads {
        if p.kind == PadKind::NpThroughHole {
            if let Some(d) = &p.drill {
                x.empty(
                    "hole",
                    &[
                        ("x", &num(p.at.x)),
                        ("y", &num(p.at.y)),
                        ("drill", &num(d.diameter)),
                    ],
                );
                slot(x, p, d);
            }
        } else if p.has(Role::Copper) {
            write_contact(x, p, &names.next().expect("a name per contact"));
        } else {
            opening(x, p, Role::Mask, p.mask_margin.unwrap_or(0.0));
            opening(x, p, Role::Paste, p.paste_margin.unwrap_or(0.0));
        }
    }
    for d in &fp.graphics {
        x.graphic(&d.graphic, layer(d.layer), 1.0, true, true);
    }
    let (lo, hi) = fp.bbox();
    x.placeholder(">NAME", Pt::new(lo.x, hi.y + 0.5), 1.0, 25);
    x.placeholder(">VALUE", Pt::new(lo.x, lo.y - 1.5), 1.0, 27);
    x.close("package");
}

/// KiCad writes an overbar as `~{RESET}`, Eagle toggles it with `!`.
fn pin_label(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(i) = rest.find("~{") {
        out += &rest[..i].replace('!', "\\!");
        let inner = &rest[i + 2..];
        let end = inner.find('}').unwrap_or(inner.len());
        out += &format!("!{}!", &inner[..end]);
        rest = inner.get(end + 1..).unwrap_or("");
    }
    out += &rest.replace('!', "\\!");
    out.replace(char::is_whitespace, "_")
}

fn read_label(name: &str) -> String {
    let name = name.split_once('@').map_or(name, |(n, _)| n);
    let mut out = String::new();
    let mut over = false;
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'!') => {
                chars.next();
                out.push('!');
            }
            '!' => {
                out.push_str(if over { "}" } else { "~{" });
                over = !over;
            }
            c => out.push(c),
        }
    }
    if over {
        out.push('}');
    }
    out
}

/// Pin names, unique within the unit. Eagle does not display what follows `@`.
fn pin_names(u: &SymbolUnit) -> Vec<String> {
    let labels: Vec<String> = u
        .pins
        .iter()
        .map(|p| match p.name.as_str() {
            "" | "~" => p.number.clone(),
            n => pin_label(n),
        })
        .collect();
    let mut used = BTreeSet::new();
    labels
        .iter()
        .zip(&u.pins)
        .map(|(l, p)| {
            let many = labels.iter().filter(|m| *m == l).count() > 1;
            let mut n = if many {
                format!("{l}@{}", p.number)
            } else {
                l.clone()
            };
            while !used.insert(n.clone()) {
                n.push('\'');
            }
            n
        })
        .collect()
}

fn direction_name(t: PinType) -> &'static str {
    match t {
        PinType::Input => "in",
        PinType::Output => "out",
        PinType::Bidirectional => "io",
        PinType::TriState => "hiz",
        PinType::PowerIn | PinType::PowerOut => "pwr",
        PinType::OpenCollector => "oc",
        PinType::NoConnect => "nc",
        PinType::Passive | PinType::OpenEmitter | PinType::Unspecified | PinType::Free => "pas",
    }
}

fn rotation(d: Direction) -> f64 {
    match d {
        Direction::Right => 0.0,
        Direction::Up => 90.0,
        Direction::Left => 180.0,
        Direction::Down => 270.0,
    }
}

fn unit_bounds(u: &SymbolUnit) -> Bounds {
    let mut b = u.body.iter().fold(Bounds::EMPTY, |b, g| b.union(g.bounds()));
    for p in &u.pins {
        b.add(p.at);
    }
    if b.is_empty() {
        b.add(Pt::new(0.0, 0.0));
    }
    b
}

fn native_length(length: f64) -> (f64, &'static str) {
    PIN_LENGTHS
        .into_iter()
        .find(|(l, _)| *l <= length + 1e-6)
        .unwrap_or((0.0, "point"))
}

fn write_symbol(x: &mut Xml, name: &str, u: &SymbolUnit, labels: bool) {
    x.open("symbol", &[("name", name)]);
    for g in &u.body {
        x.graphic(g, SYMBOLS, GRID, false, false);
    }
    for (p, name) in u.pins.iter().zip(pin_names(u)) {
        let at = Pt::new(p.at.x * GRID, p.at.y * GRID);
        let full = p.length * GRID;
        let (length, length_name) = native_length(full);
        let turn = rotation(p.direction);
        if full - length > 1e-6 {
            let along = |d: f64| {
                let r = geom::rotate(Pt::new(d, 0.0), turn);
                Pt::new(at.x + r.x, at.y + r.y)
            };
            x.wire(along(length), along(full), 0.0, 0.1524, SYMBOLS);
        }
        let visible = if p.hidden || !labels {
            "off"
        } else if matches!(p.name.as_str(), "" | "~") {
            "pad"
        } else {
            "both"
        };
        x.empty(
            "pin",
            &[
                ("name", &name),
                ("x", &num(at.x)),
                ("y", &num(at.y)),
                ("visible", visible),
                ("length", length_name),
                ("direction", direction_name(p.pin_type)),
                ("rot", &rot(turn)),
            ],
        );
    }
    let b = unit_bounds(u);
    let (left, top, bottom) = (b.lo.x * GRID, b.hi.y * GRID, b.lo.y * GRID);
    x.placeholder(">NAME", Pt::new(left, top + 1.27), 1.778, 95);
    x.placeholder(">VALUE", Pt::new(left, bottom - 3.048), 1.778, 96);
    x.close("symbol");
}

/// `*` and `?` stand for the technology and the variant inside a device set's name.
fn set_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_whitespace() || "*?".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn unit_symbol(name: &str, s: &Symbol, unit: usize) -> String {
    if s.units.len() == 1 {
        set_name(name)
    } else {
        format!("{}-{}", set_name(name), unit + 1)
    }
}

fn gate_name(s: &Symbol, unit: usize) -> String {
    if s.units.len() == 1 {
        return "G$1".into();
    }
    let n = &s.units[unit].name;
    if n.is_empty() || s.units.iter().filter(|u| u.name == *n).count() > 1 {
        format!("G${}", unit + 1)
    } else {
        n.replace(char::is_whitespace, "_")
    }
}

/// `(gate, pin, pads)` for every pin that reaches a pad, and the pins that reach none because their pad is
/// taken or missing: an Eagle pad belongs to one pin.
type Connects = (Vec<(String, String, Vec<String>)>, Vec<String>);

fn connects(part: &PartBundle) -> Connects {
    let (Some(s), Some(fp)) = (&part.symbol, &part.footprint) else {
        return Default::default();
    };
    let mut by_number: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (p, n) in contacts(fp).into_iter().zip(contact_names(fp)) {
        by_number.entry(&p.number).or_default().push(n);
    }
    let mut taken = BTreeSet::new();
    let mut out = Vec::new();
    let mut open = Vec::new();
    for (i, u) in s.units.iter().enumerate() {
        for (p, name) in u.pins.iter().zip(pin_names(u)) {
            let pads: Vec<String> = part
                .pads_of(p)
                .iter()
                .filter_map(|n| by_number.get(n.as_str()))
                .flatten()
                .filter(|n| taken.insert((*n).clone()))
                .cloned()
                .collect();
            if pads.is_empty() {
                open.push(p.number.clone());
            } else {
                out.push((gate_name(s, i), name, pads));
            }
        }
    }
    (out, open)
}

fn attribute_name(s: &str) -> String {
    s.to_uppercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

fn write_device_set(x: &mut Xml, p: &NamedPart, s: &Symbol, lib: &Library, profile: &Profile) {
    x.open(
        "deviceset",
        &[("name", &set_name(&p.name)), ("prefix", &p.part.prefix())],
    );
    let r = &p.part.record;
    let about = if r.description.is_empty() {
        &s.description
    } else {
        &r.description
    };
    if !about.is_empty() {
        x.text("description", &[], about);
    }
    x.open("gates", &[]);
    let mut y = 0.0;
    for (i, u) in s.units.iter().enumerate() {
        x.empty(
            "gate",
            &[
                ("name", &gate_name(s, i)),
                ("symbol", &unit_symbol(&p.name, s, i)),
                ("x", "0"),
                ("y", &num(y)),
            ],
        );
        y -= ((unit_bounds(u).height() * GRID / 2.54).ceil() + 4.0) * 2.54;
    }
    x.close("gates");
    x.open("devices", &[]);
    match p.footprint {
        Some(i) => x.open("device", &[("name", ""), ("package", &lib.footprints[i].name)]),
        None => x.open("device", &[("name", "")]),
    }
    let (connects, _) = connects(&p.part);
    if !connects.is_empty() {
        x.open("connects", &[]);
        for (gate, pin, pads) in connects {
            x.empty(
                "connect",
                &[("gate", &gate), ("pin", &pin), ("pad", &pads.join(" "))],
            );
        }
        x.close("connects");
    }
    x.open("technologies", &[]);
    x.open("technology", &[("name", "")]);
    for (name, value) in p.part.fields(profile) {
        x.empty(
            "attribute",
            &[
                ("name", &attribute_name(&name)),
                ("value", &value),
                ("constant", "no"),
            ],
        );
    }
    x.close("technology");
    x.close("technologies");
    x.close("device");
    x.close("devices");
    x.close("deviceset");
}

/// Write a library file.
pub fn write_library(lib: &Library, profile: &Profile) -> String {
    let mut x =
        Xml("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE eagle SYSTEM \"eagle.dtd\">\n".into());
    x.open("eagle", &[("version", VERSION)]);
    x.open("drawing", &[]);
    x.open("settings", &[]);
    x.empty("setting", &[("alwaysvectorfont", "no")]);
    x.close("settings");
    x.empty(
        "grid",
        &[
            ("distance", "0.1"),
            ("unitdist", "inch"),
            ("unit", "inch"),
            ("altdistance", "0.01"),
            ("altunitdist", "inch"),
            ("altunit", "inch"),
        ],
    );
    x.open("layers", &[]);
    for (number, name, colour, fill) in LAYERS
        .into_iter()
        .chain([(SYMBOLS, "Symbols", 4, 1), (93, "Pins", 2, 1)])
        .collect::<BTreeSet<_>>()
    {
        x.empty(
            "layer",
            &[
                ("number", &number.to_string()),
                ("name", name),
                ("color", &colour.to_string()),
                ("fill", &fill.to_string()),
            ],
        );
    }
    x.close("layers");
    x.open("library", &[("name", &profile.library)]);
    x.open("packages", &[]);
    for fp in &lib.footprints {
        write_package(&mut x, fp);
    }
    x.close("packages");
    x.open("symbols", &[]);
    for p in &lib.parts {
        if let Some(s) = &p.part.symbol {
            for (i, u) in s.units.iter().enumerate() {
                // Two-pin symbols say which end is which by their shape.
                let labels = s.pins().count() > 2;
                write_symbol(&mut x, &unit_symbol(&p.name, s, i), u, labels);
            }
        }
    }
    x.close("symbols");
    x.open("devicesets", &[]);
    for p in &lib.parts {
        if let Some(s) = &p.part.symbol {
            write_device_set(&mut x, p, s, lib, profile);
        }
    }
    x.close("devicesets");
    x.close("library");
    x.close("drawing");
    x.close("eagle");
    x.0
}

#[derive(Clone, Debug, Default)]
pub struct EagleLibrary {
    pub footprints: Vec<Footprint>,
    pub parts: Vec<PartBundle>,
}

type Node<'a> = roxmltree::Node<'a, 'a>;

fn val(n: Node, name: &str) -> f64 {
    n.attribute(name).and_then(|v| v.parse().ok()).unwrap_or(0.0)
}

fn at(n: Node) -> Pt {
    Pt::new(val(n, "x"), val(n, "y"))
}

fn turn(n: Node) -> f64 {
    n.attribute("rot")
        .and_then(|r| r.trim_start_matches(['M', 'S', 'R']).parse().ok())
        .unwrap_or(0.0)
}

fn children<'a>(n: Node<'a>, name: &'static str) -> impl Iterator<Item = Node<'a>> {
    n.children().filter(move |c| c.has_tag_name(name))
}

fn child_text(n: Node, name: &'static str) -> String {
    children(n, name)
        .next()
        .and_then(|c| c.text())
        .unwrap_or_default()
        .to_owned()
}

fn on(role: Role, side: Side) -> Layer {
    Layer { role, side }
}

fn read_contact(n: Node) -> Pad {
    let name = n.attribute("name").unwrap_or_default();
    let number = match name.split_once('@') {
        Some(("P", _)) => "",
        Some((base, _)) => base,
        None => name,
    };
    let flag = |k: &str| n.attribute(k) != Some("no");
    let mut layers = Vec::new();
    let (kind, shape, size, drill);
    if n.has_tag_name("smd") {
        let side = if val(n, "layer") == 16.0 {
            Side::Bottom
        } else {
            Side::Top
        };
        layers.push(on(Role::Copper, side));
        if flag("stop") {
            layers.push(on(Role::Mask, side));
        }
        if flag("cream") {
            layers.push(on(Role::Paste, side));
        }
        kind = PadKind::Smd;
        size = Pt::new(val(n, "dx"), val(n, "dy"));
        drill = None;
        shape = match val(n, "roundness") {
            0.0 => PadShape::Rect,
            100.0 if size.x == size.y => PadShape::Circle,
            100.0 => PadShape::Oval,
            r => PadShape::RoundRect { ratio: r / 200.0 },
        };
    } else {
        for side in [Side::Top, Side::Bottom] {
            layers.push(on(Role::Copper, side));
            if flag("stop") {
                layers.push(on(Role::Mask, side));
            }
        }
        kind = PadKind::ThroughHole;
        let bore = val(n, "drill");
        // Diameter 0 leaves the ring to the board's design rules, whose default is a quarter of the drill.
        let d = match val(n, "diameter") {
            0.0 => bore * 1.5,
            d => d,
        };
        drill = Some(Drill {
            diameter: bore,
            slot: None,
            plated: true,
        });
        (shape, size) = match n.attribute("shape") {
            Some("square") => (PadShape::Rect, Pt::new(d, d)),
            Some("long" | "offset") => (PadShape::Oval, Pt::new(2.0 * d, d)),
            _ => (PadShape::Circle, Pt::new(d, d)),
        };
    }
    Pad {
        number: number.to_owned(),
        kind,
        shape,
        at: at(n),
        size,
        rotation: turn(n),
        layers,
        drill,
        mask_margin: None,
        paste_margin: None,
    }
}

fn read_wire(n: Node, scale: f64) -> Graphic {
    let a = Pt::new(val(n, "x1") / scale, val(n, "y1") / scale);
    let b = Pt::new(val(n, "x2") / scale, val(n, "y2") / scale);
    let width = val(n, "width") / scale;
    match val(n, "curve") {
        0.0 => Graphic::Line { a, b, width },
        curve => Graphic::Arc {
            start: a,
            mid: geom::arc_mid(a, b, curve),
            end: b,
            width,
        },
    }
}

fn read_graphic(n: Node, scale: f64) -> Option<Graphic> {
    Some(match n.tag_name().name() {
        "wire" => read_wire(n, scale),
        "circle" => {
            let (c, width) = (at(n), val(n, "width"));
            Graphic::Circle {
                center: Pt::new(c.x / scale, c.y / scale),
                radius: val(n, "radius") / scale,
                width: width / scale,
                fill: width == 0.0,
            }
        }
        "rectangle" => {
            let (a, b) = (
                Pt::new(val(n, "x1"), val(n, "y1")),
                Pt::new(val(n, "x2"), val(n, "y2")),
            );
            let c = Pt::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            let points = [a, Pt::new(b.x, a.y), b, Pt::new(a.x, b.y)]
                .map(|p| {
                    let r = geom::rotate(Pt::new(p.x - c.x, p.y - c.y), turn(n));
                    Pt::new((c.x + r.x) / scale, (c.y + r.y) / scale)
                })
                .to_vec();
            Graphic::Poly {
                points,
                width: 0.0,
                fill: true,
            }
        }
        "polygon" => {
            let outline: Vec<Vertex> = children(n, "vertex")
                .map(|v| Vertex {
                    at: Pt::new(at(v).x / scale, at(v).y / scale),
                    curve: val(v, "curve"),
                })
                .collect();
            Graphic::Poly {
                points: geom::flatten(&outline, true),
                width: val(n, "width") / scale,
                fill: true,
            }
        }
        "text" => {
            let text = n.text().unwrap_or_default();
            if text.starts_with('>') {
                return None;
            }
            Graphic::Text {
                at: Pt::new(at(n).x / scale, at(n).y / scale),
                text: text.to_owned(),
                size: val(n, "size") / scale,
            }
        }
        _ => return None,
    })
}

/// A polygon in copper, stop mask or paste either gives a pad its shape or opening, or is an aperture.
fn attach(fp: &mut Footprint, l: Layer, points: Vec<Pt>) {
    let b = Bounds::of(points.iter().copied());
    let covered = |p: &&mut Pad| {
        let q = p.bounds();
        p.has(Role::Copper)
            && b.lo.x <= q.lo.x + 1e-3
            && b.lo.y <= q.lo.y + 1e-3
            && b.hi.x >= q.hi.x - 1e-3
            && b.hi.y >= q.hi.y - 1e-3
    };
    let local = |p: &Pad| -> Vec<Pt> {
        points
            .iter()
            .map(|q| geom::rotate(Pt::new(q.x - p.at.x, q.y - p.at.y), -p.rotation))
            .collect()
    };
    if let Some(p) = fp.pads.iter_mut().find(covered) {
        if l.role == Role::Copper {
            p.shape = PadShape::Polygon { points: local(p) };
        } else if !p.layers.contains(&l) {
            p.layers.push(l);
        }
        return;
    }
    if l.role == Role::Copper {
        fp.graphics.push(Drawn {
            layer: l,
            graphic: Graphic::Poly {
                points,
                width: 0.0,
                fill: true,
            },
        });
        return;
    }
    let c = b.center();
    fp.pads.push(Pad {
        number: String::new(),
        kind: PadKind::Smd,
        shape: PadShape::Polygon {
            points: points.iter().map(|q| Pt::new(q.x - c.x, q.y - c.y)).collect(),
        },
        at: c,
        size: Pt::new(b.width(), b.height()),
        rotation: 0.0,
        layers: vec![l],
        drill: None,
        mask_margin: None,
        paste_margin: None,
    });
}

fn read_package(n: Node) -> Footprint {
    let mut fp = Footprint {
        ir: IR_VERSION,
        name: n.attribute("name").unwrap_or_default().to_owned(),
        description: child_text(n, "description"),
        pads: vec![],
        graphics: vec![],
        pin1: None,
        generator: None,
        models: vec![],
    };
    for c in n.children().filter(Node::is_element) {
        match c.tag_name().name() {
            "pad" | "smd" => fp.pads.push(read_contact(c)),
            "hole" => fp.pads.push(Pad {
                number: String::new(),
                kind: PadKind::NpThroughHole,
                shape: PadShape::Circle,
                at: at(c),
                size: Pt::new(val(c, "drill"), val(c, "drill")),
                rotation: 0.0,
                layers: vec![],
                drill: Some(Drill {
                    diameter: val(c, "drill"),
                    slot: None,
                    plated: false,
                }),
                mask_margin: None,
                paste_margin: None,
            }),
            _ => {}
        }
    }
    for c in n.children().filter(Node::is_element) {
        let number = val(c, "layer") as u32;
        if number == MILLING
            && let Graphic::Line { a, b, width } = read_wire(c, 1.0)
        {
            let mid = Pt::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
            if let Some(p) = fp.pads.iter_mut().find(|p| p.at.dist(mid) < 1e-3)
                && let Some(d) = &mut p.drill
            {
                d.slot = Some(a.dist(b) + width);
            }
            continue;
        }
        let (Some(l), Some(g)) = (role(number), read_graphic(c, 1.0)) else {
            continue;
        };
        match g {
            Graphic::Poly { points, width, .. }
                if width == 0.0 && matches!(l.role, Role::Copper | Role::Mask | Role::Paste) =>
            {
                attach(&mut fp, l, points);
            }
            graphic if !matches!(c.tag_name().name(), "pad" | "smd") => {
                fp.graphics.push(Drawn { layer: l, graphic })
            }
            _ => {}
        }
    }
    fp.pin1 = fp
        .pads
        .iter()
        .find(|p| p.number == "1" || p.number == "A1")
        .map(|p| p.at);
    fp
}

fn read_pin(n: Node) -> Pin {
    let p = at(n);
    let length = match n.attribute("length") {
        Some("point") => 0.0,
        Some("short") => 2.54,
        Some("middle") => 5.08,
        _ => 7.62,
    };
    Pin {
        number: String::new(),
        name: n.attribute("name").unwrap_or_default().to_owned(),
        pin_type: match n.attribute("direction") {
            Some("in") => PinType::Input,
            Some("out") => PinType::Output,
            Some("hiz") => PinType::TriState,
            Some("pwr" | "sup") => PinType::PowerIn,
            Some("oc") => PinType::OpenCollector,
            Some("nc") => PinType::NoConnect,
            Some("pas") => PinType::Passive,
            _ => PinType::Bidirectional,
        },
        at: Pt::new(p.x / GRID, p.y / GRID),
        direction: match turn(n) as i64 {
            90 => Direction::Up,
            180 => Direction::Left,
            270 => Direction::Down,
            _ => Direction::Right,
        },
        length: length / GRID,
        hidden: false,
        alternates: vec![],
    }
}

/// Read a library: its packages, and each device (a device set in one package) as a part.
pub fn read_library(text: &str) -> Result<EagleLibrary, String> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| e.to_string())?;
    let lib = doc
        .descendants()
        .find(|n| n.has_tag_name("library"))
        .ok_or("not an Eagle library")?;
    let list =
        |group: &'static str, item: &'static str| children(lib, group).flat_map(move |g| children(g, item));
    let mut out = EagleLibrary {
        footprints: list("packages", "package").map(read_package).collect(),
        parts: vec![],
    };
    let symbols: BTreeMap<&str, Node> = list("symbols", "symbol")
        .filter_map(|s| Some((s.attribute("name")?, s)))
        .collect();
    for set in list("devicesets", "deviceset") {
        let name = set.attribute("name").unwrap_or_default();
        for device in children(set, "devices").flat_map(|d| children(d, "device")) {
            let mut pads: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
            for c in children(device, "connects").flat_map(|c| children(c, "connect")) {
                let key = (
                    c.attribute("gate").unwrap_or_default(),
                    c.attribute("pin").unwrap_or_default(),
                );
                let mut list: Vec<String> = c
                    .attribute("pad")
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(|p| p.split_once('@').map_or(p, |(n, _)| n).to_owned())
                    .collect();
                list.dedup();
                pads.insert(key, list);
            }
            let mut entries = Vec::new();
            let mut units = Vec::new();
            for gate in children(set, "gates").flat_map(|g| children(g, "gate")) {
                let gate_name = gate.attribute("name").unwrap_or_default();
                let Some(s) = gate.attribute("symbol").and_then(|s| symbols.get(s)) else {
                    continue;
                };
                let mut pins: Vec<Pin> = children(*s, "pin").map(read_pin).collect();
                for p in &mut pins {
                    let pads = pads
                        .get(&(gate_name, p.name.as_str()))
                        .cloned()
                        .unwrap_or_default();
                    p.name = read_label(&p.name);
                    p.number = pads.first().unwrap_or(&p.name).clone();
                    entries.push(PinMapEntry {
                        pin: p.number.clone(),
                        pads,
                    });
                }
                units.push(SymbolUnit {
                    name: gate_name.to_owned(),
                    body: s
                        .children()
                        .filter(|c| c.is_element() && !c.has_tag_name("pin"))
                        .filter_map(|c| read_graphic(c, GRID))
                        .collect(),
                    pins,
                    alternate_body: None,
                });
            }
            let mut record = PartRecord {
                mpn: name.to_owned(),
                description: child_text(set, "description"),
                reference: set.attribute("prefix").unwrap_or_default().to_owned(),
                package: device.attribute("package").map(str::to_owned),
                ..Default::default()
            };
            for a in device.descendants().filter(|n| n.has_tag_name("attribute")) {
                let v = a.attribute("value").unwrap_or_default().to_owned();
                match a.attribute("name") {
                    Some("MPN") => record.mpn = v,
                    Some("MANUFACTURER") => record.manufacturer = v,
                    Some("DATASHEET") => record.datasheet = Some(v),
                    Some("LICENCE") => record.licence = v,
                    _ => {}
                }
            }
            out.parts.push(PartBundle {
                symbol: Some(Symbol {
                    ir: IR_VERSION,
                    name: name.to_owned(),
                    reference: record.reference.clone(),
                    value: record.mpn.clone(),
                    description: record.description.clone(),
                    units,
                }),
                footprint: record
                    .package
                    .as_ref()
                    .and_then(|p| out.footprints.iter().find(|f| f.name == *p))
                    .cloned(),
                pin_map: Some(PinMap {
                    ir: IR_VERSION,
                    entries,
                }),
                record,
                ..Default::default()
            });
        }
    }
    Ok(out)
}

pub struct EagleTarget;

impl Target for EagleTarget {
    fn id(&self) -> &'static str {
        "eagle"
    }
    fn label(&self) -> &'static str {
        "Eagle / Fusion Electronics"
    }
    fn format(&self) -> &'static str {
        "EAGLE library 7.7.0 (.lbr, XML)"
    }
    fn evidence(&self) -> Vec<Evidence> {
        vec![
            Evidence::new(Method::Schema, "eagle.dtd 7.7.0"),
            Evidence::new(Method::Importer, "kicad-cli 10.0.9 fp and sym upgrade"),
            Evidence::new(Method::RoundTrip, "our reader"),
            Evidence::new(Method::Golden, "six reference parts"),
        ]
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            custom_pads: true,
            alternate_pins: false,
            parametric: false,
            models: vec![],
        }
    }
    fn plan(&self, part: &PartBundle, _: &Profile) -> Fidelity {
        let mut f = common_losses(part, "Eagle");
        stacked_loss(part, "Eagle", &mut f);
        let part = &fit::fitted(part);
        plain_pin_losses(part, "Eagle", &mut f);
        if let Some(s) = &part.symbol {
            let coarse = |v: f64| (v / 2.0 - (v / 2.0).round()).abs() > 1e-6;
            if s.pins().any(|p| coarse(p.at.x) || coarse(p.at.y)) {
                f.lose(
                    "off_grid",
                    &s.name,
                    "pins are not on Eagle's 0.1 inch grid; nets need a finer grid to reach them",
                );
            }
            if s.pins()
                .any(|p| p.length * GRID - native_length(p.length * GRID).0 > 1e-6)
            {
                f.lose(
                    "pin_length",
                    &s.name,
                    "Eagle has four pin lengths; the rest of a pin is drawn as a line",
                );
            }
            if s.pins().any(|p| {
                matches!(
                    p.pin_type,
                    PinType::PowerOut | PinType::OpenEmitter | PinType::Unspecified | PinType::Free
                )
            }) {
                f.lose(
                    "pin_type",
                    &s.name,
                    "power outputs become `pwr`; open emitter, unspecified and free pins `pas`",
                );
            }
            let (_, open) = connects(part);
            if !open.is_empty() {
                f.lose(
                    "unconnected_pin",
                    &s.name,
                    &format!(
                        "pins {} have no pad of their own; an Eagle pad belongs to one pin",
                        open.join(", ")
                    ),
                );
            }
        }
        if let Some(fp) = &part.footprint {
            if contacts(fp).iter().any(|p| !native_shape(p)) {
                f.lose(
                    "pad_shape",
                    &fp.name,
                    "pads Eagle has no shape for are a plain pad plus a copper polygon",
                );
            }
            if fp
                .pads
                .iter()
                .any(|p| p.drill.is_some_and(|d| d.slot.is_some_and(|s| s > d.diameter)))
            {
                f.lose(
                    "slot",
                    &fp.name,
                    "Eagle has no slotted pads; a round drill plus the slot on layer 46 Milling",
                );
            }
            if fp.graphics.iter().any(|d| d.layer.role == Role::Assembly) {
                f.lose(
                    "assembly_layer",
                    &fp.name,
                    "assembly outlines share the document layer with the fabrication outlines",
                );
            }
        }
        if !part.model_files.is_empty() {
            f.lose(
                "model_link",
                &part.record.mpn,
                "a library file cannot hold or link a 3D model; it is a file beside it",
            );
        }
        f
    }
    fn write_library(&self, library: &Library, profile: &Profile) -> Vec<File> {
        let name = safe_name(&profile.library);
        let library = &fit::fitted_library(library);
        let mut files = vec![File {
            path: format!("{name}.lbr"),
            media_type: "application/x-eagle-library".into(),
            bytes: write_library(library, profile).into_bytes(),
        }];
        files.extend(library.models.iter().map(|(n, bytes)| File {
            path: format!("{name}.3dmodels/{n}"),
            media_type: "model/step".into(),
            bytes: bytes.clone(),
        }));
        files
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overbars_and_duplicates() {
        for n in ["~{RESET}", "EN/~{FLT}", "A!B", "VCC"] {
            assert_eq!(read_label(&pin_label(n)), n);
        }
        assert_eq!(pin_label("~{RESET}"), "!RESET!");
        assert_eq!(read_label("GND@7"), "GND");
    }

    #[test]
    fn device_set_names_have_no_placeholders() {
        assert_eq!(set_name("74*00 X?"), "74_00_X_");
    }
}
