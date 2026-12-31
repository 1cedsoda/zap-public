//! Symbols and footprints of EasyEDA's Standard edition, from the file that its editor saves as "EasyEDA Source" (JSON):
//! <https://docs.easyeda.com/en/DocumentFormat/EasyEDA-Format-Standard/index.html>. They are written in KiCad's words, so
//! that one reader makes modules of both.
//!
//! A length is 10 mil and y points down. A shape is one string, its fields apart by `~` and those of a pin by `^^`.

use std::fmt::Write as _;

use serde_json::Value;
use zap_base::num::round::round_f64_to_i64;
use zap_base::num::{Nm, math};
use zap_geom::drawing::Xy;

use crate::drawing::svg::polylines;
use crate::kicad::units::kicad_mm;

#[cfg(test)]
mod tests;

/// Nanometers of one unit.
const UNIT: f64 = 254_000.0;
/// How far chords may lie from their curve, in units: 2 µm.
const CHORD: f64 = 0.008;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Symbol,
    Footprint,
}

/// A definition of the file as the text of a `.kicad_sym` or `.kicad_mod` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Converted {
    pub kind: Kind,
    pub name: String,
    pub text: String,
    /// What the file says about its rights.
    pub licence: Option<String>,
}

/// The definitions of a file: a symbol, a footprint, or a symbol with the footprint it is sold on. Empty for a file that is
/// something else, a board or a sheet of EasyEDA included.
pub fn read(text: &str) -> Vec<Converted> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut add = |of: &Value| {
        let title = of.get("title").and_then(Value::as_str);
        // The drawing is the file itself, an object in it, or that object as a text.
        let own = match of.get("dataStr") {
            Some(Value::String(text)) => serde_json::from_str(text).unwrap_or(Value::Null),
            Some(object) => object.clone(),
            None => of.clone(),
        };
        out.extend(document(&own, title));
    };
    add(&root);
    if let Some(package) = root.get("packageDetail") {
        add(package);
    }
    out
}

fn document(of: &Value, title: Option<&str>) -> Option<Converted> {
    let head = of.get("head")?;
    let kind = head.get("docType")?;
    let kind = kind.as_str().map_or_else(|| kind.to_string(), str::to_owned);
    let number = |name: &str| {
        let of = head.get(name)?;
        of.as_f64().or_else(|| of.as_str()?.trim().parse().ok())
    };
    let sheet = Sheet {
        origin: (number("x").unwrap_or(0.0), number("y").unwrap_or(0.0)),
        about: head.get("c_para").unwrap_or(&Value::Null),
        shapes: of
            .get("shape")?
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .collect(),
    };
    let (kind, name, text) = match kind.as_str() {
        "2" => {
            let name = sheet.property(&["name"]).or(title)?;
            (Kind::Symbol, name, sheet.symbol(name))
        }
        "4" => {
            let name = sheet.property(&["package", "name"]).or(title)?;
            (Kind::Footprint, name, sheet.footprint(name))
        }
        _ => return None,
    };
    Some(Converted {
        kind,
        name: file_name(name),
        text,
        licence: head.get("licence").and_then(Value::as_str).map(str::to_owned),
    })
}

/// A name that is one of a file too.
fn file_name(name: &str) -> String {
    name.trim().replace(['/', '\\', ':'], "_")
}

struct Sheet<'a> {
    origin: Xy,
    /// Names and values that people gave it.
    about: &'a Value,
    shapes: Vec<&'a str>,
}

/// A field of a shape; empty where the shape ends before it.
fn field<'a>(fields: &[&'a str], at: usize) -> &'a str {
    fields.get(at).map_or("", |f| f.trim())
}

fn number(fields: &[&str], at: usize) -> f64 {
    let of: Option<f64> = field(fields, at).parse().ok();
    of.filter(|v| v.is_finite()).unwrap_or(0.0)
}

