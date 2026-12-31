//! Single definitions of a KiCad library as Zap modules: a footprint as a `package`, a symbol as a `component` with, where
//! KiCad draws more than a box, a `symbol` of its own. Unlike [`crate::kicad::lift`], which keeps a whole project as it is,
//! this writes source that a person goes on with: arguments are named, pins of one supply are one port, and every module
//! says with `provenance(..)` where it comes from.
//!
//! What a library does not know stays open in the text: a component from here says `limits(unknown)`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use zap_base::num::{Angle, Nm, Point2};
use zap_base::world::Date;
use zap_geom::footprint::{Area, Bounds, Footprint, Line, Pad, PadKind, PadShape};
use zap_geom::layers::SideKind;
use zap_geom::schematic::Metrics;
use zap_geom::schematic::drawing::{Anchor, SQUARE};
use zap_geom::schematic::symbol::has_places;
use zap_geom::value::Region;
use zap_model::schematic::Side;

use crate::kicad::footprint::{Defaults, convert};
use crate::kicad::lift::{Port, entries, meaning_of, symbol_expr};
use crate::kicad::names::{Scope, ident, string};
use crate::kicad::sch::Pt;
use crate::kicad::sexpr::{Sexpr, parse};
use crate::kicad::symbol::{LibPin, LibSymbol, PinSide, PinType};
use crate::kicad::units::{zap_deg, zap_mm};
use crate::kicad::{KicadError, Loss, geom};

#[cfg(test)]
mod tests;

/// How far a drawn arc may be from its chords.
const ARC: i64 = 10_000;
/// The width that std draws symbols with, for a line that states none.
const DEFAULT_WIDTH: Nm = Nm(254_000);
/// The radius of the circle of an inverted pin and half the width and depth of the wedge of a clock: half of KiCad's usual text height.
const SIGN: i64 = 635_000;

/// Where a file comes from, for `provenance(..)`.
#[derive(Clone, Debug)]
pub struct Origin {
    pub source: String,
    pub id: String,
    pub url: String,
    pub licence: String,
    pub fetched: Date,
    /// `sha256:..` of the file.
    pub hash: String,
}

impl Origin {
    fn fact(&self, is_checked: bool) -> String {
        let status = if is_checked { "checked" } else { "imported" };
        format!(
            "  provenance(\n    source: {}, id: {},\n    url: {},\n    licence: {}, fetched: {},\n    hash: {},\n    status: {status},\n  )\n",
            string(&self.source),
            string(&self.id),
            string(&self.url),
            string(&self.licence),
            self.fetched,
            string(&self.hash),
        )
    }
}

/// A definition as Zap source.
#[derive(Clone, Debug)]
pub struct Module {
    /// Its name; [`file_name`] is that of its file.
    pub name: String,
    pub text: String,
    pub losses: Vec<Loss>,
    /// What does not fit together between the pins of the symbol and the pads.
    pub mismatches: Vec<String>,
}

/// What the index of a library has of one symbol or footprint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub description: String,
    pub keywords: String,
    /// The footprint a symbol names, `Library:Name`.
    pub footprint: String,
    /// A power symbol, which is no part.
    pub power: bool,
    /// What is written beside a symbol on a sheet.
    pub value: String,
    /// How many pads its pins name; how many pads with a number, for a footprint.
    pub pins: u32,
    /// The symbol it extends, which has its pins.
    pub extends: String,
}

/// What `text`, a file of symbols or a footprint, has, without reading its drawings: the official library has 38 000
/// files.
pub fn listed(text: &str) -> Vec<Listed> {
    let mut out: Vec<Listed> = Vec::new();
    // Lists by depth, so that the units inside a symbol are none of their own.
    let mut open: Vec<&str> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut rest = text;
    while let Some(at) = rest.find(['(', ')', '"']) {
        let (byte, after) = (rest.as_bytes()[at], &rest[at + 1..]);
        match byte {
            b')' => {
                open.pop();
                rest = after;
            }
            b'"' => rest = quoted(rest[at..].trim_start()).map_or("", |(_, rest)| rest),
            _ => {
                let end = after
                    .find(|c: char| c.is_ascii_whitespace() || c == '(' || c == ')')
                    .unwrap_or(after.len());
                let (head, tail) = after.split_at(end);
                rest = tail;
                let inside = open.last().copied();
                let first = || quoted(tail.trim_start());
                match (inside, head) {
                    (None, "footprint" | "module") | (Some("kicad_symbol_lib"), "symbol") => {
                        if let Some((name, tail)) = first() {
                            seen.clear();
                            out.push(Listed {
                                name,
                                ..Listed::default()
                            });
                            rest = tail;
                        }
                    }
                    (Some("symbol"), "extends") => {
                        if let (Some((of, tail)), Some(last)) = (first(), out.last_mut()) {
                            last.extends = of;
                            rest = tail;
                        }
                    }
                    // Units repeat a pin that is common to them, and stacked pins are one here.
                    (Some("pin"), "number") | (Some("footprint" | "module"), "pad") => {
                        if let (Some((number, tail)), Some(last)) = (first(), out.last_mut()) {
                            seen.extend(numbers(&number));
                            last.pins = u32::try_from(seen.len()).unwrap_or(u32::MAX);
                            rest = tail;
                        }
                    }
                    (Some("symbol"), "power") => {
                        if let Some(last) = out.last_mut() {
                            last.power = true;
                        }
                    }
                    (Some("footprint" | "module"), "descr" | "tags") => {
                        if let (Some((value, tail)), Some(last)) = (first(), out.last_mut()) {
                            match head {
                                "descr" => last.description = value,
                                _ => last.keywords = value,
                            }
                            rest = tail;
                        }
                    }
                    (Some("symbol"), "property") if open.len() == 2 => {
                        let pair = first().and_then(|(key, tail)| {
                            let (value, tail) = quoted(tail.trim_start())?;
                            Some((key, value, tail))
                        });
                        if let (Some((key, value, tail)), Some(last)) = (pair, out.last_mut()) {
                            match key.as_str() {
                                "Description" | "ki_description" => last.description = value,
                                "ki_keywords" => last.keywords = value,
                                "Footprint" => last.footprint = value,
                                "Value" => last.value = value,
                                _ => {}
                            }
                            rest = tail;
                        }
                    }
                    _ => {}
                }
                open.push(head);
            }
        }
    }
    out
}