fn mm(units: f64) -> String {
    kicad_mm(Nm(round_f64_to_i64(units * UNIT).unwrap_or(0)))
}

fn quoted(text: &str) -> String {
    format!(
        "\"{}\"",
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    )
}

/// `x y x y`, also with commas.
fn pairs(text: &str) -> Vec<Xy> {
    let all = text.split([' ', ',']).filter_map(|n| n.parse::<f64>().ok());
    let all: Vec<f64> = all.collect();
    all.as_chunks::<2>().0.iter().map(|[x, y]| (*x, *y)).collect()
}

fn is_filled(color: &str) -> bool {
    !matches!(color, "" | "none" | "transparent")
}

/// The layer of KiCad for the number of one; `None` for what is no part of a land pattern, such as notes.
fn layer(id: &str) -> Option<&'static str> {
    Some(match id {
        "1" => "F.Cu",
        "2" => "B.Cu",
        "3" => "F.SilkS",
        "4" => "B.SilkS",
        "5" => "F.Paste",
        "6" => "B.Paste",
        "7" => "F.Mask",
        "8" => "B.Mask",
        "10" => "Edge.Cuts",
        "13" | "99" => "F.Fab",
        "14" => "B.Fab",
        _ => return None,
    })
}

/// A drawing that KiCad has no kind for: its reader tells what is on this layer and left out.
fn left_out(on: &str) -> String {
    format!("(fp_image (layer \"{on}\"))")
}
impl Sheet<'_> {
    fn property(&self, names: &[&str]) -> Option<&str> {
        let mut found = names.iter().filter_map(|n| self.about.get(*n)?.as_str());
        found.find(|text| !text.trim().is_empty())
    }

    /// KiCad's numbers of a place; `up` where y points up in the file that is written.
    fn at(&self, (x, y): Xy, up: bool) -> String {
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        format!("{} {}", mm(x), mm(if up { -y } else { y }))
    }

    fn points(&self, all: &[Xy], up: bool) -> String {
        let all: Vec<String> = all.iter().map(|p| format!("(xy {})", self.at(*p, up))).collect();
        format!("(pts {})", all.join(" "))
    }

    fn symbol(&self, name: &str) -> String {
        let mut out = format!("(kicad_symbol_lib (symbol {}", quoted(&file_name(name)));
        let mut property = |name: &str, value: Option<&str>| {
            if let Some(value) = value {
                let _ = write!(out, "\n (property {} {})", quoted(name), quoted(value));
            }
        };
        property("Value", Some(name));
        let package = self.property(&["package"]).map(file_name);
        property("Footprint", package.as_deref());
        property(
            "Manufacturer",
            self.property(&["Manufacturer", "BOM_Manufacturer"]),
        );
        let part = ["Manufacturer Part", "BOM_Manufacturer Part"];
        property("MPN", self.property(&part));
        property("Datasheet", self.property(&["Datasheet", "datasheet"]));
        property("Description", self.property(&["Description", "description"]));
        let _ = write!(out, "\n (symbol {}", quoted(&format!("{}_1_1", file_name(name))));
        for shape in &self.shapes {
            let drawn = match shape.split_once('~') {
                Some(("P", _)) => self.pin(shape),
                _ => self.drawing(shape),
            };
            if let Some(drawn) = drawn {
                let _ = write!(out, "\n  {drawn}");
            }
        }
        out.push_str(")))\n");
        out
    }

    fn pin(&self, shape: &str) -> Option<String> {
        let parts: Vec<Vec<&str>> = shape.split("^^").map(|part| part.split('~').collect()).collect();
        let (own, dot, line) = (parts.first()?, parts.get(1)?, parts.get(2)?);
        let tip = (number(dot, 0), number(dot, 1));
        let path = polylines(field(line, 0), CHORD).into_iter().next()?.0;
        let far = |p: &Xy| math::sqrt((p.0 - tip.0).powi(2) + (p.1 - tip.1).powi(2));
        // The line may start at either end.
        let ends = [path.first()?, path.last()?];
        let body = ends.into_iter().max_by(|a, b| far(a).total_cmp(&far(b)))?;
        let (dx, dy) = (body.0 - tip.0, body.1 - tip.1);
        let angle = match (dx.abs() >= dy.abs(), dx < 0.0, dy > 0.0) {
            (true, false, _) => 0,
            (true, true, _) => 180,
            (false, _, false) => 90,
            (false, _, true) => 270,
        };
        let kind = match field(own, 2) {
            "1" => "input",
            "2" => "output",
            "3" => "bidirectional",
            "4" => "power_in",
            _ => "unspecified",
        };
        let text = |at: usize| parts.get(at).map_or("", |of| field(of, 4));
        let hidden = if field(own, 1) == "show" {
            ""
        } else {
            " (hide yes)"
        };
        Some(format!(
            "(pin {kind} line (at {} {angle}) (length {}){hidden} (name {}) (number {}))",
            self.at(tip, true),
            mm(far(body)),
            quoted(text(3)),
            quoted(text(4)),
        ))
    }

    /// A line or an area of a symbol.
    fn drawing(&self, shape: &str) -> Option<String> {
        let style = |width: f64, color: &str| {
            let fill = if is_filled(color) { "outline" } else { "none" };
            format!("(stroke (width {})) (fill (type {fill}))", mm(width))
        };
        let f: Vec<&str> = shape.split('~').collect();
        let (lines, width, color) = match f[0] {
            "R" => {
                let (x, y, w, h) = (number(&f, 1), number(&f, 2), number(&f, 5), number(&f, 6));
                return Some(format!(
                    "(rectangle (start {}) (end {}) {})",
                    self.at((x, y), true),
                    self.at((x + w, y + h), true),
                    style(number(&f, 8), field(&f, 10))
                ));
            }
            "PL" => (vec![pairs(field(&f, 1))], number(&f, 3), "none"),
            "PG" => {
                let mut ring = pairs(field(&f, 1));
                ring.extend(ring.first().copied());
                (vec![ring], number(&f, 3), field(&f, 5))
            }
            "L" => {
                let ends = vec![(number(&f, 1), number(&f, 2)), (number(&f, 3), number(&f, 4))];
                (vec![ends], number(&f, 6), "none")
            }
            "C" | "E" => {
                // An ellipse has a second radius, and what follows comes one later.
                let more = usize::from(f[0] == "E");
                let (cx, cy, rx, ry) = (number(&f, 1), number(&f, 2), number(&f, 3), number(&f, 3 + more));
                let (width, color) = (number(&f, 5 + more), field(&f, 7 + more));
                if mm(rx) == mm(ry) {
                    let (center, radius) = (self.at((cx, cy), true), mm(rx));
                    let style = style(width, color);
                    return Some(format!("(circle (center {center}) (radius {radius}) {style})"));
                }
                let (left, right) = (cx - rx, cx + rx);
                let path =
                    format!("M {left} {cy} A {rx} {ry} 0 1 1 {right} {cy} A {rx} {ry} 0 1 1 {left} {cy} Z");
                let lines = polylines(&path, CHORD).into_iter().map(|(line, _)| line);
                (lines.collect(), width, color)
            }
            "PT" | "A" => {
                // An arc has the place of its handles before the color.
                let more = usize::from(f[0] == "A");
                let lines = polylines(field(&f, 1), CHORD).into_iter().map(|(line, _)| line);
                (lines.collect(), number(&f, 3 + more), field(&f, 5 + more))
            }
            "T" if field(&f, 1) == "L" => {
                let at = self.at((number(&f, 2), number(&f, 3)), true);
                return Some(format!("(text {} (at {at} 0))", quoted(field(&f, 12))));
            }
            _ => return None,
        };
        let lines = lines.iter().filter(|line| line.len() > 1);
        let lines =
            lines.map(|line| format!("(polyline {} {})", self.points(line, true), style(width, color)));
        Some(lines.collect::<Vec<_>>().join("\n  "))
    }

    fn footprint(&self, name: &str) -> String {
        let mut out = format!("(footprint {} (layer \"F.Cu\")", quoted(&file_name(name)));
        if let Some(about) = self.property(&["Description", "description"]) {
            let _ = write!(out, " (descr {})", quoted(about));
        }
        for shape in &self.shapes {
            let f: Vec<&str> = shape.split('~').collect();
            let drawn = match f[0] {
                // Pictures and drawings from elsewhere; the outline of the 3D model is one too.
                "SVGNODE" if !shape.contains("outline3D") => {
                    let node = shape
                        .split_once('~')
                        .and_then(|(_, node)| serde_json::from_str::<Value>(node).ok());
                    let on = node.as_ref().and_then(|n| layer(n.get("layerid")?.as_str()?));
                    on.map(left_out)
                }
                "PAD" => self.pad(&f),
                "HOLE" => {
                    let (at, d) = (
                        self.at((number(&f, 1), number(&f, 2)), false),
                        mm(2.0 * number(&f, 3)),
                    );
                    Some(format!(
                        "(pad \"\" np_thru_hole circle (at {at}) (size {d} {d}) (drill {d}) (layers \"*.Cu\" \"*.Mask\"))"
                    ))
                }
                "VIA" => {
                    let at = self.at((number(&f, 1), number(&f, 2)), false);
                    let (d, hole) = (mm(number(&f, 3)), mm(2.0 * number(&f, 5)));
                    Some(format!(
                        "(pad \"\" thru_hole circle (at {at}) (size {d} {d}) (drill {hole}) (layers \"*.Cu\" \"*.Mask\"))"
                    ))
                }
                _ => self.mark(&f),
            };
            if let Some(drawn) = drawn {
                let _ = write!(out, "\n {drawn}");
            }
        }
        out.push_str(")\n");
        out
    }

    fn pad(&self, f: &[&str]) -> Option<String> {
        let center = (number(f, 2), number(f, 3));
        let (w, h) = (number(f, 4), number(f, 5));
        let (radius, length) = (number(f, 9), number(f, 13));
        // Either there is a hole, or the copper is on one side.
        let is_bored = radius > 0.0;
        let (kind, layers) = match (is_bored, field(f, 15), field(f, 6)) {
            (true, "N", _) => ("np_thru_hole", "\"*.Cu\" \"*.Mask\""),
            (true, ..) => ("thru_hole", "\"*.Cu\" \"*.Mask\""),
            (false, _, "2") => ("smd", "\"B.Cu\" \"B.Mask\" \"B.Paste\""),
            (false, _, "11") => ("smd", "\"*.Cu\" \"*.Mask\""),
            _ => ("smd", "\"F.Cu\" \"F.Mask\" \"F.Paste\""),
        };
        let shape = match field(f, 1) {
            "RECT" => "rect",
            "POLYGON" => "custom",
            "ELLIPSE" if mm(w) == mm(h) => "circle",
            _ => "oval",
        };
        let mut more = String::new();
        if is_bored {
            // A slot runs along the longer side of its pad.
            let d = mm(2.0 * radius);
            let _ = match (length > 2.0 * radius, w > h) {
                (false, _) => write!(more, " (drill {d})"),
                (true, true) => write!(more, " (drill oval {} {d})", mm(length)),
                (true, false) => write!(more, " (drill oval {d} {})", mm(length)),
            };
        }
        let _ = write!(more, " (solder_mask_margin {})", mm(number(f, 18)));
        if number(f, 17) != 0.0 {
            let _ = write!(more, " (solder_paste_margin {})", mm(number(f, 17)));
        }
        let number_ = quoted(field(f, 8));
        if shape == "custom" {
            // Its corners are on the board as they lie; the anchor is a grain at one of them.
            let ring = pairs(field(f, 10));
            let first = *ring.first()?;
            let own: Vec<String> = ring
                .iter()
                .map(|p| format!("(xy {} {})", mm(p.0 - first.0), mm(p.1 - first.1)))
                .collect();
            return Some(format!(
                "(pad {number_} {kind} custom (at {}) (size 0.001 0.001) (layers {layers}){more} (options (anchor circle)) \
                 (primitives (gr_poly (pts {}) (width 0) (fill yes))))",
                self.at(first, false),
                own.join(" ")
            ));
        }
        let turn = match field(f, 11) {
            "" | "0" => String::new(),
            angle => format!(" {}", angle.parse::<f64>().ok()?),
        };
        Some(format!(
            "(pad {number_} {kind} {shape} (at {}{turn}) (size {} {}) (layers {layers}){more})",
            self.at(center, false),
            mm(w),
            mm(h)
        ))
    }

    /// What a footprint draws beside its pads.
    fn mark(&self, f: &[&str]) -> Option<String> {
        let line = |points: &[Xy], width: f64, on: &str| {
            let lines = points.windows(2).map(|ends| {
                format!(
                    "(fp_line (start {}) (end {}) (stroke (width {})) (layer \"{on}\"))",
                    self.at(ends[0], false),
                    self.at(ends[1], false),
                    mm(width)
                )
            });
            lines.collect::<Vec<_>>().join("\n ")
        };
        let area = |points: &[Xy], width: f64, on: &str| {
            let points = self.points(points, false);
            format!(
                "(fp_poly {points} (stroke (width {})) (fill yes) (layer \"{on}\"))",
                mm(width)
            )
        };
        match f[0] {
            "TRACK" => Some(line(&pairs(field(f, 4)), number(f, 1), layer(field(f, 2))?)),
            "ARC" => {
                let on = layer(field(f, 2))?;
                let lines = polylines(field(f, 4), CHORD);
                let lines = lines.iter().map(|(points, _)| line(points, number(f, 1), on));
                Some(lines.collect::<Vec<_>>().join("\n "))
            }
            "CIRCLE" => {
                let (x, y, r) = (number(f, 1), number(f, 2), number(f, 3));
                Some(format!(
                    "(fp_circle (center {}) (end {}) (stroke (width {})) (fill no) (layer \"{}\"))",
                    self.at((x, y), false),
                    self.at((x + r, y), false),
                    mm(number(f, 4)),
                    layer(field(f, 5))?
                ))
            }
            "RECT" => {
                let on = layer(field(f, 5))?;
                let (x, y, w, h) = (number(f, 1), number(f, 2), number(f, 3), number(f, 4));
                let mut ring = vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                if is_filled(field(f, 9)) {
                    return Some(area(&ring, number(f, 8), on));
                }
                ring.push((x, y));
                Some(line(&ring, number(f, 8), on))
            }
            "SOLIDREGION" => {
                let on = match (field(f, 4), layer(field(f, 1))) {
                    // A hole without copper of any shape.
                    ("npth", _) => "Edge.Cuts",
                    ("solid", Some(on)) => on,
                    // What is taken out of another region.
                    (_, on) => return on.map(left_out),
                };
                let areas = polylines(field(f, 3), CHORD);
                let areas = areas.iter().filter(|(points, _)| points.len() > 2);
                let areas = areas.map(|(points, _)| area(points, 0.0, on));
                Some(areas.collect::<Vec<_>>().join("\n "))
            }
            "TEXT" if field(f, 1) == "L" && field(f, 12) != "none" => Some(format!(
                "(fp_text user {} (at {} 0) (layer \"{}\"))",
                quoted(field(f, 10)),
                self.at((number(f, 2), number(f, 3)), false),
                layer(field(f, 7))?
            )),
            _ => None,
        }
    }
}