/// The string or bare word that `text` starts with, and what follows it: older files quote only what needs it.
fn quoted(text: &str) -> Option<(String, &str)> {
    let Some(inner) = text.strip_prefix('"') else {
        let end = text.find(|c: char| c.is_ascii_whitespace() || matches!(c, '(' | ')' | '"'));
        let (word, rest) = text.split_at(end.unwrap_or(text.len()));
        return (!word.is_empty()).then(|| (word.to_owned(), rest));
    };
    let mut out = String::new();
    let mut chars = inner.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return Some((out, &inner[at + 1..])),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
    None
}

fn symbol_in(text: &str, name: &str) -> Result<Option<Sexpr>, KicadError> {
    let tree = parse(text)?;
    if tree.head() != Some("kicad_symbol_lib") {
        let found = tree.head().unwrap_or("").to_owned();
        return Err(KicadError::format("kicad_symbol_lib".to_owned(), found));
    }
    Ok(tree.children("symbol").find(|s| s.arg(0) == Some(name)).cloned())
}

/// The symbol that `name` in `text` extends.
pub fn parent(text: &str, name: &str) -> Result<Option<String>, KicadError> {
    let symbol = symbol_in(text, name)?;
    Ok(symbol.and_then(|s| s.value("extends").map(str::to_owned)))
}

/// The 3D model a footprint names, as it names it (`${KICAD10_3DMODEL_DIR}/Package_SO.3dshapes/SOIC-8.step`).
pub fn model(text: &str) -> Result<Option<String>, KicadError> {
    let tree = parse(text)?;
    let shown = tree.children("model").find(|m| !m.flag("hide"));
    Ok(shown.and_then(|m| m.arg(0)).map(str::to_owned))
}

fn at(p: Point2) -> String {
    format!("({}, {})", zap_mm(p.x), zap_mm(p.y))
}

fn points(all: &[Point2]) -> String {
    let all: Vec<String> = all.iter().map(|p| at(*p)).collect();
    format!("[{}]", all.join(", "))
}

/// The area of a pad around its center, before it is turned.
fn shape(pad: &Pad) -> String {
    let (w, h) = pad.size;
    if let Some(outline) = &pad.polygon {
        let own = |p: &Point2| Point2::new(Nm(p.x.0 - pad.center.x.0), Nm(p.y.0 - pad.center.y.0));
        let outline: Vec<Point2> = outline.iter().map(own).collect();
        return format!("polygon({})", points(&outline));
    }
    let short = w.min(h).0;
    let radius = match pad.shape {
        PadShape::Oval if w == h => return format!("circle({})", zap_mm(w)),
        shape => shape.radius(Nm(short)).0,
    };
    let round = match radius {
        0 => String::new(),
        r => format!(", radius: {}", zap_mm(Nm(r))),
    };
    format!("rect({}, {}{round})", zap_mm(w), zap_mm(h))
}

fn pad(pad: &Pad, name: &str) -> String {
    let mut out = format!(
        "  let {name} = pad({}, shape: {}, at: {}",
        string(&pad.number),
        shape(pad),
        at(pad.center)
    );
    if pad.rotation != Angle::ZERO {
        let _ = write!(out, ", rot: {}", zap_deg(pad.rotation));
    }
    if let PadKind::Plated(drill) | PadKind::Hole(drill) = pad.kind {
        let (w, h) = drill.size;
        out.push_str(", layers: through");
        let _ = match w == h {
            true => write!(out, ", drill: {}", zap_mm(w)),
            false => write!(out, ", slot: ({}, {})", zap_mm(w), zap_mm(h)),
        };
        if matches!(pad.kind, PadKind::Hole(_)) {
            out.push_str(", plated: false");
        }
    } else if pad.kind == PadKind::SmdFar {
        out.push_str(", layers: far");
    }
    // Zero is KiCad's word for "as the board has it".
    if pad.mask != Nm::ZERO {
        let _ = write!(out, ", mask: {}", zap_mm(pad.mask));
    }
    if matches!(pad.kind, PadKind::Smd | PadKind::SmdFar) {
        match pad.paste {
            None => out.push_str(", pasted: false"),
            Some(Nm::ZERO) => {}
            Some(paste) => {
                let _ = write!(out, ", paste: {}", zap_mm(paste));
            }
        }
    }
    out.push_str(")\n");
    out
}

/// Whether `boundary(polygon(..))` of the points is what they say.
fn is_simple(ring: &[Point2]) -> bool {
    Region::polygon(ring).is_ok_and(|area| area.boundary().is_ok())
}

/// A line as a curve, without the points that repeat; `None` where it has no length.
fn curve(line: &[Point2], closed: bool) -> Option<String> {
    let mut line = line.to_vec();
    line.dedup();
    let closed = closed || (line.len() > 2 && line.first() == line.last());
    if closed && line.len() > 1 && line.first() == line.last() {
        line.pop();
    }
    match (closed, line.len()) {
        (_, 0 | 1) => None,
        (true, 3..) if is_simple(&line) => Some(format!("boundary(polygon({}))", points(&line))),
        // The outline of a logo touches itself where it goes into its holes: no area has it as its one boundary.
        (true, 3..) => {
            line.push(line[0]);
            Some(format!("polyline({})", points(&line)))
        }
        _ => Some(format!("polyline({})", points(&line))),
    }
}

fn drawn(layer: &str, lines: &[Line], out: &mut String) {
    let curves = lines
        .iter()
        .filter_map(|l| Some((curve(&l.points, l.closed)?, l.width)));
    for (i, (curve, width)) in curves.enumerate() {
        let _ = writeln!(
            out,
            "  let {layer}_{} = line({layer}(near), shape: {curve}, width: {})",
            i + 1,
            zap_mm(width)
        );
    }
}

/// The region of an outline: a rectangle by its size where it is one.
fn region(ring: &[Point2]) -> String {
    if let ([a, b, c, d], Some(bounds)) = (ring, Bounds::of(ring)) {
        let is_level = |p: &Point2, q: &Point2| p.x == q.x || p.y == q.y;
        let (w, h) = (bounds.max.x.0 - bounds.min.x.0, bounds.max.y.0 - bounds.min.y.0);
        let (x, y) = (bounds.min.x.0 + bounds.max.x.0, bounds.min.y.0 + bounds.max.y.0);
        let is_rect = is_level(a, b) && is_level(b, c) && is_level(c, d) && is_level(d, a);
        if is_rect && x % 2 == 0 && y % 2 == 0 {
            let center = at(Point2::new(Nm(x / 2), Nm(y / 2)));
            return format!("rect({}, {}, at: {center})", zap_mm(Nm(w)), zap_mm(Nm(h)));
        }
    }
    format!("polygon({})", points(ring))
}

fn areas(areas: &[Area], out: &mut String) {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for area in areas {
        let (layer, name) = match area.kind {
            SideKind::Mask => ("mask", "opening"),
            SideKind::Paste => ("paste", "window"),
            _ => ("silk", "mark"),
        };
        let count = counts.entry(name).or_default();
        *count += 1;
        let holes: String = area.holes.iter().map(|h| format!(" - {}", region(h))).collect();
        let _ = writeln!(
            out,
            "  let {name}_{count} = marking({layer}({}), shape: {}{holes})",
            area.rel.name(),
            region(&area.outer)
        );
    }
}
/// Where a model stands, as the arguments of `body`; `None` for one that is scaled.
fn placed(model: &Sexpr) -> Option<String> {
    let xyz = |head: &str| {
        let of = model.child(head).and_then(|c| c.child("xyz"));
        // Angles and factors are read as lengths to keep them exact.
        [0, 1, 2].map(|i| of.and_then(|c| c.mm(i)))
    };
    if xyz("scale").iter().flatten().any(|f| *f != Nm(1_000_000)) {
        return None;
    }
    let mut out = String::new();
    // Before KiCad 5 it was `at`, in inches.
    let inches = xyz("at").map(|v| v.map(|v| Nm(v.0 * 254 / 10)));
    let offset = xyz("offset");
    let [x, y, z] = [0, 1, 2].map(|i| offset[i].or(inches[i]).unwrap_or(Nm::ZERO));
    if (x, y, z) != (Nm::ZERO, Nm::ZERO, Nm::ZERO) {
        let _ = write!(out, ", at: ({}, {}, {})", zap_mm(x), zap_mm(y), zap_mm(z));
    }
    // KiCad turns clockwise, about x, then y, then z.
    let [a, b, c] = xyz("rotate").map(|v| Angle(-v.unwrap_or(Nm::ZERO).0).normalized());
    if c != Angle::ZERO {
        let _ = write!(out, ", rot: {}", zap_deg(c));
    }
    if a != Angle::ZERO || b != Angle::ZERO {
        let _ = write!(out, ", tilt: ({}, {})", zap_deg(a), zap_deg(b));
    }
    Some(out)
}

fn header(origin: &Origin) -> String {
    format!(
        "// `{}` of the library \"{}\", as Zap source. Licence: {}.\n",
        origin.id, origin.source, origin.licence
    )
}

fn doc(text: &str) -> String {
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    lines.map(|l| format!("/// {l}\n")).collect()
}

/// The name of a definition for the name it has in a library.
pub fn type_name(id: &str) -> String {
    let own = id.split_once(':').map_or(id, |(_, own)| own);
    Scope::new().fresh(&ident(own, false), "Part")
}

/// The file of a definition, without its ending: an import names both, `use kicad::sot_23::SOT_23`.
pub fn file_name(name: &str) -> String {
    name.to_lowercase()
}
/// The land pattern of a `.kicad_mod` file.
pub fn footprint(text: &str) -> Result<(Footprint, Vec<Loss>), KicadError> {
    crate::kicad::read_footprint(text)
}

/// A `.kicad_mod` file as the `package` module `name`; `model` is the path of its 3D model in the package it is written to.
pub fn package(
    name: &str,
    text: &str,
    origin: &Origin,
    model: Option<&str>,
    is_checked: bool,
) -> Result<Module, KicadError> {
    let tree = parse(text)?;
    let (footprint, mut losses) = match tree.head() {
        Some("footprint" | "module") => convert(&tree, Defaults::default()),
        other => {
            let found = other.unwrap_or("").to_owned();
            return Err(KicadError::format("footprint".to_owned(), found));
        }
    };
    let body = match (model, tree.children("model").find(|m| !m.flag("hide"))) {
        (Some(path), Some(of)) => {
            let pose = placed(of);
            if pose.is_none() {
                losses.push(Loss::new(
                    "footprint.model",
                    format!("the model of `{}` is scaled; it is left out", footprint.name),
                ));
            }
            pose.map(|pose| format!("  body(step({}){pose})\n", string(path)))
        }
        (Some(path), None) => {
            // Every model of SnapMagic that was looked at (six of six) has y up and stands on the board otherwise.
            let (pose, how) = match origin.source.as_str() {
                "snapmagic" => (", tilt: (90deg, 0deg)", "with y up, as SnapMagic draws them"),
                _ => ("", "as it is drawn"),
            };
            losses.push(Loss::new(
                "footprint.model",
                format!(
                    "`{}` does not say how its 3D model stands; it is taken {how} (`zap model --on` finds its place on the pads)",
                    footprint.name
                ),
            ));
            Some(format!("  body(step({}){pose})\n", string(path)))
        }
        (None, _) => None,
    };
    let mut out = header(origin);
    out.push_str("use std::design::provenance\nuse std::geometry::*\nuse std::layout::*\n");
    if body.is_some() {
        out.push_str("use std::mech::body\n");
    }
    out.push_str("use std::units::*\n\n");
    out.push_str(&doc(tree.value("descr").unwrap_or("")));
    let facets = if body.is_some() { "layout, body" } else { "layout" };
    let _ = writeln!(out, "package {name}() -> [{facets}] {{");
    let _ = writeln!(out, "  footprint({})", string(&footprint.name));
    let mut names = Scope::new();
    for of in &footprint.pads {
        let number = ident(&of.number, true);
        let base = match (number.is_empty(), of.kind) {
            (true, PadKind::Hole(_)) => "hole".to_owned(),
            (true, _) => "bare".to_owned(),
            (false, _) => format!("p{number}"),
        };
        out.push_str(&pad(of, &names.fresh(&base, "p")));
    }
    if footprint.courtyard.len() > 2 {
        let yard = points(&footprint.courtyard);
        let _ = writeln!(out, "  marking(courtyard(near), shape: polygon({yard}))");
    }
    drawn("silk", &footprint.silk, &mut out);
    drawn("fab", &footprint.fab, &mut out);
    areas(&footprint.areas, &mut out);
    out.push_str(&body.unwrap_or_default());
    out.push_str(&origin.fact(is_checked));
    out.push_str("}\n");
    Ok(Module {
        name: name.to_owned(),
        text: out,
        losses,
        mismatches: Vec::new(),
    })
}

/// The pad numbers a pin stands for: KiCad 10 writes several as `[1,3-5]`.
fn numbers(number: &str) -> Vec<String> {
    let Some(list) = number.strip_prefix('[').and_then(|n| n.strip_suffix(']')) else {
        return match number {
            "" => Vec::new(),
            n => vec![n.to_owned()],
        };
    };
    let mut out = Vec::new();
    for item in list.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        let split = |text: &str| {
            let digits = text.trim_start_matches(|c: char| !c.is_ascii_digit());
            let front = &text[..text.len() - digits.len()];
            Some((front.to_owned(), digits.parse::<u32>().ok()?))
        };
        let run = item.split_once('-').and_then(|(a, b)| {
            let ((front, a), (_, b)) = (split(a)?, split(b)?);
            (a <= b && b - a < 10_000).then_some((front, a..=b))
        });
        match run {
            Some((front, run)) => out.extend(run.map(|n| format!("{front}{n}"))),
            None => out.push(item.to_owned()),
        }
    }
    out
}

/// Pins that are one port.
struct Joined<'s> {
    /// The one that is drawn.
    pin: &'s LibPin,
    pads: Vec<String>,
}

/// The pins of a symbol as ports: supplies of one name are one, as are pins of one name in one place of one unit, which
/// KiCad joins. The units of a symbol are drawn at the same place, so the place alone would join two amplifiers.
/// Pins that lead nowhere are the second result.
fn ports(symbol: &LibSymbol) -> (Vec<Joined<'_>>, Vec<String>) {
    let mut out: Vec<Joined<'_>> = Vec::new();
    let mut unconnected = Vec::new();
    for pin in symbol.distinct_pins() {
        let pads = numbers(&pin.number);
        if pin.kind == PinType::NoConnect {
            unconnected.extend(pads);
            continue;
        }
        let is_supply = |p: &LibPin| matches!(p.kind, PinType::PowerIn | PinType::PowerOut);
        let is_named = !matches!(pin.name.as_str(), "" | "~");
        let same = out.iter_mut().find(|j| {
            let is_same_supply = is_supply(j.pin) && is_supply(pin);
            let is_same_place = j.pin.unit == pin.unit && j.pin.at == pin.at;
            is_named && j.pin.name == pin.name && (is_same_supply || is_same_place)
        });
        match same {
            Some(joined) => {
                joined.pads.extend(pads);
                if joined.pin.hidden && !pin.hidden {
                    joined.pin = pin;
                }
            }
            None => out.push(Joined { pin, pads }),
        }
    }
    (out, unconnected)
}

fn is_plain(number: &str) -> bool {
    number.len() < 9 && !number.starts_with('0') && number.bytes().all(|b| b.is_ascii_digit())
}

/// One pad as `PadId` has it.
fn pad_name(number: &str) -> String {
    if is_plain(number) {
        number.to_owned()
    } else {
        string(number)
    }
}

fn pad_id(numbers: &[String]) -> String {
    match numbers {
        [one] => pad_name(one),
        all => {
            // A list has elements of one kind: `["33", "MP"]`.
            let is_number = all.iter().all(|n| is_plain(n));
            let name = |n: &String| if is_number { n.clone() } else { string(n) };
            let all: Vec<String> = all.iter().map(name).collect();
            format!("[{}]", all.join(", "))
        }
    }
}

/// The drawings of the only unit of a symbol, in file order.
fn graphics(node: &Sexpr) -> Vec<&Sexpr> {
    let units = node.children("symbol").filter(|unit| {
        // `Name_1_2` is the De Morgan form.
        let style = unit
            .arg(0)
            .and_then(|n| n.rsplit('_').next()?.parse::<u32>().ok());
        style.is_none_or(|s| s < 2)
    });
    let all = units.flat_map(|u| u.items().iter());
    all.filter(|i| !matches!(i.head(), None | Some("pin" | "unit_name")))
        .collect()
}

/// One drawing as calls of `stroke`; none for what is no line, or a line that KiCad does not show.
fn strokes(item: &Sexpr) -> Vec<String> {
    let pt = |head: &str| item.point(head).map(|(x, y)| Pt::new(x, y));
    let zap = |p: &Pt| Point2::new(Nm(p.x), Nm(p.y));
    let xy = || -> Vec<Pt> {
        let pts = item.child("pts");
        let all = pts.into_iter().flat_map(|p| p.children("xy"));
        all.filter_map(|q| Some(Pt::new(q.mm(0)?, q.mm(1)?))).collect()
    };
    // The body color is that of the sheet here; only what is filled with the color of the lines is an area.
    let is_filled = item.child("fill").and_then(|f| f.value("type")) == Some("outline");
    let width = item
        .child("stroke")
        .and_then(|s| s.child("width"))
        .and_then(|w| w.mm(0));
    // KiCad's width for "no line" is negative, zero is the default of the sheet.
    let width = match width.unwrap_or(Nm::ZERO) {
        Nm::ZERO => DEFAULT_WIDTH,
        width => width.max(Nm::ZERO),
    };
    let call = |curve: String, width: Nm, is_filled: bool| {
        let filled = if is_filled { ", filled: true" } else { "" };
        (width > Nm::ZERO || is_filled).then(|| format!("stroke({curve}, width: {}{filled})", zap_mm(width)))
    };
    let line = |points: Vec<Pt>| {
        let points: Vec<Point2> = points.iter().map(zap).collect();
        // An open line is filled up to its chord, which gets no line.
        if is_filled && points.len() > 2 && points.first() != points.last() {
            let area = curve(&points, true).and_then(|c| call(c, Nm::ZERO, true));
            let line = curve(&points, false).and_then(|c| call(c, width, false));
            return area.into_iter().chain(line).collect();
        }
        let all = curve(&points, is_filled).and_then(|c| call(c, width, is_filled));
        Vec::from_iter(all)
    };
    let drawn = || -> Option<Vec<String>> {
        Some(match item.head()? {
            "rectangle" => {
                let (a, c) = (pt("start")?, pt("end")?);
                line(vec![a, Pt { x: c.x, y: a.y }, c, Pt { x: a.x, y: c.y }, a])
            }
            "polyline" => line(xy()),
            "circle" => {
                let radius = item.child("radius").and_then(|r| r.mm(0))?;
                Vec::from_iter(call(circle(zap(&pt("center")?), radius), width, is_filled))
            }
            "arc" => {
                let start = pt("start")?;
                let mut points = vec![start];
                points.extend(geom::arc(start, pt("mid")?, pt("end")?, ARC));
                line(points)
            }
            "bezier" => line(geom::bezier(xy().try_into().ok()?)),
            _ => return None,
        })
    };
    drawn().unwrap_or_default()
}

fn circle(center: Point2, radius: Nm) -> String {
    format!(
        "boundary(circle(d: {}, center: {}))",
        zap_mm(Nm(2 * radius.0)),
        at(center)
    )
}

/// The circle of an inverted pin and the wedge of a clock, as calls of `stroke`, and how much of the pin's line they take.
fn sign(pin: &LibPin) -> (Vec<String>, Nm) {
    let (dx, dy) = match pin.side() {
        PinSide::Left => (1, 0),
        PinSide::Right => (-1, 0),
        PinSide::Top => (0, -1),
        PinSide::Bottom => (0, 1),
    };
    // From the end of the pin: along its line, and beside it.
    let place = |along: i64, beside: i64| {
        let along = pin.length.0 + along;
        Point2::new(
            Nm(pin.at.0.0 + dx * along - dy * beside),
            Nm(pin.at.1.0 + dy * along + dx * beside),
        )
    };
    let mut out = Vec::new();
    let mut taken = Nm::ZERO;
    let mut add = |shape: String| out.push(format!("stroke({shape}, width: {})", zap_mm(DEFAULT_WIDTH)));
    if pin.shape.starts_with("inverted") {
        add(circle(place(-SIGN, 0), Nm(SIGN)));
        taken = Nm(2 * SIGN).min(pin.length);
    }
    if pin.shape.ends_with("clock") {
        let wedge = [place(0, SIGN), place(2 * SIGN, 0), place(0, -SIGN)];
        add(format!("polyline({})", points(&wedge)));
    }
    (out, taken)
}
/// The body of a `symbol` module, or `None` where a standard drawing or a box says the same.
fn drawing(
    node: &Sexpr,
    symbol: &LibSymbol,
    ports: &[(String, &LibPin)],
    losses: &mut Vec<Loss>,
) -> Option<String> {
    let graphics = graphics(node);
    let is_text = |g: &Sexpr| matches!(g.head(), Some("text" | "text_box"));
    let boxes = graphics.iter().filter(|g| g.head() == Some("rectangle")).count();
    let lines = graphics.iter().filter(|g| !is_text(g)).count() - boxes;
    let mut lose = |kind, what: &str| {
        losses.push(Loss::new(kind, format!("symbol `{}`: {what}", symbol.id)));
    };
    if graphics.iter().any(|g| is_text(g)) {
        lose("symbol.text", "the texts in the drawing are left out");
    }
    let hides_names = node.child("pin_names").is_some_and(|n| n.flag("hide"));
    let named = ports
        .iter()
        .filter(|(_, p)| !matches!(p.name.as_str(), "" | "~"))
        .count();
    let is_box = boxes > 0 && (lines == 0 || (!hides_names && named > 3));
    let has_sign = |shapes: &[&str]| {
        let mut pins = ports.iter().filter(|(_, p)| !p.hidden);
        pins.any(|(_, p)| shapes.contains(&p.shape.as_str()))
    };
    if has_sign(&[
        "input_low",
        "output_low",
        "clock_low",
        "edge_clock_high",
        "non_logic",
    ]) {
        lose("symbol.pin", "the signs of pins that are active low are left out");
    }
    let has_sign = has_sign(&["inverted", "clock", "inverted_clock"]);
    let signs: Vec<(Vec<String>, Nm)> = ports
        .iter()
        .map(|(_, pin)| if pin.hidden { Default::default() } else { sign(pin) })
        .collect();
    let anchors = ports.iter().zip(&signs).map(|((name, pin), (_, taken))| Anchor {
        name: name.clone(),
        also: Vec::new(),
        at: Point2::new(pin.at.0, pin.at.1),
        edge: match pin.side() {
            PinSide::Left => Side::Left,
            PinSide::Right => Side::Right,
            PinSide::Top => Side::Top,
            PinSide::Bottom => Side::Bottom,
        },
        lead: Nm(pin.length.0 - taken.0),
    });
    let is_apart = has_places(&anchors.collect::<Vec<_>>(), Metrics { g: SQUARE.0 });
    let is_boxed = symbol.units() > 1 || is_box || lines == 0 || !is_apart;
    if is_boxed && has_sign {
        lose("symbol.pin", "a box shows no signs of inverted pins and clocks");
    }
    if symbol.units() > 1 {
        lose("symbol.units", "its units are drawn as one box");
        return None;
    }
    if is_box || lines == 0 {
        if lines > 0 {
            lose(
                "symbol.drawing",
                "it is a box with the names of its pins; the lines in it are left out",
            );
        }
        return None;
    }
    if !is_apart {
        lose(
            "symbol.drawing",
            "two of its pins meet at one place of the grid of 2.54 mm; it is drawn as a box",
        );
        return None;
    }
    let mut out = String::new();
    let lines = graphics.iter().flat_map(|g| strokes(g));
    let lines = lines.chain(signs.iter().flat_map(|(lines, _)| lines.iter().cloned()));
    for (i, stroke) in lines.enumerate() {
        let _ = writeln!(out, "  let line_{} = {stroke}", i + 1);
    }
    for ((name, pin), (_, taken)) in ports.iter().zip(&signs) {
        let edge = match pin.side() {
            PinSide::Left => "left",
            PinSide::Right => "right",
            PinSide::Top => "top",
            PinSide::Bottom => "bottom",
        };
        let place = at(Point2::new(pin.at.0, pin.at.1));
        let _ = writeln!(
            out,
            "  pin_anchor({}, at: {place}, edge: {edge}, lead: {})",
            string(name),
            zap_mm(Nm(pin.length.0 - taken.0))
        );
    }
    Some(out)
}

/// The land pattern that a part is written for.
#[derive(Clone, Copy, Debug)]
pub struct Land<'l> {
    /// The name of its module, beside that of the part.
    pub name: &'l str,
    pub footprint: &'l Footprint,
}

/// The first property of any of these names, in any case of letters.
fn property(node: &Sexpr, names: &[&str]) -> Option<String> {
    let all = node.children("property");
    let mut found = all.filter(|p| {
        p.arg(0)
            .is_some_and(|k| names.iter().any(|n| k.eq_ignore_ascii_case(n)))
    });
    let value = found.find_map(|p| p.arg(1).filter(|v| !matches!(*v, "" | "~")))?;
    Some(value.to_owned())
}

/// A pin of a part as its component has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartPort {
    pub name: String,
    pub pads: Vec<String>,
    /// The meaning it is guessed to have (`SupplyIn`), as the component states it.
    pub meaning: Option<&'static str>,
}

/// What somebody knows of a part beside its symbol. It stands where a library leaves the limits open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    /// An expression of the type `Package` in place of the land pattern, which is then only compared.
    pub package: Option<String>,
    /// An expression of the type `Symbol` in place of what the library draws.
    pub symbol: Option<String>,
    /// What the statements use of `std::model`.
    pub models: Vec<&'static str>,
    /// Statements of the component, whole lines. They may use `std::units`, `std::electrical` and `limits` with its cases.
    pub statements: String,
}

/// [`Known`] of a part with these ports.
pub type Knowing<'k> = &'k dyn Fn(&[PartPort]) -> Known;

/// A symbol as a `component`. `texts` has the file of the symbol `name` and, where it extends another, those of the others,
/// each with the name of the symbol in it. The component is called `name`.
pub fn part(
    name: &str,
    texts: &[(&str, &str)],
    origin: &Origin,
    land: Option<Land<'_>>,
) -> Result<Module, KicadError> {
    part_of(name, texts, origin, land, None)
}

/// [`part`] with what is known of it.
pub fn known_part(
    name: &str,
    texts: &[(&str, &str)],
    origin: &Origin,
    land: Option<Land<'_>>,
    knowing: Knowing<'_>,
) -> Result<Module, KicadError> {
    part_of(name, texts, origin, land, Some(knowing))
}

fn part_of(
    name: &str,
    texts: &[(&str, &str)],
    origin: &Origin,
    land: Option<Land<'_>>,
    knowing: Option<Knowing<'_>>,
) -> Result<Module, KicadError> {
    let mut nodes = Vec::new();
    for (name, text) in texts {
        let node = symbol_in(text, name)?;
        nodes.push(
            node.ok_or_else(|| KicadError::format(format!("symbol {name}"), "no such symbol".to_owned()))?,
        );
    }
    let Some(own) = nodes.first() else {
        return Err(KicadError::format("symbol".to_owned(), "nothing".to_owned()));
    };
    // What is drawn comes from the first of them that draws anything.
    let node = nodes.iter().find(|n| n.child("symbol").is_some()).unwrap_or(own);
    let mut symbol = LibSymbol::parse(node);
    let id = LibSymbol::parse(own);
    symbol.id.clone_from(&id.id);
    let (joined, mut unconnected) = ports(&symbol);
    let mut scope = Scope::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for j in &joined {
        *counts.entry(ident(&j.pin.name, true)).or_default() += 1;
    }
    let names: Vec<String> = joined
        .iter()
        .map(|j| {
            let first = ident(j.pads.first().map_or("", String::as_str), true);
            let base = ident(&j.pin.name, true);
            let base = match counts.get(&base) {
                _ if base.is_empty() => format!("p{first}"),
                Some(2..) => format!("{base}_{first}"),
                _ => base,
            };
            scope.fresh(&base, &format!("p{first}"))
        })
        .collect();

    let meanings: Vec<Option<&'static str>> = joined.iter().map(|j| meaning_of(j.pin)).collect();
    let known = knowing.map(|knowing| {
        let ports = joined.iter().zip(&names).zip(&meanings);
        let ports = ports.map(|((j, name), meaning)| PartPort {
            name: name.clone(),
            pads: j.pads.clone(),
            meaning: *meaning,
        });
        knowing(&ports.collect::<Vec<_>>())
    });
    let own_package = known.as_ref().and_then(|k| k.package.clone());

    let mut losses = Vec::new();
    let mut mismatches = Vec::new();
    if let Some(land) = &land {
        let there: BTreeSet<&str> = land.footprint.pads.iter().map(|p| p.number.as_str()).collect();
        let pins = joined.iter().flat_map(|j| &j.pads).chain(&unconnected);
        let pins: BTreeSet<&str> = pins.map(String::as_str).collect();
        let copper = land
            .footprint
            .pads
            .iter()
            .filter(|p| !matches!(p.kind, PadKind::Hole(_)));
        let copper: BTreeSet<&str> = copper
            .map(|p| p.number.as_str())
            .filter(|n| !n.is_empty())
            .collect();
        for pin in pins.difference(&there) {
            mismatches.push(format!("the pin {pin} has no pad"));
        }
        let without_pin: Vec<String> = copper.difference(&pins).map(|pad| (*pad).to_owned()).collect();
        match known {
            // Who states the limits has read the pin table: a pad it does not name is one to leave open.
            Some(_) => unconnected.extend(without_pin),
            None => mismatches.extend(without_pin.iter().map(|pad| format!("the pad {pad} has no pin"))),
        }
        // `pads` may name only what is there.
        unconnected.retain(|n| there.contains(n.as_str()));
    }
    let on_board = |n: &String| land.as_ref().is_none_or(|l| l.footprint.pad(n).is_some());

    let drawn: Vec<(String, &LibPin)> = names.iter().cloned().zip(joined.iter().map(|j| j.pin)).collect();
    let drawing_name = format!("{name}_Symbol");
    let plain: Vec<Port> = drawn
        .iter()
        .map(|(name, pin)| Port {
            name: name.clone(),
            number: pin.number.clone(),
            meaning: None,
        })
        .collect();
    let own_symbol = known.as_ref().and_then(|k| k.symbol.clone());
    let standard = own_symbol.unwrap_or_else(|| symbol_expr(&symbol, &plain));
    let is_standard = !standard.starts_with("Box") && standard != "Auto";
    let drawing = match is_standard {
        true => None,
        false => drawing(node, &symbol, &drawn, &mut losses),
    };

    let mut out = header(origin);
    out.push_str("use std::design::{ limits, provenance }\nuse std::electrical::*\n");
    if drawing.is_some() {
        out.push_str("use std::geometry::*\n");
    }
    if let Some(known) = known.as_ref().filter(|k| !k.models.is_empty()) {
        let _ = writeln!(out, "use std::model::{{{}}}", known.models.join(", "));
    }
    out.push_str("use std::package::*\n");
    let maker = property(own, &["Manufacturer", "MF", "Manufacturer_Name"]);
    let number = property(
        own,
        &[
            "MPN",
            "MP",
            "Manufacturer_Part_Number",
            "Manufacturer Part Number",
        ],
    );
    let bought = maker.zip(number);
    if bought.is_some() {
        out.push_str("use std::parts::PartId\n");
    }
    out.push_str("use std::symbol::*\n");
    if drawing.is_some() || known.is_some() {
        out.push_str("use std::units::*\n");
    }
    if let Some(land) = land.as_ref().filter(|_| own_package.is_none()) {
        let _ = writeln!(out, "use ./{}::{}", file_name(land.name), land.name);
    }
    out.push('\n');
    if let Some(drawing) = &drawing {
        let _ = writeln!(out, "symbol {drawing_name}() -> [schematic] {{");
        out.push_str(drawing);
        out.push_str(&origin.fact(mismatches.is_empty() && land.is_some()));
        out.push_str("}\n\n");
    }
    out.push_str(&doc(&id.description));
    let datasheet = property(own, &["Datasheet"]).unwrap_or_default();
    if !datasheet.is_empty() {
        let _ = writeln!(out, "/// Datasheet: {datasheet}");
    }

    let _ = writeln!(out, "component {name}(");
    let _ = writeln!(out, "  value: String = {},", string(&id.value));
    if let Some((maker, number)) = &bought {
        let _ = writeln!(
            out,
            "  part: PartId = PartId {{ manufacturer: {}, mpn: {}, datasheet: {} }},",
            string(maker),
            string(number),
            string(&datasheet)
        );
    }
    let package = own_package.unwrap_or_else(|| {
        let land = land.as_ref();
        land.map_or("Unspecified".to_owned(), |l| format!("Custom({}())", l.name))
    });
    let _ = writeln!(out, "  package: Package = {package},");
    if !joined.is_empty() {
        let pads = joined.iter().zip(&names).map(|(j, name)| {
            let there: Vec<String> = j.pads.iter().filter(|n| on_board(n)).cloned().collect();
            format!("{name}: {}", pad_id(&there))
        });
        let pads: Vec<String> = pads.collect();
        for line in entries("pads: {Pin: PadId} = { ", &pads, " },").lines() {
            let _ = writeln!(out, "  {line}");
        }
    }
    if !unconnected.is_empty() {
        let _ = writeln!(out, "  unconnected: PadId = {},", pad_id(&unconnected));
    }
    let shown = match &drawing {
        Some(_) => format!("Custom({drawing_name}())"),
        None => standard,
    };
    for line in format!("symbol: Symbol = {shown},").lines() {
        let _ = writeln!(out, "  {line}");
    }
    out.push_str(") {\n");
    if meanings.iter().any(Option::is_some) {
        out.push_str("  // What the pins mean is a guess, from the pin types and names of the library.\n");
    }
    for (name, meaning) in names.iter().zip(&meanings) {
        let _ = match meaning {
            Some(meaning) => writeln!(out, "  port {name}: Net is {meaning}"),
            None => writeln!(out, "  port {name}: Net"),
        };
    }
    match &known {
        Some(known) => {
            out.push('\n');
            out.push_str(&known.statements);
        }
        None => out.push_str(
        "\n  // The library has no limits: nothing here says what the pins bear or need. State it with the page, as\n  // \
         `require(PIN, voltage: <= 6V, level: abs_max, because: \"ds page 4\")`, and then `limits(datasheet(\"ds page 4\"))`.\n  \
         limits(unknown)\n",
        ),
    }
    out.push_str(&origin.fact(mismatches.is_empty() && land.is_some()));
    out.push_str("}\n");
    Ok(Module {
        name: name.to_owned(),
        text: out,
        losses,
        mismatches,
    })
}
